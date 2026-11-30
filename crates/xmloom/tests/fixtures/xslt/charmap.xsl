<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
  <xsl:output omit-xml-declaration="yes" use-character-maps="m" cdata-section-elements="code"/>
  <xsl:character-map name="m"><xsl:output-character character="§" string="&amp;sect;"/><xsl:output-character character="¤" string="[cur]"/></xsl:character-map>
  <xsl:template name="xsl:initial-template"><r a="§1 ¤">Section § costs ¤5 &amp; more<code>if (a &lt; b) {}</code><code>x]]&gt;y</code></r></xsl:template>
</xsl:stylesheet>
