<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:mode name="toc" on-no-match="shallow-skip"/>
  <xsl:mode name="copy" on-no-match="shallow-copy"/>
  <xsl:mode name="text" on-no-match="text-only-copy"/>
  <xsl:template match="/"><r><toc><xsl:apply-templates mode="toc"/></toc><copy><xsl:apply-templates mode="copy"/></copy><text><xsl:apply-templates mode="text"/></text><def><xsl:apply-templates select="doc/sec[1]"/></def></r></xsl:template>
  <xsl:template match="h" mode="toc"><entry level="{count(ancestor::sec)}">{.}</entry></xsl:template>
  <xsl:template match="em" mode="copy"><i><xsl:apply-templates mode="#current"/></i></xsl:template>
  <xsl:template match="note" mode="copy"/>
  <xsl:template match="sec" priority="1"><s><xsl:next-match/></s></xsl:template>
  <xsl:template match="sec"><inner n="{count(*)}"/></xsl:template>
  <xsl:template match="p" mode="text">[<xsl:apply-templates mode="#current"/>]</xsl:template>
</xsl:stylesheet>
