//! Owned regression fixtures whose expected results were produced by Saxon-HE
//! (bench/scripts/gen_fixtures.py). They let CI compare against the reference
//! implementation without the W3C corpora.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use xmloom::xdm::item::Item;
use xmloom::xml::parser::{parse_document, ParseOptions};
use xmloom::xml::serialize::{serialize, Method, SerParams};
use xmloom::xpath::eval::{Ctx, DynEnv};
use xmloom::xpath::parser::StaticContext;
use xmloom::xpath::XPath;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn eval_adaptive(expr: &str, doc: &Item) -> String {
    let mut sc = StaticContext::default();
    sc.namespaces.insert("x".into(), "urn:extra".into());
    let xp = match XPath::compile(expr, &sc) {
        Ok(x) => x,
        Err(e) if e.code_str().starts_with("XPST") => return "!ERR static".into(),
        Err(e) => return format!("!ERR {}", e.code_str()),
    };
    let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
    match xp.evaluate(&mut ctx, Some(doc.clone())) {
        Ok(v) => {
            let p = SerParams {
                method: Method::Adaptive,
                ..Default::default()
            };
            match serialize(&v, &p) {
                Ok(s) => s,
                Err(e) => format!("!ERR {}", e.code_str()),
            }
        }
        Err(e) => format!("!ERR {}", e.code_str()),
    }
}

#[test]
fn xpath_matches_saxon() {
    let dir = fixtures();
    let text = std::fs::read_to_string(dir.join("doc.xml")).unwrap();
    let doc = parse_document(
        &text,
        &ParseOptions {
            namespaces: true,
            ..Default::default()
        },
    )
    .unwrap();
    let doc = Item::Node(doc.root());
    let expected = std::fs::read_to_string(dir.join("xpath-expected.txt")).unwrap();
    let mut cases: Vec<(String, String)> = vec![];
    for line in expected.lines() {
        if let Some(e) = line.strip_prefix("=== ") {
            cases.push((e.to_string(), String::new()));
        } else if let Some(last) = cases.last_mut() {
            if !last.1.is_empty() || line.is_empty() && false {
                last.1.push('\n');
            }
            last.1.push_str(line);
        }
    }
    assert!(cases.len() > 300, "only {} cases parsed", cases.len());
    let mut failures = vec![];
    for (expr, want) in &cases {
        let got = eval_adaptive(expr, &doc);
        if got.trim_end() != want.trim_end() {
            failures.push(format!("{}\n   saxon:  {}\n   xmloom: {}", expr, want, got));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} expressions differ from Saxon:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

fn run_stylesheet(xsl: &Path) -> String {
    use xmloom::xml::tree::QName;
    use xmloom::xslt::{compile_stylesheet_file, Transform};
    let ss = match compile_stylesheet_file(xsl) {
        Ok(s) => s,
        Err(e) => return format!("!ERR {}", e.code_str()),
    };
    let mut t = Transform::new(ss);
    let src = xsl.with_extension("xml");
    if src.exists() {
        let text = std::fs::read_to_string(&src).unwrap();
        let d = parse_document(
            &text,
            &ParseOptions {
                namespaces: true,
                base_uri: Some(xmloom::uri::path_to_uri(&src)),
                ..Default::default()
            },
        )
        .unwrap();
        t.source = Some(Item::Node(d.root()));
    } else {
        t.initial_template = Some(QName::new(
            Some("xsl"),
            Some("http://www.w3.org/1999/XSL/Transform"),
            "initial-template",
        ));
    }
    match t.run().and_then(|r| r.serialize()) {
        Ok(s) => s,
        Err(e) => format!("!ERR {}", e.code_str()),
    }
}

/// HTML5 allows `<!DOCTYPE html>` in any case, with or without a newline after it.
fn normalise_doctype(s: &str) -> String {
    if s.len() > 15 && s[..15].eq_ignore_ascii_case("<!DOCTYPE html>") {
        format!("<!DOCTYPE html>{}", s[15..].trim_start_matches('\n'))
    } else {
        s.to_string()
    }
}

#[test]
fn xslt_matches_saxon() {
    let dir = fixtures().join("xslt");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "xsl"))
        .collect();
    names.sort();
    assert!(names.len() >= 20);
    let mut failures = vec![];
    for xsl in &names {
        let want = std::fs::read_to_string(xsl.with_extension("out")).unwrap();
        let got = run_stylesheet(xsl);
        if normalise_doctype(&got) != normalise_doctype(&want) {
            failures.push(format!(
                "{}\n   saxon:  {}\n   xmloom: {}",
                xsl.file_name().unwrap().to_string_lossy(),
                want,
                got
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} stylesheets differ from Saxon:\n{}",
        failures.len(),
        names.len(),
        failures.join("\n")
    );
}
