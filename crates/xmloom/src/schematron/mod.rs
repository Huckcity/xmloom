//! ISO Schematron: compiled to an XSLT 3.0 stylesheet run by xmloom's XSLT engine,
//! producing SVRL.
//!
//! Supported: sch:schema/ns/let/phase/active/pattern (incl. abstract patterns with
//! sch:param), rule (incl. abstract rules and sch:extends), assert/report with
//! sch:name, sch:value-of, sch:emph/dir/span, diagnostics and properties,
//! sch:include, foreign xsl:function/xsl:key declarations.

use crate::error::*;
use crate::xml::parser::{decode_bytes, parse_document, ParseOptions};
use crate::xml::tree::*;
use crate::xslt::{compile_stylesheet, CompileOptions, Stylesheet, Transform};
use std::collections::HashMap;
use std::rc::Rc;

pub const SCH: &str = "http://purl.oclc.org/dsdl/schematron";
pub const SVRL: &str = "http://purl.oclc.org/dsdl/svrl";
const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

#[derive(Clone, Default)]
pub struct SchematronOptions {
    pub phase: Option<String>,
    pub base_uri: Option<String>,
    /// emit svrl:fired-rule elements (default true)
    pub no_fired_rules: bool,
}

pub struct CompiledSchematron {
    pub xslt: String,
    pub stylesheet: Rc<Stylesheet>,
}

fn esc_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#xA;"),
            '\r' => o.push_str("&#xD;"),
            '\t' => o.push_str("&#x9;"),
            c => o.push(c),
        }
    }
    o
}

fn esc_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// AVT-escape a literal for use inside an attribute value template
fn avt_lit(s: &str) -> String {
    esc_attr(&s.replace('{', "{{").replace('}', "}}"))
}

fn is_sch(n: &NodeRef, local: &str) -> bool {
    n.kind() == NodeKind::Element && n.name_ref().map(|q| q.is(SCH, local)).unwrap_or(false)
}

fn elems(n: &NodeRef) -> Vec<NodeRef> {
    n.children()
        .filter(|c| c.kind() == NodeKind::Element)
        .collect()
}

fn attr(n: &NodeRef, a: &str) -> Option<String> {
    n.attr_value(a).map(|v| v.to_string())
}

/// Load a document, resolving sch:include recursively into an owned tree.
fn load(text: &str, base: Option<String>) -> XResult<Rc<Document>> {
    let opts = ParseOptions {
        base_uri: base,
        namespaces: true,
        load_external: true,
        ..Default::default()
    };
    parse_document(text, &opts)
        .map_err(|e| XError::new("SXSE0001", format!("Schematron is not well-formed: {}", e)))
}

fn load_file(href: &str, base: &str) -> XResult<(Rc<Document>, String)> {
    let abs = crate::uri::resolve(href, base).unwrap_or_else(|| href.to_string());
    let p = crate::uri::to_file_path(&abs)
        .ok_or_else(|| XError::new("SXSE0002", format!("Cannot resolve include {}", href)))?;
    let b = std::fs::read(&p)
        .map_err(|e| XError::new("SXSE0002", format!("Cannot read {}: {}", p.display(), e)))?;
    let t = decode_bytes(&b).map_err(|e| XError::new("SXSE0002", e))?;
    Ok((load(&t, Some(abs.clone()))?, abs))
}

/// A Schematron element tree flattened after include/abstract expansion.
#[derive(Clone, Debug)]
struct Rule {
    context: String,
    id: Option<String>,
    role: Option<String>,
    flag: Option<String>,
    lets: Vec<(String, Option<String>, Option<String>)>,
    checks: Vec<Check>,
}

#[derive(Clone, Debug)]
struct Check {
    is_assert: bool,
    test: String,
    id: Option<String>,
    role: Option<String>,
    flag: Option<String>,
    location: Option<String>,
    message: String,
    diagnostics: Vec<String>,
    properties: Vec<String>,
}

#[derive(Clone, Debug)]
struct Pattern {
    id: Option<String>,
    name: Option<String>,
    role: Option<String>,
    documents: Option<String>,
    lets: Vec<(String, Option<String>, Option<String>)>,
    rules: Vec<Rule>,
}

struct Ctx {
    abstract_rules: HashMap<String, NodeRef>,
    abstract_patterns: HashMap<String, NodeRef>,
    diagnostics: HashMap<String, NodeRef>,
    properties: HashMap<String, NodeRef>,
}

fn substitute(s: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return s.to_string();
    }
    // replace $name occurrences, longest names first, respecting name boundaries
    let mut ps: Vec<&(String, String)> = params.iter().collect();
    ps.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < chars.len() {
        if chars[i] == '$' {
            for (n, v) in &ps {
                let nc: Vec<char> = n.chars().collect();
                if chars.len() >= i + 1 + nc.len() && chars[i + 1..i + 1 + nc.len()] == nc[..] {
                    let after = chars.get(i + 1 + nc.len()).copied();
                    if after
                        .map(|c| !crate::xml::parser::is_name_char(c))
                        .unwrap_or(true)
                    {
                        out.push_str(v);
                        i += 1 + nc.len();
                        continue 'outer;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn sub_opt(v: Option<String>, p: &[(String, String)]) -> Option<String> {
    v.map(|s| substitute(&s, p))
}

impl Ctx {
    /// Render assert/report content to an XSLT sequence constructor fragment.
    fn message(&self, n: &NodeRef, params: &[(String, String)]) -> String {
        let mut out = String::new();
        for c in n.children() {
            match c.kind() {
                NodeKind::Text => out.push_str(&esc_text(&c.value())),
                NodeKind::Element => {
                    let q = c.name().unwrap();
                    if q.ns_str() == SCH {
                        match &*q.local {
                            "name" => match attr(&c, "path") {
                                Some(p) => out.push_str(&format!(
                                    "<xsl:value-of select=\"name({})\"/>",
                                    esc_attr(&substitute(&p, params))
                                )),
                                None => out.push_str("<xsl:value-of select=\"name(.)\"/>"),
                            },
                            "value-of" => out.push_str(&format!(
                                "<xsl:value-of select=\"{}\"/>",
                                esc_attr(&substitute(
                                    &attr(&c, "select").unwrap_or_default(),
                                    params
                                ))
                            )),
                            "emph" | "dir" | "span" => out.push_str(&self.message(&c, params)),
                            _ => out.push_str(&self.message(&c, params)),
                        }
                    } else {
                        out.push_str(&self.message(&c, params));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn collect_checks(
        &self,
        rule: &NodeRef,
        params: &[(String, String)],
        out: &mut Rule,
        depth: usize,
    ) -> XResult<()> {
        if depth > 50 {
            return Err(XError::new("SXSE0003", "Recursive sch:extends"));
        }
        for c in elems(rule) {
            if is_sch(&c, "let") {
                let name = attr(&c, "name").unwrap_or_default();
                let value = sub_opt(attr(&c, "value"), params);
                let content = if value.is_none() {
                    Some(serialize_children(&c))
                } else {
                    None
                };
                out.lets.push((name, value, content));
            } else if is_sch(&c, "assert") || is_sch(&c, "report") {
                out.checks.push(Check {
                    is_assert: is_sch(&c, "assert"),
                    test: substitute(&attr(&c, "test").unwrap_or_default(), params),
                    id: attr(&c, "id"),
                    role: attr(&c, "role"),
                    flag: attr(&c, "flag"),
                    location: sub_opt(attr(&c, "subject"), params),
                    message: self.message(&c, params),
                    diagnostics: attr(&c, "diagnostics")
                        .map(|d| d.split_whitespace().map(|s| s.to_string()).collect())
                        .unwrap_or_default(),
                    properties: attr(&c, "properties")
                        .map(|d| d.split_whitespace().map(|s| s.to_string()).collect())
                        .unwrap_or_default(),
                });
            } else if is_sch(&c, "extends") {
                if let Some(r) = attr(&c, "rule") {
                    let ar = self
                        .abstract_rules
                        .get(&r)
                        .ok_or_else(|| {
                            XError::new(
                                "SXSE0004",
                                format!("sch:extends refers to unknown abstract rule '{}'", r),
                            )
                        })?
                        .clone();
                    self.collect_checks(&ar, params, out, depth + 1)?;
                } else if let Some(h) = attr(&c, "href") {
                    let base = c.base_uri().unwrap_or_default();
                    let (d, _) = load_file(&h, &base)?;
                    let root = d
                        .root()
                        .children()
                        .find(|x| x.kind() == NodeKind::Element)
                        .unwrap();
                    self.collect_checks(&root, params, out, depth + 1)?;
                }
            }
        }
        Ok(())
    }

    fn pattern(
        &self,
        p: &NodeRef,
        params: &[(String, String)],
        id_override: Option<String>,
    ) -> XResult<Pattern> {
        let mut pat = Pattern {
            id: id_override.or_else(|| attr(p, "id")),
            name: None,
            role: attr(p, "role"),
            documents: sub_opt(attr(p, "documents"), params),
            lets: vec![],
            rules: vec![],
        };
        for c in elems(p) {
            if is_sch(&c, "title") {
                pat.name = Some(c.string_value());
            } else if is_sch(&c, "let") {
                let name = attr(&c, "name").unwrap_or_default();
                let value = sub_opt(attr(&c, "value"), params);
                let content = if value.is_none() {
                    Some(serialize_children(&c))
                } else {
                    None
                };
                pat.lets.push((name, value, content));
            } else if is_sch(&c, "rule") {
                if attr(&c, "abstract").as_deref() == Some("true") {
                    continue;
                }
                let mut r = Rule {
                    context: substitute(&attr(&c, "context").unwrap_or_default(), params),
                    id: attr(&c, "id"),
                    role: attr(&c, "role"),
                    flag: attr(&c, "flag"),
                    lets: vec![],
                    checks: vec![],
                };
                self.collect_checks(&c, params, &mut r, 0)?;
                pat.rules.push(r);
            }
        }
        Ok(pat)
    }
}

fn serialize_children(n: &NodeRef) -> String {
    let mut s = String::new();
    for c in n.children() {
        s.push_str(&crate::xml::serialize::to_xml_string(&c));
    }
    s
}

/// Replace sch:include elements by the included content (in a new document)
fn expand_includes(n: &NodeRef, b: &mut TreeBuilder, depth: usize) -> XResult<()> {
    if depth > 30 {
        return Err(XError::new("SXSE0002", "sch:include nesting too deep"));
    }
    match n.kind() {
        NodeKind::Element => {
            if is_sch(n, "include") {
                let href = attr(n, "href")
                    .ok_or_else(|| XError::new("SXSE0002", "sch:include without href"))?;
                let base = n.base_uri().unwrap_or_default();
                let (d, abs) = load_file(&href, &base)?;
                let root = d
                    .root()
                    .children()
                    .find(|x| x.kind() == NodeKind::Element)
                    .ok_or_else(|| XError::new("SXSE0002", "empty include"))?;
                // included schema: splice its children; otherwise the element itself
                if is_sch(&root, "schema") {
                    for c in root.children() {
                        expand_includes(&c, b, depth + 1)?;
                    }
                } else {
                    let _ = abs;
                    expand_includes(&root, b, depth + 1)?;
                }
                return Ok(());
            }
            let decls = n
                .in_scope_namespaces()
                .into_iter()
                .filter(|(p, _)| &**p != "xml")
                .collect();
            let idx = b.start_element(n.name().unwrap(), decls);
            let _ = idx;
            for a in n.attributes() {
                b.attribute(a.name().unwrap(), a.value())
                    .map_err(|e| XError::new(e.0, e.1))?;
            }
            if let Some(base) = n.base_uri() {
                if n.attribute(XML_NS, "base").is_none() && depth > 0 {
                    b.attribute(
                        QName::new(Some("xml"), Some(XML_NS), "base"),
                        Rc::from(base.as_str()),
                    )
                    .ok();
                }
            }
            for c in n.children() {
                expand_includes(&c, b, depth)?;
            }
            b.end_element();
        }
        NodeKind::Text => b.text(&n.value()),
        NodeKind::Comment | NodeKind::PI => {}
        NodeKind::Document => {
            b.start_document();
            for c in n.children() {
                expand_includes(&c, b, depth)?;
            }
            b.end_document();
        }
        _ => {}
    }
    Ok(())
}

pub fn compile_schematron_file(
    path: &std::path::Path,
    opts: &SchematronOptions,
) -> XResult<CompiledSchematron> {
    let b = std::fs::read(path)
        .map_err(|e| XError::new("SXSE0002", format!("Cannot read {}: {}", path.display(), e)))?;
    let t = decode_bytes(&b).map_err(|e| XError::new("SXSE0002", e))?;
    let mut o = opts.clone();
    if o.base_uri.is_none() {
        o.base_uri = Some(crate::uri::path_to_uri(path));
    }
    compile_schematron(&t, &o)
}

/// Generate the XSLT source for a Schematron schema.
pub fn schematron_to_xslt(text: &str, opts: &SchematronOptions) -> XResult<String> {
    let doc0 = load(text, opts.base_uri.clone())?;
    let mut b = TreeBuilder::new();
    expand_includes(&doc0.root(), &mut b, 0)?;
    let doc = b.finish();
    *doc.base_uri.borrow_mut() = opts.base_uri.as_deref().map(Rc::from);
    let schema = doc
        .root()
        .children()
        .find(|c| c.kind() == NodeKind::Element)
        .ok_or_else(|| XError::new("SXSE0001", "empty Schematron document"))?;
    if !is_sch(&schema, "schema") {
        return Err(XError::new(
            "SXSE0001",
            "Document element is not sch:schema",
        ));
    }
    let qb = attr(&schema, "queryBinding")
        .unwrap_or_else(|| "xslt".into())
        .to_lowercase();
    if !matches!(
        qb.as_str(),
        "xslt" | "xslt2" | "xslt3" | "xpath" | "xpath2" | "xpath3" | "xpath31" | "exslt"
    ) {
        return Err(XError::new(
            "SXSE0005",
            format!("Unsupported queryBinding '{}'", qb),
        ));
    }
    let mut cx = Ctx {
        abstract_rules: HashMap::new(),
        abstract_patterns: HashMap::new(),
        diagnostics: HashMap::new(),
        properties: HashMap::new(),
    };
    // index abstract rules/patterns, diagnostics, properties anywhere in the schema
    for d in schema.descendants() {
        if is_sch(&d, "rule") && attr(&d, "abstract").as_deref() == Some("true") {
            if let Some(id) = attr(&d, "id") {
                cx.abstract_rules.insert(id, d.clone());
            }
        }
        if is_sch(&d, "pattern") && attr(&d, "abstract").as_deref() == Some("true") {
            if let Some(id) = attr(&d, "id") {
                cx.abstract_patterns.insert(id, d.clone());
            }
        }
        if is_sch(&d, "diagnostic") {
            if let Some(id) = attr(&d, "id") {
                cx.diagnostics.insert(id, d.clone());
            }
        }
        if is_sch(&d, "property") {
            if let Some(id) = attr(&d, "id") {
                cx.properties.insert(id, d.clone());
            }
        }
    }
    // namespaces
    let mut nss: Vec<(String, String)> = vec![];
    for c in elems(&schema) {
        if is_sch(&c, "ns") {
            nss.push((
                attr(&c, "prefix").unwrap_or_default(),
                attr(&c, "uri").unwrap_or_default(),
            ));
        }
    }
    // phase selection
    let phase = opts
        .phase
        .clone()
        .or_else(|| attr(&schema, "defaultPhase"))
        .unwrap_or_else(|| "#ALL".into());
    let mut active: Option<Vec<String>> = None;
    let mut phase_lets: Vec<(String, Option<String>, Option<String>)> = vec![];
    if phase != "#ALL" && phase != "#DEFAULT" {
        let ph = elems(&schema)
            .into_iter()
            .find(|c| is_sch(c, "phase") && attr(c, "id").as_deref() == Some(&phase))
            .ok_or_else(|| XError::new("SXSE0006", format!("Unknown phase '{}'", phase)))?;
        let mut v = vec![];
        for a in elems(&ph) {
            if is_sch(&a, "active") {
                v.push(attr(&a, "pattern").unwrap_or_default());
            } else if is_sch(&a, "let") {
                let value = attr(&a, "value");
                let content = if value.is_none() {
                    Some(serialize_children(&a))
                } else {
                    None
                };
                phase_lets.push((attr(&a, "name").unwrap_or_default(), value, content));
            }
        }
        active = Some(v);
    }
    // patterns
    let mut patterns: Vec<Pattern> = vec![];
    for p in elems(&schema) {
        if !is_sch(&p, "pattern") || attr(&p, "abstract").as_deref() == Some("true") {
            continue;
        }
        if let Some(act) = &active {
            if !attr(&p, "id").map(|id| act.contains(&id)).unwrap_or(false) {
                continue;
            }
        }
        if let Some(isa) = attr(&p, "is-a") {
            let ap = cx
                .abstract_patterns
                .get(&isa)
                .ok_or_else(|| {
                    XError::new("SXSE0007", format!("Unknown abstract pattern '{}'", isa))
                })?
                .clone();
            let params: Vec<(String, String)> = elems(&p)
                .into_iter()
                .filter(|c| is_sch(c, "param"))
                .map(|c| {
                    (
                        attr(&c, "name").unwrap_or_default(),
                        attr(&c, "value").unwrap_or_default(),
                    )
                })
                .collect();
            let mut pat = cx.pattern(&ap, &params, attr(&p, "id"))?;
            if pat.documents.is_none() {
                pat.documents = attr(&p, "documents");
            }
            patterns.push(pat);
        } else {
            patterns.push(cx.pattern(&p, &[], None)?);
        }
    }
    // ---- generate XSLT ----
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\" xmlns:svrl=\"http://purl.oclc.org/dsdl/svrl\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xmloom=\"http://xmloom.dev/fn\"");
    let mut declared: Vec<String> = vec!["xsl".into(), "svrl".into(), "xs".into(), "xmloom".into()];
    for (p, u) in &nss {
        if !declared.contains(p) {
            x.push_str(&format!(" xmlns:{}=\"{}\"", p, esc_attr(u)));
            declared.push(p.clone());
        } else if p == "xs" && u != "http://www.w3.org/2001/XMLSchema" {
            return Err(XError::new(
                "SXSE0008",
                "The xs prefix must be bound to the XML Schema namespace",
            ));
        }
    }
    for (p, u) in schema.in_scope_namespaces() {
        if !p.is_empty() && !declared.contains(&p.to_string()) && &*p != "xml" {
            x.push_str(&format!(" xmlns:{}=\"{}\"", p, esc_attr(&u)));
            declared.push(p.to_string());
        }
    }
    x.push_str(" exclude-result-prefixes=\"#all\">\n");
    x.push_str("<xsl:output method=\"xml\" indent=\"yes\"/>\n");
    // foreign XSLT declarations (functions, keys)
    for c in elems(&schema) {
        if c.name_ref().map(|q| q.ns_str() == XSL).unwrap_or(false) {
            x.push_str(&crate::xml::serialize::to_xml_string(&c));
            x.push('\n');
        }
    }
    let mut emit_let =
        |x: &mut String, l: &(String, Option<String>, Option<String>)| match (&l.1, &l.2) {
            (Some(v), _) => x.push_str(&format!(
                "<xsl:variable name=\"{}\" select=\"{}\"/>\n",
                esc_attr(&l.0),
                esc_attr(v)
            )),
            (None, Some(c)) => x.push_str(&format!(
                "<xsl:variable name=\"{}\">{}</xsl:variable>\n",
                esc_attr(&l.0),
                c
            )),
            _ => x.push_str(&format!(
                "<xsl:variable name=\"{}\" select=\"()\"/>\n",
                esc_attr(&l.0)
            )),
        };
    for c in elems(&schema) {
        if is_sch(&c, "let") {
            let value = attr(&c, "value");
            let content = if value.is_none() {
                Some(serialize_children(&c))
            } else {
                None
            };
            emit_let(
                &mut x,
                &(attr(&c, "name").unwrap_or_default(), value, content),
            );
        }
    }
    for l in &phase_lets {
        emit_let(&mut x, l);
    }
    for p in &patterns {
        for l in &p.lets {
            emit_let(&mut x, l);
        }
    }
    let title = elems(&schema)
        .into_iter()
        .find(|c| is_sch(c, "title"))
        .map(|t| t.string_value());
    x.push_str("<xsl:template match=\"/\">\n<svrl:schematron-output");
    if let Some(t) = &title {
        x.push_str(&format!(" title=\"{}\"", avt_lit(t)));
    }
    if let Some(sv) = attr(&schema, "schemaVersion") {
        x.push_str(&format!(" schemaVersion=\"{}\"", avt_lit(&sv)));
    }
    if phase != "#ALL" {
        x.push_str(&format!(" phase=\"{}\"", avt_lit(&phase)));
    }
    x.push_str(">\n");
    for (p, u) in &nss {
        x.push_str(&format!(
            "<svrl:ns-prefix-in-attribute-values prefix=\"{}\" uri=\"{}\"/>\n",
            avt_lit(p),
            avt_lit(u)
        ));
    }
    for (k, p) in patterns.iter().enumerate() {
        x.push_str("<svrl:active-pattern");
        if let Some(id) = &p.id {
            x.push_str(&format!(" id=\"{}\"", avt_lit(id)));
        }
        if let Some(n) = &p.name {
            x.push_str(&format!(" name=\"{}\"", avt_lit(n)));
        }
        if let Some(r) = &p.role {
            x.push_str(&format!(" role=\"{}\"", avt_lit(r)));
        }
        x.push_str("/>\n");
        match &p.documents {
            Some(d) => x.push_str(&format!("<xsl:for-each select=\"{}\"><xsl:apply-templates select=\"doc(resolve-uri(string(.), base-uri(.)))\" mode=\"M{}\"/></xsl:for-each>\n", esc_attr(d), k)),
            None => x.push_str(&format!("<xsl:apply-templates select=\"/\" mode=\"M{}\"/>\n", k)),
        }
    }
    x.push_str("</svrl:schematron-output>\n</xsl:template>\n");
    let fired = !opts.no_fired_rules;
    for (k, p) in patterns.iter().enumerate() {
        let n = p.rules.len();
        for (j, r) in p.rules.iter().enumerate() {
            let prio = 1000 + (n - j);
            x.push_str(&format!(
                "<xsl:template match=\"{}\" priority=\"{}\" mode=\"M{}\">\n",
                esc_attr(&r.context),
                prio,
                k
            ));
            if fired {
                x.push_str(&format!(
                    "<svrl:fired-rule context=\"{}\"",
                    avt_lit(&r.context)
                ));
                if let Some(id) = &r.id {
                    x.push_str(&format!(" id=\"{}\"", avt_lit(id)));
                }
                if let Some(v) = &r.role {
                    x.push_str(&format!(" role=\"{}\"", avt_lit(v)));
                }
                if let Some(v) = &r.flag {
                    x.push_str(&format!(" flag=\"{}\"", avt_lit(v)));
                }
                x.push_str("/>\n");
            }
            for l in &r.lets {
                emit_let(&mut x, l);
            }
            for ch in &r.checks {
                let (cond, el) = if ch.is_assert {
                    (format!("not({})", ch.test), "failed-assert")
                } else {
                    (format!("({})", ch.test), "successful-report")
                };
                x.push_str(&format!(
                    "<xsl:if test=\"{}\">\n<svrl:{} test=\"{}\"",
                    esc_attr(&cond),
                    el,
                    avt_lit(&ch.test)
                ));
                if let Some(v) = &ch.id {
                    x.push_str(&format!(" id=\"{}\"", avt_lit(v)));
                }
                if let Some(v) = &ch.flag {
                    x.push_str(&format!(" flag=\"{}\"", avt_lit(v)));
                }
                if let Some(v) = &ch.role {
                    x.push_str(&format!(" role=\"{}\"", avt_lit(v)));
                }
                let loc = match &ch.location {
                    Some(s) => format!("xmloom:location({})", s),
                    None => "xmloom:location(.)".into(),
                };
                x.push_str(&format!(" location=\"{{{}}}\">\n", esc_attr(&loc)));
                x.push_str(&format!("<svrl:text>{}</svrl:text>\n", ch.message));
                for d in &ch.diagnostics {
                    if let Some(dn) = cx.diagnostics.get(d) {
                        x.push_str(&format!("<svrl:diagnostic-reference diagnostic=\"{}\">{}</svrl:diagnostic-reference>\n", avt_lit(d), cx.message(dn, &[])));
                    }
                }
                for pr in &ch.properties {
                    if let Some(pn) = cx.properties.get(pr) {
                        x.push_str(&format!("<svrl:property-reference property=\"{}\"><svrl:text>{}</svrl:text></svrl:property-reference>\n", avt_lit(pr), cx.message(pn, &[])));
                    }
                }
                x.push_str(&format!("</svrl:{}>\n</xsl:if>\n", el));
            }
            x.push_str(&format!(
                "<xsl:apply-templates select=\"@*|node()\" mode=\"M{}\"/>\n</xsl:template>\n",
                k
            ));
        }
        x.push_str(&format!(
            "<xsl:template match=\"text()\" priority=\"-1\" mode=\"M{}\"/>\n",
            k
        ));
        x.push_str(&format!("<xsl:template match=\"@*|node()\" priority=\"-2\" mode=\"M{}\"><xsl:apply-templates select=\"@*|node()\" mode=\"M{}\"/></xsl:template>\n", k, k));
    }
    x.push_str("</xsl:stylesheet>\n");
    Ok(x)
}

pub fn compile_schematron(text: &str, opts: &SchematronOptions) -> XResult<CompiledSchematron> {
    let xslt = schematron_to_xslt(text, opts)?;
    let co = CompileOptions {
        base_uri: opts.base_uri.clone(),
        allow_file_access: true,
        ..Default::default()
    };
    let ss = compile_stylesheet(&xslt, &co)
        .map_err(|e| XError::new(e.code_str(), format!("compiling generated XSLT: {}", e.msg)))?;
    Ok(CompiledSchematron {
        xslt,
        stylesheet: ss,
    })
}

/// Validation outcome
#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: &'static str,
    pub id: Option<String>,
    pub flag: Option<String>,
    pub role: Option<String>,
    pub location: String,
    pub test: String,
    pub text: String,
}

pub struct Report {
    pub svrl: Rc<Document>,
    pub findings: Vec<Finding>,
    pub fired_rules: usize,
}

impl Report {
    pub fn errors(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| {
            f.kind == "failed-assert"
                && f.flag
                    .as_deref()
                    .map(|x| x != "warning" && x != "information")
                    .unwrap_or(true)
        })
    }
    pub fn svrl_string(&self) -> String {
        let p = crate::xml::serialize::SerParams {
            indent: true,
            ..Default::default()
        };
        crate::xml::serialize::serialize(&[crate::xdm::item::Item::Node(self.svrl.root())], &p)
            .unwrap_or_default()
    }
}

/// Run a compiled validation stylesheet (Schematron-generated or an official
/// pre-compiled XSLT artefact) against a document and parse the SVRL.
pub fn validate_with(ss: &Rc<Stylesheet>, doc: &Rc<Document>) -> XResult<Report> {
    let mut t = Transform::new(ss.clone());
    t.source = Some(crate::xdm::item::Item::Node(doc.root()));
    let r = t.run()?;
    let svrl = match r.principal.first() {
        Some(crate::xdm::item::Item::Node(n)) => n.doc.clone(),
        _ => {
            return Err(XError::new(
                "SXRT0001",
                "validation produced no SVRL document",
            ))
        }
    };
    Ok(summarize(svrl))
}

pub fn summarize(svrl: Rc<Document>) -> Report {
    let mut findings = vec![];
    let mut fired = 0;
    for n in svrl.root().descendants() {
        if n.kind() != NodeKind::Element {
            continue;
        }
        let q = n.name().unwrap();
        if q.ns_str() != SVRL {
            continue;
        }
        let kind = match &*q.local {
            "failed-assert" => "failed-assert",
            "successful-report" => "successful-report",
            "fired-rule" => {
                fired += 1;
                continue;
            }
            _ => continue,
        };
        let text = n
            .children()
            .find(|c| c.name_ref().map(|x| x.is(SVRL, "text")).unwrap_or(false))
            .map(|t| t.string_value())
            .unwrap_or_default();
        findings.push(Finding {
            kind,
            id: attr(&n, "id"),
            flag: attr(&n, "flag"),
            role: attr(&n, "role"),
            location: attr(&n, "location").unwrap_or_default(),
            test: attr(&n, "test").unwrap_or_default(),
            text: text.split_whitespace().collect::<Vec<_>>().join(" "),
        });
    }
    Report {
        svrl,
        findings,
        fired_rules: fired,
    }
}

/// ISO-skeleton style location path for a node, e.g.
/// /*:Invoice[namespace-uri()='urn:...'][1]/*:ID[namespace-uri()='...'][1]
pub fn location_path(n: &NodeRef) -> String {
    let mut parts: Vec<String> = vec![];
    let mut cur = Some(n.clone());
    while let Some(x) = cur {
        let parent = x.parent();
        match x.kind() {
            NodeKind::Document => break,
            NodeKind::Element => {
                let q = x.name().unwrap();
                let pos = match &parent {
                    Some(p) => p
                        .children()
                        .filter(|c| c.kind() == NodeKind::Element && c.name() == Some(q.clone()))
                        .position(|c| c == x)
                        .map(|i| i + 1)
                        .unwrap_or(1),
                    None => 1,
                };
                parts.push(format!(
                    "*:{}[namespace-uri()='{}'][{}]",
                    q.local,
                    q.ns_str(),
                    pos
                ));
            }
            NodeKind::Attribute => {
                let q = x.name().unwrap();
                if q.ns.is_none() {
                    parts.push(format!("@{}", q.local));
                } else {
                    parts.push(format!(
                        "@*[local-name()='{}' and namespace-uri()='{}']",
                        q.local,
                        q.ns_str()
                    ));
                }
            }
            NodeKind::Text => {
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::Text)
                            .position(|c| c == x)
                            .map(|i| i + 1)
                            .unwrap_or(1)
                    })
                    .unwrap_or(1);
                parts.push(format!("text()[{}]", pos));
            }
            NodeKind::Comment => {
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::Comment)
                            .position(|c| c == x)
                            .map(|i| i + 1)
                            .unwrap_or(1)
                    })
                    .unwrap_or(1);
                parts.push(format!("comment()[{}]", pos));
            }
            NodeKind::PI => {
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::PI)
                            .position(|c| c == x)
                            .map(|i| i + 1)
                            .unwrap_or(1)
                    })
                    .unwrap_or(1);
                parts.push(format!("processing-instruction()[{}]", pos));
            }
            NodeKind::Namespace => parts.push(format!("namespace::{}", x.local_name())),
        }
        cur = parent;
    }
    parts.reverse();
    if parts.is_empty() {
        return "/".into();
    }
    format!("/{}", parts.join("/"))
}
