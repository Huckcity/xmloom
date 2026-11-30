//! xmloom command line: Saxon-compatible transform flags, XPath evaluation, Schematron validation.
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

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use xmloom::xdm::item::Item;
use xmloom::xml::parser::{decode_bytes, parse_document, ParseOptions};
use xmloom::xml::tree::QName;
use xmloom::xpath::eval::{Ctx, DynEnv};
use xmloom::xpath::parser::StaticContext;
use xmloom::xpath::XPath;
use xmloom::xslt::{compile_stylesheet_file, Transform};

const USAGE: &str = "xmloom — XSLT 3.0, XPath 3.1 and Schematron

USAGE:
  xmloom -s:SOURCE -xsl:STYLESHEET [-o:OUTPUT] [-it[:NAME]] [-im:MODE] [NAME=VALUE ...] [?NAME=XPATH ...]
  xmloom xpath [-s:SOURCE] EXPRESSION
  xmloom schematron -sch:RULES.sch -s:DOCUMENT [-phase:PHASE] [--svrl] [--compile-only]
  xmloom validate [--rules NAME] INVOICE.xml ...     (built-in e-invoicing rule sets)
  xmloom --version

Transform options follow Saxon's conventions: -s: source document, -xsl: stylesheet,
-o: output file (default stdout), -it initial template (default xsl:initial-template),
-im: initial mode, NAME=VALUE sets a string parameter, ?NAME=XPATH an XPath-valued one.
Secondary result documents (xsl:result-document) are written relative to the output file.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(move || run(args))
        .unwrap()
        .join();
    match r {
        Ok(Ok(code)) => code,
        Ok(Err(e)) => {
            eprintln!("Error {}", e);
            ExitCode::from(2)
        }
        Err(_) => ExitCode::from(3),
    }
}

fn load_doc(path: &str) -> Result<Rc<xmloom::xml::tree::Document>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path, e))?;
    let text = decode_bytes(&bytes)?;
    let uri = xmloom::uri::path_to_uri(Path::new(path));
    let opts = ParseOptions {
        base_uri: Some(uri),
        load_external: true,
        namespaces: true,
        ..Default::default()
    };
    parse_document(&text, &opts).map_err(|e| format!("{}: {}", path, e))
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help" || a == "-?") {
        print!("{}", USAGE);
        return Ok(ExitCode::SUCCESS);
    }
    if args[0] == "--version" || args[0] == "-version" {
        println!("xmloom {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    match args[0].as_str() {
        "xpath" => return xpath_cmd(&args[1..]),
        "schematron" => return schematron_cmd(&args[1..]),
        "validate" => return validate_cmd(&args[1..]),
        _ => {}
    }
    transform_cmd(&args)
}

fn transform_cmd(args: &[String]) -> Result<ExitCode, String> {
    let mut source = None;
    let mut xsl = None;
    let mut out = None;
    let mut it: Option<String> = None;
    let mut im = None;
    let mut params: Vec<(String, String, bool)> = vec![];
    for a in args {
        if let Some(v) = a.strip_prefix("-s:") {
            source = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-xsl:") {
            xsl = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-o:") {
            out = Some(v.to_string());
        } else if a == "-it" {
            it = Some(String::new());
        } else if let Some(v) = a.strip_prefix("-it:") {
            it = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-im:") {
            im = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix('?') {
            if let Some((k, val)) = v.split_once('=') {
                params.push((k.to_string(), val.to_string(), true));
            }
        } else if let Some((k, v)) = a.split_once('=') {
            if !k.starts_with('-') {
                params.push((k.to_string(), v.to_string(), false));
            }
        } else {
            return Err(format!("unrecognised argument '{}'\n\n{}", a, USAGE));
        }
    }
    let xsl = xsl.ok_or("missing -xsl:STYLESHEET")?;
    let ss = compile_stylesheet_file(Path::new(&xsl))
        .map_err(|e| format!("compiling {}: {}", xsl, e))?;
    let mut t = Transform::new(ss);
    if let Some(s) = &source {
        let d = load_doc(s)?;
        t.source = Some(Item::Node(d.root()));
    }
    let sc = StaticContext::default();
    for (k, v, is_xpath) in params {
        let q = QName::local(&k);
        let val = if is_xpath {
            let x = XPath::compile(&v, &sc).map_err(|e| e.to_string())?;
            let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
            x.evaluate(&mut ctx, None).map_err(|e| e.to_string())?
        } else {
            vec![Item::Atomic(xmloom::xdm::atomic::Atomic::Untyped(
                Rc::from(v.as_str()),
            ))]
        };
        t.params.push((q, val));
    }
    if let Some(n) = it {
        t.initial_template = Some(if n.is_empty() {
            QName::new(
                Some("xsl"),
                Some("http://www.w3.org/1999/XSL/Transform"),
                "initial-template",
            )
        } else {
            QName::local(&n)
        });
    }
    if let Some(m) = im {
        t.initial_mode = Some(QName::local(&m));
        t.initial_mode_set = true;
    }
    let out_path = out.as_ref().map(PathBuf::from);
    t.base_output_uri = Some(xmloom::uri::path_to_uri(
        &out_path.clone().unwrap_or_else(|| PathBuf::from("out.xml")),
    ));
    let r = t.run().map_err(|e| e.to_string())?;
    for m in &r.messages {
        eprintln!("{}", m);
    }
    let s = r.serialize().map_err(|e| e.to_string())?;
    match &out_path {
        Some(p) => std::fs::write(p, s).map_err(|e| e.to_string())?,
        None => print!("{}", s),
    }
    for (uri, items, sp) in &r.secondary {
        if let Some(p) = xmloom::uri::to_file_path(uri) {
            let s = xmloom::xml::serialize::serialize(items, sp).map_err(|e| e.to_string())?;
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).ok();
            }
            std::fs::write(&p, s).map_err(|e| format!("writing {}: {}", p.display(), e))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn xpath_cmd(args: &[String]) -> Result<ExitCode, String> {
    let mut source = None;
    let mut expr = None;
    for a in args {
        if let Some(v) = a.strip_prefix("-s:") {
            source = Some(v.to_string());
        } else {
            expr = Some(a.clone());
        }
    }
    let expr = expr.ok_or("missing expression")?;
    let ctx_item = match &source {
        Some(s) => Some(Item::Node(load_doc(s)?.root())),
        None => None,
    };
    let mut sc = StaticContext::default();
    if let Some(Item::Node(n)) = &ctx_item {
        if let Some(e) = n
            .children()
            .find(|c| c.kind() == xmloom::xml::tree::NodeKind::Element)
        {
            for (p, u) in e.in_scope_namespaces() {
                if !p.is_empty() {
                    sc.namespaces.entry(p.to_string()).or_insert(u.to_string());
                }
            }
        }
    }
    let x = XPath::compile(&expr, &sc).map_err(|e| e.to_string())?;
    let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
    let v = x.evaluate(&mut ctx, ctx_item).map_err(|e| e.to_string())?;
    let p = xmloom::xml::serialize::SerParams {
        method: xmloom::xml::serialize::Method::Adaptive,
        ..Default::default()
    };
    println!(
        "{}",
        xmloom::xml::serialize::serialize(&v, &p).map_err(|e| e.to_string())?
    );
    Ok(ExitCode::SUCCESS)
}

fn schematron_cmd(args: &[String]) -> Result<ExitCode, String> {
    let mut sch = None;
    let mut src = None;
    let mut phase = None;
    let mut compile_only = false;
    for a in args {
        if let Some(v) = a.strip_prefix("-sch:") {
            sch = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-s:") {
            src = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("-phase:") {
            phase = Some(v.to_string());
        } else if a == "--compile-only" {
            compile_only = true;
        } else if a == "--svrl" {
        } else {
            return Err(format!("unrecognised argument '{}'", a));
        }
    }
    let sch = sch.ok_or("missing -sch:RULES")?;
    let opts = xmloom::schematron::SchematronOptions {
        phase,
        ..Default::default()
    };
    if compile_only {
        let text = std::fs::read_to_string(&sch).map_err(|e| e.to_string())?;
        let o = xmloom::schematron::SchematronOptions {
            base_uri: Some(xmloom::uri::path_to_uri(Path::new(&sch))),
            ..opts
        };
        print!(
            "{}",
            xmloom::schematron::schematron_to_xslt(&text, &o).map_err(|e| e.to_string())?
        );
        return Ok(ExitCode::SUCCESS);
    }
    let c = xmloom::schematron::compile_schematron_file(Path::new(&sch), &opts)
        .map_err(|e| e.to_string())?;
    let src = src.ok_or("missing -s:DOCUMENT")?;
    let d = load_doc(&src)?;
    let r = xmloom::schematron::validate_with(&c.stylesheet, &d).map_err(|e| e.to_string())?;
    print!("{}", r.svrl_string());
    Ok(if r.errors().next().is_some() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

/// Validate many documents with one compiled rule set (.sch or pre-compiled .xsl/.xslt).
fn validate_cmd(args: &[String]) -> Result<ExitCode, String> {
    let mut rules = None;
    let mut format = "text".to_string();
    let mut out_dir: Option<PathBuf> = None;
    let mut phase = None;
    let mut files = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--rules" | "-r" => {
                rules = args.get(i + 1).cloned();
                i += 1;
            }
            "--format" => {
                format = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            "--out-dir" => {
                out_dir = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--phase" => {
                phase = args.get(i + 1).cloned();
                i += 1;
            }
            _ => files.push(a.clone()),
        }
        i += 1;
    }
    let rules = rules.ok_or("missing --rules RULES.sch|RULES.xsl")?;
    let t0 = std::time::Instant::now();
    let ss = if rules.ends_with(".sch") {
        let opts = xmloom::schematron::SchematronOptions {
            phase,
            ..Default::default()
        };
        xmloom::schematron::compile_schematron_file(Path::new(&rules), &opts)
            .map_err(|e| e.to_string())?
            .stylesheet
    } else {
        compile_stylesheet_file(Path::new(&rules)).map_err(|e| e.to_string())?
    };
    let compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut any_errors = false;
    let t1 = std::time::Instant::now();
    let mut json_items = vec![];
    for f in &files {
        let d = match load_doc(f) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: {}", f, e);
                any_errors = true;
                continue;
            }
        };
        let r = xmloom::schematron::validate_with(&ss, &d).map_err(|e| format!("{}: {}", f, e))?;
        let errs: Vec<_> = r.errors().collect();
        if !errs.is_empty() {
            any_errors = true;
        }
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).ok();
            let name = Path::new(f)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            std::fs::write(dir.join(format!("{}.svrl", name)), r.svrl_string())
                .map_err(|e| e.to_string())?;
        }
        match format.as_str() {
            "text" => {
                if r.findings.is_empty() {
                    println!("{}: valid ({} rules fired)", f, r.fired_rules);
                } else {
                    println!(
                        "{}: {} error(s), {} other finding(s)",
                        f,
                        errs.len(),
                        r.findings.len() - errs.len()
                    );
                    for x in &r.findings {
                        println!(
                            "  [{}] {} {}\n      at {}",
                            x.flag.clone().unwrap_or_else(|| "error".into()),
                            x.id.clone().unwrap_or_default(),
                            x.text,
                            x.location
                        );
                    }
                }
            }
            "json" => {
                let fs: Vec<String> = r.findings.iter().map(|x| format!("{{\"kind\":{:?},\"id\":{:?},\"flag\":{:?},\"location\":{:?},\"text\":{:?}}}", x.kind, x.id.clone().unwrap_or_default(), x.flag.clone().unwrap_or_default(), x.location, x.text)).collect();
                json_items.push(format!(
                    "{{\"file\":{:?},\"valid\":{},\"fired_rules\":{},\"findings\":[{}]}}",
                    f,
                    errs.is_empty(),
                    r.fired_rules,
                    fs.join(",")
                ));
            }
            _ => {}
        }
    }
    if format == "json" {
        println!("[{}]", json_items.join(",\n"));
    }
    eprintln!(
        "compiled rules in {:.0} ms; validated {} document(s) in {:.0} ms",
        compile_ms,
        files.len(),
        t1.elapsed().as_secs_f64() * 1000.0
    );
    Ok(if any_errors {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
