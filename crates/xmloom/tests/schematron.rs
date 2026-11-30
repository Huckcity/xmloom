use xmloom::schematron::{compile_schematron, validate_with, SchematronOptions};
use xmloom::xml::parser::parse_str;

const SCH: &str = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
  <ns prefix="inv" uri="urn:example:invoice"/>
  <let name="currency" value="/inv:invoice/@currency"/>
  <phase id="totals"><active pattern="totals"/></phase>
  <pattern id="abstract-positive" abstract="true">
    <rule context="$el"><assert id="POS" test="number(.) &gt;= 0">Amounts must not be negative (got <value-of select="."/>)</assert></rule>
  </pattern>
  <pattern id="lines" is-a="abstract-positive"><param name="el" value="inv:line/inv:amount"/></pattern>
  <pattern id="totals">
    <rule context="inv:invoice">
      <let name="sum" value="sum(inv:line/inv:amount)"/>
      <assert id="TOT" test="number(inv:total) = $sum" flag="fatal">Total <value-of select="inv:total"/> differs from line sum <value-of select="$sum"/></assert>
      <report id="CUR" test="$currency != 'EUR'" flag="warning">Currency is <value-of select="$currency"/></report>
    </rule>
  </pattern>
  <pattern id="ext">
    <rule abstract="true" id="has-id"><assert id="ID" test="@id">Element <name/> needs an id</assert></rule>
    <rule context="inv:line"><extends rule="has-id"/></rule>
  </pattern>
</schema>"#;

const GOOD: &str = r#"<invoice xmlns="urn:example:invoice" currency="EUR"><line id="1"><amount>10</amount></line><line id="2"><amount>5.5</amount></line><total>15.5</total></invoice>"#;
const BAD: &str = r#"<invoice xmlns="urn:example:invoice" currency="USD"><line><amount>-10</amount></line><line id="2"><amount>5.5</amount></line><total>99</total></invoice>"#;

#[test]
fn valid_document() {
    let c = compile_schematron(SCH, &SchematronOptions::default()).unwrap();
    let r = validate_with(&c.stylesheet, &parse_str(GOOD).unwrap()).unwrap();
    assert!(r.findings.is_empty(), "{:?}", r.findings);
    assert_eq!(r.fired_rules, 5);
}

#[test]
fn invalid_document() {
    let c = compile_schematron(SCH, &SchematronOptions::default()).unwrap();
    let r = validate_with(&c.stylesheet, &parse_str(BAD).unwrap()).unwrap();
    let ids: Vec<_> = r.findings.iter().map(|f| f.id.clone().unwrap()).collect();
    assert_eq!(ids, vec!["POS", "TOT", "CUR", "ID"]);
    assert_eq!(r.findings[0].text, "Amounts must not be negative (got -10)");
    assert_eq!(r.findings[1].text, "Total 99 differs from line sum -4.5");
    assert_eq!(r.findings[3].text, "Element line needs an id");
    assert_eq!(r.errors().count(), 3);
    assert!(r.findings[0].location.contains("amount"));
}

#[test]
fn phases() {
    let c = compile_schematron(
        SCH,
        &SchematronOptions {
            phase: Some("totals".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let r = validate_with(&c.stylesheet, &parse_str(BAD).unwrap()).unwrap();
    let ids: Vec<_> = r.findings.iter().map(|f| f.id.clone().unwrap()).collect();
    assert_eq!(ids, vec!["TOT", "CUR"]);
}
