import os, decimal
import xmloom

HERE = os.path.dirname(__file__)

def test_xpath_values():
    assert xmloom.xpath("sum(1 to 4)") == [10]
    assert xmloom.xpath("1.5 + 1") == [decimal.Decimal("2.5")]
    assert xmloom.xpath("map{'a': 1, 'b': (2, 3)}") == [{"a": 1, "b": [2, 3]}]
    assert xmloom.xpath("//b/@n/string()", "<a><b n='x'/><b n='y'/></a>") == ["x", "y"]

def test_transform():
    xsl = """<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
      <xsl:param name="who"/>
      <xsl:template match="/"><hi to="{$who}"><xsl:value-of select="count(//i)"/></hi></xsl:template>
    </xsl:stylesheet>"""
    out = xmloom.transform(xsl, "<r><i/><i/></r>", {"who": "you"})
    assert out.endswith('<hi to="you">2</hi>')

def test_schematron():
    sch = """<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
      <pattern><rule context="item"><assert id="R1" test="@price &gt; 0">Price must be positive</assert></rule></pattern>
    </schema>"""
    v = xmloom.Validator.schematron(text=sch)
    ok = v.validate("<items><item price='3'/></items>")
    assert ok.valid and ok.fired_rules == 1
    bad = v.validate("<items><item price='0'/><item price='-1'/></items>")
    assert not bad.valid
    assert [f.id for f in bad.errors] == ["R1", "R1"]
    assert "svrl:schematron-output" in bad.svrl
