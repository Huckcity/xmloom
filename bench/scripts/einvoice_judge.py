#!/usr/bin/env python3
"""Independent judge for e-invoice validation.

For every test document, run the official validation artefact (compiled
Schematron XSLT, or a .sch through SchXslt) with Saxon-HE and with xmloom,
and compare the SVRL outputs: the set of (rule id, location) for failed
asserts and successful reports must be identical, as must the fired-rule
count. Unit-test expectations shipped with the rule sets (success/error per
rule id) are checked for both engines.

Usage: einvoice_judge.py --xmloom target/release/xmloom --out bench/results/einvoice.json
"""
import argparse, json, os, subprocess, sys, tempfile, time, collections
from lxml import etree
from saxonche import PySaxonProcessor

SVRL = 'http://purl.oclc.org/dsdl/svrl'
VEFA = 'http://difi.no/xsd/vefa/validator/1.0'
ROOT = os.path.join(os.path.dirname(__file__), '..')
CORPUS = os.path.join(ROOT, 'corpus')


def svrl_summary(text):
    doc = etree.fromstring(text.encode('utf-8') if isinstance(text, str) else text)
    failed, reports = [], []
    fired = 0
    for el in doc.iter():
        tag = el.tag if isinstance(el.tag, str) else ''
        if tag == '{%s}failed-assert' % SVRL:
            failed.append((el.get('id') or el.get('test'), el.get('location'), (el.get('flag') or '')))
        elif tag == '{%s}successful-report' % SVRL:
            reports.append((el.get('id') or el.get('test'), el.get('location'), (el.get('flag') or '')))
        elif tag == '{%s}fired-rule' % SVRL:
            fired += 1
    return {'failed': sorted(failed), 'reports': sorted(reports), 'fired': fired}


def extract_unit_tests(path, tmpdir):
    """Split a VEFA testSet file into individual documents with expectations."""
    doc = etree.parse(path)
    out = []
    for i, t in enumerate(doc.getroot().findall('{%s}test' % VEFA)):
        a = t.find('{%s}assert' % VEFA)
        succ = [e.text.strip() for e in a.findall('{%s}success' % VEFA)] if a is not None else []
        err = [e.text.strip() for e in a.findall('{%s}error' % VEFA)] if a is not None else []
        warn = [e.text.strip() for e in a.findall('{%s}warning' % VEFA)] if a is not None else []
        body = [c for c in t if isinstance(c.tag, str) and not c.tag.startswith('{%s}' % VEFA)]
        if not body:
            continue
        fn = os.path.join(tmpdir, '%s-%s-%d.xml' % (os.path.basename(os.path.dirname(path)), os.path.basename(path)[:-4], i))
        with open(fn, 'wb') as f:
            f.write(etree.tostring(body[0], xml_declaration=True, encoding='UTF-8'))
        out.append({'file': fn, 'success': succ, 'error': err, 'warning': warn, 'source': os.path.relpath(path, CORPUS)})
    return out


def run_xmloom(exe, xsl, src, outfile):
    t = time.time()
    p = subprocess.run([exe, '-s:' + src, '-xsl:' + xsl, '-o:' + outfile], capture_output=True, text=True, timeout=300)
    dt = time.time() - t
    if p.returncode != 0:
        return None, dt, p.stderr.strip()[:500]
    with open(outfile, 'rb') as f:
        return f.read(), dt, None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--xmloom', default=os.path.join(ROOT, '..', 'target', 'release', 'xmloom'))
    ap.add_argument('--out', default=os.path.join(ROOT, 'results', 'einvoice.json'))
    ap.add_argument('--only', default=None)
    ap.add_argument('--limit', type=int, default=0)
    args = ap.parse_args()
    tmp = tempfile.mkdtemp(prefix='einv-', dir=os.path.join(ROOT, 'results'))

    suites = []
    en = os.path.join(CORPUS, 'en16931')
    for syntax, xsl in [('ubl', 'ubl/xslt/EN16931-UBL-validation.xslt'), ('cii', 'cii/xslt/EN16931-CII-validation.xslt')]:
        docs = []
        exdir = os.path.join(en, syntax, 'examples')
        if os.path.isdir(exdir):
            for f in sorted(os.listdir(exdir)):
                if f.lower().endswith('.xml'):
                    docs.append({'file': os.path.join(exdir, f), 'success': [], 'error': [], 'warning': [], 'source': os.path.join('en16931', syntax, 'examples', f)})
        unit_dirs = [os.path.join(en, 'test', d) for d in os.listdir(os.path.join(en, 'test')) if (syntax.upper() in d or (syntax == 'cii' and d == 'cii'))]
        for ud in unit_dirs:
            for root, _, files in os.walk(ud):
                for f in sorted(files):
                    if f.endswith('.xml'):
                        try:
                            docs.extend(extract_unit_tests(os.path.join(root, f), tmp))
                        except Exception as e:
                            print('skip', f, e, file=sys.stderr)
        suites.append(('EN16931-' + syntax.upper(), os.path.join(en, xsl), docs, None))
    # Peppol BIS 3 (Schematron sources compiled by SchXslt for Saxon)
    peppol_xsl = os.path.join(ROOT, 'tools', 'peppol', 'PEPPOL-EN16931-UBL.xsl')
    if os.path.exists(peppol_xsl):
        docs = []
        pdir = os.path.join(CORPUS, 'peppol', 'rules')
        for f in sorted(os.listdir(os.path.join(pdir, 'examples'))):
            if f.endswith('.xml'):
                docs.append({'file': os.path.join(pdir, 'examples', f), 'success': [], 'error': [], 'warning': [], 'source': 'peppol/examples/' + f})
        for d in sorted(os.listdir(pdir)):
            if d.startswith('unit-UBL'):
                for f in sorted(os.listdir(os.path.join(pdir, d))):
                    if f.endswith('.xml'):
                        try:
                            docs.extend(extract_unit_tests(os.path.join(pdir, d, f), tmp))
                        except Exception as e:
                            print('skip', f, e, file=sys.stderr)
        suites.append(('PEPPOL-BIS3-UBL', peppol_xsl, docs, os.path.join(CORPUS, 'peppol', 'rules', 'sch', 'PEPPOL-EN16931-UBL.sch')))
        # Peppol BIS 3 CII rules
        cdocs = []
        for d in sorted(os.listdir(pdir)):
            if d.startswith('unit-CII'):
                for f in sorted(os.listdir(os.path.join(pdir, d))):
                    if f.endswith('.xml'):
                        try:
                            cdocs.extend(extract_unit_tests(os.path.join(pdir, d, f), tmp))
                        except Exception as e:
                            print('skip', f, e, file=sys.stderr)
        ciiex = os.path.join(CORPUS, 'en16931', 'cii', 'examples')
        for f in sorted(os.listdir(ciiex)):
            if f.endswith('.xml'):
                cdocs.append({'file': os.path.join(ciiex, f), 'success': [], 'error': [], 'warning': [], 'source': 'en16931/cii/examples/' + f})
        suites.append(('PEPPOL-BIS3-CII', os.path.join(ROOT, 'tools', 'peppol', 'PEPPOL-EN16931-CII.xsl'), cdocs, os.path.join(CORPUS, 'peppol', 'rules', 'sch', 'PEPPOL-EN16931-CII.sch')))
        # CEN EN 16931 UBL rules from Schematron source (native compile vs SchXslt)
        ubl_docs = [d for d in suites[0][2]]
        suites.append(('CEN-EN16931-UBL-sch', os.path.join(ROOT, 'tools', 'peppol', 'CEN-EN16931-UBL.xsl'), ubl_docs, os.path.join(CORPUS, 'peppol', 'rules', 'sch', 'CEN-EN16931-UBL.sch')))

    xrs = os.path.join(CORPUS, 'xrechnung-schematron')
    if os.path.isdir(xrs):
        for syn, dirs, pat, rel in [('UBL', ['ubl-inv', 'ubl-cn'], '_ubl.xml', 'ubl/XRechnung-UBL-validation.sch'), ('CII', ['cii'], '_uncefact.xml', 'cii/XRechnung-CII-validation.sch')]:
            docs = []
            for d in dirs:
                dd = os.path.join(xrs, 'test', 'instances', d)
                for f in sorted(os.listdir(dd)):
                    if f.endswith('.xml'):
                        docs.append({'file': os.path.join(dd, f), 'success': [], 'error': [], 'warning': [], 'source': 'xrechnung/%s/%s' % (d, f)})
            ts = os.path.join(CORPUS, 'xrechnung-testsuite', 'src', 'test')
            for root_, _, files in os.walk(ts):
                for f in sorted(files):
                    if f.endswith(pat):
                        docs.append({'file': os.path.join(root_, f), 'success': [], 'error': [], 'warning': [], 'source': 'xrechnung-testsuite/' + f})
            suites.append(('XRechnung-' + syn, os.path.join(ROOT, 'tools', 'peppol', 'XRechnung-%s.xsl' % syn), docs, os.path.join(xrs, 'src', 'validation', 'schematron', rel)))
    results = {'suites': []}
    with PySaxonProcessor(license=False) as proc:
        x30 = proc.new_xslt30_processor()
        xpp = proc.new_xpath_processor()
        canon_cache = {}
        def canon(docfile, loc):
            key = (docfile, loc)
            if key in canon_cache:
                return canon_cache[key]
            try:
                node = proc.parse_xml(xml_file_name=os.path.abspath(docfile))
                xpp.set_context(xdm_item=node)
                v = xpp.evaluate_single('path(' + loc + ')')
                r = str(v) if v is not None else loc
            except Exception:
                r = loc
            canon_cache[key] = r
            return r
        for name, xsl, docs, native in suites:
            if args.only and args.only not in name:
                continue
            if args.limit:
                docs = docs[:args.limit]
            print('==', name, len(docs), 'documents', flush=True)
            t0 = time.time()
            exe = x30.compile_stylesheet(stylesheet_file=os.path.abspath(xsl))
            saxon_compile = time.time() - t0
            stats = collections.Counter()
            mismatches = []
            sx_time = xm_time = 0.0
            # xmloom: one batch invocation (rules compiled once)
            outdir = os.path.join(tmp, name)
            os.makedirs(outdir, exist_ok=True)
            # unique file names
            for i, d in enumerate(docs):
                d['batch'] = os.path.join(outdir, 'doc%05d.xml' % i)
                if not os.path.exists(d['batch']):
                    os.symlink(os.path.abspath(d['file']), d['batch'])
            rules = native or xsl
            t = time.time()
            p = subprocess.run([args.xmloom, 'validate', '--rules', rules, '--format', 'none', '--out-dir', outdir] + [d['batch'] for d in docs], capture_output=True, text=True, timeout=3600)
            xm_batch = time.time() - t
            print('xmloom batch:', p.stderr.strip()[-200:], flush=True)
            for d in docs:
                t = time.time()
                try:
                    sx_out = exe.transform_to_string(source_file=os.path.abspath(d['file']))
                    sx = svrl_summary(sx_out)
                except Exception as e:
                    stats['saxon-error'] += 1
                    continue
                sx_time += time.time() - t
                svrl_file = os.path.join(outdir, os.path.basename(d['batch']) + '.svrl')
                err = None
                xm_raw = open(svrl_file, 'rb').read() if os.path.exists(svrl_file) else None
                if xm_raw is None:
                    stats['xmloom-error'] += 1
                    mismatches.append({'doc': d['source'], 'file': d['file'], 'error': err})
                    continue
                xm = svrl_summary(xm_raw)
                if native:
                    # different compilers: compare rule ids and canonical node paths
                    for summ in (sx, xm):
                        summ['failed'] = sorted((i, canon(d['file'], l), f) for (i, l, f) in summ['failed'])
                        summ['reports'] = sorted((i, canon(d['file'], l), f) for (i, l, f) in summ['reports'])
                stats['documents'] += 1
                stats['saxon_failed_asserts'] += len(sx['failed'])
                stats['xmloom_failed_asserts'] += len(xm['failed'])
                same = sx == xm
                if same:
                    stats['identical'] += 1
                else:
                    stats['different'] += 1
                    mismatches.append({'doc': d['source'], 'file': d['file'], 'saxon_only': [x for x in sx['failed'] if x not in xm['failed']][:10], 'xmloom_only': [x for x in xm['failed'] if x not in sx['failed']][:10], 'fired': [sx['fired'], xm['fired']], 'reports_equal': sx['reports'] == xm['reports']})
                # unit expectations
                for engine, summ in (('saxon', sx), ('xmloom', xm)):
                    fired_ids = set(x[0] for x in summ['failed']) | set(x[0] for x in summ['reports'])
                    for rid in d['error'] + d['warning']:
                        stats[engine + '_expect_total'] += 1
                        if rid in fired_ids:
                            stats[engine + '_expect_ok'] += 1
                    for rid in d['success']:
                        stats[engine + '_expect_total'] += 1
                        if rid not in fired_ids:
                            stats[engine + '_expect_ok'] += 1
            stats['saxon_seconds'] = round(sx_time, 2)
            stats['xmloom_batch_seconds_incl_compile'] = round(xm_batch, 2)
            stats['saxon_compile_seconds'] = round(saxon_compile, 2)
            print(json.dumps(stats), flush=True)
            results['suites'].append({'name': name, 'stylesheet': os.path.relpath(xsl, ROOT), 'stats': stats, 'mismatches': mismatches[:200]})
    with open(args.out, 'w') as f:
        json.dump(results, f, indent=1)


if __name__ == '__main__':
    main()
