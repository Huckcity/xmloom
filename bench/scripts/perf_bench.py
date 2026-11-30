#!/usr/bin/env python3
"""Throughput comparison: xmloom CLI vs Saxon-HE (saxonche) on generated data.

Times are wall-clock for parse + compile + transform + serialize, best of 3.
Saxon runs in-process (no JVM start-up: SaxonC is a native image), xmloom as a
CLI process, so xmloom's numbers include process start.
"""
import os, random, subprocess, sys, time, json
from saxonche import PySaxonProcessor
D = os.path.join(os.path.dirname(__file__), '..', 'perf')
os.makedirs(D, exist_ok=True)
random.seed(7)
src = os.path.join(D, 'orders.xml')
if not os.path.exists(src):
    regions = ['north', 'south', 'east', 'west', 'central']
    skus = ['sku%03d' % i for i in range(300)]
    with open(src, 'w') as f:
        f.write('<orders>\n')
        for i in range(60000):
            f.write('<order id="o%d" region="%s" date="2026-%02d-%02d">' % (i, random.choice(regions), random.randint(1, 12), random.randint(1, 28)))
            for _ in range(random.randint(1, 4)):
                f.write('<line sku="%s" qty="%d" price="%.2f">Item description text %d</line>' % (random.choice(skus), random.randint(1, 9), random.uniform(1, 99), random.randint(0, 999)))
            f.write('</order>\n')
        f.write('</orders>\n')
H = '<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" exclude-result-prefixes="#all">'
tests = {
    'identity': H + '<xsl:mode on-no-match="shallow-copy"/></xsl:stylesheet>',
    'group-sum': H + '''<xsl:template match="/"><r><xsl:for-each-group select="//line" group-by="@sku"><xsl:sort select="current-grouping-key()"/>
        <s k="{current-grouping-key()}" n="{count(current-group())}" t="{format-number(sum(current-group()/(@qty * @price)), '0.00')}"/></xsl:for-each-group></r></xsl:template></xsl:stylesheet>''',
    'sort': H + '<xsl:template match="/"><r><xsl:for-each select="//order"><xsl:sort select="@date"/><xsl:sort select="@id"/><o id="{@id}"/></xsl:for-each></r></xsl:template></xsl:stylesheet>',
    'templates-xpath': H + '''<xsl:template match="/"><r><xsl:apply-templates select="//order[line/@qty &gt; 5]"/></r></xsl:template>
        <xsl:template match="order"><o id="{@id}" lines="{count(line)}" max="{max(line/@price)}" desc="{upper-case(string-join(line/substring(., 1, 4), '|'))}"/></xsl:template></xsl:stylesheet>''',
    'recursion': H + '''<xsl:function name="f:fib" as="xs:integer"><xsl:param name="n" as="xs:integer"/><xsl:sequence select="if ($n lt 2) then $n else f:fib($n - 1) + f:fib($n - 2)"/></xsl:function>
        <xsl:template match="/"><r>{f:fib(24)}</r></xsl:template></xsl:stylesheet>'''.replace('<r>{', '<r xsl:expand-text="yes">{'),
}
xm = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), '..', '..', 'target', 'release', 'xmloom')
res = {}
with PySaxonProcessor(license=False) as proc:
    for name, xsl in tests.items():
        p = os.path.join(D, name + '.xsl')
        open(p, 'w').write(xsl)
        sx = []
        for _ in range(3):
            t = time.time()
            x = proc.new_xslt30_processor()
            e = x.compile_stylesheet(stylesheet_file=os.path.abspath(p))
            out_s = e.transform_to_string(source_file=os.path.abspath(src))
            sx.append(time.time() - t)
        xmt = []
        for _ in range(3):
            t = time.time()
            r = subprocess.run([xm, '-s:' + src, '-xsl:' + p, '-o:' + os.path.join(D, name + '.out')], capture_output=True, text=True)
            xmt.append(time.time() - t)
            if r.returncode != 0:
                print(name, 'xmloom failed', r.stderr[:300]); break
        out_x = open(os.path.join(D, name + '.out')).read()
        same = len(out_x) > 0 and (out_x.split('?>', 1)[-1].strip() == out_s.split('?>', 1)[-1].strip())
        res[name] = {'saxon_s': round(min(sx), 3), 'xmloom_s': round(min(xmt), 3), 'outputs_identical': same}
        print(name, res[name], flush=True)
print('input size MB', round(os.path.getsize(src) / 1e6, 1))
json.dump(res, open(os.path.join(os.path.dirname(__file__), '..', 'results', 'perf.json'), 'w'), indent=1)
