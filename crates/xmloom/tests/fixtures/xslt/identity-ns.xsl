<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:a="urn:a" exclude-result-prefixes="a">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:mode on-no-match="shallow-copy"/>
  <xsl:template match="a:drop"/>
  <xsl:template match="@a:rename"><xsl:attribute name="renamed" select="."/></xsl:template>
  <xsl:template match="a:item"><xsl:element name="entry" namespace="urn:b"><xsl:apply-templates select="@* | node()"/></xsl:element></xsl:template>
  <xsl:template match="text()[normalize-space() = '']"/>
</xsl:stylesheet>
