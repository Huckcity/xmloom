//! WebAssembly bindings: transform, XPath evaluation, Schematron/XSLT validation.
#![allow(
    clippy::should_implement_trait,
    clippy::type_complexity,
    clippy::large_enum_variant,
    clippy::mutable_key_type,
    clippy::if_same_then_else,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::never_loop,
    clippy::match_like_matches_macro,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::new_without_default,
    clippy::only_used_in_recursion,
    clippy::manual_strip,
    clippy::redundant_guards,
    clippy::while_let_loop,
    clippy::needless_range_loop
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use xmloom::xdm::item::Item;
use xmloom::xml::parser::{parse_document, ParseOptions};
use xmloom::xml::serialize::{serialize, Method, SerParams};
use xmloom::xml::tree::{Document, QName};
use xmloom::xpath::eval::{Ctx, DynEnv};
use xmloom::xpath::parser::StaticContext;
use xmloom::xpath::XPath;
use xmloom::xslt::{compile_stylesheet, CompileOptions, Stylesheet, Transform};

thread_local! {
    static COMPILED: RefCell<HashMap<u32, Rc<Stylesheet>>> = RefCell::new(HashMap::new());
    static NEXT: RefCell<u32> = const { RefCell::new(1) };
}

fn now_env() -> DynEnv {
    let mut env = DynEnv::new();
    let ms = js_sys::Date::now() as i128;
    env.now = xmloom::xdm::datetime::DT::from_timeline(
        xmloom::xdm::decimal::Decimal::new(ms, 3),
        Some(0),
    );
    env.allow_file_access = false;
    env
}

fn parse(xml: &str, base: &str) -> Result<Rc<Document>, JsValue> {
    let opts = ParseOptions {
        namespaces: true,
        base_uri: Some(base.to_string()),
        ..Default::default()
    };
    parse_document(xml, &opts).map_err(|e| JsValue::from_str(&e.to_string()))
}

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn store(ss: Rc<Stylesheet>) -> u32 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        let id = *n;
        *n += 1;
        id
    });
    COMPILED.with(|c| c.borrow_mut().insert(id, ss));
    id
}

fn get(id: u32) -> Result<Rc<Stylesheet>, JsValue> {
    COMPILED
        .with(|c| c.borrow().get(&id).cloned())
        .ok_or_else(|| err("unknown compiled stylesheet handle"))
}

/// Library version
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Compile an XSLT stylesheet; returns a handle.
#[wasm_bindgen(js_name = compileStylesheet)]
pub fn compile_xslt(xslt: &str) -> Result<u32, JsValue> {
    let opts = CompileOptions {
        base_uri: Some("urn:xmloom:stylesheet".into()),
        ..Default::default()
    };
    Ok(store(compile_stylesheet(xslt, &opts).map_err(err)?))
}

/// Compile a Schematron schema (to XSLT internally); returns a handle.
#[wasm_bindgen(js_name = compileSchematron)]
pub fn compile_schematron(sch: &str, phase: Option<String>) -> Result<u32, JsValue> {
    let opts = xmloom::schematron::SchematronOptions {
        phase,
        base_uri: Some("urn:xmloom:schematron".into()),
        ..Default::default()
    };
    let c = xmloom::schematron::compile_schematron(sch, &opts).map_err(err)?;
    Ok(store(c.stylesheet))
}

/// Free a compiled stylesheet handle.
#[wasm_bindgen]
pub fn release(handle: u32) {
    COMPILED.with(|c| c.borrow_mut().remove(&handle));
}

/// Run a compiled stylesheet. `params` is a JSON object of string parameters.
/// Returns JSON: {"output": "...", "messages": [...], "secondary": [{"href":..,"output":..}]}
#[wasm_bindgen]
pub fn transform(
    handle: u32,
    xml: Option<String>,
    params_json: Option<String>,
    initial_template: Option<String>,
) -> Result<String, JsValue> {
    let ss = get(handle)?;
    let mut t = Transform::new(ss);
    t.env = Some(now_env());
    if let Some(x) = &xml {
        if !x.trim().is_empty() {
            t.source = Some(Item::Node(parse(x, "urn:xmloom:source.xml")?.root()));
        }
    }
    if let Some(p) = params_json {
        for (k, v) in parse_flat_json(&p) {
            t.params.push((
                QName::local(&k),
                vec![Item::Atomic(xmloom::xdm::atomic::Atomic::Untyped(
                    Rc::from(v.as_str()),
                ))],
            ));
        }
    }
    if let Some(it) = initial_template {
        if !it.is_empty() {
            t.initial_template = Some(if it == "xsl:initial-template" {
                QName::new(
                    Some("xsl"),
                    Some("http://www.w3.org/1999/XSL/Transform"),
                    "initial-template",
                )
            } else {
                QName::local(&it)
            });
        }
    }
    let r = t.run().map_err(err)?;
    let out = r.serialize().map_err(err)?;
    let mut secondary = vec![];
    for (href, items, sp) in &r.secondary {
        let s = serialize(items, sp).map_err(err)?;
        secondary.push(format!("{{\"href\":{},\"output\":{}}}", js(href), js(&s)));
    }
    let msgs: Vec<String> = r.messages.iter().map(|m| js(m)).collect();
    Ok(format!(
        "{{\"output\":{},\"messages\":[{}],\"secondary\":[{}]}}",
        js(&out),
        msgs.join(","),
        secondary.join(",")
    ))
}

/// Compile and run in one step.
#[wasm_bindgen(js_name = transformOnce)]
pub fn transform_once(
    xslt: &str,
    xml: Option<String>,
    params_json: Option<String>,
    initial_template: Option<String>,
) -> Result<String, JsValue> {
    let h = compile_xslt(xslt)?;
    let r = transform(h, xml, params_json, initial_template);
    release(h);
    r
}

/// Evaluate an XPath 3.1 expression; namespaces of the document element are in scope.
/// Returns the result in adaptive serialization.
#[wasm_bindgen]
pub fn xpath(expr: &str, xml: Option<String>) -> Result<String, JsValue> {
    let mut sc = StaticContext::default();
    let ctx_item = match &xml {
        Some(x) if !x.trim().is_empty() => {
            let d = parse(x, "urn:xmloom:source.xml")?;
            if let Some(e) = d
                .root()
                .children()
                .find(|c| c.kind() == xmloom::xml::tree::NodeKind::Element)
            {
                for (p, u) in e.in_scope_namespaces() {
                    if !p.is_empty() {
                        sc.namespaces.entry(p.to_string()).or_insert(u.to_string());
                    }
                }
            }
            Some(Item::Node(d.root()))
        }
        _ => None,
    };
    let x = XPath::compile(expr, &sc).map_err(err)?;
    let mut ctx = Ctx::new(Rc::new(now_env()));
    let v = x.evaluate(&mut ctx, ctx_item).map_err(err)?;
    let p = SerParams {
        method: Method::Adaptive,
        ..Default::default()
    };
    serialize(&v, &p).map_err(err)
}

/// Validate a document with a compiled Schematron or validation XSLT.
/// Returns JSON: {"valid":bool,"firedRules":n,"findings":[{kind,id,flag,role,location,test,text}],"svrl":"..."}
#[wasm_bindgen]
pub fn validate(handle: u32, xml: &str, include_svrl: bool) -> Result<String, JsValue> {
    let ss = get(handle)?;
    let d = parse(xml, "urn:xmloom:document.xml")?;
    let mut t = Transform::new(ss);
    t.env = Some(now_env());
    t.source = Some(Item::Node(d.root()));
    let r = t.run().map_err(err)?;
    let svrl_doc = match r.principal.first() {
        Some(Item::Node(n)) => n.doc.clone(),
        _ => return Err(err("validation produced no SVRL")),
    };
    let rep = xmloom::schematron::summarize(svrl_doc);
    let valid = rep.errors().next().is_none();
    let fs: Vec<String> = rep
        .findings
        .iter()
        .map(|f| format!("{{\"kind\":{},\"id\":{},\"flag\":{},\"role\":{},\"location\":{},\"test\":{},\"text\":{}}}", js(f.kind), js(f.id.as_deref().unwrap_or("")), js(f.flag.as_deref().unwrap_or("")), js(f.role.as_deref().unwrap_or("")), js(&f.location), js(&f.test), js(&f.text)))
        .collect();
    let svrl = if include_svrl {
        js(&rep.svrl_string())
    } else {
        "null".into()
    };
    Ok(format!(
        "{{\"valid\":{},\"firedRules\":{},\"findings\":[{}],\"svrl\":{}}}",
        valid,
        rep.fired_rules,
        fs.join(","),
        svrl
    ))
}

/// Schematron → XSLT source (for inspection)
#[wasm_bindgen(js_name = schematronToXslt)]
pub fn schematron_to_xslt(sch: &str) -> Result<String, JsValue> {
    xmloom::schematron::schematron_to_xslt(sch, &Default::default()).map_err(err)
}

fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Minimal flat JSON object parser for {"k":"v",...}
fn parse_flat_json(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let read_str = |i: &mut usize| -> Option<String> {
        while *i < chars.len() && chars[*i] != '"' {
            *i += 1;
        }
        if *i >= chars.len() {
            return None;
        }
        *i += 1;
        let mut v = String::new();
        while *i < chars.len() && chars[*i] != '"' {
            if chars[*i] == '\\' && *i + 1 < chars.len() {
                *i += 1;
                v.push(match chars[*i] {
                    'n' => '\n',
                    't' => '\t',
                    c => c,
                });
            } else {
                v.push(chars[*i]);
            }
            *i += 1;
        }
        *i += 1;
        Some(v)
    };
    while i < chars.len() {
        let k = match read_str(&mut i) {
            Some(k) => k,
            None => break,
        };
        let v = match read_str(&mut i) {
            Some(v) => v,
            None => break,
        };
        out.push((k, v));
    }
    out
}
