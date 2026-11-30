<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output method="text"/>
  <xsl:strip-space elements="*"/>
  <xsl:template match="/">CSV
<xsl:for-each select="//order"><xsl:value-of select="@id, @customer, count(line), sum(line/@qty)" separator=","/><xsl:text>&#10;</xsl:text></xsl:for-each>
<xsl:value-of select="'&lt;&amp;&gt;'"/></xsl:template>
</xsl:stylesheet>
