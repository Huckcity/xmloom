<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template match="/"><r><xsl:apply-templates select="//sec[1]"><xsl:with-param name="lvl" select="'T'" tunnel="yes"/><xsl:with-param name="plain" select="'P'"/></xsl:apply-templates></r></xsl:template>
  <xsl:template match="sec"><xsl:param name="plain" select="'none'"/><s p="{$plain}"><xsl:apply-templates select="h | sec"/></s></xsl:template>
  <xsl:template match="h"><xsl:param name="lvl" tunnel="yes"/><xsl:param name="plain" select="'none'"/><h t="{$lvl}" p="{$plain}">{.}</h></xsl:template>
</xsl:stylesheet>
