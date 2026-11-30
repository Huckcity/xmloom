<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output omit-xml-declaration="yes"/>
  <xsl:template match="/">
    <out>
      <xsl:iterate select="//order">
        <xsl:param name="total" select="0" as="xs:decimal"/>
        <xsl:param name="seen" select="()" as="xs:string*"/>
        <xsl:on-completion><done total="{$total}" customers="{$seen}"/></xsl:on-completion>
        <xsl:variable name="t" select="sum(line/(@qty * @price))"/>
        <xsl:choose>
          <xsl:when test="$total + $t gt 300"><xsl:break><stopped at="{@id}" total="{$total}"/></xsl:break></xsl:when>
          <xsl:otherwise>
            <o id="{@id}" running="{$total + $t}"/>
            <xsl:next-iteration>
              <xsl:with-param name="total" select="$total + $t"/>
              <xsl:with-param name="seen" select="distinct-values(($seen, string(@customer)))"/>
            </xsl:next-iteration>
          </xsl:otherwise>
        </xsl:choose>
      </xsl:iterate>
      <xsl:iterate select="1 to 5">
        <xsl:param name="acc" select="1"/>
        <xsl:on-completion><fact>{$acc}</fact></xsl:on-completion>
        <xsl:next-iteration><xsl:with-param name="acc" select="$acc * ."/></xsl:next-iteration>
      </xsl:iterate>
    </out>
  </xsl:template>
</xsl:stylesheet>
