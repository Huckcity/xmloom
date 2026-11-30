<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:mode use-accumulators="#all"/>
  <xsl:accumulator name="count-lines" initial-value="0" as="xs:integer">
    <xsl:accumulator-rule match="line" select="$value + 1"/>
  </xsl:accumulator>
  <xsl:accumulator name="running" initial-value="0" as="xs:decimal">
    <xsl:accumulator-rule match="line" select="$value + @qty * @price"/>
  </xsl:accumulator>
  <xsl:accumulator name="depth" initial-value="0" as="xs:integer">
    <xsl:accumulator-rule match="*" phase="start" select="$value + 1"/>
    <xsl:accumulator-rule match="*" phase="end" select="$value - 1"/>
  </xsl:accumulator>
  <xsl:template match="/"><out><xsl:apply-templates select="//line"/><final>{accumulator-after('count-lines')}</final></out></xsl:template>
  <xsl:template match="line"><l sku="{@sku}" n="{accumulator-before('count-lines')}" after="{accumulator-after('count-lines')}" run="{accumulator-after('running')}" d="{accumulator-before('depth')}"/></xsl:template>
</xsl:stylesheet>
