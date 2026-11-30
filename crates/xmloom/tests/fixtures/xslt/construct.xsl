<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes" xmlns:p="urn:p">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:attribute-set name="base"><xsl:attribute name="class">box</xsl:attribute><xsl:attribute name="role" select="'main'"/></xsl:attribute-set>
  <xsl:template name="xsl:initial-template">
    <root>
      <xsl:namespace name="q" select="'urn:q'"/>
      <xsl:element name="item" namespace="urn:dyn"><xsl:attribute name="p:flag" namespace="urn:p">y</xsl:attribute>v</xsl:element>
      <xsl:element name="div" use-attribute-sets="base"><xsl:attribute name="class">over</xsl:attribute></xsl:element>
      <xsl:comment> note {1 + 1} </xsl:comment>
      <xsl:processing-instruction name="pi">data</xsl:processing-instruction>
      <copy><xsl:copy-of select="$tree//b"/></copy>
      <shallow><xsl:for-each select="$tree/a/b"><xsl:copy><xsl:attribute name="n" select="position()"/></xsl:copy></xsl:for-each></shallow>
      <deep><xsl:copy select="$tree/a" copy-namespaces="no"><xsl:sequence select="@*"/></xsl:copy></deep>
      <where><xsl:where-populated><empty/></xsl:where-populated><xsl:where-populated><full>x</full></xsl:where-populated></where>
      <onempty><xsl:sequence select="()"/><xsl:on-empty><fallback/></xsl:on-empty></onempty>
      <nonempty><xsl:on-non-empty><hdr/></xsl:on-non-empty><xsl:sequence select="$tree//b[1]"/></nonempty>
      <doc>{count($rtf/node())}|{$rtf/x/@y}</doc>
      <seq><xsl:sequence select="1, 'two', 3.0"/></seq>
      <text>{'a'}<xsl:text> b </xsl:text>{'c'}</text>
    </root>
  </xsl:template>
  <xsl:variable name="tree" as="document-node()"><xsl:document><a xmlns:z="urn:z" k="1"><b z:i="1">one</b><b>two</b></a></xsl:document></xsl:variable>
  <xsl:variable name="rtf"><x y="5"/><x y="6"/>text</xsl:variable>
</xsl:stylesheet>
