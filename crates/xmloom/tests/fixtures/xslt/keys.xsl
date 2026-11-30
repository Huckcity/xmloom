<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:key name="by-sku" match="line" use="@sku"/>
  <xsl:key name="by-cust" match="order" use="lower-case(@customer)"/>
  <xsl:key name="by-month" match="order" use="substring(@date, 1, 7), 'all'"/>
  <xsl:template match="/">
    <keys>
      <a1>{count(key('by-sku', 'A1'))}</a1>
      <both>{key('by-sku', ('B7', 'C3'))/../@id}</both>
      <birch>{key('by-cust', 'birch')/@id}</birch>
      <feb>{key('by-month', '2024-02')/@id}</feb>
      <all>{count(key('by-month', 'all'))}</all>
      <none>{count(key('by-sku', 'ZZ'))}</none>
      <xsl:for-each select="distinct-values(//line/@sku)">
        <sku id="{.}" orders="{count(key('by-sku', ., root($doc)))}"/>
      </xsl:for-each>
    </keys>
  </xsl:template>
  <xsl:variable name="doc" select="/"/>
</xsl:stylesheet>
