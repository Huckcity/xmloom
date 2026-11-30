<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template name="xsl:initial-template">
    <xsl:variable name="m" as="map(xs:string, xs:integer)">
      <xsl:map><xsl:for-each select="('apple', 'banana', 'cherry')"><xsl:map-entry key="." select="string-length(.)"/></xsl:for-each></xsl:map>
    </xsl:variable>
    <xsl:variable name="inv" select="map:merge(map:keys($m) ! map{$m(.): .}, map{'duplicates': 'combine'})"/>
    <r>
      <keys>{sort(map:keys($m))}</keys>
      <banana>{$m?banana}</banana>
      <inv6>{sort($inv(6))}</inv6>
      <arr>{array:size([1 to 3, (), 'x'])}</arr>
      <xsl:for-each select="sort(map:keys($m))"><e k="{.}" v="{$m(.)}"/></xsl:for-each>
      <json>{serialize($m, map{'method': 'json', 'indent': false()}) => string-length()}</json>
      <pj>{parse-json('{"a":[1,{"b":null}]}')?a?2?b => empty()}</pj>
      <x2j>{xml-to-json(json-to-xml('{"q":[true,1.5,"s"]}'))}</x2j>
      <nested>{map{'a': map{'b': [10, 20]}}?a?b?2}</nested>
      <lookup>{[map{'n': 1}, map{'n': 2}]?*?n}</lookup>
    </r>
  </xsl:template>
</xsl:stylesheet>
