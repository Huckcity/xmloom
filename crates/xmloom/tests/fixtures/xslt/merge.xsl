<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template name="xsl:initial-template">
    <r>
      <xsl:merge>
        <xsl:merge-source name="a" select="$a"><xsl:merge-key select="xs:integer(@k)"/></xsl:merge-source>
        <xsl:merge-source name="b" select="$b"><xsl:merge-key select="xs:integer(@k)"/></xsl:merge-source>
        <xsl:merge-action><k v="{current-merge-key()}" a="{current-merge-group('a')/@v}" b="{current-merge-group('b')/@v}" n="{count(current-merge-group())}"/></xsl:merge-action>
      </xsl:merge>
    </r>
  </xsl:template>
  <xsl:variable name="a" as="element()*"><x k="1" v="a1"/><x k="3" v="a3"/><x k="3" v="a3b"/><x k="7" v="a7"/></xsl:variable>
  <xsl:variable name="b" as="element()*"><x k="2" v="b2"/><x k="3" v="b3"/><x k="9" v="b9"/></xsl:variable>
</xsl:stylesheet>
