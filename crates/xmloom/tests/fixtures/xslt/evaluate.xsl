<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template match="/">
    <r>
      <xsl:for-each select="('count(//sec)', 'string-join(//h)', 'sum($nums)', '//sec[h = $want]/p/string()')">
        <e expr="{.}"><xsl:evaluate xpath="." context-item="$doc" with-params="map{QName('', 'nums'): (1, 2, 3), QName('', 'want'): 'Detail'}"/></e>
      </xsl:for-each>
    </r>
  </xsl:template>
  <xsl:variable name="doc" select="/"/>
</xsl:stylesheet>
