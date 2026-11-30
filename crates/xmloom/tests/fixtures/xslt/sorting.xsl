<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output method="text"/>
  <xsl:template match="/">
    <xsl:for-each select="//line">
      <xsl:sort select="@sku"/>
      <xsl:sort select="xs:decimal(@qty)" order="descending"/>
      <xsl:text>{@sku}:{@qty} </xsl:text>
    </xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:for-each select="//order">
      <xsl:sort select="@customer" case-order="upper-first"/>
      <xsl:sort select="@date" order="descending"/>
      <xsl:text>{@customer}/{@id} </xsl:text>
    </xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:value-of select="sort(//order/@customer ! string(), (), lower-case#1)" separator=","/>
    <xsl:text>&#10;</xsl:text>
    <xsl:variable name="sorted" as="element()*"><xsl:perform-sort select="//line"><xsl:sort select="@qty * @price" data-type="number"/></xsl:perform-sort></xsl:variable>
    <xsl:value-of select="$sorted/@sku" separator="|"/>
    <xsl:text>&#10;</xsl:text>
    <xsl:for-each select="('10', '9', '100', '2')"><xsl:sort select="." data-type="number"/>{.} </xsl:for-each>
    <xsl:for-each select="('10', '9', '100', '2')"><xsl:sort select="."/>{.} </xsl:for-each>
  </xsl:template>
</xsl:stylesheet>
