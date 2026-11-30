use std::rc::Rc;
use xmloom::xdm::item::Item;
use xmloom::xml::parser::parse_str;
use xmloom::xml::tree::QName;
use xmloom::xslt::{compile_stylesheet, CompileOptions, Transform};

fn run(xsl: &str, xml: Option<&str>) -> String {
    let ss = compile_stylesheet(xsl, &CompileOptions::default())
        .unwrap_or_else(|e| panic!("compile: {}", e));
    let mut t = Transform::new(ss);
    match xml {
        Some(x) => t.source = Some(Item::Node(parse_str(x).unwrap().root())),
        None => {
            t.initial_template = Some(QName::new(
                Some("xsl"),
                Some("http://www.w3.org/1999/XSL/Transform"),
                "initial-template",
            ))
        }
    }
    let r = t.run().unwrap_or_else(|e| panic!("run: {}", e));
    r.serialize().unwrap()
}

const HEAD: &str = r##"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:f="urn:f" exclude-result-prefixes="#all" expand-text="yes"><xsl:output omit-xml-declaration="yes"/>"##;

fn ss(body: &str) -> String {
    format!("{}{}</xsl:stylesheet>", HEAD, body)
}

#[test]
fn templates_and_modes() {
    let out = run(
        &ss(
            r#"<xsl:template match="/"><out><xsl:apply-templates select="//i"/><xsl:apply-templates select="//i" mode="m"/></out></xsl:template>
      <xsl:template match="i[@x]">[{@x}]</xsl:template>
      <xsl:template match="i">({.})</xsl:template>
      <xsl:template match="i" mode="m"><xsl:next-match/>!</xsl:template>"#,
        ),
        Some("<r><i x='1'>a</i><i>b</i></r>"),
    );
    assert_eq!(out, "<out>[1](b)a!b!</out>");
}

#[test]
fn grouping_sorting_numbering() {
    let out = run(
        &ss(
            r#"<xsl:template match="/"><xsl:for-each-group select="//p" group-by="@c"><xsl:sort select="current-grouping-key()" order="descending"/><g k="{current-grouping-key()}" n="{count(current-group())}"><xsl:number value="position()" format="i"/></g></xsl:for-each-group></xsl:template>"#,
        ),
        Some("<r><p c='a'/><p c='b'/><p c='a'/></r>"),
    );
    assert_eq!(out, r#"<g k="b" n="1">i</g><g k="a" n="2">ii</g>"#);
}

#[test]
fn functions_variables_iterate() {
    let out = run(
        &ss(
            r#"<xsl:function name="f:fact" as="xs:integer"><xsl:param name="n" as="xs:integer"/><xsl:sequence select="if ($n le 1) then 1 else $n * f:fact($n - 1)"/></xsl:function>
      <xsl:template name="xsl:initial-template"><xsl:variable name="v" select="f:fact(10)"/><r>{$v}<xsl:iterate select="1 to 5"><xsl:param name="s" select="0"/><xsl:on-completion>,{$s}</xsl:on-completion><xsl:next-iteration><xsl:with-param name="s" select="$s + ."/></xsl:next-iteration></xsl:iterate></r></xsl:template>"#,
        ),
        None,
    );
    assert_eq!(out, "<r>3628800,15</r>");
}

#[test]
fn keys_try_catch_and_maps() {
    let out = run(&ss(r#"<xsl:key name="k" match="e" use="@id"/>
      <xsl:template match="/"><r><xsl:value-of select="key('k', 'b')/@v"/>|<xsl:try><xsl:sequence select="error(xs:QName('f:oops'), 'bad')"/><xsl:catch errors="f:*">caught {$err:description}</xsl:catch></xsl:try>|<xsl:variable name="m" as="map(*)"><xsl:map><xsl:map-entry key="'n'" select="count(//e)"/></xsl:map></xsl:variable>{$m?n}</r></xsl:template>"#).replace("exclude-result-prefixes", "xmlns:err=\"http://www.w3.org/2005/xqt-errors\" exclude-result-prefixes"),
        Some("<r><e id='a' v='1'/><e id='b' v='2'/></r>"));
    assert_eq!(out, "<r>2|caught bad|2</r>");
}

#[test]
fn identity_and_html_output() {
    let xsl = r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:output method="html" indent="no"/><xsl:mode on-no-match="shallow-copy"/><xsl:template match="b"><strong><xsl:apply-templates/></strong></xsl:template></xsl:stylesheet>"#;
    let out = run(
        xsl,
        Some("<html><body><p>a <b>bold</b><br/></p></body></html>"),
    );
    assert_eq!(
        out,
        "<!DOCTYPE html>\n<html><body><p>a <strong>bold</strong><br></p></body></html>"
    );
}

#[test]
fn static_errors() {
    let bad = compile_stylesheet(
        &ss(r#"<xsl:template match="/"><xsl:value-of select="1 +"/></xsl:template>"#),
        &CompileOptions::default(),
    );
    assert_eq!(bad.err().unwrap().code_str(), "XPST0003");
    let bad = compile_stylesheet(
        &ss(r#"<xsl:template match="/"><xsl:frobnicate/></xsl:template>"#),
        &CompileOptions::default(),
    );
    assert_eq!(bad.err().unwrap().code_str(), "XTSE0010");
    let bad = compile_stylesheet(
        &ss(r#"<xsl:template match="/" bogus="1"/>"#),
        &CompileOptions::default(),
    );
    assert_eq!(bad.err().unwrap().code_str(), "XTSE0090");
    let _ = Rc::new(0);
}

#[test]
fn backwards_compatible_mode() {
    let xsl = r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:output omit-xml-declaration="yes"/>
      <xsl:template match="/"><r a="{//i}"><xsl:value-of select="//i"/>|<xsl:value-of select="substring(//i, 1, 1) + 1"/>|<xsl:value-of select="//i = 'b'"/></r></xsl:template></xsl:stylesheet>"#;
    assert_eq!(
        run(xsl, Some("<x><i>1a</i><i>b</i></x>")),
        r#"<r a="1a">1a|2|true</r>"#
    );
}

#[test]
fn package_from_file() {
    let dir = std::env::temp_dir().join(format!("xmloom-pkg-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("lib.xsl");
    let main = dir.join("main.xsl");
    std::fs::write(
        &lib,
        r#"<xsl:package name="urn:lib" package-version="2.1" version="3.0"
             xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:l="urn:lib">
             <xsl:function name="l:twice" visibility="public"><xsl:param name="x"/><xsl:sequence select="$x * 2"/></xsl:function>
             <xsl:function name="l:hidden"><xsl:sequence select="0"/></xsl:function>
           </xsl:package>"#,
    )
    .unwrap();
    std::fs::write(
        &main,
        r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:l="urn:lib" exclude-result-prefixes="l">
             <xsl:use-package name="urn:lib" package-version="2.*"/>
             <xsl:output omit-xml-declaration="yes"/>
             <xsl:template name="xsl:initial-template"><r><xsl:value-of select="l:twice(21)"/></r></xsl:template>
           </xsl:stylesheet>"#,
    )
    .unwrap();
    let pkg = xmloom::xslt::PackageSource::from_file(&lib).unwrap();
    assert_eq!(pkg.name, "urn:lib");
    assert_eq!(pkg.version, "2.1");
    assert!(xmloom::xslt::compile_stylesheet_file(&main).is_err());
    let ss = xmloom::xslt::compile_stylesheet_file_with(&main, vec![pkg]).unwrap();
    let mut t = Transform::new(ss);
    t.initial_template = Some(QName::new(
        Some("xsl"),
        Some("http://www.w3.org/1999/XSL/Transform"),
        "initial-template",
    ));
    assert_eq!(t.run().unwrap().serialize().unwrap(), "<r>42</r>");
    std::fs::remove_dir_all(&dir).ok();
}
