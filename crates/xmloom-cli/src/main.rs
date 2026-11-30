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
use xmloom::xslt::{
    compile_stylesheet_file, compile_stylesheet_file_with, PackageSource, Transform,
};

const USAGE: &str = "xmloom — XSLT 3.0, XPath 3.1 and Schematron

USAGE:
  xmloom -s:SOURCE -xsl:STYLESHEET [-o:OUTPUT] [-it[:NAME]] [-im:MODE] [NAME=VALUE ...] [?NAME=XPATH ...]
  xmloom xpath [-s:SOURCE] EXPRESSION
  xmloom schematron -sch:RULES.sch -s:DOCUMENT [-phase:PHASE] [--svrl] [--compile-only]
  xmloom validate --rules RULES.sch|RULES.xsl FILE.xml ...   (batch validation)
  xmloom einvoice [--profile en16931|peppol|xrechnung] [--format text|json] INVOICE.xml ...
  xmloom --version

Transform options follow Saxon's conventions: -s: source document, -xsl: stylesheet,
-o: output file (default stdout), -lib: library packages for xsl:use-package
(separate several with ';'), -it initial template (default xsl:initial-template),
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
        "einvoice" => return einvoice_cmd(&args[1..]),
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
    let mut libs: Vec<String> = vec![];
    for a in args {
        if let Some(v) = a.strip_prefix("-lib:") {
            libs.extend(v.split(';').filter(|x| !x.is_empty()).map(String::from));
        } else if let Some(v) = a.strip_prefix("-s:") {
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
    let packages = libs
        .iter()
        .map(|l| PackageSource::from_file(Path::new(l)).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let ss = compile_stylesheet_file_with(Path::new(&xsl), packages)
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

// ---------------------------------------------------------------------------
// einvoice: turnkey EN 16931 / Peppol BIS / XRechnung validation with official rules

const EN16931_SHA: &str = "b17b2695e5e3e021945c38658326b78a76f80f84";
const PEPPOL_SHA: &str = "38d693d71d28d813781323a6ca97324edcc4d239";
const XRECHNUNG_SHA: &str = "7e3ddbe224674427fd174a8406635708b0d50ed1";

struct RuleSource {
    id: &'static str,
    label: &'static str,
    repo: &'static str,
    sha: &'static str,
    /// main file plus any files it includes (paths relative to the repository)
    files: &'static [&'static str],
}

const SOURCES: &[RuleSource] = &[
    RuleSource {
        id: "en16931-ubl",
        label: "EN 16931 (CEN, UBL)",
        repo: "ConnectingEurope/eInvoicing-EN16931",
        sha: EN16931_SHA,
        files: &["ubl/xslt/EN16931-UBL-validation.xslt"],
    },
    RuleSource {
        id: "en16931-cii",
        label: "EN 16931 (CEN, CII)",
        repo: "ConnectingEurope/eInvoicing-EN16931",
        sha: EN16931_SHA,
        files: &["cii/xslt/EN16931-CII-validation.xslt"],
    },
    RuleSource {
        id: "peppol-ubl",
        label: "Peppol BIS Billing 3.0 (UBL)",
        repo: "OpenPEPPOL/peppol-bis-invoice-3",
        sha: PEPPOL_SHA,
        files: &["rules/sch/PEPPOL-EN16931-UBL.sch"],
    },
    RuleSource {
        id: "peppol-cii",
        label: "Peppol BIS Billing 3.0 (CII)",
        repo: "OpenPEPPOL/peppol-bis-invoice-3",
        sha: PEPPOL_SHA,
        files: &["rules/sch/PEPPOL-EN16931-CII.sch"],
    },
    RuleSource {
        id: "xrechnung-ubl",
        label: "XRechnung 3.0 (KoSIT, UBL)",
        repo: "itplr-kosit/xrechnung-schematron",
        sha: XRECHNUNG_SHA,
        files: &[
            "src/validation/schematron/ubl/XRechnung-UBL-validation.sch",
            "src/validation/schematron/common.sch",
        ],
    },
    RuleSource {
        id: "xrechnung-cii",
        label: "XRechnung 3.0 (KoSIT, CII)",
        repo: "itplr-kosit/xrechnung-schematron",
        sha: XRECHNUNG_SHA,
        files: &[
            "src/validation/schematron/cii/XRechnung-CII-validation.sch",
            "src/validation/schematron/common.sch",
        ],
    },
];

fn cache_dir() -> PathBuf {
    if let Ok(d) = std::env::var("XMLOOM_RULES_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("xmloom").join("rules")
}

/// Ensure a rule source is present locally; returns the path of its main file.
fn fetch_rules(src: &RuleSource, offline: bool) -> Result<PathBuf, String> {
    let root = cache_dir().join(format!("{}@{}", src.repo.replace('/', "_"), &src.sha[..12]));
    for f in src.files {
        let p = root.join(f);
        if p.exists() {
            continue;
        }
        if offline {
            return Err(format!(
                "{} rules are not cached ({}); run once without --offline",
                src.label,
                p.display()
            ));
        }
        let url = format!(
            "https://raw.githubusercontent.com/{}/{}/{}",
            src.repo, src.sha, f
        );
        eprintln!("fetching {}", url);
        let body = ureq::get(&url)
            .call()
            .map_err(|e| format!("downloading {}: {}", url, e))?
            .into_string()
            .map_err(|e| e.to_string())?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, body).map_err(|e| e.to_string())?;
    }
    Ok(root.join(src.files[0]))
}

fn einvoice_cmd(args: &[String]) -> Result<ExitCode, String> {
    let mut profile = "en16931".to_string();
    let mut format = "text".to_string();
    let mut offline = false;
    let mut files = vec![];
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                profile = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            "--format" => {
                format = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            "--offline" => offline = true,
            "--fetch-only" => files.push(String::from("--fetch-only")),
            a => files.push(a.to_string()),
        }
        i += 1;
    }
    let sets_for = |syntax: &str| -> Result<Vec<&'static RuleSource>, String> {
        let mut ids = vec![format!("en16931-{}", syntax)];
        match profile.as_str() {
            "en16931" => {}
            "peppol" => ids.push(format!("peppol-{}", syntax)),
            "xrechnung" => ids.push(format!("xrechnung-{}", syntax)),
            other => {
                return Err(format!(
                    "unknown profile '{}' (use en16931, peppol or xrechnung)",
                    other
                ))
            }
        }
        Ok(ids
            .iter()
            .map(|id| SOURCES.iter().find(|s| s.id == id).unwrap())
            .collect())
    };
    if files.iter().any(|f| f == "--fetch-only") {
        for syn in ["ubl", "cii"] {
            for s in sets_for(syn)? {
                fetch_rules(s, false)?;
            }
        }
        eprintln!("rules cached in {}", cache_dir().display());
        return Ok(ExitCode::SUCCESS);
    }
    if files.is_empty() {
        return Err("no invoice files given".into());
    }
    let mut compiled: std::collections::HashMap<
        &'static str,
        std::rc::Rc<xmloom::xslt::Stylesheet>,
    > = std::collections::HashMap::new();
    let mut any_errors = false;
    let mut json = vec![];
    for f in &files {
        let d = load_doc(f)?;
        let root = d
            .root()
            .children()
            .find(|c| c.kind() == xmloom::xml::tree::NodeKind::Element)
            .ok_or_else(|| format!("{}: empty document", f))?;
        let q = root.name().unwrap();
        let syntax = match (&*q.local, q.ns_str()) {
            ("Invoice", "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2")
            | ("CreditNote", "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2") => "ubl",
            (
                "CrossIndustryInvoice",
                "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100",
            ) => "cii",
            _ => {
                return Err(format!(
                    "{}: not a UBL Invoice/CreditNote or CII CrossIndustryInvoice ({})",
                    f,
                    q.eqname()
                ))
            }
        };
        let mut per_set = vec![];
        let mut errors = 0;
        let mut others = 0;
        for src in sets_for(syntax)? {
            let ss = match compiled.get(src.id) {
                Some(s) => s.clone(),
                None => {
                    let path = fetch_rules(src, offline)?;
                    let ss = if path.extension().map(|e| e == "sch").unwrap_or(false) {
                        xmloom::schematron::compile_schematron_file(&path, &Default::default())
                            .map_err(|e| e.to_string())?
                            .stylesheet
                    } else {
                        compile_stylesheet_file(&path).map_err(|e| e.to_string())?
                    };
                    compiled.insert(src.id, ss.clone());
                    ss
                }
            };
            let r =
                xmloom::schematron::validate_with(&ss, &d).map_err(|e| format!("{}: {}", f, e))?;
            let e = r.errors().count();
            errors += e;
            others += r.findings.len() - e;
            per_set.push((src, r));
        }
        if errors > 0 {
            any_errors = true;
        }
        if format == "json" {
            let sets: Vec<String> = per_set
                .iter()
                .map(|(src, r)| {
                    let fs: Vec<String> = r.findings.iter().map(|x| format!("{{\"kind\":{:?},\"id\":{:?},\"flag\":{:?},\"location\":{:?},\"text\":{:?}}}", x.kind, x.id.clone().unwrap_or_default(), x.flag.clone().unwrap_or_default(), x.location, x.text)).collect();
                    format!("{{\"ruleset\":{:?},\"findings\":[{}]}}", src.id, fs.join(","))
                })
                .collect();
            json.push(format!(
                "{{\"file\":{:?},\"syntax\":{:?},\"valid\":{},\"errors\":{},\"rulesets\":[{}]}}",
                f,
                syntax,
                errors == 0,
                errors,
                sets.join(",")
            ));
        } else {
            println!(
                "{}: {} ({}) — {} error(s), {} warning/info",
                f,
                if errors == 0 { "VALID" } else { "INVALID" },
                syntax.to_uppercase(),
                errors,
                others
            );
            for (src, r) in &per_set {
                if r.findings.is_empty() {
                    continue;
                }
                println!("  {}", src.label);
                for x in &r.findings {
                    println!(
                        "    [{}] {} {}",
                        x.flag.clone().unwrap_or_else(|| "error".into()),
                        x.id.clone().unwrap_or_default(),
                        x.text
                    );
                }
            }
        }
    }
    if format == "json" {
        println!("[{}]", json.join(",\n"));
    }
    Ok(if any_errors {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
