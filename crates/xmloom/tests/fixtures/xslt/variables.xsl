<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:param name="who" select="'world'" as="xs:string"/>
  <xsl:variable name="g" select="count($items)"/>
  <xsl:variable name="items" select="1 to 4"/>
  <xsl:template name="xsl:initial-template">
    <xsl:variable name="local" as="xs:integer*" select="$items[. mod 2 = 0]"/>
    <r hello="{$who}" g="{$g}">
      <xsl:for-each select="$local"><xsl:variable name="sq" select=". * ."/><v>{$sq}</v></xsl:for-each>
      <xsl:call-template name="t"><xsl:with-param name="x" select="10"/></xsl:call-template>
      <xsl:call-template name="t"/>
      <xsl:choose><xsl:when test="$g gt 10">big</xsl:when><xsl:when test="$g gt 3">medium</xsl:when><xsl:otherwise>small</xsl:otherwise></xsl:choose>
      <xsl:if test="empty($local[. gt 100])"><none/></xsl:if>
    </r>
  </xsl:template>
  <xsl:template name="t"><xsl:param name="x" as="xs:integer" select="1"/><xsl:param name="y" select="$x * 2"/><t x="{$x}" y="{$y}"/></xsl:template>
</xsl:stylesheet>
