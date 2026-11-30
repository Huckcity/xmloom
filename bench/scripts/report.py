#!/usr/bin/env python3
"""Generate markdown conformance tables from runner results (bench/results/*.jsonl)."""
import json, collections, os, re, sys
from xml.etree import ElementTree as ET
root = os.path.join(os.path.dirname(__file__), '..')

def load(f):
    return [json.loads(l) for l in open(os.path.join(root, 'results', f)) if l.strip()]

def table(rows, keyf, title):
    c = collections.defaultdict(collections.Counter)
    for r in rows:
        if r['name'] == '#crash-or-timeout':
            c[keyf(r)]['fail'] += 0
            continue
        c[keyf(r)][r['status']] += 1
    out = ['| %s | tests run | pass | fail | wrong error code | pass rate | not applicable |' % title, '|---|---:|---:|---:|---:|---:|---:|']
    tot = collections.Counter()
    for k in sorted(c):
        v = c[k]; tot.update(v)
        run = v['pass'] + v['fail'] + v['wrong-error'] + v['error']
        if run == 0: continue
        out.append('| %s | %d | %d | %d | %d | %.1f%% | %d |' % (k, run, v['pass'], v['fail'] + v['error'], v['wrong-error'], 100 * v['pass'] / run, v['n/a']))
    run = tot['pass'] + tot['fail'] + tot['wrong-error'] + tot['error']
    out.append('| **total** | **%d** | **%d** | **%d** | **%d** | **%.1f%%** | %d |' % (run, tot['pass'], tot['fail'] + tot['error'], tot['wrong-error'], 100 * tot['pass'] / run, tot['n/a']))
    return '\n'.join(out)

qt3 = load('qt3.jsonl')
print('### XPath 3.1 — W3C QT3 test suite\n')
print(table(qt3, lambda r: r['set'].split('-')[0], 'area'))
# XSLT: map set name -> category dir
cat = ET.parse(os.path.join(root, 'corpus', 'xslt30', 'catalog.xml'))
ns = '{http://www.w3.org/2012/10/xslt-test-catalog}'
area = {ts.get('name'): ts.get('file').split('/')[1] for ts in cat.iter(ns + 'test-set')}
names = {'attr': 'attributes', 'decl': 'declarations', 'expr': 'expressions', 'fn': 'functions', 'insn': 'instructions', 'misc': 'miscellaneous', 'type': 'types', 'sandp': 'streaming & packaging', 'strm': 'streaming'}
xs = load('xslt30.jsonl')
print('\n### XSLT 3.0 — W3C XSLT 3.0 test suite\n')
print(table(xs, lambda r: names.get(area.get(r['set'], '?'), area.get(r['set'], '?')), 'area'))
na = collections.Counter(re.sub(r' \(satisfied.*', '', r['detail']) for r in xs if r['status'] == 'n/a')
print('\nNot-applicable reasons (XSLT):', ', '.join('%s: %d' % kv for kv in na.most_common(8)))
