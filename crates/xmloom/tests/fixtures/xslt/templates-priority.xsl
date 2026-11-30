<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template match="/"><r><xsl:apply-templates select="//*"/></r></xsl:template>
  <xsl:template match="*"><any n="{name()}"/></xsl:template>
  <xsl:template match="sec"><sec/></xsl:template>
  <xsl:template match="sec/sec"><subsec/></xsl:template>
  <xsl:template match="p[em]" priority="5"><p-em/></xsl:template>
  <xsl:template match="h[. = 'End'] | note"><special n="{name()}"/></xsl:template>
  <xsl:template match="doc//h[2]"><second-h/></xsl:template>
  <xsl:template match="*[@missing]" priority="9"><never/></xsl:template>
</xsl:stylesheet>
