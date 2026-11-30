//! Python bindings for xmloom.

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use std::path::Path;
use std::rc::Rc;
use xmloom::xdm::atomic::Atomic;
use xmloom::xdm::item::Item;
use xmloom::xml::parser::{decode_bytes, parse_document, ParseOptions};
use xmloom::xml::serialize::{serialize, SerParams};
use xmloom::xml::tree::{Document, QName};
use xmloom::xpath::eval::{Ctx, DynEnv};
use xmloom::xpath::parser::StaticContext;
use xmloom::xpath::XPath;
use xmloom::xslt::{
    compile_stylesheet, compile_stylesheet_file, CompileOptions, Stylesheet, Transform,
};

fn perr(e: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

fn parse(xml: &str, base: Option<String>) -> PyResult<Rc<Document>> {
    let opts = ParseOptions {
        namespaces: true,
        base_uri: base,
        load_external: true,
        ..Default::default()
    };
    parse_document(xml, &opts).map_err(|e| PyValueError::new_err(e.to_string()))
}

fn load_path(path: &str) -> PyResult<Rc<Document>> {
    let b = std::fs::read(path).map_err(perr)?;
    let t = decode_bytes(&b).map_err(perr)?;
    parse(&t, Some(xmloom::uri::path_to_uri(Path::new(path))))
}

/// Result of a transformation.
#[pyclass(unsendable, module = "xmloom")]
pub struct TransformResult {
    #[pyo3(get)]
    output: String,
    #[pyo3(get)]
    messages: Vec<String>,
    /// list of (href, serialized output)
    #[pyo3(get)]
    secondary: Vec<(String, String)>,
}

#[pymethods]
impl TransformResult {
    fn __str__(&self) -> String {
        self.output.clone()
    }
    fn __repr__(&self) -> String {
        format!(
            "<TransformResult {} chars, {} messages, {} secondary>",
            self.output.len(),
            self.messages.len(),
            self.secondary.len()
        )
    }
}

/// A compiled XSLT 3.0 stylesheet.
#[pyclass(unsendable, module = "xmloom")]
pub struct Stylesheet_ {
    ss: Rc<Stylesheet>,
}

#[pymethods]
impl Stylesheet_ {
    /// Compile from source text (`text=`) or a file (`path=`).
    #[new]
    #[pyo3(signature = (text=None, path=None, base_uri=None))]
    fn new(text: Option<String>, path: Option<String>, base_uri: Option<String>) -> PyResult<Self> {
        let ss = match (text, path) {
            (Some(t), _) => compile_stylesheet(
                &t,
                &CompileOptions {
                    base_uri,
                    allow_file_access: true,
                    ..Default::default()
                },
            )
            .map_err(perr)?,
            (None, Some(p)) => compile_stylesheet_file(Path::new(&p)).map_err(perr)?,
            _ => return Err(PyValueError::new_err("provide text= or path=")),
        };
        Ok(Stylesheet_ { ss })
    }

    /// Run the stylesheet. `xml` is source text, `source_path` a file; `params` maps names to strings.
    #[pyo3(signature = (xml=None, source_path=None, params=None, initial_template=None, initial_mode=None))]
    fn transform(
        &self,
        xml: Option<String>,
        source_path: Option<String>,
        params: Option<&Bound<'_, PyDict>>,
        initial_template: Option<String>,
        initial_mode: Option<String>,
    ) -> PyResult<TransformResult> {
        let mut t = Transform::new(self.ss.clone());
        if let Some(x) = xml {
            t.source = Some(Item::Node(parse(&x, None)?.root()));
        } else if let Some(p) = source_path {
            t.source = Some(Item::Node(load_path(&p)?.root()));
        }
        if let Some(ps) = params {
            for (k, v) in ps.iter() {
                let k: String = k.extract()?;
                let v: String = v.str()?.extract()?;
                t.params.push((
                    QName::local(&k),
                    vec![Item::Atomic(Atomic::Untyped(Rc::from(v.as_str())))],
                ));
            }
        }
        if let Some(it) = initial_template {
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
        if let Some(m) = initial_mode {
            t.initial_mode = Some(QName::local(&m));
            t.initial_mode_set = true;
        }
        let r = t.run().map_err(perr)?;
        let output = r.serialize().map_err(perr)?;
        let mut secondary = vec![];
        for (h, items, sp) in &r.secondary {
            secondary.push((h.clone(), serialize(items, sp).map_err(perr)?));
        }
        Ok(TransformResult {
            output,
            messages: r.messages.clone(),
            secondary,
        })
    }
}

/// One validation finding (an SVRL failed-assert or successful-report).
#[pyclass(unsendable, module = "xmloom", get_all)]
#[derive(Clone)]
pub struct Finding {
    kind: String,
    id: Option<String>,
    flag: Option<String>,
    role: Option<String>,
    location: String,
    test: String,
    text: String,
}

#[pymethods]
impl Finding {
    fn __repr__(&self) -> String {
        format!(
            "<Finding {} [{}] {}>",
            self.id.clone().unwrap_or_default(),
            self.flag.clone().unwrap_or_else(|| "error".into()),
            self.text
        )
    }
}

/// Validation report.
#[pyclass(unsendable, module = "xmloom")]
pub struct Report {
    #[pyo3(get)]
    findings: Vec<Finding>,
    #[pyo3(get)]
    fired_rules: usize,
    #[pyo3(get)]
    svrl: String,
}

#[pymethods]
impl Report {
    /// True when no failed assertion is flagged as an error (warnings/information don't count).
    #[getter]
    fn valid(&self) -> bool {
        self.errors().is_empty()
    }
    #[getter]
    fn errors(&self) -> Vec<Finding> {
        self.findings
            .iter()
            .filter(|f| {
                f.kind == "failed-assert"
                    && !matches!(f.flag.as_deref(), Some("warning") | Some("information"))
            })
            .cloned()
            .collect()
    }
    #[getter]
    fn warnings(&self) -> Vec<Finding> {
        self.findings
            .iter()
            .filter(|f| f.flag.as_deref() == Some("warning"))
            .cloned()
            .collect()
    }
    fn __repr__(&self) -> String {
        format!(
            "<Report valid={} errors={} findings={}>",
            self.valid(),
            self.errors().len(),
            self.findings.len()
        )
    }
}

/// A compiled rule set: ISO Schematron, or a pre-compiled Schematron XSLT
/// (such as the official EN 16931 artefacts).
#[pyclass(unsendable, module = "xmloom")]
pub struct Validator {
    ss: Rc<Stylesheet>,
}

#[pymethods]
impl Validator {
    /// Compile a Schematron schema from a path or from text.
    #[staticmethod]
    #[pyo3(signature = (path=None, text=None, phase=None))]
    fn schematron(
        path: Option<String>,
        text: Option<String>,
        phase: Option<String>,
    ) -> PyResult<Self> {
        let opts = xmloom::schematron::SchematronOptions {
            phase,
            ..Default::default()
        };
        let c = match (path, text) {
            (Some(p), _) => {
                xmloom::schematron::compile_schematron_file(Path::new(&p), &opts).map_err(perr)?
            }
            (None, Some(t)) => xmloom::schematron::compile_schematron(&t, &opts).map_err(perr)?,
            _ => return Err(PyValueError::new_err("provide path= or text=")),
        };
        Ok(Validator { ss: c.stylesheet })
    }
    /// Use a pre-compiled validation stylesheet (XSLT producing SVRL).
    #[staticmethod]
    #[pyo3(signature = (path=None, text=None))]
    fn xslt(path: Option<String>, text: Option<String>) -> PyResult<Self> {
        let ss = match (path, text) {
            (Some(p), _) => compile_stylesheet_file(Path::new(&p)).map_err(perr)?,
            (None, Some(t)) => compile_stylesheet(&t, &CompileOptions::default()).map_err(perr)?,
            _ => return Err(PyValueError::new_err("provide path= or text=")),
        };
        Ok(Validator { ss })
    }
    /// Validate XML text (or a file with `path=`).
    #[pyo3(signature = (xml=None, path=None))]
    fn validate(&self, xml: Option<String>, path: Option<String>) -> PyResult<Report> {
        let d = match (xml, path) {
            (Some(x), _) => parse(&x, None)?,
            (None, Some(p)) => load_path(&p)?,
            _ => return Err(PyValueError::new_err("provide xml or path=")),
        };
        let r = xmloom::schematron::validate_with(&self.ss, &d).map_err(perr)?;
        let findings = r
            .findings
            .iter()
            .map(|f| Finding {
                kind: f.kind.to_string(),
                id: f.id.clone(),
                flag: f.flag.clone(),
                role: f.role.clone(),
                location: f.location.clone(),
                test: f.test.clone(),
                text: f.text.clone(),
            })
            .collect();
        Ok(Report {
            findings,
            fired_rules: r.fired_rules,
            svrl: r.svrl_string(),
        })
    }
}

fn to_py(py: Python<'_>, i: &Item) -> PyResult<PyObject> {
    Ok(match i {
        Item::Atomic(a) => match a {
            Atomic::Boolean(b) => b.into_pyobject(py)?.to_owned().into_any().unbind(),
            Atomic::Integer(v, _) => {
                if let Ok(x) = i64::try_from(*v) {
                    x.into_pyobject(py)?.into_any().unbind()
                } else {
                    v.to_string().into_pyobject(py)?.into_any().unbind()
                }
            }
            Atomic::Double(d) => d.into_pyobject(py)?.into_any().unbind(),
            Atomic::Float(f) => (*f as f64).into_pyobject(py)?.into_any().unbind(),
            Atomic::Decimal(_) => {
                let dec = py.import("decimal")?.getattr("Decimal")?;
                dec.call1((a.to_str().to_string(),))?.unbind()
            }
            other => other
                .to_str()
                .to_string()
                .into_pyobject(py)?
                .into_any()
                .unbind(),
        },
        Item::Node(n) => {
            let p = SerParams {
                omit_xml_declaration: true,
                ..Default::default()
            };
            match n.kind() {
                xmloom::xml::tree::NodeKind::Attribute | xmloom::xml::tree::NodeKind::Text => {
                    n.string_value().into_pyobject(py)?.into_any().unbind()
                }
                _ => serialize(&[i.clone()], &p)
                    .map_err(perr)?
                    .into_pyobject(py)?
                    .into_any()
                    .unbind(),
            }
        }
        Item::Array(a) => {
            let l = PyList::empty(py);
            for m in &a.members {
                let inner = PyList::empty(py);
                for x in m {
                    inner.append(to_py(py, x)?)?;
                }
                if m.len() == 1 {
                    l.append(inner.get_item(0)?)?;
                } else {
                    l.append(inner)?;
                }
            }
            l.into_any().unbind()
        }
        Item::Map(m) => {
            let d = PyDict::new(py);
            for (k, v) in &m.entries {
                let vals: Vec<PyObject> =
                    v.iter().map(|x| to_py(py, x)).collect::<PyResult<_>>()?;
                if vals.len() == 1 {
                    d.set_item(k.to_str().to_string(), vals.into_iter().next().unwrap())?;
                } else {
                    d.set_item(k.to_str().to_string(), vals)?;
                }
            }
            d.into_any().unbind()
        }
        Item::Function(_) => "<function>".into_pyobject(py)?.into_any().unbind(),
    })
}

/// Evaluate an XPath 3.1 expression; returns a list of Python values
/// (nodes come back as serialized XML strings).
#[pyfunction]
#[pyo3(signature = (expr, xml=None))]
fn xpath(py: Python<'_>, expr: &str, xml: Option<String>) -> PyResult<Vec<PyObject>> {
    let mut sc = StaticContext::default();
    let ctx_item = match xml {
        Some(x) => {
            let d = parse(&x, None)?;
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
        None => None,
    };
    let x = XPath::compile(expr, &sc).map_err(perr)?;
    let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
    let v = x.evaluate(&mut ctx, ctx_item).map_err(perr)?;
    v.iter().map(|i| to_py(py, i)).collect()
}

/// One-shot transformation: returns the serialized principal result.
#[pyfunction]
#[pyo3(signature = (xslt, xml=None, params=None))]
fn transform(
    xslt: &str,
    xml: Option<String>,
    params: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let s = Stylesheet_::new(Some(xslt.to_string()), None, None)?;
    Ok(s.transform(xml, None, params, None, None)?.output)
}

/// Generate the XSLT that xmloom compiles a Schematron schema into.
#[pyfunction]
fn schematron_to_xslt(sch: &str) -> PyResult<String> {
    xmloom::schematron::schematron_to_xslt(sch, &Default::default()).map_err(perr)
}

#[pymodule]
fn _xmloom(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Stylesheet_>()?;
    m.add_class::<TransformResult>()?;
    m.add_class::<Validator>()?;
    m.add_class::<Report>()?;
    m.add_class::<Finding>()?;
    m.add_function(wrap_pyfunction!(xpath, m)?)?;
    m.add_function(wrap_pyfunction!(transform, m)?)?;
    m.add_function(wrap_pyfunction!(schematron_to_xslt, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
