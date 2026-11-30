use xmloom::xdm::item::Item;
use xmloom::xml::parser::parse_str;
use xmloom::xml::serialize::{serialize, Method, SerParams};

fn eval(expr: &str, xml: Option<&str>) -> String {
    let ctx = xml.map(|x| Item::Node(parse_str(x).unwrap().root()));
    let v = xmloom::xpath::evaluate(expr, ctx).unwrap_or_else(|e| panic!("{}: {}", expr, e));
    let p = SerParams {
        method: Method::Adaptive,
        item_separator: Some(" ".into()),
        ..Default::default()
    };
    serialize(&v, &p).unwrap()
}

fn err(expr: &str) -> String {
    xmloom::xpath::evaluate(expr, None)
        .err()
        .map(|e| e.code_str().to_string())
        .unwrap_or_default()
}

#[test]
fn arithmetic_and_types() {
    assert_eq!(eval("1 + 2 * 3", None), "7");
    assert_eq!(eval("1 div 3", None), "0.333333333333333333");
    assert_eq!(eval("7 idiv 2, 7 mod 2", None), "3 1");
    assert_eq!(eval("1e3 + 1", None), "1.001e3");
    assert_eq!(
        eval("string(1e6), string(0.1e0 + 0.2e0)", None),
        "\"1.0E6\" \"0.30000000000000004\""
    );
    assert_eq!(
        eval("xs:date('2024-02-28') + xs:dayTimeDuration('P2D')", None),
        "xs:date(\"2024-03-01\")"
    );
    assert_eq!(
        eval(
            "xs:dateTime('2024-01-01T10:00:00Z') - xs:dateTime('2023-12-31T09:30:00Z')",
            None
        ),
        "xs:dayTimeDuration(\"P1DT30M\")"
    );
    assert_eq!(
        eval("5 instance of xs:decimal, 'a' castable as xs:integer", None),
        "true() false()"
    );
    assert_eq!(err("1 div 0"), "FOAR0001");
    assert_eq!(err("xs:integer('x')"), "FORG0001");
}

#[test]
fn paths_and_predicates() {
    let x = "<r><a n='1'><b>x</b></a><a n='2'><b>y</b><b>z</b></a></r>";
    assert_eq!(eval("count(//b)", Some(x)), "3");
    assert_eq!(eval("string(//a[@n = 2]/b[last()])", Some(x)), "\"z\"");
    assert_eq!(eval("//b[2]/string()", Some(x)), "\"z\"");
    assert_eq!(eval("(//b)[2]/string()", Some(x)), "\"y\"");
    assert_eq!(eval("string-join(//a/@n, '+')", Some(x)), "\"1+2\"");
    assert_eq!(eval("//b[. = 'y']/../@n/string()", Some(x)), "\"2\"");
    assert_eq!(eval("count(//a[1]/following::b)", Some(x)), "2");
    assert_eq!(
        eval("path((//b)[3])", Some(x)),
        "\"/Q{}r[1]/Q{}a[2]/Q{}b[2]\""
    );
}

#[test]
fn functions_maps_arrays() {
    assert_eq!(
        eval("for-each(1 to 3, function($x) { $x * $x })", None),
        "1 4 9"
    );
    assert_eq!(
        eval("fold-left(1 to 5, 0, function($a, $b) { $a + $b })", None),
        "15"
    );
    assert_eq!(eval("map { 'a': 1, 'b': 2 }?b", None), "2");
    assert_eq!(eval("array:size([1, (2, 3), ()])", None), "3");
    assert_eq!(
        eval("sort((3, 1, 2), (), function($x) { -$x })", None),
        "3 2 1"
    );
    assert_eq!(
        eval("parse-json('{\"x\": [1, true, null]}')?x?2", None),
        "true()"
    );
    assert_eq!(
        eval(
            "serialize(map { 'k': 'v' }, map { 'method': 'json' })",
            None
        ),
        "\"{\"\"k\"\":\"\"v\"\"}\""
    );
    assert_eq!(
        eval("tokenize('a, b,c', ',\\s*')", None),
        "\"a\" \"b\" \"c\""
    );
    assert_eq!(
        eval(
            "replace('2024-11-30', '(\\d+)-(\\d+)-(\\d+)', '$3/$2/$1')",
            None
        ),
        "\"30/11/2024\""
    );
    assert_eq!(
        eval("format-number(1234567.891, '#,##0.00')", None),
        "\"1,234,567.89\""
    );
    assert_eq!(
        eval("format-integer(1999, 'I'), format-integer(3, 'w')", None),
        "\"MCMXCIX\" \"three\""
    );
    assert_eq!(
        eval(
            "format-date(xs:date('2024-11-30'), '[D1o] [MNn] [Y]')",
            None
        ),
        "\"30th November 2024\""
    );
    assert_eq!(eval("matches('abcabc', '^(abc)\\1$')", None), "true()");
    assert_eq!(
        eval("let $f := concat('x', ?) return $f('y')", None),
        "\"xy\""
    );
}

#[test]
fn errors_are_reported() {
    assert_eq!(err("undefined-function()"), "XPST0017");
    assert_eq!(err("$undeclared"), "XPST0008");
    assert_eq!(err("1 +"), "XPST0003");
    assert_eq!(err("(1, 2) + 1"), "XPTY0004");
}
