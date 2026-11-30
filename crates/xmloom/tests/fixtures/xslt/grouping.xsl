<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" xmlns:map="http://www.w3.org/2005/xpath-functions/map" xmlns:array="http://www.w3.org/2005/xpath-functions/array" exclude-result-prefixes="#all" expand-text="yes">
  <xsl:output indent="no" omit-xml-declaration="yes"/>
  <xsl:template match="/orders">
    <report>
      <by-customer>
        <xsl:for-each-group select="order" group-by="lower-case(@customer)">
          <xsl:sort select="current-grouping-key()"/>
          <c name="{current-grouping-key()}" n="{count(current-group())}" total="{format-number(sum(current-group()/line/(@qty * @price)), '0.00')}"/>
        </xsl:for-each-group>
      </by-customer>
      <by-month>
        <xsl:for-each-group select="order" group-adjacent="substring(@date, 1, 7)">
          <m key="{current-grouping-key()}">{current-group()/@id}</m>
        </xsl:for-each-group>
      </by-month>
      <starting>
        <xsl:for-each-group select="//line" group-starting-with="line[@sku = 'A1']">
          <g>{current-group()/@sku}</g>
        </xsl:for-each-group>
      </starting>
      <ending>
        <xsl:for-each-group select="//line" group-ending-with="line[@qty > 2]">
          <g pos="{position()}">{string-join(current-group()/@qty, '+')}</g>
        </xsl:for-each-group>
      </ending>
      <composite>
        <xsl:for-each-group select="//line" group-by="@sku, ../@customer" composite="yes">
          <xsl:sort select="current-grouping-key()[1]"/><xsl:sort select="current-grouping-key()[2]"/>
          <k>{current-grouping-key()}: {sum(current-group()/@qty)}</k>
        </xsl:for-each-group>
      </composite>
      <multi>
        <xsl:for-each-group select="order" group-by="line/@sku">
          <xsl:sort select="current-grouping-key()" order="descending"/>
          <s sku="{current-grouping-key()}">{current-group()/@id}</s>
        </xsl:for-each-group>
      </multi>
    </report>
  </xsl:template>
</xsl:stylesheet>
