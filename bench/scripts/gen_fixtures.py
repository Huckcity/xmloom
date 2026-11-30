"""Generate expected results for the owned test fixtures with Saxon-HE (the reference).

    bench/.venv/bin/python bench/scripts/gen_fixtures.py

XPath: crates/xmloom/tests/fixtures/xpath-exprs.txt -> xpath-expected.txt
  Each expression is evaluated with doc.xml as the context item and the result
  serialized with the adaptive method; a dynamic or static error is recorded as
  "!ERR <local code>".
XSLT: crates/xmloom/tests/fixtures/xslt/NAME.xsl (+ optional NAME.xml) -> NAME.out
  The principal result, serialized as the stylesheet's xsl:output asks.
"""
import pathlib
import re
import sys

from saxonche import PySaxonProcessor

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIX = ROOT / "crates/xmloom/tests/fixtures"
NS = {
    "x": "urn:extra",
    "math": "http://www.w3.org/2005/xpath-functions/math",
    "map": "http://www.w3.org/2005/xpath-functions/map",
    "array": "http://www.w3.org/2005/xpath-functions/array",
}


def err_code(e):
    m = re.search(r"\b((?:XP|FO|XT|SE|XQ)[A-Z]{2}\d{4})\b", str(e))
    if m:
        return m.group(1)
    m = re.search(r"\b(\w+:\w+)\b", str(e))
    return m.group(1).split(":")[1] if m else "UNKNOWN"


XPATH_DRIVER = """<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
  xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:fn="http://www.w3.org/2005/xpath-functions"
  xmlns:err="http://www.w3.org/2005/xqt-errors" xmlns:x="urn:extra"
  xmlns:math="http://www.w3.org/2005/xpath-functions/math"
  xmlns:map="http://www.w3.org/2005/xpath-functions/map"
  xmlns:array="http://www.w3.org/2005/xpath-functions/array">
  <xsl:param name="exprs" as="xs:string*"/>
  <xsl:param name="doc" as="document-node()"/>
  <xsl:output method="text"/>
  <xsl:template name="xsl:initial-template">
    <xsl:for-each select="$exprs">
      <xsl:variable name="e" select="."/>
      <xsl:text>=== </xsl:text><xsl:value-of select="$e"/><xsl:text>&#10;</xsl:text>
      <xsl:try>
        <xsl:variable name="v"><xsl:evaluate xpath="'serialize((' || $e || '), map{&quot;method&quot;:&quot;adaptive&quot;})'" context-item="$doc"/></xsl:variable>
        <xsl:value-of select="$v"/>
        <xsl:catch><xsl:value-of select="'!ERR ' || (if ($err:code eq xs:QName('err:XTDE3160')) then 'static' else local-name-from-QName($err:code))"/></xsl:catch>
      </xsl:try>
      <xsl:text>&#10;</xsl:text>
    </xsl:for-each>
  </xsl:template>
</xsl:stylesheet>"""


def gen_xpath(proc):
    doc = proc.parse_xml(xml_file_name=str(FIX / "doc.xml"))
    exprs = [
        l
        for l in (FIX / "xpath-exprs.txt").read_text().splitlines()
        if l.strip() and not l.startswith("#")
    ]
    x = proc.new_xslt30_processor()
    exe = x.compile_stylesheet(stylesheet_text=XPATH_DRIVER)
    exe.set_parameter("exprs", proc.make_array([proc.make_string_value(e) for e in exprs]))
    exe.set_parameter("doc", doc)
    res = exe.call_template_returning_string(None)
    (FIX / "xpath-expected.txt").write_text(res)
    print("xpath:", len(exprs), "expressions,", res.count("!ERR"), "errors", flush=True)


def gen_xslt(proc):
    n = 0
    for xsl in sorted((FIX / "xslt").glob("*.xsl")):
        x = proc.new_xslt30_processor()
        src = xsl.with_suffix(".xml")
        try:
            exe = x.compile_stylesheet(stylesheet_file=str(xsl))
            if src.exists():
                res = exe.transform_to_string(source_file=str(src))
            else:
                res = exe.call_template_returning_string(None)
        except Exception as e:  # noqa: BLE001
            res = "!ERR " + err_code(e)
        if res is None:
            res = ""
        xsl.with_suffix(".out").write_text(res)
        n += 1
    print("xslt:", n, "stylesheets", flush=True)


if __name__ == "__main__":
    with PySaxonProcessor(license=False) as proc:
        if len(sys.argv) < 2 or sys.argv[1] == "xpath":
            gen_xpath(proc)
        if len(sys.argv) < 2 or sys.argv[1] == "xslt":
            gen_xslt(proc)
