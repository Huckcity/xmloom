<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template name="xsl:initial-template">
    <r>
      <xsl:analyze-string select="'Call 555-1234 or 555-9876 today'" regex="(\d{{3}})-(\d{{4}})">
        <xsl:matching-substring><num ex="{regex-group(1)}" line="{regex-group(2)}"/></xsl:matching-substring>
        <xsl:non-matching-substring><t>{.}</t></xsl:non-matching-substring>
      </xsl:analyze-string>
      <xsl:analyze-string select="'a,b;;c'" regex="[,;]"><xsl:non-matching-substring><p>{.}</p></xsl:non-matching-substring></xsl:analyze-string>
      <fmt>{format-number(1234.5, '#,##0.00')} {format-number(-0.07, '0.0%')} {format-number(3, '000.###')}</fmt>
      <date>{format-date(xs:date('2025-07-04'), '[FNn] [D1o] [MNn] [Y0001]')}</date>
      <pad>{string-join(for $i in 1 to 3 return format-integer($i, '001'), '/')}</pad>
      <tok>{tokenize('  one two   three ') => reverse()}</tok>
      <xsl:value-of select="'a', 'b', 'c'" separator="&lt;&amp;&gt;"/>
      <xsl:value-of select="upper-case('mixed Case'), lower-case('ÄÖÜ')"/>
      <cdata>{codepoints-to-string(65 to 70)}</cdata>
    </r>
  </xsl:template>
</xsl:stylesheet>
