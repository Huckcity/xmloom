<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:f="urn:f">
  <xsl:output method="text"/>
  <xsl:decimal-format name="f:eu" decimal-separator="," grouping-separator="." minus-sign="−" NaN="n/a" infinity="∞"/>
  <xsl:decimal-format zero-digit="٠"/>
  <xsl:template name="xsl:initial-template">
    <xsl:value-of select="format-number(1234567.891, '#.##0,00', 'f:eu'), format-number(-5, '0,0', 'f:eu'), format-number(number('x'), '0', 'f:eu'), format-number(1 div 0e0, '0', 'f:eu'), format-number(42.5, '٠٠٠.٠')" separator=" | "/>
  </xsl:template>
</xsl:stylesheet>
