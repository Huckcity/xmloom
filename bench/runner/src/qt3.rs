//! QT3 (XPath 3.1) conformance test driver.

use crate::common::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use xmloom::error::*;
use xmloom::xdm::atomic::Atomic;
use xmloom::xdm::compare::*;
use xmloom::xdm::item::*;
use xmloom::xml::parser::*;
use xmloom::xml::tree::*;
use xmloom::xpath::eval::*;
use xmloom::xpath::parser::*;
use xmloom::xpath::XPath;

#[derive(Clone, Default)]
pub struct Env {
    pub sources: Vec<(String, PathBuf, Option<String>)>, // role, file, uri
    pub params: Vec<(String, String, bool)>,
    pub namespaces: Vec<(String, String)>,
    pub decimal_formats: Vec<(Option<String>, Vec<(String, String)>)>,
    pub collation: Option<String>,
    pub static_base: Option<String>,
    pub resources: Vec<(String, PathBuf)>,
    pub collections: Vec<(String, Vec<PathBuf>)>,
    pub context_item: Option<String>,
    pub schema: bool,
    pub content_sources: Vec<(String, String)>,
}

fn parse_env(e: &NodeRef, dir: &Path) -> Env {
    let mut env = Env::default();
    for c in children(e) {
        match &*c.local_name() {
            "source" => {
                let role = attr(&c, "role").unwrap_or_default();
                if attr(&c, "validation").as_deref() == Some("strict")
                    || attr(&c, "validation").as_deref() == Some("lax")
                {
                    env.schema = true;
                }
                if let Some(f) = attr(&c, "file") {
                    env.sources.push((role, dir.join(f), attr(&c, "uri")));
                } else if let Some(content) = children(&c)
                    .into_iter()
                    .find(|x| &*x.local_name() == "content")
                {
                    env.content_sources.push((role, content.string_value()));
                }
            }
            "param" => env.params.push((
                attr(&c, "name").unwrap_or_default(),
                attr(&c, "select").unwrap_or_else(|| "()".into()),
                attr(&c, "declared").as_deref() == Some("true"),
            )),
            "namespace" => env.namespaces.push((
                attr(&c, "prefix").unwrap_or_default(),
                attr(&c, "uri").unwrap_or_default(),
            )),
            "decimal-format" => {
                let name = attr(&c, "name").map(|n| match n.find(':') {
                    Some(i) if !n.starts_with("Q{") => format!(
                        "Q{{{}}}{}",
                        c.lookup_prefix(&n[..i])
                            .map(|u| u.to_string())
                            .unwrap_or_default(),
                        &n[i + 1..]
                    ),
                    _ => n,
                });
                let props = c
                    .attributes()
                    .filter(|a| a.local_name().as_ref() != "name")
                    .map(|a| (a.local_name().to_string(), a.value().to_string()))
                    .collect();
                env.decimal_formats.push((name, props));
            }
            "collation" => {
                if attr(&c, "default").as_deref() == Some("true") {
                    env.collation = attr(&c, "uri");
                }
            }
            "static-base-uri" => env.static_base = attr(&c, "uri"),
            "resource" => {
                if let (Some(f), Some(u)) = (attr(&c, "file"), attr(&c, "uri")) {
                    env.resources.push((u, dir.join(f)));
                }
            }
            "collection" => {
                let uri = attr(&c, "uri").unwrap_or_default();
                let files = children(&c)
                    .into_iter()
                    .filter(|x| &*x.local_name() == "source")
                    .filter_map(|x| attr(&x, "file").map(|f| dir.join(f)))
                    .collect();
                env.collections.push((uri, files));
            }
            "context-item" => env.context_item = attr(&c, "select"),
            "schema" => env.schema = true,
            _ => {}
        }
    }
    env
}

struct Resolver {
    resources: HashMap<String, PathBuf>,
    collections: HashMap<String, Vec<PathBuf>>,
    default_collection: Option<Vec<PathBuf>>,
}

impl ResourceResolver for Resolver {
    fn resolve_doc(&self, uri: &str) -> Option<XResult<Rc<Document>>> {
        let p = self.resources.get(uri)?;
        Some(load_file(p, Some(uri)))
    }
    fn resolve_text(&self, uri: &str) -> Option<XResult<String>> {
        let p = self.resources.get(uri)?;
        Some(
            std::fs::read(p)
                .map_err(|e| XError::new("FOUT1170", e.to_string()))
                .and_then(|b| xmloom::xpath::lib_misc::decode_text(&b, None)),
        )
    }
    fn resolve_collection(&self, uri: Option<&str>) -> Option<XResult<Seq>> {
        let files = match uri {
            None => self.default_collection.as_ref()?,
            Some(u) => self.collections.get(u)?,
        };
        let mut out = vec![];
        for f in files {
            match load_file(f, None) {
                Ok(d) => out.push(Item::Node(d.root())),
                Err(e) => return Some(Err(e)),
            }
        }
        Some(Ok(out))
    }
}

pub fn load_file(p: &Path, uri: Option<&str>) -> XResult<Rc<Document>> {
    let bytes =
        std::fs::read(p).map_err(|e| XError::new("FODC0002", format!("{}: {}", p.display(), e)))?;
    let text = decode_bytes(&bytes).map_err(|e| XError::new("FODC0002", e))?;
    let u = uri
        .map(|s| s.to_string())
        .unwrap_or_else(|| xmloom::uri::path_to_uri(p));
    let opts = ParseOptions {
        base_uri: Some(u.clone()),
        load_external: true,
        namespaces: true,
        ..Default::default()
    };
    let d = parse_document(&text, &opts).map_err(|e| XError::new("FODC0002", e.to_string()))?;
    // document-uri should reflect the declared uri when given, else the file uri
    *d.uri.borrow_mut() = Some(Rc::from(u.as_str()));
    Ok(d)
}

fn spec_ok(v: &str) -> bool {
    v.split_whitespace().any(|t| {
        if let Some(r) = t.strip_prefix("XP") {
            if let Some(n) = r.strip_suffix('+') {
                return n <= "31";
            }
            return r == "31";
        }
        false
    })
}

/// Returns Some(reason) if the test should be skipped
fn dependency_skip(deps: &[NodeRef]) -> Option<String> {
    for d in deps {
        let t = attr(d, "type").unwrap_or_default();
        let v = attr(d, "value").unwrap_or_default();
        let sat = attr(d, "satisfied").map(|s| s != "false").unwrap_or(true);
        let supported = match t.as_str() {
            "spec" => {
                if !spec_ok(&v) {
                    return Some(format!("spec {}", v));
                }
                continue;
            }
            "feature" => match v.as_str() {
                "higherOrderFunctions"
                | "namespace-axis"
                | "fn-format-integer-CLDR"
                | "non_empty_sequence_collection"
                | "directory-as-collection-uri"
                | "collection-stability"
                | "serialization"
                | "simple-uca-fallback" => true,
                "schemaImport"
                | "schemaValidation"
                | "staticTyping"
                | "xpath-1.0-compatibility"
                | "fn-transform-XSLT"
                | "fn-transform-XSLT30"
                | "fn-load-xquery-module"
                | "remote_http"
                | "infoset-dtd"
                | "advanced-uca-fallback"
                | "non_unicode_codepoint_collation"
                | "olson-timezone"
                | "typedData"
                | "moduleImport"
                | "schemaLocationHint"
                | "XQUpdate" => false,
                _ => false,
            },
            "xsd-version" => v == "1.1",
            "xml-version" => v == "1.0" || v == "1.0:4-" || v == "1.0:5+",
            "language" | "default-language" => v == "en",
            "limits" => true,
            "calendar" => false,
            "format-integer-sequence" => false,
            "unicode-version" => false,
            "unicode-normalization-form" => v != "FULLY-NORMALIZED",
            "collection-stability" => true,
            _ => false,
        };
        if supported != sat {
            return Some(format!("{} {} (satisfied={})", t, v, sat));
        }
    }
    None
}

pub struct TestResult {
    pub name: String,
    pub status: &'static str,
    pub detail: String,
    pub result_xml: Option<String>,
}

pub fn run_set(
    suite: &Path,
    set_file: &Path,
    global_envs: &HashMap<String, (Env, PathBuf)>,
    only: Option<&str>,
    emit: &mut dyn FnMut(&str, TestResult),
) {
    let doc = match load_file(set_file, None) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cannot load {}: {}", set_file.display(), e);
            return;
        }
    };
    let root = doc_elem(&doc);
    let set_name = attr(&root, "name").unwrap_or_default();
    let dir = set_file.parent().unwrap().to_path_buf();
    let mut local_envs: HashMap<String, (Env, PathBuf)> = HashMap::new();
    let mut set_deps = vec![];
    for c in children(&root) {
        match &*c.local_name() {
            "environment" => {
                if let Some(n) = attr(&c, "name") {
                    local_envs.insert(n, (parse_env(&c, &dir), dir.clone()));
                }
            }
            "dependency" => set_deps.push(c.clone()),
            _ => {}
        }
    }
    let _ = suite;
    CUR_DIR.with(|d| *d.borrow_mut() = dir.clone());
    for tc in children(&root) {
        if &*tc.local_name() != "test-case" {
            continue;
        }
        let name = attr(&tc, "name").unwrap_or_default();
        if let Some(o) = only {
            if name != o {
                continue;
            }
        }
        let mut deps = set_deps.clone();
        deps.extend(
            children(&tc)
                .into_iter()
                .filter(|c| &*c.local_name() == "dependency"),
        );
        if let Some(reason) = dependency_skip(&deps) {
            emit(
                &set_name,
                TestResult {
                    name,
                    status: "n/a",
                    detail: reason,
                    result_xml: None,
                },
            );
            continue;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_case(&tc, &dir, &local_envs, global_envs)
        }));
        let res = match r {
            Ok(r) => r,
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                TestResult {
                    name: name.clone(),
                    status: "fail",
                    detail: format!("PANIC: {}", msg),
                    result_xml: None,
                }
            }
        };
        emit(&set_name, TestResult { name, ..res });
    }
}

fn run_case(
    tc: &NodeRef,
    dir: &Path,
    local_envs: &HashMap<String, (Env, PathBuf)>,
    global_envs: &HashMap<String, (Env, PathBuf)>,
) -> TestResult {
    let name = attr(tc, "name").unwrap_or_default();
    // environment
    let mut env = Env::default();
    let mut env_dir = dir.to_path_buf();
    for c in children(tc) {
        if &*c.local_name() == "environment" {
            if let Some(r) = attr(&c, "ref") {
                if let Some((e, d)) = local_envs.get(&r).or_else(|| global_envs.get(&r)) {
                    env = e.clone();
                    env_dir = d.clone();
                } else {
                    return TestResult {
                        name,
                        status: "n/a",
                        detail: format!("unknown environment {}", r),
                        result_xml: None,
                    };
                }
            } else {
                env = parse_env(&c, dir);
            }
        }
    }
    let _ = env_dir;
    if env.schema {
        return TestResult {
            name,
            status: "n/a",
            detail: "schema-aware environment".into(),
            result_xml: None,
        };
    }
    let test = children(tc)
        .into_iter()
        .find(|c| &*c.local_name() == "test")
        .unwrap();
    let query = match attr(&test, "file") {
        Some(f) => std::fs::read_to_string(dir.join(f)).unwrap_or_default(),
        None => test.string_value(),
    };
    let result_el = children(tc)
        .into_iter()
        .find(|c| &*c.local_name() == "result")
        .unwrap();
    let expected = children(&result_el).into_iter().next().unwrap();

    // static context
    let mut sc = StaticContext::default();
    for (p, u) in &env.namespaces {
        if p.is_empty() {
            sc.default_elem_ns = if u.is_empty() { None } else { Some(u.clone()) };
        } else {
            sc.namespaces.insert(p.clone(), u.clone());
        }
    }
    let test_base = xmloom::uri::path_to_uri(&dir.join("x"));
    sc.base_uri = match env.static_base.as_deref() {
        Some("#UNDEFINED") => None,
        Some(u) => Some(u.to_string()),
        None => Some(test_base.clone()),
    };
    let mut denv = DynEnv::new();
    denv.static_base_uri = sc.base_uri.clone();
    if let Some(c) = &env.collation {
        match Collation::from_uri(c) {
            Some(col) => denv.default_collation = col,
            None => {
                return TestResult {
                    name,
                    status: "n/a",
                    detail: format!("collation {}", c),
                    result_xml: None,
                }
            }
        }
    }
    for (n, props) in &env.decimal_formats {
        let mut df = xmloom::xpath::format::DecimalFormat::default();
        for (k, v) in props {
            let ch = v.chars().next().unwrap_or(' ');
            match k.as_str() {
                "decimal-separator" => df.decimal_separator = ch,
                "grouping-separator" => df.grouping_separator = ch,
                "exponent-separator" => df.exponent_separator = ch,
                "infinity" => df.infinity = v.clone(),
                "minus-sign" => df.minus_sign = ch,
                "NaN" => df.nan = v.clone(),
                "percent" => df.percent = ch,
                "per-mille" => df.per_mille = ch,
                "zero-digit" => df.zero_digit = ch,
                "digit" => df.digit = ch,
                "pattern-separator" => df.pattern_separator = ch,
                _ => {}
            }
        }
        let key = match n {
            None => String::new(),
            Some(n) if n.starts_with("Q{") => n.clone(),
            Some(n) => {
                if let Some(i) = n.find(':') {
                    let ns = sc.namespaces.get(&n[..i]).cloned().unwrap_or_default();
                    format!("Q{{{}}}{}", ns, &n[i + 1..])
                } else if n.starts_with("Q{") {
                    n.clone()
                } else {
                    format!("Q{{}}{}", n)
                }
            }
        };
        denv.decimal_formats.borrow_mut().insert(key, df);
    }
    *denv.namespaces.borrow_mut() = sc.namespaces.clone();
    let mut resources = HashMap::new();
    for (u, p) in &env.resources {
        resources.insert(u.clone(), p.clone());
    }
    let mut collections = HashMap::new();
    let mut default_collection = None;
    for (u, files) in &env.collections {
        if u.is_empty() {
            default_collection = Some(files.clone());
        } else {
            collections.insert(u.clone(), files.clone());
        }
    }
    denv.resolver = Box::new(Resolver {
        resources,
        collections,
        default_collection,
    });
    denv.env_vars = vec![
        ("QTTEST".into(), "42".into()),
        ("QTTEST2".into(), "other".into()),
        ("QTTESTEMPTY".into(), "".into()),
    ];
    let denv = Rc::new(denv);
    let mut ctx = Ctx::new(denv.clone());

    // globals: sources with $var roles and params
    let mut globals: HashMap<QName, usize> = HashMap::new();
    let mut values: Vec<Seq> = vec![];
    let mut context_item: Option<Item> = None;
    for (role, file, uri) in &env.sources {
        let d = match load_file(file, uri.as_deref()) {
            Ok(d) => d,
            Err(e) => {
                return TestResult {
                    name,
                    status: "error",
                    detail: format!("source load: {}", e),
                    result_xml: None,
                }
            }
        };
        if let Some(u) = uri {
            let abs = match &sc.base_uri {
                Some(b) => xmloom::uri::resolve(u, b).unwrap_or(u.clone()),
                None => u.clone(),
            };
            denv.docs.borrow_mut().insert(abs, d.clone());
            denv.docs.borrow_mut().insert(u.clone(), d.clone());
        }
        if role == "." {
            context_item = Some(Item::Node(d.root()));
        } else if let Some(v) = role.strip_prefix('$') {
            let q = resolve_qname(v, &sc, false).unwrap_or_else(|_| QName::local(v));
            globals.insert(q, values.len());
            values.push(vec![Item::Node(d.root())]);
        }
    }
    for (role, content) in &env.content_sources {
        let d = match parse_document(
            content,
            &ParseOptions {
                namespaces: true,
                ..Default::default()
            },
        ) {
            Ok(d) => d,
            Err(e) => {
                return TestResult {
                    name,
                    status: "error",
                    detail: format!("content source: {}", e),
                    result_xml: None,
                }
            }
        };
        if role == "." {
            context_item = Some(Item::Node(d.root()));
        }
    }
    for (pname, sel, _declared) in &env.params {
        let sc2 = sc.clone();
        let v = match XPath::compile(sel, &sc2).and_then(|x| x.evaluate(&mut ctx, None)) {
            Ok(v) => v,
            Err(e) => {
                return TestResult {
                    name,
                    status: "error",
                    detail: format!("param eval: {}", e),
                    result_xml: None,
                }
            }
        };
        let q = resolve_qname(pname, &sc, false).unwrap_or_else(|_| QName::local(pname));
        globals.insert(q, values.len());
        values.push(v);
    }
    if let Some(sel) = &env.context_item {
        match XPath::compile(sel, &sc).and_then(|x| x.evaluate(&mut ctx, None)) {
            Ok(v) => context_item = v.into_iter().next(),
            Err(e) => {
                return TestResult {
                    name,
                    status: "error",
                    detail: format!("context item: {}", e),
                    result_xml: None,
                }
            }
        }
    }
    sc.globals = Rc::new(globals);
    ctx.globals = values
        .into_iter()
        .map(|v| GlobalSlot::Done(Rc::new(v)))
        .collect();

    // run
    let outcome: XResult<Seq> =
        XPath::compile(&query, &sc).and_then(|xp| xp.evaluate(&mut ctx, context_item.clone()));
    let (ok, detail) = check(&expected, &outcome, &mut ctx, &sc);
    let result_xml = match &outcome {
        Ok(v) => Some(transport(v)),
        Err(e) => Some(format!("ERROR {}", e.code.eqname())),
    };
    let status = if ok {
        "pass"
    } else {
        match &outcome {
            Err(e) if expects_error(&expected) => {
                let _ = e;
                "wrong-error"
            }
            Err(_) => "fail",
            Ok(_) => "fail",
        }
    };
    let detail = if ok {
        String::new()
    } else {
        match &outcome {
            Ok(v) => format!("{} | got: {}", detail, truncate(&transport(v), 300)),
            Err(e) => format!(
                "{} | got error {}: {}",
                detail,
                e.code.local,
                truncate(&e.msg, 200)
            ),
        }
    };
    TestResult {
        name,
        status,
        detail,
        result_xml,
    }
}

fn expects_error(e: &NodeRef) -> bool {
    match &*e.local_name() {
        "error" => true,
        "any-of" => children(e).iter().any(expects_error),
        _ => false,
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// Transport form for results (used in logs and by the independent judge)
pub fn transport(v: &[Item]) -> String {
    let p = xmloom::xml::serialize::SerParams {
        method: xmloom::xml::serialize::Method::Adaptive,
        item_separator: Some(", ".into()),
        ..Default::default()
    };
    match xmloom::xml::serialize::serialize(v, &p) {
        Ok(s) => format!("({})", s),
        Err(e) => format!("<unserializable: {}>", e),
    }
}

fn eval_expected(src: &str, sc: &StaticContext, ctx: &mut Ctx) -> XResult<Seq> {
    let x = XPath::compile(src, sc)?;
    let saved_globals = std::mem::take(&mut ctx.globals);
    let saved_frame = std::mem::take(&mut ctx.frame);
    let r = x.evaluate(ctx, None);
    ctx.globals = saved_globals;
    ctx.frame = saved_frame;
    r
}

fn check(e: &NodeRef, outcome: &XResult<Seq>, ctx: &mut Ctx, sc: &StaticContext) -> (bool, String) {
    let kind = e.local_name();
    match &*kind {
        "error" => {
            let code = attr(e, "code").unwrap_or_default();
            match outcome {
                Err(err) => {
                    if code == "*"
                        || err.code.local.as_ref() == code.trim_start_matches("err:")
                        || format!("{}", err.code.local) == code
                    {
                        (true, String::new())
                    } else {
                        (false, format!("expected error {}", code))
                    }
                }
                Ok(_) => (false, format!("expected error {}", code)),
            }
        }
        "any-of" => {
            let mut msgs = vec![];
            for c in children(e) {
                let (ok, m) = check(&c, outcome, ctx, sc);
                if ok {
                    return (true, String::new());
                }
                msgs.push(m);
            }
            (false, format!("any-of[{}]", msgs.join("; ")))
        }
        "all-of" => {
            for c in children(e) {
                let (ok, m) = check(&c, outcome, ctx, sc);
                if !ok {
                    return (false, m);
                }
            }
            (true, String::new())
        }
        "not" => {
            let c = children(e).into_iter().next().unwrap();
            let (ok, _) = check(&c, outcome, ctx, sc);
            (!ok, "not".into())
        }
        _ => {
            let v = match outcome {
                Ok(v) => v,
                Err(_) => return (false, format!("expected {}", kind)),
            };
            let text = e.string_value();
            let cx = CmpCtx {
                collation: &Collation::Codepoint,
                implicit_tz: 0,
            };
            match &*kind {
                "assert-true" => (
                    matches!(v.as_slice(), [Item::Atomic(Atomic::Boolean(true))]),
                    "expected true".into(),
                ),
                "assert-false" => (
                    matches!(v.as_slice(), [Item::Atomic(Atomic::Boolean(false))]),
                    "expected false".into(),
                ),
                "assert-empty" => (v.is_empty(), "expected empty".into()),
                "assert-count" => (
                    v.len().to_string() == text.trim(),
                    format!("expected count {}", text.trim()),
                ),
                "assert-eq" => match eval_expected(&text, sc, ctx) {
                    Ok(exp) => {
                        if v.len() != 1 || exp.len() != 1 {
                            return (false, format!("assert-eq {}", text));
                        }
                        let ok = match (&v[0], &exp[0]) {
                            (Item::Atomic(a), Item::Atomic(b)) => {
                                (a.is_nan() && b.is_nan())
                                    || compare_atomic(a, b, CmpOp::Eq, &cx).unwrap_or(false)
                            }
                            _ => false,
                        };
                        (ok, format!("assert-eq {}", text))
                    }
                    Err(er) => (
                        false,
                        format!("assert-eq: cannot evaluate expected: {}", er),
                    ),
                },
                "assert-deep-eq" => match eval_expected(&text, sc, ctx) {
                    Ok(exp) => (
                        deep_equal(v, &exp, &cx).unwrap_or(false),
                        format!("assert-deep-eq {}", text),
                    ),
                    Err(er) => (
                        false,
                        format!("assert-deep-eq: cannot evaluate expected: {}", er),
                    ),
                },
                "assert-permutation" => match eval_expected(&text, sc, ctx) {
                    Ok(exp) => {
                        if exp.len() != v.len() {
                            return (false, "permutation length".into());
                        }
                        let mut used = vec![false; exp.len()];
                        for x in v {
                            let mut found = false;
                            for (i, y) in exp.iter().enumerate() {
                                if !used[i] && deep_equal_item(x, y, &cx).unwrap_or(false) {
                                    used[i] = true;
                                    found = true;
                                    break;
                                }
                            }
                            if !found {
                                return (false, format!("assert-permutation {}", text));
                            }
                        }
                        (true, String::new())
                    }
                    Err(er) => (false, format!("permutation expected: {}", er)),
                },
                "assert-string-value" => {
                    let parts: Vec<String> = v
                        .iter()
                        .map(|i| string_value(i).map(|s| s.to_string()).unwrap_or_default())
                        .collect();
                    let got = parts.join(" ");
                    let norm = attr(e, "normalize-space").as_deref() == Some("true");
                    let (g, x) = if norm {
                        (normalize(&got), normalize(&text))
                    } else {
                        (got, text.clone())
                    };
                    (
                        g == x,
                        format!("assert-string-value '{}'", truncate(&text, 100)),
                    )
                }
                "assert-type" => match parse_sequence_type(&text, sc) {
                    Ok(t) => (t.matches(v), format!("assert-type {}", text)),
                    Err(er) => (false, format!("assert-type parse: {}", er)),
                },
                "assert" => {
                    let mut sc2 = sc.clone();
                    let mut g = (*sc2.globals).clone();
                    let idx = ctx.globals.len();
                    g.insert(QName::local("result"), idx);
                    sc2.globals = Rc::new(g);
                    ctx.globals.push(GlobalSlot::Done(Rc::new(v.clone())));
                    let r = XPath::compile(&text, &sc2).and_then(|x| x.evaluate(ctx, None));
                    ctx.globals.pop();
                    match r {
                        Ok(b) => (
                            matches!(b.as_slice(), [Item::Atomic(Atomic::Boolean(true))]),
                            format!("assert {}", truncate(&text, 120)),
                        ),
                        Err(er) => (
                            false,
                            format!("assert {} raised {}", truncate(&text, 80), er),
                        ),
                    }
                }
                "assert-xml" => {
                    let exp_text = match attr(e, "file") {
                        Some(f) => std::fs::read_to_string(CUR_DIR.with(|d| d.borrow().join(f)))
                            .unwrap_or_default(),
                        None => text.clone(),
                    };
                    let p = xmloom::xml::serialize::SerParams {
                        omit_xml_declaration: true,
                        ..Default::default()
                    };
                    let got = match xmloom::xml::serialize::serialize(v, &p) {
                        Ok(s) => s,
                        Err(er) => return (false, format!("serialize: {}", er)),
                    };
                    let ignore_prefixes = attr(e, "ignore-prefixes").as_deref() == Some("true");
                    (
                        xml_equal(&got, &exp_text, ignore_prefixes),
                        format!("assert-xml {}", truncate(&exp_text, 120)),
                    )
                }
                "serialization-matches" => {
                    let p = xmloom::xml::serialize::SerParams {
                        omit_xml_declaration: true,
                        ..Default::default()
                    };
                    let got = xmloom::xml::serialize::serialize(v, &p).unwrap_or_default();
                    let flags = attr(e, "flags").unwrap_or_default();
                    match xmloom::xpath::regex::Regex::new(&text, &flags) {
                        Ok(re) => (re.is_match(&got), format!("serialization-matches {}", text)),
                        Err(_) => (false, "bad regex".into()),
                    }
                }
                "assert-serialization-error" => (false, "serialization error expected".into()),
                _ => (false, format!("unknown assertion {}", kind)),
            }
        }
    }
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn xml_equal(a: &str, b: &str, _ignore_prefixes: bool) -> bool {
    if a == b {
        return true;
    }
    let wrap = |s: &str| format!("<w>{}</w>", s);
    let opts = ParseOptions {
        namespaces: true,
        ..Default::default()
    };
    let (da, db) = match (
        parse_document(&wrap(a), &opts),
        parse_document(&wrap(b), &opts),
    ) {
        (Ok(x), Ok(y)) => (x, y),
        _ => return false,
    };
    let cx = CmpCtx {
        collation: &Collation::Codepoint,
        implicit_tz: 0,
    };
    if deep_equal_node(&da.root(), &db.root(), &cx) {
        return true;
    }
    // canonical XML ignores whitespace outside the document element: compare
    // top-level children with whitespace-only text nodes removed
    let top = |d: &Rc<Document>| -> Vec<NodeRef> {
        let w = d.root().first_child().unwrap();
        w.children()
            .filter(|c| {
                !(c.kind() == NodeKind::Text && c.value().trim().is_empty())
                    && c.kind() != NodeKind::Comment
                    && c.kind() != NodeKind::PI
            })
            .collect()
    };
    let (ta, tb) = (top(&da), top(&db));
    ta.len() == tb.len()
        && ta
            .iter()
            .zip(tb.iter())
            .all(|(x, y)| deep_equal_node(x, y, &cx))
}

pub fn load_catalog(suite: &Path) -> (Vec<PathBuf>, HashMap<String, (Env, PathBuf)>) {
    let cat = load_file(&suite.join("catalog.xml"), None).expect("catalog");
    let root = doc_elem(&cat);
    let mut sets = vec![];
    let mut envs = HashMap::new();
    for c in children(&root) {
        match &*c.local_name() {
            "environment" => {
                if let Some(n) = attr(&c, "name") {
                    envs.insert(n, (parse_env(&c, suite), suite.to_path_buf()));
                }
            }
            "test-set" => {
                if let Some(f) = attr(&c, "file") {
                    sets.push(suite.join(f));
                }
            }
            _ => {}
        }
    }
    (sets, envs)
}
