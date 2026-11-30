//! Static validation of XSLT element syntax: allowed/required attributes and their values.

use crate::error::*;
use crate::xml::tree::*;

#[derive(Clone, Copy, PartialEq)]
enum T {
    Any,
    YesNo,
    QName,
    QNames,
    Enum(&'static [&'static str]),
    Decimal,
}

const STD: &[&str] = &[
    "default-collation",
    "default-mode",
    "default-validation",
    "exclude-result-prefixes",
    "expand-text",
    "extension-element-prefixes",
    "use-when",
    "version",
    "xpath-default-namespace",
];

const OUTPUT_PARAMS: &[&str] = &[
    "method",
    "allow-duplicate-names",
    "build-tree",
    "byte-order-mark",
    "cdata-section-elements",
    "doctype-public",
    "doctype-system",
    "encoding",
    "escape-uri-attributes",
    "html-version",
    "include-content-type",
    "indent",
    "item-separator",
    "json-node-output-method",
    "media-type",
    "normalization-form",
    "omit-xml-declaration",
    "parameter-document",
    "standalone",
    "suppress-indentation",
    "undeclare-prefixes",
    "use-character-maps",
    "output-version",
];

const VIS: T = T::Enum(&["public", "private", "final", "abstract", "hidden"]);

/// (attribute, type, required)
fn spec(local: &str) -> Option<&'static [(&'static str, T, bool)]> {
    use T::*;
    Some(match local {
        "stylesheet" | "transform" => &[
            ("id", Any, false),
            ("version", Decimal, true),
            (
                "input-type-annotations",
                Enum(&["preserve", "strip", "unspecified"]),
                false,
            ),
            ("declared-modes", YesNo, false),
        ],
        "package" => &[
            ("id", Any, false),
            ("version", Decimal, true),
            ("name", Any, false),
            ("package-version", Any, false),
            (
                "input-type-annotations",
                Enum(&["preserve", "strip", "unspecified"]),
                false,
            ),
            ("declared-modes", YesNo, false),
        ],
        "import" | "include" => &[("href", Any, true)],
        "use-package" => &[("name", Any, true), ("package-version", Any, false)],
        "expose" | "accept" => &[
            (
                "component",
                Enum(&[
                    "template",
                    "function",
                    "attribute-set",
                    "variable",
                    "mode",
                    "*",
                ]),
                true,
            ),
            ("names", Any, true),
            ("visibility", VIS, true),
        ],
        "override" => &[],
        "template" => &[
            ("match", Any, false),
            ("name", QName, false),
            ("priority", Decimal, false),
            ("mode", Any, false),
            ("as", Any, false),
            ("visibility", VIS, false),
        ],
        "param" => &[
            ("name", QName, true),
            ("select", Any, false),
            ("as", Any, false),
            ("required", YesNo, false),
            ("tunnel", YesNo, false),
            ("static", YesNo, false),
        ],
        "variable" => &[
            ("name", QName, true),
            ("select", Any, false),
            ("as", Any, false),
            ("static", YesNo, false),
            ("visibility", VIS, false),
        ],
        "function" => &[
            ("name", QName, true),
            ("as", Any, false),
            ("visibility", VIS, false),
            ("streamability", Any, false),
            ("override-extension-function", YesNo, false),
            ("override", YesNo, false),
            (
                "new-each-time",
                Enum(&["yes", "no", "maybe", "true", "false", "1", "0"]),
                false,
            ),
            ("cache", YesNo, false),
        ],
        "key" => &[
            ("name", QName, true),
            ("match", Any, true),
            ("use", Any, false),
            ("composite", YesNo, false),
            ("collation", Any, false),
        ],
        "mode" => &[
            ("name", QName, false),
            ("streamable", YesNo, false),
            ("use-accumulators", Any, false),
            (
                "on-no-match",
                Enum(&[
                    "deep-copy",
                    "shallow-copy",
                    "deep-skip",
                    "shallow-skip",
                    "text-only-copy",
                    "fail",
                    "shallow-copy-all",
                ]),
                false,
            ),
            ("on-multiple-match", Enum(&["fail", "use-last"]), false),
            ("warning-on-no-match", YesNo, false),
            ("warning-on-multiple-match", YesNo, false),
            (
                "typed",
                Enum(&[
                    "yes",
                    "no",
                    "true",
                    "false",
                    "1",
                    "0",
                    "strict",
                    "lax",
                    "unspecified",
                ]),
                false,
            ),
            ("visibility", Enum(&["public", "private", "final"]), false),
        ],
        "output" => &[("name", QName, false)],
        "decimal-format" => &[
            ("name", QName, false),
            ("decimal-separator", Any, false),
            ("grouping-separator", Any, false),
            ("infinity", Any, false),
            ("minus-sign", Any, false),
            ("exponent-separator", Any, false),
            ("NaN", Any, false),
            ("percent", Any, false),
            ("per-mille", Any, false),
            ("zero-digit", Any, false),
            ("digit", Any, false),
            ("pattern-separator", Any, false),
        ],
        "strip-space" | "preserve-space" => &[("elements", Any, true)],
        "namespace-alias" => &[
            ("stylesheet-prefix", Any, true),
            ("result-prefix", Any, true),
        ],
        "attribute-set" => &[
            ("name", QName, true),
            ("use-attribute-sets", QNames, false),
            ("visibility", VIS, false),
            ("streamable", YesNo, false),
        ],
        "character-map" => &[("name", QName, true), ("use-character-maps", QNames, false)],
        "output-character" => &[("character", Any, true), ("string", Any, true)],
        "accumulator" => &[
            ("name", QName, true),
            ("initial-value", Any, true),
            ("as", Any, false),
            ("streamable", YesNo, false),
        ],
        "accumulator-rule" => &[
            ("match", Any, true),
            ("phase", Enum(&["start", "end"]), false),
            ("select", Any, false),
        ],
        "global-context-item" | "context-item" => &[
            ("as", Any, false),
            ("use", Enum(&["required", "optional", "absent"]), false),
        ],
        "import-schema" => &[("namespace", Any, false), ("schema-location", Any, false)],
        "apply-templates" => &[("select", Any, false), ("mode", Any, false)],
        "apply-imports"
        | "next-match"
        | "choose"
        | "otherwise"
        | "fallback"
        | "matching-substring"
        | "non-matching-substring"
        | "next-iteration"
        | "where-populated"
        | "map"
        | "fork"
        | "merge"
        | "merge-action" => &[],
        "call-template" => &[("name", QName, true)],
        "with-param" => &[
            ("name", QName, true),
            ("select", Any, false),
            ("as", Any, false),
            ("tunnel", YesNo, false),
        ],
        "sort" => &[
            ("select", Any, false),
            ("lang", Any, false),
            ("order", Any, false),
            ("collation", Any, false),
            ("stable", Any, false),
            ("case-order", Any, false),
            ("data-type", Any, false),
        ],
        "for-each" => &[("select", Any, true)],
        "for-each-group" => &[
            ("select", Any, true),
            ("group-by", Any, false),
            ("group-adjacent", Any, false),
            ("group-starting-with", Any, false),
            ("group-ending-with", Any, false),
            ("composite", YesNo, false),
            ("collation", Any, false),
        ],
        "if" | "when" => &[("test", Any, true)],
        "value-of" => &[
            ("select", Any, false),
            ("separator", Any, false),
            ("disable-output-escaping", YesNo, false),
        ],
        "text" => &[("disable-output-escaping", YesNo, false)],
        "copy" => &[
            ("select", Any, false),
            ("copy-namespaces", YesNo, false),
            ("inherit-namespaces", YesNo, false),
            ("use-attribute-sets", QNames, false),
            ("type", Any, false),
            (
                "validation",
                Enum(&["strict", "lax", "preserve", "strip"]),
                false,
            ),
        ],
        "copy-of" => &[
            ("select", Any, true),
            ("copy-namespaces", YesNo, false),
            ("copy-accumulators", YesNo, false),
            ("type", Any, false),
            (
                "validation",
                Enum(&["strict", "lax", "preserve", "strip"]),
                false,
            ),
        ],
        "sequence" => &[("select", Any, false)],
        "element" => &[
            ("name", Any, true),
            ("namespace", Any, false),
            ("inherit-namespaces", YesNo, false),
            ("use-attribute-sets", QNames, false),
            ("type", Any, false),
            (
                "validation",
                Enum(&["strict", "lax", "preserve", "strip"]),
                false,
            ),
        ],
        "attribute" => &[
            ("name", Any, true),
            ("namespace", Any, false),
            ("select", Any, false),
            ("separator", Any, false),
            ("type", Any, false),
            (
                "validation",
                Enum(&["strict", "lax", "preserve", "strip"]),
                false,
            ),
        ],
        "comment" => &[("select", Any, false)],
        "processing-instruction" | "namespace" => &[("name", Any, true), ("select", Any, false)],
        "document" => &[
            (
                "validation",
                Enum(&["strict", "lax", "preserve", "strip"]),
                false,
            ),
            ("type", Any, false),
        ],
        "number" => &[
            ("value", Any, false),
            ("select", Any, false),
            ("level", Enum(&["single", "multiple", "any"]), false),
            ("count", Any, false),
            ("from", Any, false),
            ("format", Any, false),
            ("lang", Any, false),
            ("letter-value", Any, false),
            ("ordinal", Any, false),
            ("start-at", Any, false),
            ("grouping-separator", Any, false),
            ("grouping-size", Any, false),
        ],
        "message" => &[
            ("select", Any, false),
            ("terminate", Any, false),
            ("error-code", Any, false),
        ],
        "analyze-string" => &[
            ("select", Any, true),
            ("regex", Any, true),
            ("flags", Any, false),
        ],
        "result-document" => &[
            ("format", Any, false),
            ("href", Any, false),
            ("validation", Any, false),
            ("type", Any, false),
        ],
        "try" => &[("select", Any, false), ("rollback-output", YesNo, false)],
        "catch" => &[("errors", Any, false), ("select", Any, false)],
        "iterate" => &[("select", Any, true)],
        "break" | "on-completion" | "on-empty" | "on-non-empty" | "perform-sort" => {
            &[("select", Any, false)]
        }
        "map-entry" => &[("key", Any, true), ("select", Any, false)],
        "evaluate" => &[
            ("xpath", Any, true),
            ("as", Any, false),
            ("base-uri", Any, false),
            ("with-params", Any, false),
            ("context-item", Any, false),
            ("namespace-context", Any, false),
            ("schema-aware", Any, false),
        ],
        "assert" => &[
            ("test", Any, true),
            ("select", Any, false),
            ("error-code", Any, false),
        ],
        "source-document" | "stream" => &[
            ("href", Any, true),
            ("streamable", YesNo, false),
            ("use-accumulators", Any, false),
            ("validation", Any, false),
            ("type", Any, false),
        ],
        "merge-source" => &[
            ("name", Any, false),
            ("for-each-item", Any, false),
            ("for-each-source", Any, false),
            ("select", Any, true),
            ("streamable", YesNo, false),
            ("use-accumulators", Any, false),
            ("sort-before-merge", YesNo, false),
            ("validation", Any, false),
            ("type", Any, false),
        ],
        "merge-key" => &[
            ("select", Any, false),
            ("lang", Any, false),
            ("order", Any, false),
            ("collation", Any, false),
            ("case-order", Any, false),
            ("data-type", Any, false),
        ],
        _ => return None,
    })
}

fn yes_no_ok(v: &str) -> bool {
    matches!(v.trim(), "yes" | "no" | "true" | "false" | "1" | "0")
}

fn is_avt(v: &str) -> bool {
    v.contains('{')
}

fn forwards(e: &NodeRef) -> bool {
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            let is_x = n
                .name_ref()
                .map(|q| q.ns_str() == super::compile::XSL)
                .unwrap_or(false);
            let v = if is_x {
                n.attr_value("version")
            } else {
                n.attribute(super::compile::XSL, "version")
                    .map(|a| a.value())
            };
            if let Some(v) = v {
                return v.trim().parse::<f64>().map(|f| f > 3.0).unwrap_or(false);
            }
        }
        cur = n.parent();
    }
    false
}

/// Validate one XSLT element's attributes.
pub fn check_element(e: &NodeRef) -> XResult<()> {
    let q = match e.name_ref() {
        Some(q) => q.clone(),
        None => return Ok(()),
    };
    let local = &*q.local;
    let sp = match spec(local) {
        Some(s) => s,
        None => return Ok(()),
    };
    let fwd = forwards(e);
    let avt_attrs = local == "result-document" || local == "sort" || local == "merge-key";
    for a in e.attributes() {
        let an = a.name().unwrap();
        if an.ns.is_some() {
            if an.ns_str() == super::compile::XSL {
                return Err(XError::new(
                    "XTSE0090",
                    format!(
                        "Attribute xsl:{} is not allowed on an XSLT element",
                        an.local
                    ),
                ));
            }
            continue;
        }
        let name = &*an.local;
        let (base, shadow) = match name.strip_prefix('_') {
            Some(b) => (b, true),
            None => (name, false),
        };
        let found = sp.iter().find(|(n, _, _)| *n == base);
        let is_std = STD.contains(&base);
        let is_output =
            (local == "output" || local == "result-document") && OUTPUT_PARAMS.contains(&base);
        if found.is_none() && !is_std && !is_output {
            if fwd {
                continue;
            }
            return Err(XError::new(
                "XTSE0090",
                format!("Attribute '{}' is not allowed on xsl:{}", name, local),
            ));
        }
        if shadow {
            continue;
        }
        let v = a.value();
        if let Some((_, t, _)) = found {
            match t {
                T::YesNo => {
                    if !(avt_attrs && is_avt(&v)) && !yes_no_ok(&v) {
                        return Err(XError::new(
                            "XTSE0020",
                            format!("Invalid value '{}' for {}", v, name),
                        ));
                    }
                }
                T::Enum(vals) => {
                    if !(avt_attrs && is_avt(&v)) && !vals.contains(&v.trim()) {
                        return Err(XError::new(
                            "XTSE0020",
                            format!("Invalid value '{}' for {} on xsl:{}", v, name, local),
                        ));
                    }
                }
                T::QName => check_qname(e, v.trim(), name)?,
                T::QNames => {
                    for t in v.split_whitespace() {
                        check_qname(e, t, name)?;
                    }
                }
                T::Decimal => {
                    let t = v.trim();
                    if t.parse::<f64>().is_err()
                        || t.contains(['e', 'E'])
                        || t.contains("INF")
                        || t.contains("NaN")
                    {
                        return Err(XError::new(
                            if name == "version" {
                                "XTSE0110"
                            } else {
                                "XTSE0530"
                            },
                            format!("Invalid value '{}' for {}", v, name),
                        ));
                    }
                }
                T::Any => {}
            }
        }
        match base {
            "expand-text" | "_expand-text" => {
                if !yes_no_ok(&v) {
                    return Err(XError::new(
                        "XTSE0020",
                        format!("Invalid expand-text value '{}'", v),
                    ));
                }
            }
            "default-validation" => {
                if !matches!(v.trim(), "strip" | "preserve") {
                    return Err(XError::new("XTSE0020", "Invalid default-validation"));
                }
            }
            "version"
                if !matches!(local, "stylesheet" | "transform" | "package")
                    && v.trim().parse::<f64>().is_err() =>
            {
                return Err(XError::new("XTSE0110", format!("Invalid version '{}'", v)));
            }
            _ => {}
        }
        if (base == "validation" || base == "type")
            && !fwd
            && (base == "type" || matches!(v.trim(), "strict" | "lax"))
        {
            return Err(XError::new(
                "XTSE1660",
                "Schema validation is not supported by a non-schema-aware processor",
            ));
        }
    }
    for (n, _, req) in sp {
        if *req && e.attr_value(n).is_none() && e.attr_value(&format!("_{}", n)).is_none() {
            if fwd {
                continue;
            }
            return Err(XError::new(
                "XTSE0010",
                format!("xsl:{} requires attribute '{}'", local, n),
            ));
        }
    }
    // elements that must be empty
    if matches!(
        local,
        "output"
            | "strip-space"
            | "preserve-space"
            | "namespace-alias"
            | "import"
            | "include"
            | "decimal-format"
            | "output-character"
            | "import-schema"
            | "global-context-item"
            | "context-item"
            | "use-package"
            | "expose"
            | "accept"
    ) {
        for c in e.children() {
            let bad = match c.kind() {
                NodeKind::Element => {
                    !(local == "use-package"
                        && c.name_ref()
                            .map(|x| x.ns_str() == super::compile::XSL)
                            .unwrap_or(false))
                        && local != "import-schema"
                }
                NodeKind::Text => !c.value().trim().is_empty(),
                _ => false,
            };
            if bad {
                return Err(XError::new(
                    "XTSE0260",
                    format!("xsl:{} must be empty", local),
                ));
            }
        }
    }
    Ok(())
}

fn check_qname(e: &NodeRef, v: &str, attr: &str) -> XResult<()> {
    if let Some(rest) = v.strip_prefix("Q{") {
        if rest.contains('}') {
            return Ok(());
        }
        return Err(XError::new(
            "XTSE0020",
            format!("Invalid EQName '{}' in {}", v, attr),
        ));
    }
    if (attr == "mode" || attr == "name") && v.starts_with('#') {
        return Ok(());
    }
    if !crate::xml::parser::is_qname(v) {
        return Err(XError::new(
            "XTSE0020",
            format!("Invalid QName '{}' in {}", v, attr),
        ));
    }
    if let Some(i) = v.find(':') {
        let p = &v[..i];
        if p != "xml" && e.lookup_prefix(p).is_none() {
            return Err(XError::new(
                "XTSE0280",
                format!("Undeclared namespace prefix '{}' in {}", p, attr),
            ));
        }
    }
    Ok(())
}

fn xsl_local(n: &NodeRef) -> Option<String> {
    n.name_ref()
        .filter(|q| q.ns_str() == super::compile::XSL)
        .map(|q| q.local.to_string())
}

/// Content-model checks (XTSE0010)
pub fn check_content(e: &NodeRef) -> XResult<()> {
    let local = match xsl_local(e) {
        Some(l) => l,
        None => return Ok(()),
    };
    if forwards(e) {
        return Ok(());
    }
    let kids: Vec<NodeRef> = e
        .children()
        .filter(|c| {
            c.kind() == NodeKind::Element
                || (c.kind() == NodeKind::Text && !c.value().trim().is_empty())
        })
        .collect();
    let only: Option<&[&str]> = match local.as_str() {
        "apply-templates" => Some(&["sort", "with-param", "fallback"]),
        "apply-imports" | "next-match" | "call-template" => Some(&["with-param", "fallback"]),
        "choose" => Some(&["when", "otherwise", "fallback"]),
        "analyze-string" => Some(&["matching-substring", "non-matching-substring", "fallback"]),
        "character-map" => Some(&["output-character"]),
        "attribute-set" => Some(&["attribute"]),
        "merge" => Some(&["merge-source", "merge-action", "fallback"]),
        "merge-source" => Some(&["merge-key"]),
        "next-iteration" => Some(&["with-param"]),
        "evaluate" => Some(&["with-param", "fallback"]),
        "fork" => Some(&["sequence", "for-each-group", "fallback"]),
        "accumulator" => Some(&["accumulator-rule"]),
        "mode" => Some(&[]),
        _ => None,
    };
    if let Some(allowed) = only {
        for k in &kids {
            match xsl_local(k) {
                Some(l) if allowed.contains(&l.as_str()) => {}
                _ => {
                    let what = if k.kind() == NodeKind::Text {
                        "text".to_string()
                    } else {
                        k.name().unwrap().lexical()
                    };
                    return Err(XError::new(
                        "XTSE0010",
                        format!("{} is not allowed in xsl:{}", what, local),
                    ));
                }
            }
        }
    }
    // ordering constraints
    let names: Vec<Option<String>> = kids.iter().map(xsl_local).collect();
    let first_not = |n: &str| {
        names
            .iter()
            .position(|x| x.as_deref() != Some(n))
            .unwrap_or(names.len())
    };
    match local.as_str() {
        "for-each" | "for-each-group" | "perform-sort" => {
            let f = first_not("sort");
            if names[f..].iter().any(|x| x.as_deref() == Some("sort")) {
                return Err(XError::new(
                    "XTSE0010",
                    format!("xsl:sort must come first in xsl:{}", local),
                ));
            }
        }
        "function" | "template" | "iterate" => {
            let f = names
                .iter()
                .position(|x| !matches!(x.as_deref(), Some("param") | Some("context-item")))
                .unwrap_or(names.len());
            if names[f..].iter().any(|x| x.as_deref() == Some("param")) {
                return Err(XError::new(
                    "XTSE0010",
                    format!("xsl:param must come first in xsl:{}", local),
                ));
            }
        }
        "choose" => {
            if let Some(o) = names.iter().position(|x| x.as_deref() == Some("otherwise")) {
                if names[o + 1..]
                    .iter()
                    .any(|x| matches!(x.as_deref(), Some("when") | Some("otherwise")))
                {
                    return Err(XError::new(
                        "XTSE0010",
                        "xsl:otherwise must be last in xsl:choose",
                    ));
                }
            }
        }
        _ => {}
    }
    if local == "iterate"
        && names
            .iter()
            .filter(|x| x.as_deref() == Some("on-completion"))
            .count()
            > 1
    {
        return Err(XError::new("XTSE0010", "Multiple xsl:on-completion"));
    }
    if local == "iterate" {
        if let Some(oc) = names
            .iter()
            .position(|x| x.as_deref() == Some("on-completion"))
        {
            if names[..oc].iter().any(|x| x.as_deref() != Some("param")) {
                return Err(XError::new(
                    "XTSE0010",
                    "xsl:on-completion must follow the xsl:param elements",
                ));
            }
        }
    }
    // xsl:on-empty must be the last instruction of its sequence constructor (ignoring xsl:fallback)
    if let Some(i) = names.iter().position(|x| x.as_deref() == Some("on-empty")) {
        if names[i + 1..]
            .iter()
            .any(|x| x.as_deref() != Some("fallback"))
        {
            return Err(XError::new(
                "XTSE0010",
                "xsl:on-empty must be the last instruction in a sequence constructor",
            ));
        }
    }
    // mode attribute on apply-templates must be a QName or a special token
    if local == "apply-templates" {
        if let Some(m) = e.attr_value("mode") {
            let m = m.trim();
            if !matches!(m, "#default" | "#unnamed" | "#current") {
                check_qname(e, m, "mode")?;
            }
        }
    }
    // tunnel/required restrictions on top-level parameters
    if local == "param" {
        let top = e
            .parent()
            .map(|p| {
                matches!(
                    xsl_local(&p).as_deref(),
                    Some("stylesheet") | Some("transform") | Some("package")
                )
            })
            .unwrap_or(false);
        let in_fn = e
            .parent()
            .map(|p| xsl_local(&p).as_deref() == Some("function"))
            .unwrap_or(false);
        if (top || in_fn)
            && e.attr_value("tunnel")
                .map(|v| matches!(v.trim(), "yes" | "true" | "1"))
                .unwrap_or(false)
        {
            return Err(XError::new(
                "XTSE0020",
                "tunnel=\"yes\" is not allowed on a stylesheet or function parameter",
            ));
        }
        if !top
            && e.attr_value("static")
                .map(|v| matches!(v.trim(), "yes" | "true" | "1"))
                .unwrap_or(false)
        {
            return Err(XError::new(
                "XTSE0020",
                "static=\"yes\" is only allowed on top-level parameters",
            ));
        }
    }
    if local == "variable" {
        let top = e
            .parent()
            .map(|p| {
                matches!(
                    xsl_local(&p).as_deref(),
                    Some("stylesheet") | Some("transform") | Some("package")
                )
            })
            .unwrap_or(false);
        if !top
            && e.attr_value("static")
                .map(|v| matches!(v.trim(), "yes" | "true" | "1"))
                .unwrap_or(false)
        {
            return Err(XError::new(
                "XTSE0020",
                "static=\"yes\" is only allowed on top-level variables",
            ));
        }
    }
    Ok(())
}

/// Validate all XSLT elements in a module.
pub fn check_module(root: &NodeRef) -> XResult<()> {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        if n.kind() == NodeKind::Element {
            let is_x = n
                .name_ref()
                .map(|q| q.ns_str() == super::compile::XSL)
                .unwrap_or(false);
            let uw = if is_x {
                n.attribute("", "use-when").is_some()
            } else {
                n.attribute(super::compile::XSL, "use-when").is_some()
            };
            if uw {
                continue;
            }
            if is_x {
                check_element(&n)?;
                check_content(&n)?;
            }
            for c in n.children() {
                if c.kind() == NodeKind::Element {
                    stack.push(c);
                }
            }
        }
    }
    Ok(())
}
