//! Documents, resources, parsing, serialization and JSON functions.

use super::eval::*;
use super::func::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::item::*;
use crate::xml::parser::{parse_document, ParseOptions};
use crate::xml::serialize::*;
use crate::xml::tree::*;
use std::rc::Rc;

pub const FN_NS: &str = "http://www.w3.org/2005/xpath-functions";
pub const OUTPUT_NS: &str = "http://www.w3.org/2010/xslt-xquery-serialization";

pub fn resolve_against_base(c: &Ctx, uri: &str) -> XResult<String> {
    if uri.contains('#') && !uri.starts_with('#') {
        // fragment identifiers are not allowed for doc()
    }
    if crate::uri::is_absolute(uri) {
        return Ok(uri.to_string());
    }
    match &c.static_base_uri() {
        Some(b) => crate::uri::resolve(uri, b)
            .ok_or_else(|| XError::new("FODC0005", format!("Cannot resolve '{}'", uri))),
        None => Ok(uri.to_string()),
    }
}

pub fn load_doc(c: &Ctx, uri: &str) -> XResult<Rc<Document>> {
    let abs = resolve_against_base(c, uri)?;
    if let Some(d) = c.env.docs.borrow().get(&abs) {
        return Ok(d.clone());
    }
    if let Some(r) = c.env.resolver.resolve_doc(&abs) {
        let d = r?;
        c.env.docs.borrow_mut().insert(abs.clone(), d.clone());
        return Ok(d);
    }
    if !c.env.allow_file_access {
        return Err(XError::new(
            "FODC0002",
            format!("Cannot retrieve document '{}'", uri),
        ));
    }
    let path = crate::uri::to_file_path(&abs)
        .ok_or_else(|| XError::new("FODC0002", format!("Cannot retrieve document '{}'", abs)))?;
    let bytes = std::fs::read(&path)
        .map_err(|e| XError::new("FODC0002", format!("Cannot read '{}': {}", abs, e)))?;
    let text = crate::xml::parser::decode_bytes(&bytes).map_err(|e| XError::new("FODC0002", e))?;
    let opts = ParseOptions {
        base_uri: Some(abs.clone()),
        load_external: true,
        namespaces: true,
        ..Default::default()
    };
    let d = parse_document(&text, &opts)
        .map_err(|e| XError::new("FODC0002", format!("{}: {}", abs, e)))?;
    c.env.docs.borrow_mut().insert(abs, d.clone());
    Ok(d)
}

pub fn load_text(c: &Ctx, uri: &str, encoding: Option<&str>) -> XResult<String> {
    if uri.contains('#') {
        return Err(XError::new(
            "FOUT1170",
            "Fragment identifier in unparsed-text URI",
        ));
    }
    let abs = resolve_against_base(c, uri).map_err(|_| XError::new("FOUT1170", "Invalid URI"))?;
    if let Some(r) = c.env.resolver.resolve_text(&abs) {
        return r;
    }
    if !c.env.allow_file_access {
        return Err(XError::new(
            "FOUT1170",
            format!("Cannot retrieve '{}'", uri),
        ));
    }
    let path = crate::uri::to_file_path(&abs)
        .ok_or_else(|| XError::new("FOUT1170", format!("Cannot retrieve '{}'", abs)))?;
    let bytes = std::fs::read(&path)
        .map_err(|e| XError::new("FOUT1170", format!("Cannot read '{}': {}", abs, e)))?;
    decode_text(&bytes, encoding)
}

pub fn decode_text(bytes: &[u8], encoding: Option<&str>) -> XResult<String> {
    let enc = encoding.map(|e| e.to_lowercase());
    let s = if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
    {
        crate::xml::parser::decode_bytes(bytes).map_err(|e| XError::new("FOUT1190", e))?
    } else {
        match enc.as_deref() {
            Some("iso-8859-1") | Some("latin1") => bytes.iter().map(|&b| b as char).collect(),
            Some("utf-16") | Some("utf-16le") => {
                let u: Vec<u16> = bytes
                    .chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                    .collect();
                String::from_utf16(&u).map_err(|e| XError::new("FOUT1190", e.to_string()))?
            }
            Some("utf-8") | Some("utf8") | None => String::from_utf8(bytes.to_vec())
                .map_err(|_| XError::new("FOUT1190", "Invalid UTF-8 in unparsed text"))?,
            Some(other) => {
                return Err(XError::new(
                    "FOUT1190",
                    format!("Unsupported encoding '{}'", other),
                ))
            }
        }
    };
    for ch in s.chars() {
        if !crate::xml::parser::is_xml_char(ch, false) {
            return Err(XError::new(
                "FOUT1190",
                format!(
                    "Unparsed text contains non-XML character U+{:04X}",
                    ch as u32
                ),
            ));
        }
    }
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

pub fn register(r: &mut Reg) {
    r.f(
        "fn:doc($uri as xs:string?) as document-node()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => Ok(vec![Item::Node(load_doc(c, &u)?.root())]),
            None => none(),
        },
    );
    r.f(
        "fn:doc-available($uri as xs:string?) as xs:boolean",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => b(load_doc(c, &u).is_ok()),
            None => b(false),
        },
    );
    r.f("fn:collection() as item()*", |c, _| collection(c, None));
    r.f("fn:collection($uri as xs:string?) as item()*", |c, a| {
        let u = arg_opt_str(a, 0);
        collection(c, u.as_deref())
    });
    r.f("fn:uri-collection() as xs:anyURI*", |c, _| {
        uri_collection(c, None)
    });
    r.f(
        "fn:uri-collection($uri as xs:string?) as xs:anyURI*",
        |c, a| {
            let u = arg_opt_str(a, 0);
            uri_collection(c, u.as_deref())
        },
    );
    r.f(
        "fn:unparsed-text($uri as xs:string?) as xs:string?",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => s(load_text(c, &u, None)?),
            None => none(),
        },
    );
    r.f(
        "fn:unparsed-text($uri as xs:string?, $enc as xs:string) as xs:string?",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => s(load_text(c, &u, Some(&arg_str(a, 1)))?),
            None => none(),
        },
    );
    r.f(
        "fn:unparsed-text-lines($uri as xs:string?) as xs:string*",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => Ok(lines(&load_text(c, &u, None)?)),
            None => none(),
        },
    );
    r.f(
        "fn:unparsed-text-lines($uri as xs:string?, $enc as xs:string) as xs:string*",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => Ok(lines(&load_text(c, &u, Some(&arg_str(a, 1)))?)),
            None => none(),
        },
    );
    r.f(
        "fn:unparsed-text-available($uri as xs:string?) as xs:boolean",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => b(load_text(c, &u, None).is_ok()),
            None => b(false),
        },
    );
    r.f(
        "fn:unparsed-text-available($uri as xs:string?, $enc as xs:string) as xs:boolean",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => b(load_text(c, &u, Some(&arg_str(a, 1))).is_ok()),
            None => b(false),
        },
    );
    r.f(
        "fn:environment-variable($name as xs:string) as xs:string?",
        |c, a| {
            let n = arg_str(a, 0);
            Ok(c.env
                .env_vars
                .iter()
                .find(|(k, _)| **k == *n)
                .map(|(_, v)| Item::str(v))
                .into_iter()
                .collect())
        },
    );
    r.f(
        "fn:available-environment-variables() as xs:string*",
        |c, _| Ok(c.env.env_vars.iter().map(|(k, _)| Item::str(k)).collect()),
    );
    r.f(
        "fn:parse-xml($s as xs:string?) as document-node(element(*))?",
        |c, a| {
            let t = match arg_opt_str(a, 0) {
                Some(t) => t,
                None => return none(),
            };
            let opts = ParseOptions {
                base_uri: c.static_base_uri(),
                namespaces: true,
                ..Default::default()
            };
            let d = parse_document(&t, &opts)
                .map_err(|e| XError::new("FODC0006", format!("parse-xml: {}", e)))?;
            *d.uri.borrow_mut() = None;
            Ok(vec![Item::Node(d.root())])
        },
    );
    r.f(
        "fn:parse-xml-fragment($s as xs:string?) as document-node()?",
        |c, a| {
            let t = match arg_opt_str(a, 0) {
                Some(t) => t,
                None => return none(),
            };
            let opts = ParseOptions {
                base_uri: c.static_base_uri(),
                namespaces: true,
                fragment: true,
                ..Default::default()
            };
            let d = parse_document(&t, &opts)
                .map_err(|e| XError::new("FODC0006", format!("parse-xml-fragment: {}", e)))?;
            *d.uri.borrow_mut() = None;
            Ok(vec![Item::Node(d.root())])
        },
    );
    r.f("fn:serialize($a as item()*) as xs:string", |_, a| {
        let p = SerParams {
            omit_xml_declaration: true,
            ..Default::default()
        };
        s(serialize(&a[0], &p)?)
    });
    r.f(
        "fn:serialize($a as item()*, $params as item()?) as xs:string",
        |c, a| {
            let p = ser_params(c, a[1].first())?;
            s(serialize(&a[0], &p)?)
        },
    );
    r.f(
        "fn:parse-json($s as xs:string?) as item()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(t) => parse_json(c, &t, None),
            None => none(),
        },
    );
    r.f(
        "fn:parse-json($s as xs:string?, $o as map(*)) as item()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(t) => parse_json(c, &t, Some(&a[1][0])),
            None => none(),
        },
    );
    r.f(
        "fn:json-doc($u as xs:string?) as item()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => {
                let t = load_text(c, &u, None)?;
                parse_json(c, &t, None)
            }
            None => none(),
        },
    );
    r.f(
        "fn:json-doc($u as xs:string?, $o as map(*)) as item()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(u) => {
                let t = load_text(c, &u, None)?;
                parse_json(c, &t, Some(&a[1][0]))
            }
            None => none(),
        },
    );
    r.f(
        "fn:json-to-xml($s as xs:string?) as document-node()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(t) => json_to_xml(c, &t, None),
            None => none(),
        },
    );
    r.f(
        "fn:json-to-xml($s as xs:string?, $o as map(*)) as document-node()?",
        |c, a| match arg_opt_str(a, 0) {
            Some(t) => json_to_xml(c, &t, Some(&a[1][0])),
            None => none(),
        },
    );
    r.f(
        "fn:xml-to-json($n as node()?) as xs:string?",
        |_, a| match a[0].first() {
            Some(Item::Node(n)) => s(xml_to_json(n, false)?),
            _ => none(),
        },
    );
    r.f(
        "fn:xml-to-json($n as node()?, $o as map(*)) as xs:string?",
        |_, a| {
            let indent = match &a[1][0] {
                Item::Map(m) => matches!(
                    m.get(&Atomic::str("indent"))
                        .and_then(|v| v.first().cloned()),
                    Some(Item::Atomic(Atomic::Boolean(true)))
                ),
                _ => false,
            };
            match a[0].first() {
                Some(Item::Node(n)) => s(xml_to_json(n, indent)?),
                _ => none(),
            }
        },
    );
    r.f(
        "fn:random-number-generator() as map(xs:string, item())",
        |c, _| rng(c, 42),
    );
    r.f(
        "fn:random-number-generator($seed as xs:anyAtomicType?) as map(xs:string, item())",
        |c, a| {
            let seed = arg_atomic(a, 0).map(|x| {
                let s = x.to_str();
                let mut h: u64 = 1469598103934665603;
                for b in s.bytes() {
                    h = (h ^ b as u64).wrapping_mul(1099511628211);
                }
                h
            });
            rng(c, seed.unwrap_or(42))
        },
    );
    r.f(
        "fn:load-xquery-module($m as xs:string) as map(*)",
        |_, _| Err(XError::new("FOQM0006", "XQuery modules are not supported")),
    );
    r.f(
        "fn:load-xquery-module($m as xs:string, $o as map(*)) as map(*)",
        |_, _| Err(XError::new("FOQM0006", "XQuery modules are not supported")),
    );
    r.f("fn:transform($o as map(*)) as map(*)", |c, a| {
        crate::xslt::exec::fn_transform(c, &a[0][0])
    });
}

fn lines(t: &str) -> Seq {
    let t = t.strip_suffix('\n').unwrap_or(t);
    if t.is_empty() {
        return vec![];
    }
    t.split('\n').map(Item::str).collect()
}

fn collection(c: &Ctx, uri: Option<&str>) -> XResult<Seq> {
    let abs = match uri {
        Some(u) => Some(
            resolve_against_base(c, u)
                .map_err(|_| XError::new("FODC0004", "Invalid collection URI"))?,
        ),
        None => None,
    };
    if let Some(r) = c.env.resolver.resolve_collection(abs.as_deref()) {
        return r;
    }
    // directory collection
    if let Some(a) = &abs {
        if let Some(p) = crate::uri::to_file_path(a) {
            if p.is_dir() {
                let mut out = vec![];
                let mut entries: Vec<_> = std::fs::read_dir(&p)
                    .map_err(|e| XError::new("FODC0002", e.to_string()))?
                    .filter_map(|e| e.ok())
                    .collect();
                entries.sort_by_key(|e| e.path());
                for e in entries {
                    let path = e.path();
                    if path.extension().map(|x| x == "xml").unwrap_or(false) {
                        let u = crate::uri::path_to_uri(&path);
                        out.push(Item::Node(load_doc(c, &u)?.root()));
                    }
                }
                return Ok(out);
            }
        }
    }
    Err(XError::new(
        "FODC0002",
        format!("Collection '{}' not available", abs.unwrap_or_default()),
    ))
}

fn uri_collection(c: &Ctx, uri: Option<&str>) -> XResult<Seq> {
    let docs = collection(c, uri)?;
    Ok(docs
        .iter()
        .filter_map(|d| d.as_node().and_then(|n| n.document_uri()))
        .map(|u| Item::Atomic(Atomic::AnyURI(u)))
        .collect())
}

fn rng(_c: &Ctx, seed: u64) -> XResult<Seq> {
    // deterministic xorshift-based generator
    fn make(seed: u64) -> Item {
        let mut x = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        x ^= x >> 33;
        let num = (x >> 11) as f64 / (1u64 << 53) as f64;
        let mut m = XMap::new();
        m.insert(Atomic::str("number"), vec![Item::double(num)]);
        let next_seed = x;
        let next = Rc::new(super::func::Function {
            kind: super::func::FnKind::Partial(
                Item::Function(Rc::new(super::func::Function::builtin(
                    super::func::lookup_builtin(
                        &QName::new(None, Some(FN_NS), "random-number-generator"),
                        1,
                    )
                    .unwrap(),
                    1,
                    None,
                ))),
                vec![Some(vec![Item::int(next_seed as i128)])],
            ),
            name: None,
            arity: 0,
            sig: Rc::new(crate::xdm::types::FuncType {
                params: vec![],
                ret: crate::xdm::types::SeqType::any(),
            }),
        });
        m.insert(Atomic::str("next"), vec![Item::Function(next)]);
        let perm = super::func::lookup_builtin(
            &QName::new(None, Some("http://xmloom.dev/internal"), "permute"),
            1,
        )
        .unwrap();
        m.insert(
            Atomic::str("permute"),
            vec![Item::Function(Rc::new(super::func::Function::builtin(
                perm, 1, None,
            )))],
        );
        Item::Map(Rc::new(m))
    }
    Ok(vec![make(seed)])
}

fn compat_num(v: &[Item]) -> f64 {
    match v.first() {
        None => f64::NAN,
        Some(Item::Atomic(Atomic::Boolean(b))) => *b as i32 as f64,
        Some(Item::Atomic(a)) if a.is_numeric() => a.to_f64(),
        Some(i) => match string_value(i) {
            Ok(s) => parse_double(s.trim())
                .filter(|_| !s.trim().is_empty() && !s.contains(['e', 'E']) && !s.contains("INF"))
                .unwrap_or(f64::NAN),
            Err(_) => f64::NAN,
        },
    }
}

fn compat_compare(op: &str, a: &[Item], b: &[Item]) -> XResult<bool> {
    let ord = |x: f64, y: f64| -> bool {
        match op {
            "=" => x == y,
            "!=" => x != y,
            "<" => x < y,
            "<=" => x <= y,
            ">" => x > y,
            _ => x >= y,
        }
    };
    let is_bool = |v: &[Item]| v.len() == 1 && matches!(v[0], Item::Atomic(Atomic::Boolean(_)));
    let is_num = |v: &[Item]| v.len() == 1 && matches!(&v[0], Item::Atomic(x) if x.is_numeric());
    if is_bool(a) || is_bool(b) {
        let x = ebv_seq(a)? as i32 as f64;
        let y = ebv_seq(b)? as i32 as f64;
        return Ok(ord(x, y));
    }
    let relational = !matches!(op, "=" | "!=");
    let numeric = relational || is_num(a) || is_num(b);
    for x in a {
        for y in b {
            if numeric {
                if ord(
                    compat_num(std::slice::from_ref(x)),
                    compat_num(std::slice::from_ref(y)),
                ) {
                    return Ok(true);
                }
            } else {
                let (sx, sy) = (string_value(x)?, string_value(y)?);
                if (op == "=") == (sx == sy) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub fn register_internal(r: &mut Reg) {
    r.f(
        "Q{http://xmloom.dev/internal}unavailable-function($msg as xs:string) as item()*",
        |_, a| Err(XError::new("XTDE1425", arg_str(a, 0).to_string())),
    )
    .raw = true;
    r.f(
        "Q{http://xmloom.dev/internal}compat-number($a as item()*) as xs:double",
        |_, a| Ok(vec![Item::double(compat_num(&a[0]))]),
    )
    .raw = true;
    r.f(
        "Q{http://xmloom.dev/internal}compat-string($a as item()*) as xs:string",
        |_, a| {
            s(match a[0].first() {
                Some(i) => string_value(i)?.to_string(),
                None => String::new(),
            })
        },
    )
    .raw = true;
    r.f(
        "Q{http://xmloom.dev/internal}compat-first($a as item()*) as item()?",
        |_, a| Ok(a[0].first().cloned().into_iter().collect()),
    )
    .raw = true;
    r.f("Q{http://xmloom.dev/internal}compat-compare($op as xs:string, $a as item()*, $b as item()*) as xs:boolean", |_, a| b(compat_compare(&arg_str(a, 0), &a[1], &a[2])?)).raw = true;
    r.f(
        "Q{http://xmloom.dev/fn}location($n as node()?) as xs:string",
        |_, a| match a[0].first() {
            Some(Item::Node(n)) => s(crate::schematron::location_path(n)),
            _ => s(String::new()),
        },
    );
    r.f(
        "Q{http://xmloom.dev/internal}permute($s as item()*) as item()*",
        |_, a| {
            let mut v = a[0].clone();
            let n = v.len();
            let mut x: u64 = 0x9E3779B97F4A7C15 ^ n as u64;
            for i in (1..n).rev() {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let j = (x % (i as u64 + 1)) as usize;
                v.swap(i, j);
            }
            Ok(v)
        },
    );
}

pub fn ser_params(c: &mut Ctx, p: Option<&Item>) -> XResult<SerParams> {
    let mut sp = SerParams {
        omit_xml_declaration: true,
        ..Default::default()
    };
    let p = match p {
        None => return Ok(sp),
        Some(p) => p,
    };
    match p {
        Item::Map(m) => {
            for (k, v) in &m.entries {
                let key = k.to_str();
                let one_str = || -> XResult<Option<String>> {
                    match v.as_slice() {
                        [] => Ok(None),
                        [Item::Atomic(a)] => Ok(Some(a.to_str().to_string())),
                        _ => Err(XError::new(
                            "XPTY0004",
                            format!("Invalid value for serialization parameter '{}'", key),
                        )),
                    }
                };
                let one_bool = || -> XResult<Option<bool>> {
                    match v.as_slice() {
                        [] => Ok(None),
                        [Item::Atomic(Atomic::Boolean(b))] => Ok(Some(*b)),
                        _ => Err(XError::new(
                            "XPTY0004",
                            format!("Serialization parameter '{}' must be a boolean", key),
                        )),
                    }
                };
                match &*key {
                    "method" => {
                        if let Some(s) = one_str()? {
                            sp.method = method_from_str(&s).ok_or_else(|| {
                                XError::new("SEPM0017", format!("Unknown method '{}'", s))
                            })?;
                        }
                    }
                    "indent" => sp.indent = one_bool()?.unwrap_or(false),
                    "omit-xml-declaration" => sp.omit_xml_declaration = one_bool()?.unwrap_or(true),
                    "item-separator" => sp.item_separator = one_str()?,
                    "doctype-public" => sp.doctype_public = one_str()?,
                    "doctype-system" => sp.doctype_system = one_str()?,
                    "encoding" => sp.encoding = one_str()?.unwrap_or_else(|| "UTF-8".into()),
                    "html-version" => {
                        if let Some(s) = one_str()? {
                            sp.html_version = s.parse().unwrap_or(5.0);
                        }
                    }
                    "include-content-type" => sp.include_content_type = one_bool()?.unwrap_or(true),
                    "escape-uri-attributes" => {
                        sp.escape_uri_attributes = one_bool()?.unwrap_or(true)
                    }
                    "undeclare-prefixes" => sp.undeclare_prefixes = one_bool()?.unwrap_or(false),
                    "allow-duplicate-names" => {
                        sp.allow_duplicate_names = one_bool()?.unwrap_or(false)
                    }
                    "byte-order-mark" => sp.byte_order_mark = one_bool()?.unwrap_or(false),
                    "media-type" => sp.media_type = one_str()?,
                    "normalization-form" => sp.normalization_form = one_str()?,
                    "version" => sp.version = one_str()?.unwrap_or_else(|| "1.0".into()),
                    "standalone" => {
                        sp.standalone = match v.as_slice() {
                            [] => None,
                            [Item::Atomic(Atomic::Boolean(b))] => {
                                Some(if *b { "yes".into() } else { "no".into() })
                            }
                            _ => {
                                return Err(XError::new(
                                    "XPTY0004",
                                    "standalone must be a boolean or empty",
                                ))
                            }
                        }
                    }
                    "json-node-output-method" => {
                        if let Some(s) = one_str()? {
                            sp.json_node_output_method = method_from_str(&s).unwrap_or(Method::Xml);
                        }
                    }
                    "cdata-section-elements" | "suppress-indentation" => {
                        let mut qs = vec![];
                        for i in v {
                            match i {
                                Item::Atomic(Atomic::QName(q)) => qs.push(q.clone()),
                                _ => {
                                    return Err(XError::new(
                                        "XPTY0004",
                                        format!("{} must be a sequence of QNames", key),
                                    ))
                                }
                            }
                        }
                        if &*key == "cdata-section-elements" {
                            sp.cdata_section_elements = qs;
                        } else {
                            sp.suppress_indentation = qs;
                        }
                    }
                    "use-character-maps" => {
                        if let [Item::Map(cm)] = v.as_slice() {
                            for (ck, cv) in &cm.entries {
                                let ks = ck.to_str();
                                let mut chars = ks.chars();
                                let ch = chars.next().ok_or_else(|| {
                                    XError::new(
                                        "SEPM0016",
                                        "character map key must be a single character",
                                    )
                                })?;
                                if chars.next().is_some() {
                                    return Err(XError::new(
                                        "SEPM0016",
                                        "character map key must be a single character",
                                    ));
                                }
                                let rv = match cv.as_slice() {
                                    [Item::Atomic(a)] => a.to_str().to_string(),
                                    _ => {
                                        return Err(XError::new(
                                            "XPTY0004",
                                            "character map value must be a string",
                                        ))
                                    }
                                };
                                sp.character_map.insert(ch, rv);
                            }
                        } else {
                            return Err(XError::new(
                                "XPTY0004",
                                "use-character-maps must be a map",
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        Item::Node(n) => {
            let x = ser_params_from_node(n)?;
            sp = x;
        }
        _ => return Err(XError::new("XPTY0004", "Invalid serialization parameters")),
    }
    let _ = c;
    Ok(sp)
}

/// Parse an output:serialization-parameters element (or document) into SerParams.
pub fn ser_params_from_node(n: &NodeRef) -> XResult<SerParams> {
    let mut sp = SerParams {
        omit_xml_declaration: true,
        ..Default::default()
    };
    {
        {
            let root = if n.kind() == NodeKind::Document {
                n.children().find(|c| c.kind() == NodeKind::Element)
            } else {
                Some(n.clone())
            };
            let root =
                root.ok_or_else(|| XError::new("XPTY0004", "Invalid serialization parameters"))?;
            if !root
                .name()
                .map(|q| q.is(OUTPUT_NS, "serialization-parameters"))
                .unwrap_or(false)
            {
                return Err(XError::new(
                    "XPTY0004",
                    "Serialization parameters element must be output:serialization-parameters",
                ));
            }
            let mut seen = std::collections::HashSet::new();
            for ch in root.children() {
                if ch.kind() != NodeKind::Element {
                    continue;
                }
                let q = ch.name().unwrap();
                if q.ns_str() != OUTPUT_NS {
                    continue;
                }
                if !seen.insert(q.local.to_string()) {
                    return Err(XError::new(
                        "SEPM0019",
                        format!("Duplicate serialization parameter '{}'", q.local),
                    ));
                }
                let val = ch.attr_value("value").map(|v| v.trim().to_string());
                let yes = |v: &Option<String>| -> XResult<bool> {
                    match v.as_deref() {
                        Some("yes") | Some("true") | Some("1") => Ok(true),
                        Some("no") | Some("false") | Some("0") => Ok(false),
                        _ => Err(XError::new(
                            "SEPM0017",
                            format!("Invalid value for {}", q.local),
                        )),
                    }
                };
                match &*q.local {
                    "method" => {
                        let v = val.clone().unwrap_or_default();
                        sp.method = method_from_str(&v).ok_or_else(|| {
                            XError::new("SEPM0017", format!("Unknown method '{}'", v))
                        })?;
                    }
                    "indent" => sp.indent = yes(&val)?,
                    "omit-xml-declaration" => sp.omit_xml_declaration = yes(&val)?,
                    "item-separator" => {
                        sp.item_separator = ch.attr_value("value").map(|v| v.to_string())
                    }
                    "doctype-public" => sp.doctype_public = val.clone(),
                    "doctype-system" => sp.doctype_system = val.clone(),
                    "encoding" => sp.encoding = val.clone().unwrap_or_default(),
                    "html-version" => {
                        sp.html_version = val.as_deref().and_then(|v| v.parse().ok()).unwrap_or(5.0)
                    }
                    "standalone" => {
                        sp.standalone = match val.as_deref() {
                            Some("omit") => None,
                            Some(x) => {
                                yes(&val)?;
                                Some(if matches!(x, "yes" | "true" | "1") {
                                    "yes".into()
                                } else {
                                    "no".into()
                                })
                            }
                            None => None,
                        }
                    }
                    "include-content-type" => sp.include_content_type = yes(&val)?,
                    "undeclare-prefixes" => sp.undeclare_prefixes = yes(&val)?,
                    "media-type" => sp.media_type = val.clone(),
                    "normalization-form" => sp.normalization_form = val.clone(),
                    "version" => sp.version = val.clone().unwrap_or_default(),
                    "allow-duplicate-names" => sp.allow_duplicate_names = yes(&val)?,
                    "json-node-output-method" => {
                        sp.json_node_output_method = val
                            .as_deref()
                            .and_then(method_from_str)
                            .unwrap_or(Method::Xml)
                    }
                    "cdata-section-elements" | "suppress-indentation" => {
                        let mut qs = vec![];
                        for tok in val.clone().unwrap_or_default().split_whitespace() {
                            let qn = if let Some(rest) = tok.strip_prefix("Q{") {
                                let e = rest.find('}').unwrap_or(0);
                                QName::new(None, Some(&rest[..e]), &rest[e + 1..])
                            } else {
                                match tok.find(':') {
                                    Some(i) => {
                                        let u = ch.lookup_prefix(&tok[..i]).ok_or_else(|| {
                                            XError::new("SEPM0017", "Undeclared prefix")
                                        })?;
                                        QName::new(Some(&tok[..i]), Some(&u), &tok[i + 1..])
                                    }
                                    None => QName::new(None, ch.lookup_prefix("").as_deref(), tok),
                                }
                            };
                            qs.push(qn);
                        }
                        if &*q.local == "cdata-section-elements" {
                            sp.cdata_section_elements = qs;
                        } else {
                            sp.suppress_indentation = qs;
                        }
                    }
                    "use-character-maps" => {
                        for m in ch.children() {
                            if m.kind() == NodeKind::Element {
                                let k = m.attr_value("character").unwrap_or_default();
                                let v = m.attr_value("map-string").unwrap_or_default();
                                if k.chars().count() != 1 {
                                    return Err(XError::new(
                                        "SEPM0017",
                                        "character must be a single character",
                                    ));
                                }
                                let ch0 = k.chars().next().unwrap();
                                if sp.character_map.contains_key(&ch0) {
                                    return Err(XError::new(
                                        "SEPM0018",
                                        "Duplicate character in character map",
                                    ));
                                }
                                sp.character_map.insert(ch0, v.to_string());
                            }
                        }
                    }
                    "escape-uri-attributes" => sp.escape_uri_attributes = yes(&val)?,
                    "byte-order-mark" => sp.byte_order_mark = yes(&val)?,
                    _ => {
                        return Err(XError::new(
                            "SEPM0017",
                            format!("Unknown serialization parameter '{}'", q.local),
                        ))
                    }
                }
            }
        }
    }
    Ok(sp)
}

// ---------------- JSON parsing ----------------

struct JsonOpts {
    liberal: bool,
    duplicates: String,
    escape: bool,
    fallback: Option<Item>,
    validate: bool,
}

fn json_opts(o: Option<&Item>, for_xml: bool) -> XResult<JsonOpts> {
    let mut jo = JsonOpts {
        liberal: false,
        duplicates: if for_xml {
            "retain".into()
        } else {
            "use-first".into()
        },
        escape: false,
        fallback: None,
        validate: false,
    };
    if let Some(Item::Map(m)) = o {
        for (k, v) in &m.entries {
            let key = k.to_str();
            let bool_v = || -> XResult<bool> {
                match v.as_slice() {
                    [Item::Atomic(Atomic::Boolean(b))] => Ok(*b),
                    _ => Err(XError::new(
                        "XPTY0004",
                        format!("Option '{}' must be a boolean", key),
                    )),
                }
            };
            match &*key {
                "liberal" => jo.liberal = bool_v()?,
                "escape" => jo.escape = bool_v()?,
                "validate" => jo.validate = bool_v()?,
                "duplicates" => {
                    let s = match v.as_slice() {
                        [Item::Atomic(a)] if a.type_of().is_string_like() => a.to_str().to_string(),
                        _ => return Err(XError::new("XPTY0004", "duplicates must be a string")),
                    };
                    let ok = if for_xml {
                        matches!(s.as_str(), "reject" | "use-first" | "retain")
                    } else {
                        matches!(s.as_str(), "reject" | "use-first" | "use-last")
                    };
                    if !ok {
                        return Err(XError::new(
                            "FOJS0005",
                            format!("Invalid duplicates option '{}'", s),
                        ));
                    }
                    jo.duplicates = s;
                }
                "fallback" => match v.as_slice() {
                    [f] if f.is_function() => {
                        if function_arity(f) != 1 {
                            return Err(XError::new(
                                "XPTY0004",
                                "fallback must be a function of arity 1",
                            ));
                        }
                        jo.fallback = Some(f.clone())
                    }
                    _ => return Err(XError::new("XPTY0004", "fallback must be a function")),
                },
                _ => {}
            }
        }
    }
    if jo.escape && jo.fallback.is_some() {
        return Err(XError::new(
            "FOJS0005",
            "escape and fallback options are mutually exclusive",
        ));
    }
    Ok(jo)
}

enum JVal {
    Obj(Vec<(String, JVal, bool)>),
    Arr(Vec<JVal>),
    Str(String, bool),
    Num(String),
    Bool(bool),
    Null,
}

struct JP<'a> {
    c: Vec<char>,
    i: usize,
    o: &'a JsonOpts,
    ctx: &'a mut Ctx,
}

fn jerr<T>(m: &str) -> XResult<T> {
    Err(XError::new("FOJS0001", format!("Invalid JSON: {}", m)))
}

impl<'a> JP<'a> {
    fn ws(&mut self) {
        while self.i < self.c.len() && matches!(self.c[self.i], ' ' | '\t' | '\n' | '\r') {
            self.i += 1;
        }
    }
    fn value(&mut self) -> XResult<JVal> {
        self.ws();
        let c = match self.c.get(self.i) {
            Some(c) => *c,
            None => return jerr("unexpected end"),
        };
        match c {
            '{' => {
                self.i += 1;
                let mut entries: Vec<(String, JVal, bool)> = vec![];
                self.ws();
                if self.c.get(self.i) == Some(&'}') {
                    self.i += 1;
                    return Ok(JVal::Obj(entries));
                }
                loop {
                    self.ws();
                    if self.c.get(self.i) != Some(&'"') {
                        if self.o.liberal {
                            // unquoted key
                        }
                        return jerr("expected string key");
                    }
                    let (k, kesc) = self.string()?;
                    self.ws();
                    if self.c.get(self.i) != Some(&':') {
                        return jerr("expected ':'");
                    }
                    self.i += 1;
                    let v = self.value()?;
                    entries.push((k, v, kesc));
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => {
                            self.i += 1;
                        }
                        Some('}') => {
                            self.i += 1;
                            return Ok(JVal::Obj(entries));
                        }
                        _ => return jerr("expected ',' or '}'"),
                    }
                }
            }
            '[' => {
                self.i += 1;
                let mut v = vec![];
                self.ws();
                if self.c.get(self.i) == Some(&']') {
                    self.i += 1;
                    return Ok(JVal::Arr(v));
                }
                loop {
                    v.push(self.value()?);
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => {
                            self.i += 1;
                        }
                        Some(']') => {
                            self.i += 1;
                            return Ok(JVal::Arr(v));
                        }
                        _ => return jerr("expected ',' or ']'"),
                    }
                }
            }
            '"' => {
                let (s, e) = self.string()?;
                Ok(JVal::Str(s, e))
            }
            't' if self.lit("true") => Ok(JVal::Bool(true)),
            'f' if self.lit("false") => Ok(JVal::Bool(false)),
            'n' if self.lit("null") => Ok(JVal::Null),
            '-' | '0'..='9' => {
                let st = self.i;
                if self.c[self.i] == '-' {
                    self.i += 1;
                }
                let ds = self.i;
                while self.i < self.c.len() && self.c[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let int_part: String = self.c[ds..self.i].iter().collect();
                if int_part.is_empty()
                    || (int_part.len() > 1 && int_part.starts_with('0') && !self.o.liberal)
                {
                    return jerr("invalid number");
                }
                if self.c.get(self.i) == Some(&'.') {
                    self.i += 1;
                    let fs = self.i;
                    while self.i < self.c.len() && self.c[self.i].is_ascii_digit() {
                        self.i += 1;
                    }
                    if self.i == fs {
                        return jerr("invalid number");
                    }
                }
                if matches!(self.c.get(self.i), Some('e') | Some('E')) {
                    self.i += 1;
                    if matches!(self.c.get(self.i), Some('+') | Some('-')) {
                        self.i += 1;
                    }
                    let es = self.i;
                    while self.i < self.c.len() && self.c[self.i].is_ascii_digit() {
                        self.i += 1;
                    }
                    if self.i == es {
                        return jerr("invalid number");
                    }
                }
                Ok(JVal::Num(self.c[st..self.i].iter().collect()))
            }
            _ => jerr(&format!("unexpected character '{}'", c)),
        }
    }
    fn lit(&mut self, w: &str) -> bool {
        let wc: Vec<char> = w.chars().collect();
        if self.c.len() >= self.i + wc.len() && self.c[self.i..self.i + wc.len()] == wc[..] {
            self.i += wc.len();
            true
        } else {
            false
        }
    }
    /// returns (string, contains-escapes-needed-for-escaped-attr)
    fn string(&mut self) -> XResult<(String, bool)> {
        self.i += 1;
        let mut out = String::new();
        let mut had_esc = false;
        loop {
            let c = match self.c.get(self.i) {
                Some(c) => *c,
                None => return jerr("unterminated string"),
            };
            self.i += 1;
            match c {
                '"' => return Ok((out, had_esc)),
                '\\' => {
                    let e = match self.c.get(self.i) {
                        Some(e) => *e,
                        None => return jerr("bad escape"),
                    };
                    self.i += 1;
                    let ch: Option<char> = match e {
                        '"' => Some('"'),
                        '\\' => Some('\\'),
                        '/' => Some('/'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'n' => Some('\n'),
                        'r' => Some('\r'),
                        't' => Some('\t'),
                        'u' => {
                            let h: String = self
                                .c
                                .get(self.i..self.i + 4)
                                .map(|x| x.iter().collect())
                                .unwrap_or_default();
                            if h.len() != 4 || !h.chars().all(|x| x.is_ascii_hexdigit()) {
                                return jerr("bad \\u escape");
                            }
                            self.i += 4;
                            let mut cp = u32::from_str_radix(&h, 16).unwrap();
                            if (0xD800..0xDC00).contains(&cp)
                                && self.c.get(self.i) == Some(&'\\')
                                && self.c.get(self.i + 1) == Some(&'u')
                            {
                                let h2: String = self
                                    .c
                                    .get(self.i + 2..self.i + 6)
                                    .map(|x| x.iter().collect())
                                    .unwrap_or_default();
                                if let Ok(lo) = u32::from_str_radix(&h2, 16) {
                                    if (0xDC00..0xE000).contains(&lo) {
                                        self.i += 6;
                                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    }
                                }
                            }
                            match char::from_u32(cp)
                                .filter(|ch| crate::xml::parser::is_xml_char(*ch, false))
                            {
                                Some(ch) => {
                                    if self.o.escape {
                                        // keep escaped form for non-XML or special chars
                                        if (cp < 0x20 && cp != 0x9 && cp != 0xA && cp != 0xD)
                                            || ch == '\\'
                                        {
                                            had_esc = true;
                                            out.push_str(&format!("\\u{}", h.to_uppercase()));
                                            None
                                        } else {
                                            Some(ch)
                                        }
                                    } else {
                                        Some(ch)
                                    }
                                }
                                None => {
                                    if self.o.escape {
                                        had_esc = true;
                                        out.push_str(&format!("\\u{}", h.to_uppercase()));
                                        None
                                    } else {
                                        let rep = match &self.o.fallback {
                                            Some(f) => {
                                                let f = f.clone();
                                                let r = self.ctx.call_item(
                                                    &f,
                                                    vec![vec![Item::string(format!(
                                                        "\\u{}",
                                                        h.to_uppercase()
                                                    ))]],
                                                )?;
                                                r.first()
                                                    .map(|x| string_value(x).map(|s| s.to_string()))
                                                    .transpose()?
                                                    .unwrap_or_default()
                                            }
                                            None => "\u{FFFD}".to_string(),
                                        };
                                        out.push_str(&rep);
                                        None
                                    }
                                }
                            }
                        }
                        _ => return jerr("invalid escape"),
                    };
                    if let Some(ch) = ch {
                        if self.o.escape
                            && matches!(
                                ch,
                                '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' | '"' | '/'
                            )
                        {
                            had_esc = true;
                            match ch {
                                '\\' => out.push_str("\\\\"),
                                '\u{8}' => out.push_str("\\b"),
                                '\u{c}' => out.push_str("\\f"),
                                '\n' => out.push_str("\\n"),
                                '\r' => out.push_str("\\r"),
                                '\t' => out.push_str("\\t"),
                                '/' => out.push('/'),
                                _ => out.push('"'),
                            }
                        } else {
                            out.push(ch);
                        }
                    }
                }
                c if (c as u32) < 0x20 && !self.o.liberal => {
                    return jerr("control character in string")
                }
                c => {
                    if !crate::xml::parser::is_xml_char(c, false) {
                        out.push('\u{FFFD}');
                    } else {
                        out.push(c)
                    }
                }
            }
        }
    }
}

fn parse_json_val(c: &mut Ctx, text: &str, o: &JsonOpts) -> XResult<JVal> {
    let chars: Vec<char> = text.chars().collect();
    let mut p = JP {
        c: chars,
        i: 0,
        o,
        ctx: c,
    };
    // BOM
    if p.c.first() == Some(&'\u{FEFF}') {
        p.i = 1;
    }
    let v = p.value()?;
    p.ws();
    if p.i < p.c.len() {
        return jerr("trailing content");
    }
    Ok(v)
}

fn parse_json(c: &mut Ctx, text: &str, opts: Option<&Item>) -> XResult<Seq> {
    let o = json_opts(opts, false)?;
    let v = parse_json_val(c, text, &o)?;
    fn conv(v: JVal, o: &JsonOpts) -> XResult<Seq> {
        Ok(match v {
            JVal::Null => vec![],
            JVal::Bool(b) => vec![Item::bool(b)],
            JVal::Num(n) => vec![Item::double(n.parse::<f64>().unwrap_or(f64::NAN))],
            JVal::Str(s, _) => vec![Item::string(s)],
            JVal::Arr(a) => {
                let mut m = vec![];
                for x in a {
                    m.push(conv(x, o)?);
                }
                vec![Item::Array(Rc::new(XArray { members: m }))]
            }
            JVal::Obj(e) => {
                let mut m = XMap::new();
                for (k, v, _) in e {
                    let key = Atomic::string(k.clone());
                    if m.contains(&key) {
                        match o.duplicates.as_str() {
                            "reject" => {
                                return Err(XError::new(
                                    "FOJS0003",
                                    format!("Duplicate key '{}'", k),
                                ))
                            }
                            "use-last" => {
                                m.insert(key, conv(v, o)?);
                            }
                            _ => {}
                        }
                        continue;
                    }
                    m.insert(key, conv(v, o)?);
                }
                vec![Item::Map(Rc::new(m))]
            }
        })
    }
    conv(v, &o)
}

fn json_to_xml(c: &mut Ctx, text: &str, opts: Option<&Item>) -> XResult<Seq> {
    let o = json_opts(opts, true)?;
    let v = parse_json_val(c, text, &o)?;
    let mut b = TreeBuilder::new();
    b.start_document();
    fn emit(
        b: &mut TreeBuilder,
        v: &JVal,
        key: Option<(&str, bool)>,
        o: &JsonOpts,
        first: bool,
    ) -> XResult<()> {
        let q = |l: &str| QName::new(None, Some(FN_NS), l);
        let decls = if first {
            vec![(Rc::from(""), Rc::from(FN_NS))]
        } else {
            vec![]
        };
        let name = match v {
            JVal::Obj(_) => "map",
            JVal::Arr(_) => "array",
            JVal::Str(..) => "string",
            JVal::Num(_) => "number",
            JVal::Bool(_) => "boolean",
            JVal::Null => "null",
        };
        b.start_element(q(name), decls);
        if let Some((k, kesc)) = key {
            b.attribute(QName::local("key"), Rc::from(k)).ok();
            if kesc && o.escape {
                b.attribute(QName::local("escaped-key"), Rc::from("true"))
                    .ok();
            }
        }
        match v {
            JVal::Obj(e) => {
                let mut seen: Vec<&str> = vec![];
                for (k, val, kesc) in e {
                    if seen.contains(&k.as_str()) {
                        match o.duplicates.as_str() {
                            "reject" => {
                                return Err(XError::new(
                                    "FOJS0003",
                                    format!("Duplicate key '{}'", k),
                                ))
                            }
                            "use-first" => continue,
                            _ => {}
                        }
                    }
                    seen.push(k);
                    emit(b, val, Some((k, *kesc)), o, false)?;
                }
            }
            JVal::Arr(a) => {
                for x in a {
                    emit(b, x, None, o, false)?;
                }
            }
            JVal::Str(s, esc) => {
                if *esc && o.escape {
                    b.attribute(QName::local("escaped"), Rc::from("true")).ok();
                }
                b.text(s);
            }
            JVal::Num(n) => b.text(n),
            JVal::Bool(x) => b.text(if *x { "true" } else { "false" }),
            JVal::Null => {}
        }
        b.end_element();
        Ok(())
    }
    emit(&mut b, &v, None, &o, true)?;
    b.end_document();
    Ok(vec![Item::Node(b.finish().root())])
}

fn xml_to_json(n: &NodeRef, indent: bool) -> XResult<String> {
    let _ = indent;
    let mut out = String::new();
    let target = match n.kind() {
        NodeKind::Document => {
            let els: Vec<NodeRef> = n
                .children()
                .filter(|c| c.kind() == NodeKind::Element)
                .collect();
            if els.len() != 1 {
                return Err(XError::new(
                    "FOJS0006",
                    "Document must contain exactly one element",
                ));
            }
            els[0].clone()
        }
        NodeKind::Element => n.clone(),
        _ => return Err(XError::new("FOJS0006", "Invalid input to xml-to-json")),
    };
    xj(&target, &mut out, false)?;
    Ok(out)
}

fn is_true(v: &str) -> XResult<bool> {
    match v.trim() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(XError::new("FOJS0006", "Invalid boolean attribute")),
    }
}

fn json_esc_str(s: &str, escaped: bool, out: &mut String) -> XResult<()> {
    out.push('"');
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if escaped && c == '\\' {
            // validate escape
            let n = cs.get(i + 1).copied();
            match n {
                Some('"') | Some('\\') | Some('/') | Some('b') | Some('f') | Some('n')
                | Some('r') | Some('t') => {
                    out.push('\\');
                    out.push(n.unwrap());
                    i += 2;
                    continue;
                }
                Some('u') => {
                    let h: String = cs
                        .get(i + 2..i + 6)
                        .map(|x| x.iter().collect())
                        .unwrap_or_default();
                    if h.len() != 4 || !h.chars().all(|x| x.is_ascii_hexdigit()) {
                        return Err(XError::new("FOJS0007", "Invalid escape sequence"));
                    }
                    out.push_str("\\u");
                    out.push_str(&h);
                    i += 6;
                    continue;
                }
                _ => return Err(XError::new("FOJS0007", "Invalid escape sequence")),
            }
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '/' => out.push_str("\\/"),
            c if (c as u32) < 0x20 || (0x7F..=0x9F).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            c => out.push(c),
        }
        i += 1;
    }
    out.push('"');
    Ok(())
}

fn xj(n: &NodeRef, out: &mut String, in_map: bool) -> XResult<()> {
    let q = n.name().unwrap();
    if q.ns_str() != FN_NS {
        return Err(XError::new(
            "FOJS0006",
            format!("Element {} is not in the fn namespace", q.lexical()),
        ));
    }
    // attribute checks
    for a in n.attributes() {
        let an = a.name().unwrap();
        if an.ns.is_none() {
            match &*an.local {
                "key" | "escaped-key" if in_map => {}
                "escaped" if &*q.local == "string" => {
                    is_true(&a.value())?;
                }
                _ => {
                    return Err(XError::new(
                        "FOJS0006",
                        format!("Invalid attribute {}", an.local),
                    ))
                }
            }
        } else if an.ns_str() == FN_NS {
            return Err(XError::new("FOJS0006", "Invalid attribute in fn namespace"));
        }
    }
    if in_map && n.attribute("", "key").is_none() {
        return Err(XError::new("FOJS0006", "Map entry lacks a key attribute"));
    }
    let elem_children: Vec<NodeRef> = n
        .children()
        .filter(|c| c.kind() == NodeKind::Element)
        .collect();
    let has_text = n
        .children()
        .any(|c| c.kind() == NodeKind::Text && !c.value().trim().is_empty());
    match &*q.local {
        "map" => {
            if has_text {
                return Err(XError::new("FOJS0006", "Text inside map"));
            }
            out.push('{');
            let mut keys: Vec<String> = vec![];
            for (i, ch) in elem_children.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let k = ch.attr_value("key").unwrap_or_default();
                let kesc = ch
                    .attr_value("escaped-key")
                    .map(|v| is_true(&v))
                    .transpose()?
                    .unwrap_or(false);
                let norm = if kesc {
                    unescape_json(&k)
                } else {
                    k.to_string()
                };
                if keys.contains(&norm) {
                    return Err(XError::new("FOJS0006", format!("Duplicate key '{}'", k)));
                }
                keys.push(norm);
                json_esc_str(&k, kesc, out)?;
                out.push(':');
                xj(ch, out, true)?;
            }
            out.push('}');
        }
        "array" => {
            if has_text {
                return Err(XError::new("FOJS0006", "Text inside array"));
            }
            out.push('[');
            for (i, ch) in elem_children.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                xj(ch, out, false)?;
            }
            out.push(']');
        }
        "string" => {
            if !elem_children.is_empty() {
                return Err(XError::new("FOJS0006", "Element inside string"));
            }
            let esc = n
                .attr_value("escaped")
                .map(|v| is_true(&v))
                .transpose()?
                .unwrap_or(false);
            json_esc_str(&n.string_value(), esc, out)?;
        }
        "number" => {
            if !elem_children.is_empty() {
                return Err(XError::new("FOJS0006", "Element inside number"));
            }
            let v = n.string_value();
            let f =
                parse_double(v.trim()).ok_or_else(|| XError::new("FOJS0006", "Invalid number"))?;
            if f.is_nan() || f.is_infinite() {
                return Err(XError::new("FOJS0006", "Invalid number"));
            }
            out.push_str(&format_double(f).replace("E", "e"));
        }
        "boolean" => {
            if !elem_children.is_empty() {
                return Err(XError::new("FOJS0006", "Element inside boolean"));
            }
            out.push_str(if is_true(&n.string_value())? {
                "true"
            } else {
                "false"
            });
        }
        "null" => {
            if !elem_children.is_empty()
                || has_text
                || n.children()
                    .any(|c| c.kind() == NodeKind::Text && !c.value().is_empty())
            {
                return Err(XError::new("FOJS0006", "null must be empty"));
            }
            out.push_str("null");
        }
        _ => {
            return Err(XError::new(
                "FOJS0006",
                format!("Invalid element {}", q.local),
            ))
        }
    }
    Ok(())
}

fn unescape_json(s: &str) -> String {
    let mut out = String::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\\' && i + 1 < cs.len() {
            match cs[i + 1] {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let h: String = cs
                        .get(i + 2..i + 6)
                        .map(|x| x.iter().collect())
                        .unwrap_or_default();
                    if let Some(c) = u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                    i += 6;
                    continue;
                }
                c => out.push(c),
            }
            i += 2;
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}
