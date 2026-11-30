<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:function name="f:fib" as="xs:integer" cache="yes"><xsl:param name="n" as="xs:integer"/><xsl:sequence select="if ($n lt 2) then $n else f:fib($n - 1) + f:fib($n - 2)"/></xsl:function>
  <xsl:function name="f:wrap" as="element()"><xsl:param name="name" as="xs:string"/><xsl:param name="content"/><xsl:element name="{$name}"><xsl:sequence select="$content"/></xsl:element></xsl:function>
  <xsl:function name="f:apply" as="item()*"><xsl:param name="fn" as="function(*)"/><xsl:param name="xs" as="item()*"/><xsl:sequence select="$xs ! $fn(.)"/></xsl:function>
  <xsl:function name="f:roman-sum" as="xs:string"><xsl:param name="a"/><xsl:param name="b"/><xsl:number value="$a + $b" format="I"/></xsl:function>
  <xsl:template name="xsl:initial-template">
    <r>
      <fib>{(0 to 15) ! f:fib(.)}</fib>
      <fib90>{f:fib(90)}</fib90>
      {f:wrap('w', 'text')}
      <hof>{f:apply(function($x) { $x * $x }, 1 to 5)}</hof>
      <ref>{f:apply(f:fib#1, 10 to 12)}</ref>
      <roman>{f:roman-sum(1990, 34)}</roman>
      <lookup>{function-lookup(xs:QName('f:fib'), 1)(20)}</lookup>
      <avail>{function-available('f:fib', 1)} {function-available('f:fib', 2)}</avail>
    </r>
  </xsl:template>
</xsl:stylesheet>
