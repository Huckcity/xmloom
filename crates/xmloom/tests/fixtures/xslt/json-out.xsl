<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all">
  <xsl:output method="json" indent="no"/>
  <xsl:template match="/">
    <xsl:sequence select="map{
      'orders': array{ //order ! map{ 'id': string(@id), 'lines': count(line), 'total': sum(line/(xs:decimal(@qty) * xs:decimal(@price))) } },
      'customers': array{ sort(distinct-values(//order/@customer ! string())) },
      'empty': [], 'flag': true(), 'nothing': ()
    }"/>
  </xsl:template>
</xsl:stylesheet>
