<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output method="text"/>
  <xsl:template name="xsl:initial-template">
    <xsl:variable name="d" select="xs:date('2024-02-28')"/>
    <xsl:for-each select="0 to 3"><xsl:value-of select="$d + xs:dayTimeDuration('P' || . || 'D')"/><xsl:text> </xsl:text></xsl:for-each>
    <xsl:text>&#10;</xsl:text>
    <xsl:value-of select="format-date($d, '[D01]/[M01]/[Y0001]'), format-date($d, '[MNn,3-3] [D], [Y]'), format-date($d, '[FNn,3-3]'), format-date($d, '[d]')" separator=" | "/>
    <xsl:text>&#10;</xsl:text>
    <xsl:value-of select="days-from-duration(xs:date('2024-12-25') - $d), month-from-date($d), xs:date('2023-02-28') + xs:yearMonthDuration('P1Y')" separator=" "/>
    <xsl:text>&#10;</xsl:text>
    <xsl:value-of select="format-dateTime(xs:dateTime('2024-06-01T08:05:03-04:00'), '[Y]-[M01]-[D01] [H01]:[m01]:[s01] [Z]'), format-dateTime(xs:dateTime('2024-06-01T23:59:59Z'), '[h].[m01]')"/>
  </xsl:template>
</xsl:stylesheet>
