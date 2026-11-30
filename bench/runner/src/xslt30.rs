//! W3C XSLT 3.0 test suite driver.

use crate::common::*;
use crate::qt3::{load_file, xml_equal, TestResult};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use xmloom::error::*;
use xmloom::xdm::atomic::Atomic;
use xmloom::xdm::compare::*;
use xmloom::xdm::item::*;
use xmloom::xml::parser::*;
use xmloom::xml::serialize::*;
use xmloom::xml::tree::*;
use xmloom::xpath::eval::*;
use xmloom::xpath::parser::*;
use xmloom::xpath::XPath;
use xmloom::xslt::*;

#[derive(Clone, Default)]
struct Env {
    sources: Vec<Source>,
    params: Vec<(String, String, bool)>,
    stylesheets: Vec<PathBuf>,
    resources: Vec<(String, PathBuf)>,
    collections: Vec<(String, Vec<PathBuf>)>,
    collation: Option<String>,
    schema: bool,
    streaming: bool,
    packages: Vec<PathBuf>,
}

#[derive(Clone)]
struct Source {
    role: String,
    file: Option<PathBuf>,
    content: Option<String>,
    uri: Option<String>,
    select: Option<String>,
}

fn parse_env(e: &NodeRef, dir: &Path) -> Env {
    let mut env = Env::default();
    for c in children(e) {
        match &*c.local_name() {
            "source" => {
                if attr(&c, "validation")
                    .map(|v| v == "strict" || v == "lax")
                    .unwrap_or(false)
                {
                    env.schema = true;
                }
                if attr(&c, "streaming").as_deref() == Some("true") {
                    env.streaming = true;
                }
                let content = children(&c)
                    .into_iter()
                    .find(|x| &*x.local_name() == "content")
                    .map(|x| x.string_value());
                env.sources.push(Source {
                    role: attr(&c, "role").unwrap_or_default(),
                    file: attr(&c, "file").map(|f| dir.join(f)),
                    content,
                    uri: attr(&c, "uri"),
                    select: attr(&c, "select"),
                });
            }
            "param" => env.params.push((
                attr(&c, "name").unwrap_or_default(),
                attr(&c, "select").unwrap_or_else(|| "()".into()),
                attr(&c, "static").as_deref() == Some("yes"),
            )),
            "stylesheet" => {
                if let Some(f) = attr(&c, "file") {
                    env.stylesheets.push(dir.join(f));
                }
            }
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
            "collation" => env.collation = attr(&c, "uri"),
            "package" => {
                if let Some(f) = attr(&c, "file") {
                    if attr(&c, "role").as_deref() == Some("principal") {
                        env.stylesheets.insert(0, dir.join(f));
                    } else {
                        env.packages.push(dir.join(f));
                    }
                }
            }
            "schema" => env.schema = true,
            _ => {}
        }
    }
    env
}

fn spec_ok(v: &str) -> bool {
    v.split_whitespace()
        .any(|t| matches!(t, "XSLT10+" | "XSLT20+" | "XSLT30+" | "XSLT30"))
}

fn dependency_skip(deps: &[NodeRef]) -> Option<String> {
    for d in deps {
        let t = d.local_name().to_string();
        let v = attr(d, "value").unwrap_or_default();
        let sat = attr(d, "satisfied").map(|s| s != "false").unwrap_or(true);
        let supported = match t.as_str() {
            "spec" => {
                if !spec_ok(&v) {
                    return Some(format!("spec {}", v));
                }
                continue;
            }
            "feature" => matches!(
                v.as_str(),
                "higher_order_functions"
                    | "backwards_compatibility"
                    | "XPath_3.1"
                    | "dtd"
                    | "namespace_axis"
                    | "dynamic_evaluation"
                    | "serialization"
                    | "built_in_derived_types"
                    | "XSD_1.1"
            ),
            "year_component_values" => true,
            "on-multiple-match" => v == "use-last" || v == "error" && false,
            "enable_assertions" => true,
            "additional_normalization_form" => true,
            "unparsed_text_encoding" => true,
            "languages_for_numbering" => v == "en",
            "combinations_for_numbering" => false,
            "unicode-version" => true,
            "default_html_version" => v == "5",
            "maximum_number_of_decimal_digits" => true,
            "default_language_for_numbering" => v == "en",
            "default_calendar_in_date_formatting_functions" => v == "AD",
            "package_version_resolution" | "sweep_and_posture" | "streaming" => false,
            _ => false,
        };
        if supported != sat {
            return Some(format!("{} {} (satisfied={})", t, v, sat));
        }
    }
    None
}

struct Resolver {
    resources: HashMap<String, PathBuf>,
    collections: HashMap<String, Vec<PathBuf>>,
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
        let files = self.collections.get(uri.unwrap_or(""))?;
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

pub fn run_set(set_file: &Path, only: Option<&str>, emit: &mut dyn FnMut(&str, TestResult)) {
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
    CUR_DIR.with(|d| *d.borrow_mut() = dir.clone());
    let mut envs: HashMap<String, Env> = HashMap::new();
    let mut set_deps = vec![];
    for c in children(&root) {
        match &*c.local_name() {
            "environment" => {
                if let Some(n) = attr(&c, "name") {
                    envs.insert(n, parse_env(&c, &dir));
                }
            }
            "dependencies" => set_deps.extend(children(&c)),
            _ => {}
        }
    }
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
        for c in children(&tc) {
            if &*c.local_name() == "dependencies" {
                deps.extend(children(&c));
            }
        }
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
        let r =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_case(&tc, &dir, &envs)));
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

struct Outcome {
    principal: Seq,
    raw: Seq,
    secondary: Vec<(String, Seq, SerParams)>,
    messages: Vec<String>,
    ser: SerParams,
    serialized: Option<XResult<String>>,
}

fn run_case(tc: &NodeRef, dir: &Path, envs: &HashMap<String, Env>) -> TestResult {
    let name = attr(tc, "name").unwrap_or_default();
    let mut env = Env::default();
    for c in children(tc) {
        if &*c.local_name() == "environment" {
            match attr(&c, "ref") {
                Some(r) => match envs.get(&r) {
                    Some(e) => env = e.clone(),
                    None => {
                        return TestResult {
                            name,
                            status: "n/a",
                            detail: format!("unknown environment {}", r),
                            result_xml: None,
                        }
                    }
                },
                None => env = parse_env(&c, dir),
            }
        }
    }
    if env.schema {
        return TestResult {
            name,
            status: "n/a",
            detail: "schema-aware environment".into(),
            result_xml: None,
        };
    }
    let test = match children(tc)
        .into_iter()
        .find(|c| &*c.local_name() == "test")
    {
        Some(t) => t,
        None => {
            return TestResult {
                name,
                status: "n/a",
                detail: "no test element".into(),
                result_xml: None,
            }
        }
    };
    let result_el = children(tc)
        .into_iter()
        .find(|c| &*c.local_name() == "result")
        .unwrap();
    let expected = children(&result_el).into_iter().next().unwrap();
    let outcome = execute(&test, dir, &env);
    let (ok, detail) = check(&expected, &outcome, &test);
    let status = if ok {
        "pass"
    } else if outcome.is_err() && expects_error(&expected) {
        "wrong-error"
    } else {
        "fail"
    };
    let detail = if ok {
        String::new()
    } else {
        match &outcome {
            Ok(o) => {
                let s = match &o.serialized {
                    Some(Ok(s)) => s.clone(),
                    _ => format!("{:?}", o.raw),
                };
                format!("{} | got: {}", detail, trunc(&s, 400))
            }
            Err(e) => format!(
                "{} | got error {}: {}",
                detail,
                e.code.local,
                trunc(&e.msg, 300)
            ),
        }
    };
    TestResult {
        name,
        status,
        detail,
        result_xml: None,
    }
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn expects_error(e: &NodeRef) -> bool {
    match &*e.local_name() {
        "error" => true,
        "any-of" => children(e).iter().any(expects_error),
        _ => false,
    }
}

fn execute(test: &NodeRef, dir: &Path, env: &Env) -> XResult<Outcome> {
    // stylesheet
    let mut ss_file = None;
    for c in children(test) {
        if &*c.local_name() == "stylesheet"
            && attr(&c, "role").map(|r| r == "principal").unwrap_or(true)
        {
            ss_file = attr(&c, "file").map(|f| dir.join(f));
        }
        if &*c.local_name() == "package" && attr(&c, "role").as_deref() == Some("principal") {
            ss_file = attr(&c, "file").map(|f| dir.join(f));
        }
    }
    if ss_file.is_none() {
        ss_file = env.stylesheets.first().cloned();
    }
    let ss_file = ss_file.ok_or_else(|| XError::new("NA", "no stylesheet"))?;
    // params
    let mut params: Vec<(String, String, bool)> = env.params.clone();
    for c in children(test) {
        if &*c.local_name() == "param" {
            params.push((
                attr(&c, "name").unwrap_or_default(),
                attr(&c, "select").unwrap_or_else(|| "()".into()),
                attr(&c, "static").as_deref() == Some("yes"),
            ));
        }
    }
    let sc = StaticContext::default();
    let mut tmp_ctx = Ctx::new(Rc::new(DynEnv::new()));
    let mut static_params = vec![];
    let mut dyn_params = vec![];
    for (n, sel, is_static) in &params {
        let q = resolve_qname(n, &sc, false).unwrap_or_else(|_| QName::local(n));
        let v = XPath::compile(sel, &sc)
            .and_then(|x| x.evaluate(&mut tmp_ctx, None))
            .map_err(|e| XError::new("NA", format!("param eval: {}", e)))?;
        if *is_static {
            static_params.push((q, v));
        } else {
            dyn_params.push((q, v));
        }
    }
    let bytes = std::fs::read(&ss_file).map_err(|e| XError::new("NA", e.to_string()))?;
    let text = decode_bytes(&bytes).map_err(|e| XError::new("XTSE0010", e))?;
    // library packages from the environment and the test
    let mut pkg_files: Vec<PathBuf> = env.packages.clone();
    for c in children(test) {
        if &*c.local_name() == "package" && attr(&c, "role").as_deref() != Some("principal") {
            if let Some(f) = attr(&c, "file") {
                pkg_files.push(dir.join(f));
            }
        }
    }
    let mut packages = vec![];
    for pf in pkg_files {
        if let Ok(b) = std::fs::read(&pf) {
            if let Ok(t) = decode_bytes(&b) {
                if let Ok(d) = parse_document(
                    &t,
                    &ParseOptions {
                        namespaces: true,
                        ..Default::default()
                    },
                ) {
                    if let Some(r) = d.root().children().find(|x| x.kind() == NodeKind::Element) {
                        packages.push(xmloom::xslt::compile::PackageSource {
                            name: attr(&r, "name").unwrap_or_default(),
                            version: attr(&r, "package-version").unwrap_or_else(|| "1".into()),
                            text: t,
                            base_uri: Some(xmloom::uri::path_to_uri(&pf)),
                        });
                    }
                }
            }
        }
    }
    let opts = CompileOptions {
        packages,
        base_uri: Some(xmloom::uri::path_to_uri(&ss_file)),
        static_params: static_params.clone(),
        allow_file_access: true,
        ..Default::default()
    };
    let ss = compile_stylesheet(&text, &opts)?;
    let mut t = Transform::new(ss.clone());
    t.params = dyn_params.into_iter().chain(static_params).collect();
    // environment
    let mut denv = DynEnv::new();
    denv.static_base_uri = Some(xmloom::uri::path_to_uri(&ss_file));
    if let Some(cu) = &env.collation {
        if let Some(c) = Collation::from_uri(cu) {
            denv.default_collation = c;
        }
    }
    let mut resources = HashMap::new();
    for (u, p) in &env.resources {
        resources.insert(u.clone(), p.clone());
    }
    let mut collections = HashMap::new();
    for (u, f) in &env.collections {
        collections.insert(u.clone(), f.clone());
    }
    denv.resolver = Box::new(Resolver {
        resources,
        collections,
    });
    // sources
    let mut source: Option<Item> = None;
    for s in &env.sources {
        let d = if let Some(f) = &s.file {
            Some(load_file(f, None)?)
        } else if let Some(c) = &s.content {
            let opts = ParseOptions {
                namespaces: true,
                base_uri: Some(xmloom::uri::path_to_uri(&dir.join("content.xml"))),
                ..Default::default()
            };
            Some(parse_document(c, &opts).map_err(|e| XError::new("FODC0002", e.to_string()))?)
        } else {
            None
        };
        if let Some(d) = d {
            if let Some(u) = &s.uri {
                let abs = xmloom::uri::resolve(u, &xmloom::uri::path_to_uri(&dir.join("x")))
                    .unwrap_or(u.clone());
                denv.docs.borrow_mut().insert(abs, d.clone());
            }
            if s.role == "." {
                let mut item = Item::Node(d.root());
                if let Some(sel) = &s.select {
                    let mut c2 = Ctx::new(Rc::new(DynEnv::new()));
                    let v = XPath::compile(sel, &sc)
                        .and_then(|x| x.evaluate(&mut c2, Some(item.clone())))?;
                    if let Some(i) = v.into_iter().next() {
                        item = i;
                    }
                }
                source = Some(item);
            }
        }
    }
    t.env = Some(denv);
    t.source = source.clone();
    let tname = test
        .parent()
        .and_then(|p| attr(&p, "name"))
        .unwrap_or_else(|| "out".into());
    t.base_output_uri = Some(xmloom::uri::path_to_uri(
        &dir.join("results").join(format!("{}.xml", tname)),
    ));
    let mut raw_result = false;
    for c in children(test) {
        match &*c.local_name() {
            "initial-template" => {
                let n = attr(&c, "name").unwrap_or_default();
                let q = resolve_qname_on(&c, &n)?;
                t.initial_template = Some(q);
                for p in children(&c) {
                    if &*p.local_name() == "param" {
                        let q = resolve_qname_on(&p, &attr(&p, "name").unwrap_or_default())?;
                        let v =
                            XPath::compile(&attr(&p, "select").unwrap_or_else(|| "()".into()), &sc)
                                .and_then(|x| x.evaluate(&mut tmp_ctx, None))?;
                        t.template_params.push((
                            q,
                            v,
                            attr(&p, "tunnel").as_deref() == Some("yes"),
                        ));
                    }
                }
            }
            "initial-mode" => {
                if let Some(n) = attr(&c, "name") {
                    t.initial_mode = if n == "#unnamed" {
                        None
                    } else {
                        Some(resolve_qname_on(&c, &n)?)
                    };
                    t.initial_mode_set = true;
                    if n == "#default" {
                        t.initial_mode_set = false;
                    }
                }
                if let Some(sel) = attr(&c, "select") {
                    let mut c2 = Ctx::new(Rc::new(DynEnv::new()));
                    let v = XPath::compile(&sel, &sc)
                        .and_then(|x| x.evaluate(&mut c2, source.clone()))?;
                    t.initial_match_selection = Some(v);
                }
                for p in children(&c) {
                    if &*p.local_name() == "param" {
                        let q = resolve_qname_on(&p, &attr(&p, "name").unwrap_or_default())?;
                        let v =
                            XPath::compile(&attr(&p, "select").unwrap_or_else(|| "()".into()), &sc)
                                .and_then(|x| x.evaluate(&mut tmp_ctx, None))?;
                        t.template_params.push((
                            q,
                            v,
                            attr(&p, "tunnel").as_deref() == Some("yes"),
                        ));
                    }
                }
            }
            "initial-function" => {
                let n = attr(&c, "name").unwrap_or_default();
                let q = resolve_qname_on(&c, &n)?;
                let mut args = vec![];
                for p in children(&c) {
                    if &*p.local_name() == "param" {
                        let v =
                            XPath::compile(&attr(&p, "select").unwrap_or_else(|| "()".into()), &sc)
                                .and_then(|x| x.evaluate(&mut tmp_ctx, None))?;
                        args.push(v);
                    }
                }
                t.initial_function = Some((q, args));
                raw_result = true;
            }
            "output" if attr(&c, "tree").as_deref() == Some("no") => {
                raw_result = true;
            }
            _ => {}
        }
    }
    t.raw_result = raw_result;
    let r = t.run()?;
    let raw = r.principal.clone();
    let serialized = Some(r.serialize());
    Ok(Outcome {
        principal: r.principal,
        raw,
        secondary: r.secondary,
        messages: r.messages,
        ser: r.ser,
        serialized,
    })
}

fn resolve_qname_on(e: &NodeRef, n: &str) -> XResult<QName> {
    let n = n.trim();
    if let Some(rest) = n.strip_prefix("Q{") {
        let i = rest.find('}').unwrap_or(0);
        return Ok(QName::new(None, Some(&rest[..i]), &rest[i + 1..]));
    }
    match n.find(':') {
        Some(i) => {
            let p = &n[..i];
            let u = e
                .lookup_prefix(p)
                .ok_or_else(|| XError::new("NA", format!("prefix {}", p)))?;
            Ok(QName::new(Some(p), Some(&u), &n[i + 1..]))
        }
        None => Ok(QName::local(n)),
    }
}

fn assert_sc(e: &NodeRef) -> StaticContext {
    let mut sc = StaticContext::default();
    for (p, u) in e.in_scope_namespaces() {
        if !p.is_empty() {
            sc.namespaces.insert(p.to_string(), u.to_string());
        }
    }
    sc
}

fn check(e: &NodeRef, outcome: &XResult<Outcome>, test: &NodeRef) -> (bool, String) {
    let kind = e.local_name();
    match &*kind {
        "error" => {
            let code = attr(e, "code").unwrap_or_default();
            match outcome {
                Err(err) => {
                    let c = code.split(':').next_back().unwrap_or("");
                    if code == "*" || &*err.code.local == c {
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
                let (ok, m) = check(&c, outcome, test);
                if ok {
                    return (true, String::new());
                }
                msgs.push(m);
            }
            (false, format!("any-of[{}]", msgs.join("; ")))
        }
        "all-of" => {
            for c in children(e) {
                let (ok, m) = check(&c, outcome, test);
                if !ok {
                    return (false, m);
                }
            }
            (true, String::new())
        }
        "not" => {
            let c = children(e).into_iter().next().unwrap();
            let (ok, _) = check(&c, outcome, test);
            (!ok, "not".into())
        }
        "assert-warning" => (true, String::new()),
        _ => {
            let o = match outcome {
                Ok(o) => o,
                Err(err) => {
                    if err.code.local.as_ref() == "NA" {
                        return (false, format!("N/A: {}", err.msg));
                    }
                    return (false, format!("expected {}", kind));
                }
            };
            check_value(e, &o.principal, &o.raw, o.serialized.as_ref(), o, &o.ser)
        }
    }
}

fn ser_string(v: &[Item], ser: &SerParams) -> XResult<String> {
    serialize(v, ser)
}

fn check_value(
    e: &NodeRef,
    principal: &Seq,
    raw: &Seq,
    serialized: Option<&XResult<String>>,
    o: &Outcome,
    ser: &SerParams,
) -> (bool, String) {
    let kind = e.local_name();
    let text = e.string_value();
    let cx = CmpCtx {
        collation: &Collation::Codepoint,
        implicit_tz: 0,
    };
    let sc = assert_sc(e);
    let eval_with = |src: &str, ctx_item: Option<Item>| -> XResult<Seq> {
        let mut sc2 = sc.clone();
        let mut g = HashMap::new();
        g.insert(QName::local("result"), 0usize);
        sc2.globals = Rc::new(g);
        let x = XPath::compile(src, &sc2)?;
        let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
        ctx.globals = vec![GlobalSlot::Done(Rc::new(raw.clone()))];
        x.evaluate(&mut ctx, ctx_item)
    };
    let ctx_item = principal.first().cloned();
    match &*kind {
        "all-of" => {
            for c in children(e) {
                let (ok, m) = check_value(&c, principal, raw, serialized, o, ser);
                if !ok {
                    return (false, m);
                }
            }
            (true, String::new())
        }
        "any-of" => {
            let mut ms = vec![];
            for c in children(e) {
                let (ok, m) = check_value(&c, principal, raw, serialized, o, ser);
                if ok {
                    return (true, String::new());
                }
                ms.push(m);
            }
            (false, ms.join("; "))
        }
        "not" => {
            let c = children(e).into_iter().next().unwrap();
            (
                !check_value(&c, principal, raw, serialized, o, ser).0,
                "not".into(),
            )
        }
        "error" => (false, "expected error".into()),
        "assert" => match eval_with(&text, ctx_item) {
            Ok(v) => (
                ebv_seq(&v).unwrap_or(false),
                format!("assert {}", trunc(&text, 150)),
            ),
            Err(er) => (false, format!("assert {} raised {}", trunc(&text, 100), er)),
        },
        "assert-true" => (
            matches!(raw.as_slice(), [Item::Atomic(Atomic::Boolean(true))]),
            "expected true".into(),
        ),
        "assert-false" => (
            matches!(raw.as_slice(), [Item::Atomic(Atomic::Boolean(false))]),
            "expected false".into(),
        ),
        "assert-empty" => (
            raw.is_empty()
                || matches!(raw.as_slice(), [Item::Node(n)] if n.kind() == NodeKind::Document && n.first_child().is_none()),
            "expected empty".into(),
        ),
        "assert-count" => (
            raw.len().to_string() == text.trim(),
            format!("count {}", text.trim()),
        ),
        "assert-eq" => match eval_with(&text, None) {
            Ok(exp) => {
                let ok = raw.len() == 1
                    && exp.len() == 1
                    && match (&raw[0], &exp[0]) {
                        (Item::Atomic(a), Item::Atomic(b)) => {
                            (a.is_nan() && b.is_nan())
                                || compare_atomic(a, b, CmpOp::Eq, &cx).unwrap_or(false)
                        }
                        (Item::Node(n), Item::Atomic(b)) => compare_atomic(
                            &Atomic::String(n.string_value_rc(), xmloom::xdm::atomic::AT::String),
                            b,
                            CmpOp::Eq,
                            &cx,
                        )
                        .unwrap_or(false),
                        _ => false,
                    };
                (ok, format!("assert-eq {}", text))
            }
            Err(er) => (false, format!("assert-eq expected: {}", er)),
        },
        "assert-deep-eq" => match eval_with(&text, None) {
            Ok(exp) => (
                deep_equal(raw, &exp, &cx).unwrap_or(false),
                format!("assert-deep-eq {}", text),
            ),
            Err(er) => (false, format!("assert-deep-eq expected: {}", er)),
        },
        "assert-type" => match parse_sequence_type(&text, &sc) {
            Ok(t) => (t.matches(raw), format!("assert-type {}", text)),
            Err(er) => (false, format!("assert-type: {}", er)),
        },
        "assert-string-value" => {
            let parts: Vec<String> = raw
                .iter()
                .map(|i| string_value(i).map(|s| s.to_string()).unwrap_or_default())
                .collect();
            let got = parts.join(" ");
            let norm = attr(e, "normalize-space").as_deref() != Some("false");
            let (g, x) = if norm {
                (normalize(&got), normalize(&text))
            } else {
                (got, text.clone())
            };
            (
                g == x,
                format!("assert-string-value '{}'", trunc(&text, 100)),
            )
        }
        "assert-xml" => {
            let exp = match attr(e, "file") {
                Some(f) => std::fs::read_to_string(CUR_DIR.with(|d| d.borrow().join(f)))
                    .unwrap_or_default(),
                None => text.clone(),
            };
            let exp = strip_decl(&exp);
            let p = SerParams {
                omit_xml_declaration: true,
                ..Default::default()
            };
            let got = match serialize(principal, &p) {
                Ok(s) => s,
                Err(er) => return (false, format!("serialize: {}", er)),
            };
            (
                xml_equal(&got, &exp, false),
                format!("assert-xml {}", trunc(&exp, 200)),
            )
        }
        "serialization-matches" => {
            let got = match serialized {
                Some(Ok(s)) => s.clone(),
                _ => ser_string(principal, ser).unwrap_or_default(),
            };
            let flags = attr(e, "flags").unwrap_or_default();
            match xmloom::xpath::regex::Regex::new(&text, &flags) {
                Ok(re) => (
                    re.is_match(&got),
                    format!("serialization-matches {}", trunc(&text, 100)),
                ),
                Err(_) => (false, "bad regex".into()),
            }
        }
        "assert-serialization" => {
            let exp = match attr(e, "file") {
                Some(f) => std::fs::read_to_string(CUR_DIR.with(|d| d.borrow().join(f)))
                    .unwrap_or_default(),
                None => text.clone(),
            };
            let got = match serialized {
                Some(Ok(s)) => s.clone(),
                _ => return (false, "serialization failed".into()),
            };
            let ok = got == exp
                || normalize(&got) == normalize(&exp)
                || xml_equal(&strip_decl(&got), &strip_decl(&exp), false);
            (ok, format!("assert-serialization {}", trunc(&exp, 150)))
        }
        "assert-serialization-error" => match serialized {
            Some(Err(er)) => {
                let code = attr(e, "code").unwrap_or_default();
                (
                    code.ends_with(&*er.code.local),
                    format!("expected serialization error {}", code),
                )
            }
            _ => (false, "expected serialization error".into()),
        },
        "assert-result-document" => {
            let uri = attr(e, "uri").unwrap_or_default();
            let found = o.secondary.iter().find(|(u, _, _)| {
                u.ends_with(&format!("/{}", uri)) || *u == uri || u.ends_with(&uri)
            });
            match found {
                Some((_, v, sp)) => {
                    let s = ser_string(v, sp);
                    for c in children(e) {
                        let (ok, m) = check_value(&c, v, v, Some(&s), o, sp);
                        if !ok {
                            return (false, format!("result-document {}: {}", uri, m));
                        }
                    }
                    (true, String::new())
                }
                None => (
                    false,
                    format!(
                        "no result document {} (have {:?})",
                        uri,
                        o.secondary.iter().map(|x| x.0.clone()).collect::<Vec<_>>()
                    ),
                ),
            }
        }
        "assert-message" => {
            for m in &o.messages {
                let opts = ParseOptions {
                    namespaces: true,
                    fragment: true,
                    ..Default::default()
                };
                let d = match parse_document(m, &opts) {
                    Ok(d) => d,
                    Err(_) => continue,
                };
                let v = vec![Item::Node(d.root())];
                let s: XResult<String> = Ok(m.clone());
                let all_ok = children(e)
                    .iter()
                    .all(|c| check_value(c, &v, &v, Some(&s), o, &SerParams::default()).0);
                if all_ok {
                    return (true, String::new());
                }
            }
            (
                false,
                format!(
                    "no matching message among {:?}",
                    o.messages.iter().map(|m| trunc(m, 60)).collect::<Vec<_>>()
                ),
            )
        }
        other => (false, format!("unsupported assertion {}", other)),
    }
}

fn strip_decl(s: &str) -> String {
    let t = s.trim_start_matches('\u{feff}');
    if t.trim_start().starts_with("<?xml") {
        if let Some(i) = t.find("?>") {
            return t[i + 2..].to_string();
        }
    }
    t.to_string()
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn load_catalog(suite: &Path) -> Vec<PathBuf> {
    let cat = load_file(&suite.join("catalog.xml"), None).expect("catalog");
    let root = doc_elem(&cat);
    children(&root)
        .into_iter()
        .filter(|c| &*c.local_name() == "test-set")
        .filter_map(|c| attr(&c, "file").map(|f| suite.join(f)))
        .collect()
}
