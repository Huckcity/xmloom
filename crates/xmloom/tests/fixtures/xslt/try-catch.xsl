<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes" xmlns:err="http://www.w3.org/2005/xqt-errors">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template name="xsl:initial-template">
    <r>
      <xsl:try select="1 div 0"><xsl:catch errors="err:FOAR0001">div:{$err:code}</xsl:catch></xsl:try>
      <xsl:try><xsl:sequence select="error(xs:QName('f:custom'), 'my message', 42)"/><xsl:catch><e code="{local-name-from-QName($err:code)}" d="{$err:description}" v="{$err:value}"/></xsl:catch></xsl:try>
      <xsl:try select="xs:integer('abc')"><xsl:catch errors="err:XPTY0004">wrong</xsl:catch><xsl:catch errors="*">any:{local-name-from-QName($err:code)}</xsl:catch></xsl:try>
      <ok><xsl:try select="5"><xsl:catch>never</xsl:catch></xsl:try></ok>
      <nested><xsl:try><xsl:try select="error()"><xsl:catch><xsl:sequence select="error(xs:QName('f:again'))"/></xsl:catch></xsl:try><xsl:catch>outer:{local-name-from-QName($err:code)}</xsl:catch></xsl:try></nested>
    </r>
  </xsl:template>
</xsl:stylesheet>
