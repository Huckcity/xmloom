<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all">
  <xsl:output method="text"/>
  <xsl:template match="/">
    <xsl:for-each select="//h"><xsl:number level="multiple" count="sec" format="1.1 "/><xsl:value-of select="."/><xsl:text>; </xsl:text></xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:for-each select="//p"><xsl:number level="any" count="p | h" format="(a) "/></xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:for-each select="//h"><xsl:number count="sec" from="doc/sec[1]" level="any"/>,</xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:number value="(1, 2, 3, 12345)" format="1, i, A, 1"/><xsl:text> | </xsl:text>
    <xsl:number value="1234567" grouping-separator="," grouping-size="3"/><xsl:text> | </xsl:text>
    <xsl:number value="7" format="01"/><xsl:text> | </xsl:text>
    <xsl:number value="21" format="w" ordinal="yes"/><xsl:text> | </xsl:text>
    <xsl:number value="3" format="Ww"/><xsl:text> | </xsl:text>
    <xsl:number value="0" format="i"/>
  </xsl:template>
</xsl:stylesheet>
