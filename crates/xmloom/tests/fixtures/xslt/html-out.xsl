<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" expand-text="yes">
  <xsl:output method="html" version="5" indent="no" include-content-type="no"/>
  <xsl:template name="xsl:initial-template">
    <html><head><title>T &amp; U</title><script>if (a &lt; b) x();</script></head>
    <body><p>Line<br/>break</p><input type="checkbox" checked="checked"/><img src="a b.png" alt=""/><p>{'&lt;tag&gt;'}</p></body></html>
  </xsl:template>
</xsl:stylesheet>
