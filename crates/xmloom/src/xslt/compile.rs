//! Stylesheet compiler: modules, declarations, instructions.

use super::pattern::*;
use super::*;
use crate::error::*;
use crate::xdm::atomic::{Atomic, XS};
use crate::xdm::item::{Item, Seq};
use crate::xdm::types::*;
use crate::xml::parser::{decode_bytes, parse_document, ParseOptions};
use crate::xml::serialize::{method_from_str, Method, SerParams};
use crate::xml::tree::*;
use crate::xpath::eval::{Ctx, DynEnv, GlobalSlot};
use crate::xpath::parser::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

/// A library package available to xsl:use-package
#[derive(Clone, Default)]
pub struct PackageSource {
    pub name: String,
    pub version: String,
    pub text: String,
    pub base_uri: Option<String>,
}

#[derive(Clone, Default)]
pub struct CompileOptions {
    pub packages: Vec<PackageSource>,
    pub base_uri: Option<String>,
    pub static_params: Vec<(QName, Seq)>,
    /// in-memory modules for xsl:include/import (uri -> text)
    pub modules: HashMap<String, String>,
    pub allow_file_access: bool,
}

fn serr<T>(code: &str, msg: impl Into<String>) -> XResult<T> {
    Err(XError::new(code, msg))
}

fn read_module(path: &std::path::Path) -> XResult<String> {
    let bytes = std::fs::read(path).map_err(|e| {
        XError::new(
            "XTSE0165",
            format!("Cannot read stylesheet {}: {}", path.display(), e),
        )
    })?;
    decode_bytes(&bytes).map_err(|e| XError::new("XTSE0165", e))
}

impl PackageSource {
    /// Load a library package from a file, taking its name and
    /// package-version from the xsl:package element.
    pub fn from_file(path: &std::path::Path) -> XResult<PackageSource> {
        let text = read_module(path)?;
        let base_uri = crate::uri::path_to_uri(path);
        let d = parse_document(
            &text,
            &ParseOptions {
                namespaces: true,
                base_uri: Some(base_uri.clone()),
                ..Default::default()
            },
        )
        .map_err(|e| XError::new("XTSE0165", format!("{}: {}", path.display(), e)))?;
        let root = d
            .root()
            .children()
            .find(|c| c.kind() == NodeKind::Element)
            .ok_or_else(|| XError::new("XTSE0165", format!("{}: empty package", path.display())))?;
        Ok(PackageSource {
            name: root
                .attr_value("name")
                .map(|v| v.to_string())
                .unwrap_or_default(),
            version: root
                .attr_value("package-version")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "1".into()),
            text,
            base_uri: Some(base_uri),
        })
    }
}

pub fn compile_stylesheet_file(path: &std::path::Path) -> XResult<Rc<Stylesheet>> {
    compile_stylesheet_file_with(path, vec![])
}

/// Compile a stylesheet file with library packages available to xsl:use-package.
pub fn compile_stylesheet_file_with(
    path: &std::path::Path,
    packages: Vec<PackageSource>,
) -> XResult<Rc<Stylesheet>> {
    let text = read_module(path)?;
    let opts = CompileOptions {
        base_uri: Some(crate::uri::path_to_uri(path)),
        allow_file_access: true,
        packages,
        ..Default::default()
    };
    compile_stylesheet(&text, &opts)
}

struct Decl {
    elem: NodeRef,
    prec: i32,
    module: usize,
}

struct Builder<'a> {
    opts: &'a CompileOptions,
    decls: Vec<Decl>,
    counter: i32,
    stack: Vec<String>,
    modules: Vec<String>,
    static_vals: HashMap<QName, Seq>,
    static_decl: HashMap<QName, i32>,
    sc_cache: HashMap<(u64, u32), Rc<StaticContext>>,
    globals: HashMap<QName, usize>,
    user_fns: HashMap<(QName, usize), usize>,
    ns_alias: HashMap<String, (String, String)>,
    named_templates: HashSet<QName>,
    attr_set_names: HashSet<QName>,
    version: f64,
    accumulator_names: HashSet<QName>,
    mode_names: HashSet<QName>,
    module_imports: Vec<Vec<usize>>,
    /// modes referenced by apply-templates (None = unnamed)
    used_modes: Vec<Option<QName>>,
    declared_modes: bool,
    // ---- packages ----
    doc_pkg: HashMap<u64, usize>,
    pkg_stack: Vec<usize>,
    pkgs: Vec<PkgInfo>,
    /// use-package element (doc id, idx) -> used package instance
    use_target: HashMap<(u64, u32), usize>,
    pkg_fns: Vec<Rc<HashMap<(QName, usize), usize>>>,
    pkg_globals: Vec<Rc<HashMap<QName, usize>>>,
    pkg_templates: Vec<HashMap<QName, QName>>,
    pkg_modes: Vec<HashMap<Option<QName>, Option<QName>>>,
    /// override declaration (doc id, idx) -> mangled name of the overridden component (with arity for functions)
    original_of: HashMap<(u64, u32), (QName, usize)>,
    vis_of: HashMap<(u64, u32), Vis>,
}

struct PkgInfo {
    is_package: bool,
    uses: Vec<(usize, NodeRef)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Vis {
    Public,
    Private,
    Final,
    Abstract,
    Hidden,
}

fn parse_vis(v: &str) -> Option<Vis> {
    Some(match v.trim() {
        "public" => Vis::Public,
        "private" => Vis::Private,
        "final" => Vis::Final,
        "abstract" => Vis::Abstract,
        "hidden" => Vis::Hidden,
        _ => return None,
    })
}

/// Name of a component private to package instance `pkg` (pkg 0 keeps plain names)
pub fn mangle(pkg: usize, q: &QName) -> QName {
    if pkg == 0 {
        return q.clone();
    }
    QName::new(
        q.prefix.as_deref(),
        Some(&format!("xmloom-pkg:{}:{}", pkg, q.ns_str())),
        &q.local,
    )
}

/// Compare package versions: numeric parts (trailing zeros ignored), then release > pre-release
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |x: &str| -> (Vec<u64>, Option<String>) {
        let x = x.trim();
        let (num, pre) = match x.find('-') {
            Some(i) => (&x[..i], Some(x[i + 1..].to_string())),
            None => (x, None),
        };
        let mut parts: Vec<u64> = num.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        while parts.len() > 1 && *parts.last().unwrap() == 0 {
            parts.pop();
        }
        (parts, pre)
    };
    let (na, pa) = split(a);
    let (nb, pb) = split(b);
    na.cmp(&nb).then_with(|| match (pa, pb) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    })
}

fn version_matches(spec: &str, v: &str) -> bool {
    use std::cmp::Ordering::*;
    for alt in spec.split(',') {
        let a = alt.trim();
        if let Some((lo, hi)) = a.split_once("to") {
            let (lo, hi) = (lo.trim(), hi.trim());
            let lo_ok = lo.is_empty() || version_cmp(v, lo) != Less;
            let hi_ok = hi.is_empty() || version_cmp(v, hi) != Greater || {
                // "to 2.0" also admits 2.0.x
                let hv: Vec<&str> = hi.split('.').collect();
                let vv: Vec<&str> = v.split(['.', '-']).collect();
                vv.len() > hv.len() && vv[..hv.len()] == hv[..]
            };
            if lo_ok && hi_ok {
                return true;
            }
            continue;
        }
        if a.ends_with('+') && version_cmp(v, a.trim_end_matches('+')) != Less {
            return true;
        }
        if version_matches_old(a, v) {
            return true;
        }
    }
    false
}

fn version_matches_old(spec: &str, v: &str) -> bool {
    let norm = |x: &str| -> Vec<u64> {
        let mut parts: Vec<u64> = x
            .trim()
            .split(['.', '-'])
            .filter_map(|p| p.parse().ok())
            .collect();
        while parts.len() > 1 && *parts.last().unwrap() == 0 {
            parts.pop();
        }
        parts
    };
    for alt in spec.split(',') {
        let a = alt.trim();
        if a == "*" || a.is_empty() {
            return true;
        }
        if let Some(pfx) = a.strip_suffix(".*") {
            let pv = norm(pfx);
            let vv = norm(v);
            if vv.len() >= pv.len() && vv[..pv.len()] == pv[..] || norm(v) == pv {
                return true;
            }
            continue;
        }
        if let Some(lo) = a.strip_suffix('+') {
            if norm(v) >= norm(lo) {
                return true;
            }
            continue;
        }
        if let Some((lo, hi)) = a.split_once(" to ") {
            let vv = norm(v);
            let lo_ok = lo.trim().is_empty() || vv >= norm(lo);
            let hiv = norm(hi);
            let hi_ok = vv <= hiv || (vv.len() > hiv.len() && vv[..hiv.len()] == hiv[..]);
            if lo_ok && hi_ok {
                return true;
            }
            continue;
        }
        if norm(a) == norm(v) {
            return true;
        }
    }
    false
}

fn is_xsl(e: &NodeRef, local: &str) -> bool {
    e.kind() == NodeKind::Element && e.name_ref().map(|q| q.is(XSL, local)).unwrap_or(false)
}

fn xsl_local(e: &NodeRef) -> Option<Rc<str>> {
    if e.kind() != NodeKind::Element {
        return None;
    }
    let q = e.name_ref()?;
    if q.ns_str() == XSL {
        Some(q.local.clone())
    } else {
        None
    }
}

fn elem_children(e: &NodeRef) -> Vec<NodeRef> {
    e.children()
        .filter(|c| c.kind() == NodeKind::Element)
        .collect()
}

thread_local! {
    /// static variables visible while compiling (for shadow attributes)
    static STATIC_VALS: std::cell::RefCell<HashMap<QName, Seq>> = std::cell::RefCell::new(HashMap::new());
}

fn get_attr(e: &NodeRef, name: &str) -> Option<String> {
    if e.name_ref().map(|q| q.ns_str() == XSL).unwrap_or(false) {
        if let Some(sv) = e.attr_value(&format!("_{}", name)) {
            if let Ok(v) = eval_shadow_static(&sv, e) {
                return Some(v);
            }
        }
    }
    e.attr_value(name).map(|v| v.to_string())
}

fn eval_shadow_static(s: &str, e: &NodeRef) -> XResult<String> {
    let vals = STATIC_VALS.with(|v| v.borrow().clone());
    let mut sc = StaticContext::default();
    sc.namespaces.clear();
    for (p, u) in e.in_scope_namespaces() {
        if !p.is_empty() {
            sc.namespaces.insert(p.to_string(), u.to_string());
        }
    }
    sc.namespaces.insert("xml".into(), XML_NS.into());
    sc.xslt = true;
    let mut g = HashMap::new();
    let mut slots = vec![];
    for (i, (q, v)) in vals.iter().enumerate() {
        g.insert(q.clone(), i);
        slots.push(GlobalSlot::Done(Rc::new(v.clone())));
    }
    sc.globals = Rc::new(g);
    let mut scope = VarScope::new();
    let parts = parse_avt(s, &sc, &mut scope, false)?;
    let mut out = String::new();
    let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
    ctx.globals = slots;
    ctx.set_frame_size(scope.frame_size());
    for p in parts {
        match p {
            AvtPart::Lit(l) => out.push_str(&l),
            AvtPart::Expr(x) => {
                let v = ctx.eval(&x)?;
                let strs: Vec<String> = crate::xpath::eval::atomize(&v)?
                    .iter()
                    .map(|a| a.to_str().to_string())
                    .collect();
                out.push_str(&strs.join(" "));
            }
        }
    }
    Ok(out)
}

fn is_preserved(e: &NodeRef) -> bool {
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            if let Some(a) = n.attribute(XML_NS, "space") {
                return &*a.value() == "preserve";
            }
        }
        cur = n.parent();
    }
    false
}

fn parse_yes_no(v: &str, attr: &str) -> XResult<bool> {
    match v.trim() {
        "yes" | "true" | "1" => Ok(true),
        "no" | "false" | "0" => Ok(false),
        _ => serr(
            "XTSE0020",
            format!(
                "Invalid value '{}' for attribute {} (expected yes/no)",
                v, attr
            ),
        ),
    }
}

pub fn compile_stylesheet(text: &str, opts: &CompileOptions) -> XResult<Rc<Stylesheet>> {
    let mut b = Builder {
        opts,
        decls: vec![],
        counter: 0,
        stack: vec![],
        modules: vec![],
        static_vals: HashMap::new(),
        static_decl: HashMap::new(),
        sc_cache: HashMap::new(),
        globals: HashMap::new(),
        user_fns: HashMap::new(),
        ns_alias: HashMap::new(),
        named_templates: HashSet::new(),
        attr_set_names: HashSet::new(),
        version: 3.0,
        accumulator_names: HashSet::new(),
        mode_names: HashSet::new(),
        module_imports: vec![],
        used_modes: vec![],
        declared_modes: false,
        doc_pkg: HashMap::new(),
        pkg_stack: vec![0],
        pkgs: vec![],
        use_target: HashMap::new(),
        pkg_fns: vec![],
        pkg_globals: vec![],
        pkg_templates: vec![],
        pkg_modes: vec![],
        original_of: HashMap::new(),
        vis_of: HashMap::new(),
    };
    STATIC_VALS.with(|sv| sv.borrow_mut().clear());
    for (q, v) in &opts.static_params {
        b.static_vals.insert(q.clone(), v.clone());
        STATIC_VALS.with(|sv| sv.borrow_mut().insert(q.clone(), v.clone()));
    }
    let root = b.load_module_text(text, opts.base_uri.clone())?;
    b.pkgs.push(PkgInfo {
        is_package: is_xsl(&root, "package"),
        uses: vec![],
    });
    b.gather(&root, opts.base_uri.clone().unwrap_or_default())?;
    b.build()
}

impl<'a> Builder<'a> {
    /// Name-match for xsl:expose / xsl:accept tokens
    fn names_match(tok: &str, e: &NodeRef, name: &QName, arity: Option<usize>) -> bool {
        let (t, ar) = match tok.rsplit_once('#') {
            Some((a, b)) if b.chars().all(|c| c.is_ascii_digit()) => (a, b.parse::<usize>().ok()),
            _ => (tok, None),
        };
        if let (Some(want), Some(have)) = (ar, arity) {
            if want != have {
                return false;
            }
        }
        if t == "*" {
            return true;
        }
        if let Some(pfx) = t.strip_suffix(":*") {
            return e
                .lookup_prefix(pfx)
                .map(|u| *u == *name.ns_str())
                .unwrap_or(false);
        }
        if let Some(l) = t.strip_prefix("*:") {
            return *name.local == *l;
        }
        if let Some(rest) = t.strip_prefix("Q{") {
            if let Some((u, l)) = rest.split_once('}') {
                return name.ns_str() == u && (l == "*" || *name.local == *l);
            }
        }
        let (p, l) = match t.split_once(':') {
            Some((p, l)) => (p, l),
            None => ("", t),
        };
        let u = if p.is_empty() {
            None
        } else {
            e.lookup_prefix(p)
        };
        if !p.is_empty() && u.is_none() {
            return false;
        }
        *name.local == *l && name.ns_str() == u.as_deref().unwrap_or("")
    }

    /// Compute visibility of every component and per-package name maps (plain -> mangled).
    fn package_maps(
        &mut self,
        decls: &[Decl],
    ) -> XResult<(
        Vec<HashMap<(char, QName, usize), (QName, usize)>>,
        HashMap<(u64, u32), Vis>,
    )> {
        let n = self.pkgs.len();
        struct C {
            kind: char,
            pkg: usize,
            name: QName,
            arity: usize,
            vis: Vis,
            ov: Option<usize>,
            elem: NodeRef,
        }
        let mut comps: Vec<C> = vec![];
        let mut expose: Vec<Vec<NodeRef>> = vec![vec![]; n];
        for d in decls {
            if is_xsl(&d.elem, "expose") {
                let pkg = self.pkg_of(&d.elem);
                expose[pkg].push(d.elem.clone());
            }
        }
        for d in decls {
            let e = &d.elem;
            let pkg = self.pkg_of(e);
            if is_xsl(e, "expose") {
                continue;
            }
            let kind = match xsl_local(e).as_deref() {
                Some("function") => 'f',
                Some("template") if get_attr(e, "name").is_some() => 't',
                Some("variable") | Some("param") => 'v',
                Some("attribute-set") => 'a',
                Some("mode") if get_attr(e, "name").is_some() => 'm',
                _ => continue,
            };
            let sc = self.static_sc(e);
            let name = resolve_qname(&get_attr(e, "name").unwrap_or_default(), &sc, false)?;
            let arity = if kind == 'f' {
                elem_children(e)
                    .iter()
                    .filter(|c| is_xsl(c, "param"))
                    .count()
            } else {
                0
            };
            let explicit = get_attr(e, "visibility").and_then(|v| parse_vis(&v));
            let ov = self.override_target(e);
            let vis = match explicit {
                Some(v) => v,
                None => {
                    let mut v = if self.pkgs[pkg].is_package && kind != 'v'
                        || self.pkgs[pkg].is_package && kind == 'v'
                    {
                        Vis::Private
                    } else {
                        Vis::Public
                    };
                    if ov.is_none() {
                        let kname = match kind {
                            'f' => "function",
                            't' => "template",
                            'v' => "variable",
                            'a' => "attribute-set",
                            _ => "mode",
                        };
                        for ex in &expose[pkg] {
                            let comp = get_attr(ex, "component").unwrap_or_default();
                            if comp != kname && comp != "*" {
                                continue;
                            }
                            let names = get_attr(ex, "names").unwrap_or_default();
                            if names.split_whitespace().any(|t| {
                                Self::names_match(
                                    t,
                                    ex,
                                    &name,
                                    if kind == 'f' { Some(arity) } else { None },
                                )
                            }) {
                                if let Some(nv) =
                                    get_attr(ex, "visibility").and_then(|x| parse_vis(&x))
                                {
                                    v = nv;
                                }
                            }
                        }
                    }
                    v
                }
            };
            if kind == 'v' && is_xsl(e, "param") && matches!(vis, Vis::Abstract) {
                return serr("XTSE3040", "A stylesheet parameter cannot be abstract");
            }
            comps.push(C {
                kind,
                pkg,
                name,
                arity,
                vis,
                ov,
                elem: e.clone(),
            });
        }
        // expose names must match something when not wildcards (XTSE3020)
        for (pkg, exs) in expose.iter().enumerate() {
            for ex in exs {
                let comp = get_attr(ex, "component").unwrap_or_default();
                for t in get_attr(ex, "names").unwrap_or_default().split_whitespace() {
                    if t.contains('*') {
                        continue;
                    }
                    let kind = match comp.as_str() {
                        "function" => 'f',
                        "template" => 't',
                        "variable" => 'v',
                        "attribute-set" => 'a',
                        "mode" => 'm',
                        _ => continue,
                    };
                    if !comps.iter().any(|c| {
                        c.pkg == pkg
                            && c.kind == kind
                            && c.ov.is_none()
                            && Self::names_match(
                                t,
                                ex,
                                &c.name,
                                if kind == 'f' { Some(c.arity) } else { None },
                            )
                    }) {
                        return serr(
                            "XTSE3020",
                            format!("xsl:expose names '{}' but no such component exists", t),
                        );
                    }
                }
            }
        }
        let mut maps: Vec<HashMap<(char, QName, usize), (QName, usize)>> = vec![HashMap::new(); n];
        let mut vis_of: HashMap<(u64, u32), Vis> = HashMap::new();
        for c in &comps {
            vis_of.insert((c.elem.doc.id, c.elem.idx), c.vis);
            maps[c.pkg].insert(
                (c.kind, c.name.clone(), c.arity),
                (mangle(c.pkg, &c.name), c.arity),
            );
        }
        // exports: components visible to users of a package (own public + re-exported accepted)
        // (kind, name, arity) -> (mangled target, visibility)
        let mut exports: Vec<HashMap<(char, QName, usize), (QName, Vis)>> = vec![HashMap::new(); n];
        for c in comps.iter().filter(|c| c.ov.is_none()) {
            if matches!(c.vis, Vis::Public | Vis::Final | Vis::Abstract) {
                exports[c.pkg].insert(
                    (c.kind, c.name.clone(), c.arity),
                    (mangle(c.pkg, &c.name), c.vis),
                );
            }
        }
        // process users after the packages they use (instances are numbered in discovery order)
        for p in (0..n).rev() {
            let uses: Vec<(usize, NodeRef)> = self.pkgs[p].uses.clone();
            for (q, use_el) in uses {
                let accepts: Vec<NodeRef> = elem_children(&use_el)
                    .into_iter()
                    .filter(|a| is_xsl(a, "accept"))
                    .collect();
                let items: Vec<((char, QName, usize), (QName, Vis))> = exports[q]
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for ((kind, cname, arity), (target, vis)) in items {
                    let kname = match kind {
                        'f' => "function",
                        't' => "template",
                        'v' => "variable",
                        'a' => "attribute-set",
                        _ => "mode",
                    };
                    let mut acc_vis = match vis {
                        Vis::Abstract => Vis::Abstract,
                        _ => Vis::Private,
                    };
                    let mut explicitly = false;
                    for a in &accepts {
                        let comp = get_attr(a, "component").unwrap_or_default();
                        if comp != kname && comp != "*" {
                            continue;
                        }
                        if get_attr(a, "names")
                            .unwrap_or_default()
                            .split_whitespace()
                            .any(|t| {
                                Self::names_match(
                                    t,
                                    a,
                                    &cname,
                                    if kind == 'f' { Some(arity) } else { None },
                                )
                            })
                        {
                            if let Some(v) = get_attr(a, "visibility").and_then(|x| parse_vis(&x)) {
                                if v == Vis::Abstract && vis != Vis::Abstract {
                                    return serr(
                                        "XTSE3040",
                                        "xsl:accept cannot make a component abstract",
                                    );
                                }
                                if vis == Vis::Final && v == Vis::Public {
                                    acc_vis = Vis::Final;
                                } else {
                                    acc_vis = v;
                                }
                                explicitly = true;
                            }
                        }
                    }
                    let _ = explicitly;
                    if acc_vis == Vis::Hidden {
                        continue;
                    }
                    let key = (kind, cname.clone(), arity);
                    let overridden = comps.iter().any(|o| {
                        o.pkg == p
                            && o.ov == Some(q)
                            && o.kind == kind
                            && o.name == cname
                            && o.arity == arity
                    });
                    if overridden {
                        continue;
                    }
                    if let Some(existing) = maps[p].get(&key) {
                        if existing.0 != target {
                            if kind != 'm' {
                                return serr(
                                    "XTSE3050",
                                    format!(
                                        "Component {} conflicts with a component of a used package",
                                        cname.lexical()
                                    ),
                                );
                            }
                            continue;
                        }
                    }
                    maps[p].insert(key.clone(), (target.clone(), arity));
                    if matches!(acc_vis, Vis::Public | Vis::Final | Vis::Abstract) {
                        exports[p].insert(key, (target, acc_vis));
                    }
                }
            }
        }
        // overrides rebind every reference to the overridden component
        for o in comps.iter().filter(|c| c.ov.is_some()) {
            let q = o.ov.unwrap();
            let key = (o.kind, o.name.clone(), o.arity);
            let (orig, ovis) = match exports[q].get(&key) {
                Some((t, v)) => (t.clone(), *v),
                None => {
                    let private = comps.iter().any(|c| {
                        c.pkg == q && c.kind == o.kind && c.name == o.name && c.arity == o.arity
                    });
                    return serr(
                        if private { "XTSE3060" } else { "XTSE3058" },
                        format!(
                            "xsl:override: no overridable component {} in the used package",
                            o.name.lexical()
                        ),
                    );
                }
            };
            if !matches!(ovis, Vis::Public | Vis::Abstract) {
                return serr(
                    "XTSE3060",
                    format!(
                        "Component {} cannot be overridden (visibility {:?})",
                        o.name.lexical(),
                        ovis
                    ),
                );
            }
            let mangled = (mangle(o.pkg, &o.name), o.arity);
            for m in maps.iter_mut() {
                for v in m.values_mut() {
                    if v.0 == orig && v.1 == o.arity {
                        *v = mangled.clone();
                    }
                }
            }
            maps[o.pkg].insert(key, mangled);
            self.original_of
                .insert((o.elem.doc.id, o.elem.idx), (orig, o.arity));
        }
        // abstract components left un-overridden in the top-level package (XTSE3080)
        for c in comps
            .iter()
            .filter(|c| c.vis == Vis::Abstract && c.ov.is_none())
        {
            if c.pkg == 0 {
                return serr(
                    "XTSE3080",
                    format!(
                        "Top-level package contains abstract component {}",
                        c.name.lexical()
                    ),
                );
            }
        }
        Ok((maps, vis_of))
    }

    /// The top-level declaration (child of xsl:override) enclosing e, if any
    fn override_decl(&self, e: &NodeRef) -> Option<NodeRef> {
        let mut cur = Some(e.clone());
        while let Some(n) = cur {
            if let Some(p) = n.parent() {
                if is_xsl(&p, "override") {
                    return Some(n);
                }
            }
            cur = n.parent();
        }
        None
    }

    fn resolve_mode(&self, e: &NodeRef, m: Option<QName>) -> Option<QName> {
        let p = match self.override_decl(e).and_then(|d| self.override_target(&d)) {
            Some(q) => q,
            None => self.pkg_of(e),
        };
        if let Some(mm) = self.pkg_modes.get(p).and_then(|map| map.get(&m)) {
            return mm.clone();
        }
        if p == 0 {
            return m;
        }
        Some(mangle(p, &m.unwrap_or_else(|| QName::local("#unnamed"))))
    }

    fn is_abstract(&self, e: &NodeRef) -> bool {
        self.vis_of.get(&(e.doc.id, e.idx)) == Some(&Vis::Abstract)
    }

    fn pkg_of(&self, e: &NodeRef) -> usize {
        *self.doc_pkg.get(&e.doc.id).unwrap_or(&0)
    }

    /// For a declaration inside xsl:override: the package instance being overridden
    fn override_target(&self, e: &NodeRef) -> Option<usize> {
        let ov = e.parent()?;
        if !is_xsl(&ov, "override") {
            return None;
        }
        let up = ov.parent()?;
        self.use_target.get(&(up.doc.id, up.idx)).copied()
    }

    fn load_module_text(&mut self, text: &str, base: Option<String>) -> XResult<NodeRef> {
        let popts = ParseOptions {
            base_uri: base.clone(),
            namespaces: true,
            load_external: self.opts.allow_file_access,
            ..Default::default()
        };
        let doc = parse_document(text, &popts).map_err(|e| {
            XError::new("XTSE0010", format!("Stylesheet is not well-formed: {}", e))
        })?;
        let cur = *self.pkg_stack.last().unwrap_or(&0);
        self.doc_pkg.insert(doc.id, cur);
        let root = doc
            .root()
            .children()
            .find(|c| c.kind() == NodeKind::Element)
            .ok_or_else(|| XError::new("XTSE0010", "Stylesheet has no document element"))?;
        Ok(root)
    }

    fn load_module(&mut self, href: &str, base: &str) -> XResult<(NodeRef, String)> {
        let abs = crate::uri::resolve(href, base).unwrap_or_else(|| href.to_string());
        if let Some(t) = self
            .opts
            .modules
            .get(&abs)
            .or_else(|| self.opts.modules.get(href))
        {
            let t = t.clone();
            let r = self.load_module_text(&t, Some(abs.clone()))?;
            return Ok((r, abs));
        }
        let path = crate::uri::to_file_path(&abs)
            .ok_or_else(|| XError::new("XTSE0165", format!("Cannot load module {}", abs)))?;
        let bytes = std::fs::read(&path)
            .map_err(|e| XError::new("XTSE0165", format!("Cannot load module {}: {}", abs, e)))?;
        let text = decode_bytes(&bytes).map_err(|e| XError::new("XTSE0165", e))?;
        let r = self.load_module_text(&text, Some(abs.clone()))?;
        Ok((r, abs))
    }

    /// Process a module: returns its module index
    fn gather(&mut self, root: &NodeRef, uri: String) -> XResult<usize> {
        if self.stack.contains(&uri) && !uri.is_empty() {
            return serr("XTSE0210", format!("Recursive import of {}", uri));
        }
        super::syntax::check_module(root)?;
        self.stack.push(uri.clone());
        let module = self.modules.len();
        self.modules.push(uri.clone());
        self.module_imports.push(vec![]);
        let mut own: Vec<NodeRef> = vec![];
        let is_ss =
            is_xsl(root, "stylesheet") || is_xsl(root, "transform") || is_xsl(root, "package");
        if !is_ss {
            // simplified stylesheet
            if root.attribute(XSL, "version").is_none() {
                if root.name_ref().map(|q| q.ns_str() == XSL).unwrap_or(false) {
                    return serr(
                        "XTSE0010",
                        format!(
                            "Invalid stylesheet document element xsl:{}",
                            root.local_name()
                        ),
                    );
                }
                return serr("XTSE0150", "A literal result element used as a stylesheet must have an xsl:version attribute");
            }
            own.push(root.clone());
        } else {
            if root.attribute("", "version").is_none() {
                return serr("XTSE0010", "xsl:stylesheet requires a version attribute");
            }
            if module == 0 {
                let dflt = is_xsl(root, "package");
                self.declared_modes = get_attr(root, "declared-modes")
                    .map(|v| matches!(v.trim(), "yes" | "true" | "1"))
                    .unwrap_or(dflt);
            }
            if let Some(v) = get_attr(root, "version") {
                if let Ok(f) = v.trim().parse::<f64>() {
                    if module == 0 {
                        self.version = f;
                    }
                } else {
                    return serr("XTSE0110", format!("Invalid version '{}'", v));
                }
            }
            self.collect_own(root, &mut own, &uri, module)?;
        }
        let p = self.counter;
        self.counter += 1;
        for e in own {
            self.decls.push(Decl {
                elem: e,
                prec: p,
                module,
            });
        }
        self.stack.pop();
        Ok(module)
    }

    fn collect_own(
        &mut self,
        root: &NodeRef,
        own: &mut Vec<NodeRef>,
        uri: &str,
        module: usize,
    ) -> XResult<()> {
        let mut seen_non_import = false;
        for c in root.children() {
            if c.kind() == NodeKind::Text {
                if !c.value().trim().is_empty() {
                    return serr(
                        "XTSE0120",
                        "Text is not allowed at the top level of a stylesheet",
                    );
                }
                continue;
            }
            if c.kind() != NodeKind::Element {
                continue;
            }
            if !self.use_when(&c)? {
                continue;
            }
            let base = c.base_uri().unwrap_or_else(|| uri.to_string());
            match xsl_local(&c).as_deref() {
                Some("import") => {
                    if seen_non_import && !is_xsl(root, "package") {
                        return serr("XTSE0200", "xsl:import must come before other declarations");
                    }
                    let href = get_attr(&c, "href")
                        .ok_or_else(|| XError::new("XTSE0010", "xsl:import requires href"))?;
                    let (r, abs) = self.load_module(&href, &base)?;
                    let m = self.gather(&r, abs)?;
                    self.module_imports[module].push(m);
                }
                Some("include") => {
                    seen_non_import = true;
                    let href = get_attr(&c, "href")
                        .ok_or_else(|| XError::new("XTSE0010", "xsl:include requires href"))?;
                    let (r, abs) = self.load_module(&href, &base)?;
                    if self.stack.contains(&abs) {
                        return serr("XTSE0180", format!("Recursive inclusion of {}", abs));
                    }
                    self.stack.push(abs.clone());
                    if is_xsl(&r, "stylesheet") || is_xsl(&r, "transform") || is_xsl(&r, "package")
                    {
                        self.collect_own(&r, own, &abs, module)?;
                    } else {
                        own.push(r.clone());
                    }
                    self.stack.pop();
                }
                Some("use-package") => {
                    let name = get_attr(&c, "name").unwrap_or_default();
                    let spec = get_attr(&c, "package-version").unwrap_or_else(|| "*".into());
                    let mut best: Option<&PackageSource> = None;
                    for ps in &self.opts.packages {
                        if ps.name == name && version_matches(&spec, &ps.version) {
                            let better = match best {
                                None => true,
                                Some(b) => {
                                    version_cmp(&ps.version, &b.version)
                                        == std::cmp::Ordering::Greater
                                }
                            };
                            if better {
                                best = Some(ps);
                            }
                        }
                    }
                    let src = best.cloned().ok_or_else(|| {
                        XError::new(
                            "XTSE3000",
                            format!("Cannot find package '{}' (version {})", name, spec),
                        )
                    })?;
                    let user_pkg = *self.pkg_stack.last().unwrap();
                    let k = self.pkgs.len();
                    self.pkg_stack.push(k);
                    let r = self.load_module_text(&src.text, src.base_uri.clone())?;
                    self.pkgs.push(PkgInfo {
                        is_package: is_xsl(&r, "package"),
                        uses: vec![],
                    });
                    let res = self.gather(
                        &r,
                        src.base_uri
                            .clone()
                            .unwrap_or_else(|| format!("urn:xmloom:package:{}", k)),
                    );
                    self.pkg_stack.pop();
                    res?;
                    self.pkgs[user_pkg].uses.push((k, c.clone()));
                    self.use_target.insert((c.doc.id, c.idx), k);
                    // overriding declarations belong to the using package
                    for ov in elem_children(&c) {
                        if is_xsl(&ov, "override") {
                            for d in elem_children(&ov) {
                                if self.use_when(&d)? {
                                    own.push(d);
                                }
                            }
                        }
                    }
                }
                _ => {
                    seen_non_import = true;
                    // static variables are evaluated immediately so later use-when can see them
                    if (is_xsl(&c, "variable") || is_xsl(&c, "param"))
                        && get_attr(&c, "static")
                            .map(|s| parse_yes_no(&s, "static").unwrap_or(false))
                            .unwrap_or(false)
                    {
                        self.eval_static_var(&c)?;
                    }
                    own.push(c);
                }
            }
        }
        Ok(())
    }

    fn eval_static_var(&mut self, e: &NodeRef) -> XResult<()> {
        let name_s = get_attr(e, "name")
            .ok_or_else(|| XError::new("XTSE0010", "static variable requires a name"))?;
        let sc = self.static_sc(e);
        let name = resolve_qname(&name_s, &sc, false)?;
        if self.static_vals.contains_key(&name)
            && is_xsl(e, "param")
            && self.opts.static_params.iter().any(|(q, _)| *q == name)
        {
            return Ok(());
        }
        if let Some(prev) = self.static_decl.get(&name) {
            let _ = prev;
            if self.static_vals.contains_key(&name) {
                return serr(
                    "XTSE3450",
                    format!("Static variable {} declared more than once", name.lexical()),
                );
            }
        }
        let v = match get_attr(e, "select") {
            Some(s) => self.static_eval(&s, e)?,
            None => {
                if get_attr(e, "required")
                    .map(|r| parse_yes_no(&r, "required").unwrap_or(false))
                    .unwrap_or(false)
                {
                    return serr(
                        "XTDE0050",
                        format!("Required static parameter {} not supplied", name.lexical()),
                    );
                }
                vec![Item::str("")]
            }
        };
        let v = match get_attr(e, "as") {
            Some(t) => {
                let st = parse_sequence_type(&t, &sc)?;
                let env = Rc::new(DynEnv::new());
                let mut ctx = Ctx::new(env);
                ctx.coerce(v, &st, || format!("static variable {}", name.lexical()))?
            }
            None => v,
        };
        self.static_decl.insert(name.clone(), 0);
        STATIC_VALS.with(|sv| sv.borrow_mut().insert(name.clone(), v.clone()));
        self.static_vals.insert(name, v);
        Ok(())
    }

    /// static context containing only static variables (for use-when / shadow attributes)
    fn static_sc(&self, e: &NodeRef) -> StaticContext {
        let mut sc = StaticContext::default();
        sc.namespaces.clear();
        for (p, u) in e.in_scope_namespaces() {
            if !p.is_empty() {
                sc.namespaces.insert(p.to_string(), u.to_string());
            }
        }
        sc.namespaces.insert("xml".into(), XML_NS.into());
        sc.default_elem_ns = inherited_attr(e, "xpath-default-namespace").filter(|s| !s.is_empty());
        sc.xslt = true;
        let mut g = HashMap::new();
        for (i, (q, _)) in self.static_vals.iter().enumerate() {
            g.insert(q.clone(), i);
        }
        sc.globals = Rc::new(g);
        sc.base_uri = e.base_uri();
        sc
    }

    fn static_eval(&self, src: &str, e: &NodeRef) -> XResult<Seq> {
        let sc = self.static_sc(e);
        let x = crate::xpath::XPath::compile(src, &sc).map_err(|err| {
            if err.is("XPST0008") {
                XError::new("XPST0008", err.msg)
            } else {
                err
            }
        })?;
        let denv = DynEnv::new();
        denv.xslt_functions.set(true);
        *denv.namespaces.borrow_mut() = sc.namespaces.clone();
        let env = Rc::new(denv);
        let mut ctx = Ctx::new(env);
        let mut vals: Vec<(usize, Seq)> = vec![];
        for (q, i) in sc.globals.iter() {
            vals.push((*i, self.static_vals[q].clone()));
        }
        vals.sort_by_key(|(i, _)| *i);
        ctx.globals = vals
            .into_iter()
            .map(|(_, v)| GlobalSlot::Done(Rc::new(v)))
            .collect();
        x.evaluate(&mut ctx, None)
    }

    fn use_when(&self, e: &NodeRef) -> XResult<bool> {
        let uw = if xsl_local(e).is_some() {
            e.attribute("", "use-when")
        } else {
            e.attribute(XSL, "use-when")
        };
        match uw {
            None => Ok(true),
            Some(a) => {
                let v = self.static_eval(&a.value(), e)?;
                crate::xpath::eval::ebv_seq(&v)
            }
        }
    }

    // ------------------------------------------------------------------
    fn build(mut self) -> XResult<Rc<Stylesheet>> {
        // pass 1: names
        let decls = std::mem::take(&mut self.decls);
        let mut ss = Stylesheet {
            templates: vec![],
            named: HashMap::new(),
            modes: HashMap::new(),
            default_mode: None,
            functions: vec![],
            fn_index: HashMap::new(),
            globals: vec![],
            global_index: HashMap::new(),
            keys: HashMap::new(),
            outputs: HashMap::new(),
            decimal_formats: HashMap::new(),
            strip: StripRules::default(),
            attribute_sets: HashMap::new(),
            character_maps: HashMap::new(),
            accumulators: HashMap::new(),
            base_uri: self.opts.base_uri.clone(),
            namespaces: HashMap::new(),
            sc: StaticContext::default(),
            global_context_item_use: None,
            global_context_item_type: None,
            unnamed_mode_declared: false,
            version: self.version,
            has_initial_template: false,
            modules: self.modules.clone(),
            module_imports: self.module_imports.clone(),
            at: None,
            public_templates: None,
        };
        if let Some(d) = decls.iter().find(|d| d.module == 0) {
            if let Some(p) = d.elem.parent() {
                if p.kind() == NodeKind::Element {
                    for (pf, u) in p.in_scope_namespaces() {
                        ss.namespaces.insert(pf.to_string(), u.to_string());
                    }
                    if let Some(dm) = get_attr(&p, "default-mode") {
                        if dm.trim() != "#unnamed" {
                            let sc = self.static_sc(&p);
                            ss.default_mode = Some(resolve_qname(dm.trim(), &sc, false)?);
                        }
                    }
                }
            }
        }
        let (name_maps, vis_of) = self.package_maps(&decls)?;
        // static variables become globals too
        let mut global_defs: Vec<(Decl, QName)> = vec![];
        let mut fn_decls: Vec<(usize, &Decl)> = vec![];
        let mut fn_prec: HashMap<(QName, usize), i32> = HashMap::new();
        for d in decls.iter() {
            let e = &d.elem;
            match xsl_local(e).as_deref() {
                Some("variable") | Some("param") => {
                    let sc = self.static_sc(e);
                    let name = resolve_qname(
                        &get_attr(e, "name")
                            .ok_or_else(|| XError::new("XTSE0010", "variable requires name"))?,
                        &sc,
                        false,
                    )?;
                    let name = mangle(self.pkg_of(e), &name);
                    global_defs.push((
                        Decl {
                            elem: e.clone(),
                            prec: d.prec,
                            module: d.module,
                        },
                        name,
                    ));
                }
                Some("function") => {
                    let sc = self.static_sc(e);
                    let name_s = get_attr(e, "name")
                        .ok_or_else(|| XError::new("XTSE0010", "xsl:function requires name"))?;
                    let name = resolve_qname(&name_s, &sc, false)?;
                    if name.ns.is_none() {
                        return serr(
                            "XTSE0740",
                            format!("Function name {} must be in a namespace", name_s),
                        );
                    }
                    if matches!(
                        name.ns_str(),
                        XSL | FN_NS | XS | MATH_NS | MAP_NS | ARRAY_NS
                    ) || name.ns_str() == "http://www.w3.org/2001/XMLSchema-instance"
                    {
                        return serr(
                            "XTSE0080",
                            format!("Function name {} uses a reserved namespace", name_s),
                        );
                    }
                    let arity = elem_children(e)
                        .iter()
                        .filter(|c| is_xsl(c, "param"))
                        .count();
                    let key = (mangle(self.pkg_of(e), &name), arity);
                    if let Some(p) = fn_prec.get(&key) {
                        if *p == d.prec {
                            return serr(
                                "XTSE0770",
                                format!("Duplicate function {}#{}", name.lexical(), arity),
                            );
                        }
                        if *p > d.prec {
                            continue;
                        }
                    }
                    fn_prec.insert(key.clone(), d.prec);
                    let idx = fn_decls.len();
                    fn_decls.push((idx, d));
                    self.user_fns.insert(key, idx);
                }
                Some("template") => {
                    if let Some(n) = get_attr(e, "name") {
                        let sc = self.static_sc(e);
                        let q = resolve_qname(&n, &sc, false)?;
                        self.named_templates.insert(mangle(self.pkg_of(e), &q));
                    }
                }
                Some("attribute-set") => {
                    let sc = self.static_sc(e);
                    if let Some(n) = get_attr(e, "name") {
                        self.attr_set_names.insert(resolve_qname(&n, &sc, false)?);
                    }
                }
                Some("namespace-alias") => {
                    let sp = get_attr(e, "stylesheet-prefix").unwrap_or_default();
                    let rp = get_attr(e, "result-prefix").unwrap_or_default();
                    let lookup = |p: &str| -> XResult<String> {
                        if p == "#default" {
                            return Ok(e
                                .lookup_prefix("")
                                .map(|u| u.to_string())
                                .unwrap_or_default());
                        }
                        e.lookup_prefix(p).map(|u| u.to_string()).ok_or_else(|| {
                            XError::new(
                                "XTSE0812",
                                format!("Undeclared prefix '{}' in xsl:namespace-alias", p),
                            )
                        })
                    };
                    let su = lookup(&sp)?;
                    let ru = lookup(&rp)?;
                    let rpfx = if rp == "#default" {
                        String::new()
                    } else {
                        rp.clone()
                    };
                    self.ns_alias.insert(su, (rpfx, ru));
                }
                Some("accumulator") => {
                    let sc = self.static_sc(e);
                    if let Some(n) = get_attr(e, "name") {
                        self.accumulator_names
                            .insert(resolve_qname(&n, &sc, false)?);
                    }
                }
                Some("mode") => {
                    let sc = self.static_sc(e);
                    if let Some(n) = get_attr(e, "name") {
                        self.mode_names.insert(resolve_qname(&n, &sc, false)?);
                    }
                }
                _ => {}
            }
        }
        // globals: highest precedence wins
        let mut chosen: HashMap<QName, (usize, i32)> = HashMap::new();
        for (i, (d, name)) in global_defs.iter().enumerate() {
            match chosen.get(name) {
                Some((_, p)) if *p > d.prec => {}
                Some((_, p)) if *p == d.prec => {
                    return serr(
                        "XTSE0630",
                        format!("Duplicate global variable {}", name.lexical()),
                    );
                }
                _ => {
                    chosen.insert(name.clone(), (i, d.prec));
                }
            }
        }
        let mut order: Vec<(usize, QName)> =
            chosen.iter().map(|(q, (i, _))| (*i, q.clone())).collect();
        order.sort_by_key(|(i, _)| *i);
        for (gi, (_, q)) in order.iter().enumerate() {
            self.globals.insert(q.clone(), gi);
        }
        // per-package resolution maps
        for p in 0..self.pkgs.len() {
            let mut fns: HashMap<(QName, usize), usize> = HashMap::new();
            let mut gls: HashMap<QName, usize> = HashMap::new();
            let mut tms: HashMap<QName, QName> = HashMap::new();
            let mut mds: HashMap<Option<QName>, Option<QName>> = HashMap::new();
            for ((kind, plain, arity), (mangled, _)) in &name_maps[p] {
                match kind {
                    'f' => {
                        if let Some(&i) = self.user_fns.get(&(mangled.clone(), *arity)) {
                            fns.insert((plain.clone(), *arity), i);
                        }
                    }
                    'v' => {
                        if let Some(&i) = self.globals.get(mangled) {
                            gls.insert(plain.clone(), i);
                        }
                    }
                    't' => {
                        tms.insert(plain.clone(), mangled.clone());
                    }
                    'm' => {
                        mds.insert(Some(plain.clone()), Some(mangled.clone()));
                    }
                    _ => {}
                }
            }
            self.pkg_fns.push(Rc::new(fns));
            self.pkg_globals.push(Rc::new(gls));
            self.pkg_templates.push(tms);
            self.pkg_modes.push(mds);
        }
        if self.pkgs.first().map(|p| p.is_package).unwrap_or(false) {
            let mut pubs = HashSet::new();
            for d in decls.iter() {
                if is_xsl(&d.elem, "template") && self.pkg_of(&d.elem) == 0 {
                    if let Some(n) = get_attr(&d.elem, "name") {
                        let v = vis_of.get(&(d.elem.doc.id, d.elem.idx)).copied();
                        if matches!(v, Some(Vis::Public) | Some(Vis::Final)) {
                            let sc = self.static_sc(&d.elem);
                            pubs.insert(resolve_qname(&n, &sc, false)?);
                        }
                    }
                }
            }
            ss.public_templates = Some(pubs);
        }
        self.vis_of = vis_of;
        // base static context
        let mut base = StaticContext::default();
        base.globals = Rc::new(self.globals.clone());
        base.user_fns = Rc::new(self.user_fns.clone());
        base.xslt = true;
        ss.global_index = self.globals.clone();
        ss.fn_index = self.user_fns.clone();

        // pass 2: compile globals
        for (i, q) in &order {
            let (d, _) = &global_defs[*i];
            let g = self.compile_global(&d.elem, q.clone(), d.prec, &base)?;
            ss.globals.push(g);
        }
        // functions
        for (_, d) in &fn_decls {
            let f = self.compile_function(&d.elem, d.prec, &base)?;
            ss.functions.push(f);
        }
        // other declarations
        let mut template_order = 0usize;
        let mut raw_maps: Vec<(QName, Vec<QName>, Vec<(char, String)>, i32)> = vec![];
        let mut output_seen: HashMap<Option<QName>, (i32, HashMap<String, String>)> =
            HashMap::new();
        for d in decls.iter() {
            let e = &d.elem;
            let local = match xsl_local(e) {
                Some(l) => l,
                None => {
                    if e.name_ref().map(|q| q.ns.is_none()).unwrap_or(true)
                        && e.parent()
                            .map(|p| p.kind() == NodeKind::Document)
                            .unwrap_or(false)
                    {
                        // simplified stylesheet: template match="/"
                        let mut scope = VarScope::new();
                        let body = self.compile_lre(e, &base, &mut scope)?;
                        let sc = self.sc_for(e, &base);
                        let pat = compile_pattern("/", &sc, &mut VarScope::new())?;
                        ss.templates.push(Template {
                            pattern: Some(pat),
                            priority: -0.5,
                            precedence: d.prec,
                            order: template_order,
                            name: None,
                            modes: vec![None],
                            all_modes: false,
                            params: vec![],
                            body: vec![body],
                            frame_size: scope.frame_size(),
                            as_type: None,
                            context_item_absent: false,
                            context_item_type: None,
                            module: d.module,
                        });
                        template_order += 1;
                        continue;
                    }
                    // user-defined data elements are allowed if namespaced
                    if e.name_ref().map(|q| q.ns.is_none()).unwrap_or(true) {
                        return serr(
                            "XTSE0130",
                            format!(
                                "Top-level element {} must be in a namespace",
                                e.name().unwrap().lexical()
                            ),
                        );
                    }
                    continue;
                }
            };
            match &*local {
                "template" => {
                    let t = self.compile_template(e, d.prec, template_order, d.module, &base)?;
                    template_order += 1;
                    if let Some(n) = &t.name {
                        if let Some(&prev) = ss.named.get(n) {
                            if ss.templates[prev].precedence == d.prec {
                                return serr(
                                    "XTSE0660",
                                    format!("Duplicate named template {}", n.lexical()),
                                );
                            }
                            if ss.templates[prev].precedence > d.prec {
                                ss.templates.push(t.clone());
                                continue;
                            }
                        }
                        ss.named.insert(n.clone(), ss.templates.len());
                        if n.is(XSL, "initial-template") {
                            ss.has_initial_template = true;
                        }
                    }
                    ss.templates.push(t);
                }
                "variable" | "param" | "function" | "import" | "include" | "namespace-alias"
                | "use-package" | "expose" | "accept" | "override" => {}
                "key" => {
                    let sc = self.sc_for(e, &base);
                    let name = resolve_qname(
                        &get_attr(e, "name")
                            .ok_or_else(|| XError::new("XTSE0010", "xsl:key requires name"))?,
                        &sc,
                        false,
                    )?;
                    let mut scope = VarScope::new();
                    let m = get_attr(e, "match")
                        .ok_or_else(|| XError::new("XTSE0010", "xsl:key requires match"))?;
                    let pattern = compile_pattern(&m, &sc, &mut scope)?;
                    let use_expr = match get_attr(e, "use") {
                        Some(u) => Some(parse_xpath(&u, &sc, &mut scope)?),
                        None => None,
                    };
                    let body = if use_expr.is_none() {
                        Some(self.compile_body(e, &base, &mut scope)?)
                    } else {
                        None
                    };
                    if use_expr.is_some()
                        && e.children().any(|c| {
                            c.kind() == NodeKind::Element
                                || (c.kind() == NodeKind::Text && !c.value().trim().is_empty())
                        })
                    {
                        return serr(
                            "XTSE1205",
                            "xsl:key must not have both a use attribute and content",
                        );
                    }
                    if use_expr.is_none() && body.as_ref().map(|b| b.is_empty()).unwrap_or(true) {
                        return serr("XTSE1205", "xsl:key requires a use attribute or content");
                    }
                    let collation = get_attr(e, "collation");
                    let composite = get_attr(e, "composite")
                        .map(|v| parse_yes_no(&v, "composite"))
                        .transpose()?
                        .unwrap_or(false);
                    let list = ss.keys.entry(name).or_default();
                    if let Some(first) = list.first() {
                        if first.collation != collation {
                            return serr("XTSE1220", "All xsl:key declarations with the same name must use the same collation");
                        }
                        if first.composite != composite {
                            return serr("XTSE1222", "All xsl:key declarations with the same name must have the same composite value");
                        }
                    }
                    list.push(KeyDef {
                        pattern,
                        use_expr,
                        body,
                        frame_size: scope.frame_size(),
                        collation,
                        composite,
                    });
                }
                "output" => {
                    let sc = self.static_sc(e);
                    let name = match get_attr(e, "name") {
                        Some(n) => Some(resolve_qname(&n, &sc, false)?),
                        None => None,
                    };
                    let entry = output_seen
                        .entry(name.clone())
                        .or_insert((d.prec, HashMap::new()));
                    if let Some(pd) = get_attr(e, "parameter-document") {
                        let base = e.base_uri().unwrap_or_default();
                        let abs = crate::uri::resolve(&pd, &base).unwrap_or(pd.clone());
                        entry.1.insert("#parameter-document".into(), abs);
                    }
                    for a in e.attributes() {
                        let an = a.name().unwrap();
                        if an.ns.is_some() || &*an.local == "name" {
                            continue;
                        }
                        let k = an.local.to_string();
                        let v = a.value().to_string();
                        if k == "cdata-section-elements"
                            || k == "suppress-indentation"
                            || k == "use-character-maps"
                        {
                            // accumulate as resolved EQNames
                            let mut resolved = vec![];
                            for tok in v.split_whitespace() {
                                let q = resolve_qname(tok, &sc, k != "use-character-maps")?;
                                resolved.push(q.eqname());
                            }
                            let ent = entry.1.entry(k).or_default();
                            if !ent.is_empty() {
                                ent.push(' ');
                            }
                            ent.push_str(&resolved.join(" "));
                            continue;
                        }
                        if let Some(prev) = entry.1.get(&k) {
                            if *prev != v && entry.0 == d.prec {
                                return serr(
                                    "XTSE1560",
                                    format!("Conflicting values for output attribute {}", k),
                                );
                            }
                            if entry.0 > d.prec {
                                continue;
                            }
                        }
                        entry.1.insert(k, v);
                    }
                    if d.prec > entry.0 {
                        entry.0 = d.prec;
                    }
                }
                "decimal-format" => {
                    let sc = self.static_sc(e);
                    let key = match get_attr(e, "name") {
                        Some(n) => resolve_qname(&n, &sc, false)?.eqname(),
                        None => String::new(),
                    };
                    let mut df = ss.decimal_formats.get(&key).cloned().unwrap_or_default();
                    let defaults = crate::xpath::format::DecimalFormat::default();
                    for a in e.attributes() {
                        let an = a.local_name();
                        let v = a.value();
                        let ch = || -> XResult<char> {
                            let mut it = v.chars();
                            let c = it.next().ok_or_else(|| {
                                XError::new("XTSE0020", "empty decimal-format character")
                            })?;
                            if it.next().is_some() {
                                return serr(
                                    "XTSE0020",
                                    format!("decimal-format {} must be a single character", an),
                                );
                            }
                            Ok(c)
                        };
                        let prev_same = |cur: char, def: char| cur == def;
                        match &*an {
                            "decimal-separator" => {
                                let c = ch()?;
                                if !prev_same(df.decimal_separator, defaults.decimal_separator)
                                    && df.decimal_separator != c
                                {
                                    return serr(
                                        "XTSE1290",
                                        "Conflicting decimal-format declarations",
                                    );
                                }
                                df.decimal_separator = c
                            }
                            "grouping-separator" => df.grouping_separator = ch()?,
                            "exponent-separator" => df.exponent_separator = ch()?,
                            "infinity" => df.infinity = v.to_string(),
                            "minus-sign" => df.minus_sign = ch()?,
                            "NaN" => df.nan = v.to_string(),
                            "percent" => df.percent = ch()?,
                            "per-mille" => df.per_mille = ch()?,
                            "zero-digit" => {
                                let c = ch()?;
                                if crate::xpath::format::digit_value(c)
                                    .map(|(v, _)| v != 0)
                                    .unwrap_or(true)
                                {
                                    return serr(
                                        "XTSE1295",
                                        "zero-digit must be a digit with value zero",
                                    );
                                }
                                df.zero_digit = c
                            }
                            "digit" => df.digit = ch()?,
                            "pattern-separator" => df.pattern_separator = ch()?,
                            _ => {}
                        }
                    }
                    // distinct characters check
                    let chars = [
                        df.decimal_separator,
                        df.grouping_separator,
                        df.percent,
                        df.per_mille,
                        df.zero_digit,
                        df.digit,
                        df.pattern_separator,
                        df.exponent_separator,
                    ];
                    let mut set = HashSet::new();
                    for c in chars {
                        if !set.insert(c) {
                            return serr("XTSE1300", "decimal-format characters must be distinct");
                        }
                    }
                    ss.decimal_formats.insert(key, df);
                }
                "strip-space" | "preserve-space" => {
                    let sc = self.static_sc(e);
                    let strip = &*local == "strip-space";
                    for tok in get_attr(e, "elements")
                        .unwrap_or_default()
                        .split_whitespace()
                    {
                        let (nt, prio) = if tok == "*" {
                            (NameTest::Any, -0.5)
                        } else if let Some(p) = tok.strip_suffix(":*") {
                            let u = sc.namespaces.get(p).cloned().ok_or_else(|| {
                                XError::new("XTSE0280", format!("Undeclared prefix {}", p))
                            })?;
                            (NameTest::AnyLocal(Some(Rc::from(u.as_str()))), -0.25)
                        } else if let Some(l) = tok.strip_prefix("*:") {
                            (NameTest::AnyNs(Rc::from(l)), -0.25)
                        } else if let Some(rest) = tok.strip_prefix("Q{") {
                            let ei = rest.find('}').unwrap_or(0);
                            if &rest[ei + 1..] == "*" {
                                (NameTest::AnyLocal(Some(Rc::from(&rest[..ei]))), -0.25)
                            } else {
                                (
                                    NameTest::Name(QName::new(
                                        None,
                                        Some(&rest[..ei]),
                                        &rest[ei + 1..],
                                    )),
                                    0.0,
                                )
                            }
                        } else {
                            let q = resolve_qname(tok, &sc, true)?;
                            (NameTest::Name(q), 0.0)
                        };
                        ss.strip.rules.push((nt, strip, d.prec, prio));
                    }
                }
                "attribute-set" => {
                    let sc = self.sc_for(e, &base);
                    let name = resolve_qname(&get_attr(e, "name").unwrap_or_default(), &sc, false)?;
                    let mut scope = VarScope::new();
                    let mut parts = vec![];
                    if let Some(u) = get_attr(e, "use-attribute-sets") {
                        for tok in u.split_whitespace() {
                            let q = resolve_qname(tok, &sc, false)?;
                            if !self.attr_set_names.contains(&q) {
                                return serr("XTSE0710", format!("Unknown attribute set {}", tok));
                            }
                            parts.push(AttrSetPart::Use(q));
                        }
                    }
                    for c in elem_children(e) {
                        if is_xsl(&c, "attribute") {
                            if !self.use_when(&c)? {
                                continue;
                            }
                            let i = self.compile_instr(&c, &base, &mut scope)?;
                            parts.push(AttrSetPart::Attr(i));
                        } else {
                            return serr(
                                "XTSE0010",
                                "xsl:attribute-set may contain only xsl:attribute",
                            );
                        }
                    }
                    let fs = scope.frame_size();
                    let ent = ss.attribute_sets.entry(name).or_insert(AttrSet {
                        parts: vec![],
                        frame_size: 0,
                    });
                    ent.parts.extend(parts);
                    ent.frame_size = ent.frame_size.max(fs);
                }
                "character-map" => {
                    let sc = self.static_sc(e);
                    let name = resolve_qname(&get_attr(e, "name").unwrap_or_default(), &sc, false)?;
                    let mut uses = vec![];
                    if let Some(u) = get_attr(e, "use-character-maps") {
                        for tok in u.split_whitespace() {
                            uses.push(resolve_qname(tok, &sc, false)?);
                        }
                    }
                    let mut m = vec![];
                    for c in elem_children(e) {
                        if is_xsl(&c, "output-character") {
                            let ch = get_attr(&c, "character").unwrap_or_default();
                            let mut it = ch.chars();
                            let k = it.next().ok_or_else(|| {
                                XError::new("XTSE0020", "output-character requires a character")
                            })?;
                            if it.next().is_some() {
                                return serr(
                                    "XTSE0020",
                                    "output-character must be a single character",
                                );
                            }
                            m.push((k, get_attr(&c, "string").unwrap_or_default()));
                        }
                    }
                    if raw_maps
                        .iter()
                        .any(|(n, _, _, p)| *n == name && *p == d.prec)
                    {
                        return serr(
                            "XTSE1580",
                            format!("Duplicate character map {}", name.lexical()),
                        );
                    }
                    raw_maps.push((name, uses, m, d.prec));
                }
                "mode" => {
                    let sc = self.static_sc(e);
                    let name = match get_attr(e, "name") {
                        Some(n) => Some(resolve_qname(&n, &sc, false)?),
                        None => None,
                    };
                    if name.is_none() && self.pkg_of(e) == 0 {
                        ss.unnamed_mode_declared = true;
                    }
                    let name = self.resolve_mode(e, name);
                    let md = ss.modes.entry(name).or_default();
                    if md.declared && false {
                        return serr("XTSE0545", "Duplicate mode declaration");
                    }
                    md.declared = true;
                    if let Some(v) = get_attr(e, "on-no-match") {
                        if !matches!(
                            v.trim(),
                            "deep-copy"
                                | "shallow-copy"
                                | "deep-skip"
                                | "shallow-skip"
                                | "text-only-copy"
                                | "fail"
                                | "shallow-copy-all"
                        ) {
                            return serr("XTSE0020", format!("Invalid on-no-match value '{}'", v));
                        }
                        md.on_no_match = v.trim().to_string();
                    }
                    if let Some(v) = get_attr(e, "on-multiple-match") {
                        md.on_multiple_match = v.trim().to_string();
                    }
                    md.typed = get_attr(e, "typed");
                    md.visibility = get_attr(e, "visibility");
                }
                "global-context-item" => {
                    ss.global_context_item_use = get_attr(e, "use");
                    if let Some(t) = get_attr(e, "as") {
                        let sc = self.static_sc(e);
                        ss.global_context_item_type = Some(parse_sequence_type(&t, &sc)?);
                    }
                }
                "accumulator" => {
                    let sc = self.sc_for(e, &base);
                    let name = resolve_qname(&get_attr(e, "name").unwrap_or_default(), &sc, false)?;
                    let mut scope = VarScope::new();
                    let initial = parse_xpath(
                        &get_attr(e, "initial-value").ok_or_else(|| {
                            XError::new("XTSE0010", "accumulator requires initial-value")
                        })?,
                        &sc,
                        &mut scope,
                    )?;
                    let as_type = match get_attr(e, "as") {
                        Some(t) => Some(parse_sequence_type(&t, &sc)?),
                        None => None,
                    };
                    let mut rules = vec![];
                    for c in elem_children(e) {
                        if is_xsl(&c, "accumulator-rule") {
                            let csc = self.sc_for(&c, &base);
                            let pat = compile_pattern(
                                &get_attr(&c, "match").unwrap_or_default(),
                                &csc,
                                &mut scope,
                            )?;
                            let post = get_attr(&c, "phase")
                                .map(|p| p.trim() == "end")
                                .unwrap_or(false);
                            let m = scope.mark();
                            let slot = scope.declare(QName::local("value"));
                            let val = match get_attr(&c, "select") {
                                Some(s) => {
                                    VarValue::Select(parse_xpath(&s, &csc, &mut scope)?, None)
                                }
                                None => VarValue::Seq(
                                    self.compile_body(&c, &base, &mut scope)?,
                                    SeqType::any(),
                                ),
                            };
                            scope.release(m);
                            rules.push((pat, post, val, slot));
                        }
                    }
                    ss.accumulators.insert(
                        name.clone(),
                        Accumulator {
                            name,
                            initial,
                            rules,
                            frame_size: scope.frame_size(),
                            as_type,
                        },
                    );
                }
                "import-schema" => {
                    return serr("XTSE1650", "Schema-aware processing is not supported")
                }
                "package" | "stylesheet" | "transform" => {}
                other => {
                    if self.version > 3.0 {
                        continue;
                    }
                    return serr(
                        "XTSE0010",
                        format!("Unknown top-level XSLT element xsl:{}", other),
                    );
                }
            }
        }
        // character maps (resolved after all declarations, highest precedence wins)
        {
            let mut best: HashMap<QName, usize> = HashMap::new();
            for (i, (n, _, _, p)) in raw_maps.iter().enumerate() {
                match best.get(n) {
                    Some(&j) if raw_maps[j].3 > *p => {}
                    _ => {
                        best.insert(n.clone(), i);
                    }
                }
            }
            fn resolve_map(
                n: &QName,
                raw: &[(QName, Vec<QName>, Vec<(char, String)>, i32)],
                best: &HashMap<QName, usize>,
                stack: &mut Vec<QName>,
            ) -> XResult<HashMap<char, String>> {
                if stack.contains(n) {
                    return serr(
                        "XTSE1600",
                        format!("Circular character map {}", n.lexical()),
                    );
                }
                let i = *best.get(n).ok_or_else(|| {
                    XError::new("XTSE1590", format!("Unknown character map {}", n.lexical()))
                })?;
                stack.push(n.clone());
                let mut m = HashMap::new();
                for u in &raw[i].1 {
                    for (k, v) in resolve_map(u, raw, best, stack)? {
                        m.insert(k, v);
                    }
                }
                for (k, v) in &raw[i].2 {
                    m.insert(*k, v.clone());
                }
                stack.pop();
                Ok(m)
            }
            for n in best.keys() {
                let m = resolve_map(n, &raw_maps, &best, &mut vec![])?;
                ss.character_maps.insert(n.clone(), m);
            }
        }
        // outputs
        for (name, (_, attrs)) in output_seen {
            let sp = build_ser_params(&attrs, &ss.character_maps)?;
            ss.outputs.insert(name, sp);
        }
        ss.outputs.entry(None).or_default();
        // modes & rules
        let mut seen_modes: HashSet<Option<QName>> = HashSet::new();
        for (ti, t) in ss.templates.iter().enumerate() {
            let pat = match &t.pattern {
                Some(p) => p,
                None => continue,
            };
            let modes: Vec<Option<QName>> = if t.all_modes { vec![] } else { t.modes.clone() };
            for alt in alternatives(&pat.expr) {
                let prio = if t.priority.is_nan() {
                    default_priority(&alt)
                } else {
                    t.priority
                };
                let rule = Rule {
                    template: ti,
                    pattern: alt.clone(),
                    priority: prio,
                    precedence: t.precedence,
                    order: t.order,
                };
                if t.all_modes {
                    // registered later into every mode
                    ss.modes
                        .entry(Some(QName::new(None, Some("#all"), "#all")))
                        .or_default()
                        .rules
                        .push(rule.clone());
                } else {
                    for m in &modes {
                        seen_modes.insert(m.clone());
                        ss.modes
                            .entry(m.clone())
                            .or_default()
                            .rules
                            .push(rule.clone());
                    }
                }
            }
        }
        let all_key = Some(QName::new(None, Some("#all"), "#all"));
        let all_rules = ss
            .modes
            .remove(&all_key)
            .map(|m| m.rules)
            .unwrap_or_default();
        ss.modes.entry(None).or_default();
        if let Some(dm) = ss.default_mode.clone() {
            ss.modes.entry(Some(dm)).or_default();
        }
        for md in ss.modes.values_mut() {
            md.rules.extend(all_rules.iter().cloned());
            // sort by precedence desc, priority desc, order desc
            md.rules.sort_by(|a, b| {
                b.precedence
                    .cmp(&a.precedence)
                    .then(
                        b.priority
                            .partial_cmp(&a.priority)
                            .unwrap_or(std::cmp::Ordering::Equal),
                    )
                    .then(b.order.cmp(&a.order))
            });
            for (ri, r) in md.rules.iter().enumerate() {
                match index_hint(&r.pattern) {
                    Some((k, Some(name))) => {
                        md.buckets.entry((k as u8, name)).or_default().push(ri)
                    }
                    Some((k, None)) => md.kind_buckets.entry(k as u8).or_default().push(ri),
                    None => md.generic.push(ri),
                }
            }
            if md.on_no_match.is_empty() {
                md.on_no_match = "text-only-copy".into();
            }
        }
        // declared-modes: every mode used must be declared with xsl:mode
        if self.declared_modes {
            let declared = |m: &Option<QName>| ss.modes.get(m).map(|d| d.declared).unwrap_or(false);
            for t in &ss.templates {
                if t.pattern.is_some() && !t.all_modes {
                    for m in &t.modes {
                        if !declared(m) {
                            return serr(
                                "XTSE3085",
                                format!(
                                    "Mode {} is used but not declared (declared-modes=yes)",
                                    m.as_ref()
                                        .map(|q| q.lexical())
                                        .unwrap_or_else(|| "#unnamed".into())
                                ),
                            );
                        }
                    }
                }
            }
            for m in &self.used_modes {
                if !declared(m) {
                    return serr(
                        "XTSE3085",
                        format!(
                            "Mode {} is used but not declared (declared-modes=yes)",
                            m.as_ref()
                                .map(|q| q.lexical())
                                .unwrap_or_else(|| "#unnamed".into())
                        ),
                    );
                }
            }
        }
        ss.sc = base;
        let _ = seen_modes;
        Ok(Rc::new(ss))
    }

    fn sc_for(&mut self, e: &NodeRef, base: &StaticContext) -> StaticContext {
        let key = (e.doc.id, e.idx);
        if let Some(sc) = self.sc_cache.get(&key) {
            return (**sc).clone();
        }
        let mut sc = base.clone();
        sc.namespaces.clear();
        for (p, u) in e.in_scope_namespaces() {
            if !p.is_empty() {
                sc.namespaces.insert(p.to_string(), u.to_string());
            }
        }
        sc.namespaces.insert("xml".into(), XML_NS.into());
        sc.default_elem_ns = inherited_attr(e, "xpath-default-namespace").filter(|s| !s.is_empty());
        sc.default_collation = inherited_attr(e, "default-collation");
        sc.base_uri = e.base_uri();
        let pk = self.pkg_of(e);
        if pk < self.pkg_fns.len() {
            sc.user_fns = self.pkg_fns[pk].clone();
            sc.globals = self.pkg_globals[pk].clone();
        }
        if let Some(d) = self.override_decl(e) {
            if let Some((orig, arity)) = self.original_of.get(&(d.doc.id, d.idx)).cloned() {
                let xo = QName::new(Some("xsl"), Some(XSL), "original");
                if is_xsl(&d, "function") {
                    if let Some(&i) = self.user_fns.get(&(orig.clone(), arity)) {
                        let mut f = (*sc.user_fns).clone();
                        f.insert((xo, arity), i);
                        sc.user_fns = Rc::new(f);
                    }
                } else if is_xsl(&d, "variable") || is_xsl(&d, "param") {
                    if let Some(&i) = self.globals.get(&orig) {
                        let mut g = (*sc.globals).clone();
                        g.insert(xo, i);
                        sc.globals = Rc::new(g);
                    }
                }
            }
        }
        sc.xpath1_compat = inherited_attr(e, "version")
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v < 2.0)
            .unwrap_or(false);
        let rc = Rc::new(sc.clone());
        self.sc_cache.insert(key, rc);
        sc
    }

    // ------------------------------------------------------------------
    fn compile_global(
        &mut self,
        e: &NodeRef,
        name: QName,
        prec: i32,
        base: &StaticContext,
    ) -> XResult<GlobalVar> {
        let sc = self.sc_for(e, base);
        let mut scope = VarScope::new();
        let is_param = is_xsl(e, "param");
        let as_type = match get_attr(e, "as") {
            Some(t) => Some(parse_sequence_type(&t, &sc)?),
            None => None,
        };
        let required = get_attr(e, "required")
            .map(|v| parse_yes_no(&v, "required"))
            .transpose()?
            .unwrap_or(false);
        let value = self.var_value(e, &sc, base, &mut scope, as_type.clone())?;
        if required && !matches!(value, VarValue::Empty(_)) {
            return serr(
                "XTSE0010",
                "A required parameter must not have a default value",
            );
        }
        let static_value = self.static_vals.get(&name).map(|v| Rc::new(v.clone()));
        Ok(GlobalVar {
            name,
            value,
            frame_size: scope.frame_size(),
            is_param,
            required,
            as_type,
            precedence: prec,
            static_value,
        })
    }

    fn var_value(
        &mut self,
        e: &NodeRef,
        sc: &StaticContext,
        base: &StaticContext,
        scope: &mut VarScope,
        as_type: Option<SeqType>,
    ) -> XResult<VarValue> {
        let has_content = e.children().any(|c| {
            c.kind() == NodeKind::Element
                || (c.kind() == NodeKind::Text
                    && (!c.value().trim().is_empty() || is_preserved(&c)))
        });
        match get_attr(e, "select") {
            Some(s) => {
                if has_content {
                    return serr(
                        "XTSE0620",
                        "Variable must not have both a select attribute and content",
                    );
                }
                Ok(VarValue::Select(parse_xpath(&s, sc, scope)?, as_type))
            }
            None => {
                if !has_content {
                    return Ok(VarValue::Empty(as_type));
                }
                let body = self.compile_body(e, base, scope)?;
                Ok(match as_type {
                    Some(t) => VarValue::Seq(body, t),
                    None => VarValue::Tree(body, e.base_uri().map(|b| Rc::from(b.as_str()))),
                })
            }
        }
    }

    fn compile_function(
        &mut self,
        e: &NodeRef,
        prec: i32,
        base: &StaticContext,
    ) -> XResult<UserFunction> {
        let sc = self.sc_for(e, base);
        let name = resolve_qname(&get_attr(e, "name").unwrap(), &sc, false)?;
        let mut scope = VarScope::new();
        let mut params = vec![];
        let mut names = HashSet::new();
        for c in elem_children(e) {
            if is_xsl(&c, "param") {
                let pn = resolve_qname(&get_attr(&c, "name").unwrap_or_default(), &sc, false)?;
                if !names.insert(pn.clone()) {
                    return serr("XTSE0580", format!("Duplicate parameter {}", pn.lexical()));
                }
                if get_attr(&c, "select").is_some()
                    || c.children().any(|x| x.kind() == NodeKind::Element)
                {
                    return serr(
                        "XTSE0760",
                        "Function parameters must not have default values",
                    );
                }
                if get_attr(&c, "required")
                    .map(|v| v.trim() == "no")
                    .unwrap_or(false)
                {
                    return serr("XTSE0020", "Function parameters are always required");
                }
                let t = match get_attr(&c, "as") {
                    Some(t) => parse_sequence_type(&t, &self.sc_for(&c, base))?,
                    None => SeqType::any(),
                };
                let slot = scope.declare(pn);
                params.push((slot, t));
            }
        }
        let ret = match get_attr(e, "as") {
            Some(t) => parse_sequence_type(&t, &sc)?,
            None => SeqType::any(),
        };
        let body = if self.is_abstract(e) {
            vec![Instr::Error(
                "XTDE3052".into(),
                "Abstract function was invoked but never overridden".into(),
            )]
        } else {
            self.compile_body_skip(e, base, &mut scope, &["param"])?
        };
        let cache = get_attr(e, "cache")
            .map(|v| parse_yes_no(&v, "cache"))
            .transpose()?
            .unwrap_or(false);
        Ok(UserFunction {
            name,
            params,
            ret,
            body,
            frame_size: scope.frame_size(),
            precedence: prec,
            cache,
        })
    }

    fn compile_template(
        &mut self,
        e: &NodeRef,
        prec: i32,
        order: usize,
        module: usize,
        base: &StaticContext,
    ) -> XResult<Template> {
        let sc = self.sc_for(e, base);
        let name = match get_attr(e, "name") {
            Some(n) => Some(mangle(self.pkg_of(e), &resolve_qname(&n, &sc, false)?)),
            None => None,
        };
        let mut scope = VarScope::new();
        let pattern = match get_attr(e, "match") {
            Some(m) => Some(compile_pattern(&m, &sc, &mut scope)?),
            None => None,
        };
        if pattern.is_none() && name.is_none() {
            return serr(
                "XTSE0500",
                "xsl:template requires a match or name attribute",
            );
        }
        if pattern.is_none() && (get_attr(e, "mode").is_some() || get_attr(e, "priority").is_some())
        {
            return serr(
                "XTSE0500",
                "mode/priority not allowed on a template without match",
            );
        }
        let priority = match get_attr(e, "priority") {
            Some(p) => p
                .trim()
                .parse::<f64>()
                .map_err(|_| XError::new("XTSE0530", format!("Invalid priority '{}'", p)))?,
            None => f64::NAN,
        };
        let mut modes = vec![];
        let mut all_modes = false;
        match get_attr(e, "mode") {
            Some(m) => {
                let toks: Vec<&str> = m.split_whitespace().collect();
                if toks.is_empty() {
                    return serr("XTSE0550", "Empty mode list");
                }
                for tok in &toks {
                    match *tok {
                        "#default" => {
                            let dm = inherited_default_mode(e, &sc)?;
                            modes.push(dm);
                        }
                        "#unnamed" => modes.push(None),
                        "#all" => {
                            if toks.len() > 1 {
                                return serr("XTSE0550", "#all must be used alone");
                            }
                            all_modes = true
                        }
                        t => modes.push(Some(resolve_qname(t, &sc, false)?)),
                    }
                }
                let mut seen = HashSet::new();
                for m in &modes {
                    if !seen.insert(m.clone()) {
                        return serr("XTSE0550", "Duplicate mode in mode list");
                    }
                }
            }
            None => modes.push(inherited_default_mode(e, &sc)?),
        }
        let modes: Vec<Option<QName>> =
            modes.into_iter().map(|m| self.resolve_mode(e, m)).collect();
        let mut params = vec![];
        let mut context_item_absent = false;
        let mut context_item_type = None;
        let mut seen_names = HashSet::new();
        for c in elem_children(e) {
            if is_xsl(&c, "context-item") {
                if let Some(u) = get_attr(&c, "use") {
                    context_item_absent = u.trim() == "absent";
                }
                if let Some(t) = get_attr(&c, "as") {
                    context_item_type = Some(parse_sequence_type(&t, &sc)?);
                }
                continue;
            }
            if !is_xsl(&c, "param") {
                break;
            }
            let p = self.compile_param(&c, base, &mut scope)?;
            if !seen_names.insert(p.name.clone()) {
                return serr(
                    "XTSE0580",
                    format!("Duplicate parameter {}", p.name.lexical()),
                );
            }
            params.push(p);
        }
        let as_type = match get_attr(e, "as") {
            Some(t) => Some(parse_sequence_type(&t, &sc)?),
            None => None,
        };
        let body = if self.is_abstract(e) {
            vec![Instr::Error(
                "XTDE3052".into(),
                "Abstract template was invoked but never overridden".into(),
            )]
        } else {
            self.compile_body_skip(e, base, &mut scope, &["param", "context-item"])?
        };
        Ok(Template {
            pattern,
            priority,
            precedence: prec,
            order,
            name,
            modes,
            all_modes,
            params,
            body,
            frame_size: scope.frame_size(),
            as_type,
            context_item_absent,
            context_item_type,
            module,
        })
    }

    fn compile_param(
        &mut self,
        c: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<ParamDef> {
        let sc = self.sc_for(c, base);
        let pn = resolve_qname(
            &get_attr(c, "name")
                .ok_or_else(|| XError::new("XTSE0010", "xsl:param requires name"))?,
            &sc,
            false,
        )?;
        let as_type = match get_attr(c, "as") {
            Some(t) => Some(parse_sequence_type(&t, &sc)?),
            None => None,
        };
        let required = get_attr(c, "required")
            .map(|v| parse_yes_no(&v, "required"))
            .transpose()?
            .unwrap_or(false);
        let tunnel = get_attr(c, "tunnel")
            .map(|v| parse_yes_no(&v, "tunnel"))
            .transpose()?
            .unwrap_or(false);
        let value = self.var_value(c, &sc, base, scope, as_type.clone())?;
        if required && !matches!(value, VarValue::Empty(_)) {
            return serr(
                "XTSE0010",
                "A required parameter must not have a default value",
            );
        }
        let implicit_default = matches!(value, VarValue::Empty(_));
        let slot = scope.declare(pn.clone());
        Ok(ParamDef {
            name: pn,
            slot,
            value,
            required,
            tunnel,
            as_type,
            implicit_default,
        })
    }

    fn compile_body(
        &mut self,
        parent: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Body> {
        self.compile_body_skip(parent, base, scope, &[])
    }

    fn compile_body_skip(
        &mut self,
        parent: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
        skip: &[&str],
    ) -> XResult<Body> {
        let mark = scope.mark();
        let mut body = vec![];
        let preserve = is_xsl(parent, "text") || is_preserved(parent);
        let mut seen_other = false;
        // merge text nodes separated only by comments/PIs (these are removed before stripping)
        let kids: Vec<NodeRef> = parent
            .children()
            .filter(|c| !matches!(c.kind(), NodeKind::Comment | NodeKind::PI))
            .collect();
        let mut merged: Vec<(NodeRef, Option<Rc<str>>)> = vec![];
        for c in kids {
            if c.kind() == NodeKind::Text {
                if let Some((prev, acc)) = merged.last_mut() {
                    if prev.kind() == NodeKind::Text {
                        let mut s = acc
                            .as_ref()
                            .map(|a| a.to_string())
                            .unwrap_or_else(|| prev.value().to_string());
                        s.push_str(&c.value());
                        *acc = Some(Rc::from(s.as_str()));
                        continue;
                    }
                }
            }
            merged.push((c, None));
        }
        for (c, merged_text) in merged {
            match c.kind() {
                NodeKind::Text => {
                    let v = merged_text.unwrap_or_else(|| c.value());
                    if v.trim().is_empty() && !preserve {
                        continue;
                    }
                    if expand_text(parent) {
                        let sc = self.sc_for(parent, base);
                        let parts = parse_avt(&v, &sc, scope, true)?;
                        if parts.iter().all(|p| matches!(p, AvtPart::Lit(_))) {
                            let s: String = parts
                                .iter()
                                .map(|p| {
                                    if let AvtPart::Lit(s) = p {
                                        s.to_string()
                                    } else {
                                        String::new()
                                    }
                                })
                                .collect();
                            body.push(Instr::Text(Rc::from(s.as_str())));
                        } else {
                            body.push(Instr::Tvt(parts));
                        }
                    } else {
                        body.push(Instr::Text(v.clone()));
                    }
                    seen_other = true;
                }
                NodeKind::Element => {
                    if let Some(l) = xsl_local(&c) {
                        if skip.contains(&&*l) {
                            if seen_other && &*l == "param" {
                                return serr(
                                    "XTSE0010",
                                    "xsl:param must come before other content",
                                );
                            }
                            continue;
                        }
                        if &*l == "fallback" {
                            continue;
                        }
                        if &*l == "param" {
                            return serr("XTSE0010", "xsl:param is not allowed here");
                        }
                    }
                    if !self.use_when(&c)? {
                        continue;
                    }
                    seen_other = true;
                    if is_xsl(&c, "variable") {
                        let sc = self.sc_for(&c, base);
                        let name = resolve_qname(
                            &get_attr(&c, "name").ok_or_else(|| {
                                XError::new("XTSE0010", "xsl:variable requires name")
                            })?,
                            &sc,
                            false,
                        )?;
                        let as_type = match get_attr(&c, "as") {
                            Some(t) => Some(parse_sequence_type(&t, &sc)?),
                            None => None,
                        };
                        let value = self.var_value(&c, &sc, base, scope, as_type)?;
                        let slot = scope.declare(name);
                        body.push(Instr::Variable { slot, value });
                        continue;
                    }
                    body.push(self.compile_instr(&c, base, scope)?);
                }
                _ => {}
            }
        }
        scope.release(mark);
        Ok(body)
    }

    fn avt(
        &mut self,
        e: &NodeRef,
        attr: &str,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Option<Avt>> {
        match get_attr(e, attr) {
            Some(v) => {
                let sc = self.sc_for(e, base);
                Ok(Some(Avt {
                    parts: parse_avt(&v, &sc, scope, false)?,
                }))
            }
            None => Ok(None),
        }
    }

    fn expr_attr(
        &mut self,
        e: &NodeRef,
        attr: &str,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Option<Expr>> {
        // shadow attribute _attr overrides
        let shadow = format!("_{}", attr);
        let src = match get_attr(e, &shadow) {
            Some(s) => {
                let parts = {
                    let ssc = self.static_sc(e);
                    parse_avt(&s, &ssc, &mut VarScope::new(), false)?
                };
                let mut out = String::new();
                for p in parts {
                    match p {
                        AvtPart::Lit(l) => out.push_str(&l),
                        AvtPart::Expr(_) => {
                            // evaluate statically
                        }
                    }
                }
                Some(self.eval_shadow(&s, e)?.unwrap_or(out))
            }
            None => get_attr(e, attr),
        };
        match src {
            Some(s) => {
                let sc = self.sc_for(e, base);
                Ok(Some(parse_xpath(&s, &sc, scope)?))
            }
            None => Ok(None),
        }
    }

    fn eval_shadow(&self, s: &str, e: &NodeRef) -> XResult<Option<String>> {
        let ssc = self.static_sc(e);
        let mut sc2 = VarScope::new();
        let parts = parse_avt(s, &ssc, &mut sc2, false)?;
        let mut out = String::new();
        for p in parts {
            match p {
                AvtPart::Lit(l) => out.push_str(&l),
                AvtPart::Expr(x) => {
                    let env = Rc::new(DynEnv::new());
                    let mut ctx = Ctx::new(env);
                    let mut vals: Vec<(usize, Seq)> = ssc
                        .globals
                        .iter()
                        .map(|(q, i)| (*i, self.static_vals[q].clone()))
                        .collect();
                    vals.sort_by_key(|(i, _)| *i);
                    ctx.globals = vals
                        .into_iter()
                        .map(|(_, v)| GlobalSlot::Done(Rc::new(v)))
                        .collect();
                    ctx.set_frame_size(sc2.frame_size());
                    let v = ctx.eval(&x)?;
                    let strs: Vec<String> = crate::xpath::eval::atomize(&v)?
                        .iter()
                        .map(|a| a.to_str().to_string())
                        .collect();
                    out.push_str(&strs.join(" "));
                }
            }
        }
        Ok(Some(out))
    }

    fn attr_str(&self, e: &NodeRef, attr: &str) -> XResult<Option<String>> {
        let shadow = format!("_{}", attr);
        if let Some(s) = get_attr(e, &shadow) {
            return self.eval_shadow(&s, e);
        }
        Ok(get_attr(e, attr))
    }

    fn sorts(
        &mut self,
        e: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Vec<SortKey>> {
        let mut v = vec![];
        let mut seen_other = false;
        for c in elem_children(e) {
            if is_xsl(&c, "sort") {
                if seen_other && !is_xsl(e, "perform-sort") && !is_xsl(e, "merge-source") {
                    return serr("XTSE0010", "xsl:sort must come first");
                }
                let select = self.expr_attr(&c, "select", base, scope)?;
                let select = if self.sc_for(&c, base).xpath1_compat {
                    select.map(crate::xpath::parser::compat_first)
                } else {
                    select
                };
                let has_body = c.children().any(|x| {
                    x.kind() == NodeKind::Element
                        || (x.kind() == NodeKind::Text && !x.value().trim().is_empty())
                });
                if select.is_some() && has_body {
                    return serr("XTSE1015", "xsl:sort must not have both select and content");
                }
                let body = if has_body {
                    Some(self.compile_body(&c, base, scope)?)
                } else {
                    None
                };
                let k = SortKey {
                    select,
                    body,
                    order: self.avt(&c, "order", base, scope)?,
                    data_type: self.avt(&c, "data-type", base, scope)?,
                    case_order: self.avt(&c, "case-order", base, scope)?,
                    lang: self.avt(&c, "lang", base, scope)?,
                    collation: self.avt(&c, "collation", base, scope)?,
                    stable: self.avt(&c, "stable", base, scope)?,
                };
                if let Some(Some(s)) = k.stable.as_ref().map(|a| a.as_literal()) {
                    if !v.is_empty() {
                        return serr("XTSE1017", "stable is allowed only on the first xsl:sort");
                    }
                    parse_yes_no(s, "stable")?;
                }
                if let Some(Some(o)) = k.order.as_ref().map(|a| a.as_literal()) {
                    if !matches!(o.trim(), "ascending" | "descending") {
                        return serr("XTSE0020", format!("Invalid order '{}'", o));
                    }
                }
                v.push(k);
            } else if !is_xsl(&c, "with-param") && !is_xsl(&c, "fallback") {
                seen_other = true;
            }
        }
        Ok(v)
    }

    fn with_params(
        &mut self,
        e: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Vec<WithParam>> {
        let mut v = vec![];
        let mut names = HashSet::new();
        for c in elem_children(e) {
            if is_xsl(&c, "with-param") {
                let sc = self.sc_for(&c, base);
                let name = resolve_qname(
                    &get_attr(&c, "name")
                        .ok_or_else(|| XError::new("XTSE0010", "xsl:with-param requires name"))?,
                    &sc,
                    false,
                )?;
                if !names.insert(name.clone()) {
                    return serr(
                        "XTSE0670",
                        format!("Duplicate parameter {}", name.lexical()),
                    );
                }
                let as_type = match get_attr(&c, "as") {
                    Some(t) => Some(parse_sequence_type(&t, &sc)?),
                    None => None,
                };
                let value = self.var_value(&c, &sc, base, scope, as_type)?;
                let tunnel = get_attr(&c, "tunnel")
                    .map(|v| parse_yes_no(&v, "tunnel"))
                    .transpose()?
                    .unwrap_or(false);
                v.push(WithParam {
                    name,
                    value,
                    tunnel,
                });
            }
        }
        Ok(v)
    }

    fn attr_sets(
        &mut self,
        e: &NodeRef,
        attr_ns: &str,
        base: &StaticContext,
    ) -> XResult<Vec<QName>> {
        let v = if attr_ns.is_empty() {
            get_attr(e, "use-attribute-sets")
        } else {
            e.attribute(attr_ns, "use-attribute-sets")
                .map(|a| a.value().to_string())
        };
        let mut out = vec![];
        if let Some(v) = v {
            let sc = self.sc_for(e, base);
            for tok in v.split_whitespace() {
                let q = resolve_qname(tok, &sc, false)?;
                if !self.attr_set_names.contains(&q) {
                    return serr("XTSE0710", format!("Unknown attribute set {}", tok));
                }
                out.push(q);
            }
        }
        Ok(out)
    }

    fn ns_ctx(&self, e: &NodeRef) -> Rc<Vec<(String, String)>> {
        Rc::new(
            e.in_scope_namespaces()
                .into_iter()
                .map(|(p, u)| (p.to_string(), u.to_string()))
                .collect(),
        )
    }

    fn compile_lre(
        &mut self,
        e: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Instr> {
        let name = e.name().unwrap();
        // namespaces: in-scope minus excluded
        let excluded = excluded_namespaces(e)?;
        let mut ns: Vec<(Rc<str>, Rc<str>)> = vec![];
        for (p, u) in e.in_scope_namespaces() {
            if &*u == XSL || excluded.contains(&u.to_string()) || &*p == "xml" {
                continue;
            }
            if let Some((rp, ru)) = self.ns_alias.get(&*u) {
                ns.push((Rc::from(rp.as_str()), Rc::from(ru.as_str())));
                continue;
            }
            ns.push((p, u));
        }
        let aliased = |q: QName, al: &HashMap<String, (String, String)>| -> QName {
            match al.get(q.ns_str()) {
                Some((rp, ru)) => QName::new(Some(rp), Some(ru), &q.local),
                None => q,
            }
        };
        let name = aliased(name, &self.ns_alias);
        let sc = self.sc_for(e, base);
        let mut attrs = vec![];
        for a in e.attributes() {
            let an = a.name().unwrap();
            if an.ns_str() == XSL {
                match &*an.local {
                    "version"
                    | "exclude-result-prefixes"
                    | "extension-element-prefixes"
                    | "xpath-default-namespace"
                    | "default-collation"
                    | "use-when"
                    | "use-attribute-sets"
                    | "type"
                    | "validation"
                    | "expand-text"
                    | "inherit-namespaces"
                    | "default-mode"
                    | "default-validation" => continue,
                    _ => {
                        return serr(
                            "XTSE0805",
                            format!(
                                "Unknown XSLT attribute xsl:{} on literal result element",
                                an.local
                            ),
                        )
                    }
                }
            }
            let av = Avt {
                parts: parse_avt(&a.value(), &sc, scope, false)?,
            };
            attrs.push((aliased(an, &self.ns_alias), av));
        }
        let attr_sets = self.attr_sets(e, XSL, base)?;
        let body = self.compile_body(e, base, scope)?;
        Ok(Instr::Lre {
            name,
            ns,
            attrs,
            attr_sets,
            body,
        })
    }

    fn compile_instr(
        &mut self,
        e: &NodeRef,
        base: &StaticContext,
        scope: &mut VarScope,
    ) -> XResult<Instr> {
        let local = match xsl_local(e) {
            Some(l) => l,
            None => {
                // extension element?
                if let Some(q) = e.name_ref() {
                    if is_extension_ns(e, q.ns_str()) {
                        // use xsl:fallback if present
                        let fbs: Vec<NodeRef> = elem_children(e)
                            .into_iter()
                            .filter(|c| is_xsl(c, "fallback"))
                            .collect();
                        if fbs.is_empty() {
                            return Ok(Instr::Error(
                                "XTDE1450".into(),
                                format!("Unknown extension instruction {}", q.lexical()),
                            ));
                        }
                        let mut body = vec![];
                        for f in fbs {
                            body.extend(self.compile_body(&f, base, scope)?);
                        }
                        return Ok(Instr::SequenceBody(body));
                    }
                }
                return self.compile_lre(e, base, scope);
            }
        };
        let sc = self.sc_for(e, base);
        Ok(match &*local {
            "text" => {
                if elem_children(e).iter().any(|_| true) {
                    return serr("XTSE0010", "xsl:text must not contain elements");
                }
                let t = e.string_value();
                if expand_text(e) {
                    let parts = parse_avt(&t, &sc, scope, true)?;
                    if parts.iter().all(|p| matches!(p, AvtPart::Lit(_))) {
                        Instr::Text(Rc::from(t.replace("{{", "{").replace("}}", "}").as_str()))
                    } else {
                        Instr::Tvt(parts)
                    }
                } else {
                    Instr::Text(Rc::from(t.as_str()))
                }
            }
            "value-of" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let has_body = e.children().any(|c| {
                    c.kind() == NodeKind::Element
                        || c.kind() == NodeKind::Text && !c.value().trim().is_empty()
                });
                if select.is_some() && has_body {
                    return serr(
                        "XTSE0870",
                        "xsl:value-of must not have both select and content",
                    );
                }
                let body = if select.is_none() {
                    Some(self.compile_body(e, base, scope)?)
                } else {
                    None
                };
                let sep = self.avt(e, "separator", base, scope)?;
                let select = if sc.xpath1_compat && sep.is_none() {
                    select.map(crate::xpath::parser::compat_first)
                } else {
                    select
                };
                Instr::ValueOf { select, body, sep }
            }
            "sequence" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                match select {
                    Some(s) => {
                        if elem_children(e).iter().any(|c| !is_xsl(c, "fallback")) {
                            return serr(
                                "XTSE3185",
                                "xsl:sequence must not have both select and content",
                            );
                        }
                        Instr::Sequence(s)
                    }
                    None => Instr::SequenceBody(self.compile_body(e, base, scope)?),
                }
            }
            "element" => {
                let name = self
                    .avt(e, "name", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:element requires name"))?;
                if let Some(l) = name.as_literal() {
                    if !crate::xml::parser::is_qname(l.trim()) && !l.trim().starts_with("Q{") {
                        return serr("XTDE0820", format!("Invalid element name '{}'", l));
                    }
                }
                let ns = self.avt(e, "namespace", base, scope)?;
                let attr_sets = self.attr_sets(e, "", base)?;
                let inherit = get_attr(e, "inherit-namespaces")
                    .map(|v| parse_yes_no(&v, "inherit-namespaces"))
                    .transpose()?
                    .unwrap_or(true);
                let body = self.compile_body(e, base, scope)?;
                Instr::Element {
                    name,
                    ns,
                    attr_sets,
                    body,
                    ns_ctx: self.ns_ctx(e),
                    default_ns: e.lookup_prefix("").map(|u| u.to_string()),
                    inherit,
                }
            }
            "attribute" => {
                let name = self
                    .avt(e, "name", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:attribute requires name"))?;
                let ns = self.avt(e, "namespace", base, scope)?;
                let select = self.expr_attr(e, "select", base, scope)?;
                let has_body = e.children().any(|c| {
                    c.kind() == NodeKind::Element
                        || c.kind() == NodeKind::Text && !c.value().trim().is_empty()
                });
                if select.is_some() && has_body {
                    return serr(
                        "XTSE0840",
                        "xsl:attribute must not have both select and content",
                    );
                }
                let body = if select.is_none() {
                    Some(self.compile_body(e, base, scope)?)
                } else {
                    None
                };
                let sep = self.avt(e, "separator", base, scope)?;
                Instr::Attribute {
                    name,
                    ns,
                    select,
                    body,
                    sep,
                    ns_ctx: self.ns_ctx(e),
                }
            }
            "comment" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let body = if select.is_none() {
                    Some(self.compile_body(e, base, scope)?)
                } else {
                    None
                };
                Instr::Comment { select, body }
            }
            "processing-instruction" => {
                let name = self.avt(e, "name", base, scope)?.ok_or_else(|| {
                    XError::new("XTSE0010", "xsl:processing-instruction requires name")
                })?;
                let select = self.expr_attr(e, "select", base, scope)?;
                let body = if select.is_none() {
                    Some(self.compile_body(e, base, scope)?)
                } else {
                    None
                };
                Instr::PI { name, select, body }
            }
            "namespace" => {
                let name = self
                    .avt(e, "name", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:namespace requires name"))?;
                let select = self.expr_attr(e, "select", base, scope)?;
                let body = if select.is_none() {
                    Some(self.compile_body(e, base, scope)?)
                } else {
                    None
                };
                Instr::Namespace { name, select, body }
            }
            "document" => Instr::Document {
                body: self.compile_body(e, base, scope)?,
            },
            "copy" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let copy_ns = get_attr(e, "copy-namespaces")
                    .map(|v| parse_yes_no(&v, "copy-namespaces"))
                    .transpose()?
                    .unwrap_or(true);
                let attr_sets = self.attr_sets(e, "", base)?;
                Instr::Copy {
                    select,
                    body: self.compile_body(e, base, scope)?,
                    copy_ns,
                    attr_sets,
                }
            }
            "copy-of" => {
                let select = self
                    .expr_attr(e, "select", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:copy-of requires select"))?;
                let copy_ns = get_attr(e, "copy-namespaces")
                    .map(|v| parse_yes_no(&v, "copy-namespaces"))
                    .transpose()?
                    .unwrap_or(true);
                Instr::CopyOf { select, copy_ns }
            }
            "apply-templates" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let mode = match self.attr_str(e, "mode")? {
                    None => ModeRef::Default,
                    Some(m) => match m.trim() {
                        "#default" => ModeRef::Default,
                        "#current" => ModeRef::Current,
                        "#unnamed" => ModeRef::Unnamed,
                        t => {
                            let q = resolve_qname(t, &sc, false)?;
                            ModeRef::Named(q)
                        }
                    },
                };
                let mode = match mode {
                    ModeRef::Default => match inherited_default_mode(e, &sc)? {
                        Some(q) => ModeRef::Named(q),
                        None => ModeRef::Unnamed,
                    },
                    m => m,
                };
                let mode = match mode {
                    ModeRef::Named(q) => match self.resolve_mode(e, Some(q)) {
                        Some(r) => ModeRef::Named(r),
                        None => ModeRef::Unnamed,
                    },
                    ModeRef::Unnamed => match self.resolve_mode(e, None) {
                        Some(r) => ModeRef::Named(r),
                        None => ModeRef::Unnamed,
                    },
                    m => m,
                };
                match &mode {
                    ModeRef::Named(q) => self.used_modes.push(Some(q.clone())),
                    ModeRef::Unnamed => self.used_modes.push(None),
                    _ => {}
                }
                for c in elem_children(e) {
                    if !is_xsl(&c, "sort") && !is_xsl(&c, "with-param") && !is_xsl(&c, "fallback") {
                        return serr(
                            "XTSE0010",
                            format!("xsl:{} not allowed in xsl:apply-templates", c.local_name()),
                        );
                    }
                }
                let sorts = self.sorts(e, base, scope)?;
                let params = self.with_params(e, base, scope)?;
                Instr::ApplyTemplates {
                    select,
                    mode,
                    sorts,
                    params,
                }
            }
            "apply-imports" => Instr::ApplyImports {
                params: self.with_params(e, base, scope)?,
            },
            "next-match" => Instr::NextMatch {
                params: self.with_params(e, base, scope)?,
            },
            "call-template" => {
                let n = self
                    .attr_str(e, "name")?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:call-template requires name"))?;
                let plain = resolve_qname(&n, &sc, false)?;
                let name = if plain.is(XSL, "original") {
                    let d = self.override_decl(e).ok_or_else(|| {
                        XError::new("XTSE3075", "xsl:original used outside xsl:override")
                    })?;
                    self.original_of
                        .get(&(d.doc.id, d.idx))
                        .map(|(q, _)| q.clone())
                        .ok_or_else(|| {
                            XError::new(
                                "XTSE3075",
                                "xsl:original does not refer to an overridden template",
                            )
                        })?
                } else {
                    match self
                        .pkg_templates
                        .get(self.pkg_of(e))
                        .and_then(|m| m.get(&plain))
                    {
                        Some(m) => m.clone(),
                        None => mangle(self.pkg_of(e), &plain),
                    }
                };
                if !self.named_templates.contains(&name) {
                    return serr("XTSE0650", format!("No template named {}", n));
                }
                Instr::CallTemplate {
                    name,
                    params: self.with_params(e, base, scope)?,
                    compat: sc.xpath1_compat,
                }
            }
            "for-each" => {
                let select = self
                    .expr_attr(e, "select", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:for-each requires select"))?;
                let sorts = self.sorts(e, base, scope)?;
                let body = self.compile_body_skip(e, base, scope, &["sort"])?;
                Instr::ForEach {
                    select,
                    sorts,
                    body,
                }
            }
            "for-each-group" => {
                let select = self
                    .expr_attr(e, "select", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:for-each-group requires select"))?;
                let n_kinds = [
                    "group-by",
                    "group-adjacent",
                    "group-starting-with",
                    "group-ending-with",
                ]
                .iter()
                .filter(|a| get_attr(e, a).is_some())
                .count();
                if n_kinds != 1 {
                    return serr(
                        "XTSE1080",
                        "xsl:for-each-group requires exactly one grouping attribute",
                    );
                }
                let kind = if let Some(x) = self.expr_attr(e, "group-by", base, scope)? {
                    GroupKind::By(x)
                } else if let Some(x) = self.expr_attr(e, "group-adjacent", base, scope)? {
                    GroupKind::Adjacent(x)
                } else if let Some(p) = get_attr(e, "group-starting-with") {
                    GroupKind::StartingWith(compile_pattern(&p, &sc, scope)?)
                } else {
                    GroupKind::EndingWith(compile_pattern(
                        &get_attr(e, "group-ending-with").unwrap(),
                        &sc,
                        scope,
                    )?)
                };
                let collation = self.avt(e, "collation", base, scope)?;
                if collation.is_some() && !matches!(kind, GroupKind::By(_) | GroupKind::Adjacent(_))
                {
                    return serr(
                        "XTSE1090",
                        "collation is only allowed with group-by or group-adjacent",
                    );
                }
                let composite = get_attr(e, "composite")
                    .map(|v| parse_yes_no(&v, "composite"))
                    .transpose()?
                    .unwrap_or(false);
                let sorts = self.sorts(e, base, scope)?;
                let body = self.compile_body_skip(e, base, scope, &["sort"])?;
                Instr::ForEachGroup {
                    select,
                    kind,
                    sorts,
                    body,
                    collation,
                    composite,
                }
            }
            "if" => {
                let test = self
                    .expr_attr(e, "test", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:if requires test"))?;
                Instr::If {
                    test,
                    body: self.compile_body(e, base, scope)?,
                }
            }
            "choose" => {
                let mut whens = vec![];
                let mut otherwise = None;
                for c in elem_children(e) {
                    if !self.use_when(&c)? {
                        continue;
                    }
                    if is_xsl(&c, "when") {
                        if otherwise.is_some() {
                            return serr("XTSE0010", "xsl:when after xsl:otherwise");
                        }
                        let t = self
                            .expr_attr(&c, "test", base, scope)?
                            .ok_or_else(|| XError::new("XTSE0010", "xsl:when requires test"))?;
                        whens.push((t, self.compile_body(&c, base, scope)?));
                    } else if is_xsl(&c, "otherwise") {
                        if otherwise.is_some() {
                            return serr("XTSE0010", "Multiple xsl:otherwise");
                        }
                        otherwise = Some(self.compile_body(&c, base, scope)?);
                    } else if !is_xsl(&c, "fallback") {
                        return serr(
                            "XTSE0010",
                            format!("{} not allowed in xsl:choose", c.name().unwrap().lexical()),
                        );
                    }
                }
                if e.children()
                    .any(|c| c.kind() == NodeKind::Text && !c.value().trim().is_empty())
                {
                    return serr("XTSE0010", "Text not allowed in xsl:choose");
                }
                if whens.is_empty() {
                    return serr("XTSE0010", "xsl:choose requires at least one xsl:when");
                }
                Instr::Choose { whens, otherwise }
            }
            "message" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                Instr::Message {
                    select,
                    body: self.compile_body(e, base, scope)?,
                    terminate: self.avt(e, "terminate", base, scope)?,
                    code: self.avt(e, "error-code", base, scope)?,
                }
            }
            "number" => {
                let level = get_attr(e, "level").unwrap_or_else(|| "single".into());
                if !matches!(level.as_str(), "single" | "multiple" | "any") {
                    return serr("XTSE0020", format!("Invalid level '{}'", level));
                }
                let value = self.expr_attr(e, "value", base, scope)?;
                let select = self.expr_attr(e, "select", base, scope)?;
                if value.is_some()
                    && (select.is_some()
                        || get_attr(e, "count").is_some()
                        || get_attr(e, "from").is_some()
                        || get_attr(e, "level").is_some())
                {
                    return serr(
                        "XTSE0975",
                        "xsl:number value attribute conflicts with select/count/from/level",
                    );
                }
                let count = match get_attr(e, "count") {
                    Some(p) => Some(compile_pattern(&p, &sc, scope)?),
                    None => None,
                };
                let from = match get_attr(e, "from") {
                    Some(p) => Some(compile_pattern(&p, &sc, scope)?),
                    None => None,
                };
                let spec = NumberSpec {
                    value,
                    select,
                    level,
                    count,
                    from,
                    format: self
                        .avt(e, "format", base, scope)?
                        .unwrap_or_else(|| Avt::lit("1")),
                    lang: self.avt(e, "lang", base, scope)?,
                    letter_value: self.avt(e, "letter-value", base, scope)?,
                    ordinal: self.avt(e, "ordinal", base, scope)?,
                    grouping_separator: self.avt(e, "grouping-separator", base, scope)?,
                    grouping_size: self.avt(e, "grouping-size", base, scope)?,
                    start_at: self.avt(e, "start-at", base, scope)?,
                };
                Instr::Number(Box::new(spec))
            }
            "analyze-string" => {
                let select = self
                    .expr_attr(e, "select", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:analyze-string requires select"))?;
                let regex = self
                    .avt(e, "regex", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:analyze-string requires regex"))?;
                let flags = self.avt(e, "flags", base, scope)?;
                let mut matching = None;
                let mut non_matching = None;
                for c in elem_children(e) {
                    if is_xsl(&c, "matching-substring") {
                        if non_matching.is_some() || matching.is_some() {
                            return serr("XTSE0010", "xsl:matching-substring out of order");
                        }
                        matching = Some(self.compile_body(&c, base, scope)?);
                    } else if is_xsl(&c, "non-matching-substring") {
                        if non_matching.is_some() {
                            return serr("XTSE0010", "Duplicate xsl:non-matching-substring");
                        }
                        non_matching = Some(self.compile_body(&c, base, scope)?);
                    } else if !is_xsl(&c, "fallback") {
                        return serr("XTSE0010", "Invalid child of xsl:analyze-string");
                    }
                }
                if matching.is_none() && non_matching.is_none() {
                    return serr(
                        "XTSE1130",
                        "xsl:analyze-string requires matching-substring or non-matching-substring",
                    );
                }
                if let (Some(r), f) = (regex.as_literal(), flags.as_ref().map(|f| f.as_literal())) {
                    let fl = f.flatten().unwrap_or("");
                    if flags.is_none() || f.is_some() && f.unwrap().is_some() {
                        let re = crate::xpath::regex::Regex::new(r, fl)
                            .map_err(|e| XError::new("XTDE1140", e.msg))?;
                        if re.matches_empty() {
                            return serr("XTDE1150", "Regex matches the empty string");
                        }
                    }
                }
                Instr::AnalyzeString {
                    select,
                    regex,
                    flags,
                    matching,
                    non_matching,
                }
            }
            "result-document" => {
                let href = self.avt(e, "href", base, scope)?;
                let format = self.avt(e, "format", base, scope)?;
                let mut props = vec![];
                for a in e.attributes() {
                    let an = a.name().unwrap();
                    if an.ns.is_some() {
                        continue;
                    }
                    if matches!(
                        &*an.local,
                        "href" | "format" | "validation" | "type" | "use-when"
                    ) {
                        continue;
                    }
                    let av = Avt {
                        parts: parse_avt(&a.value(), &sc, scope, false)?,
                    };
                    props.push((an.local.to_string(), av));
                }
                Instr::ResultDocument {
                    href,
                    format,
                    props,
                    body: self.compile_body(e, base, scope)?,
                    ns_ctx: self.ns_ctx(e),
                }
            }
            "try" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let mut body = match select {
                    Some(s) => vec![Instr::Sequence(s)],
                    None => vec![],
                };
                let mut catches = vec![];
                let mut seen_catch = false;
                let mark = scope.mark();
                let mut tmp_body_elems = vec![];
                for c in e.children() {
                    if c.kind() == NodeKind::Element && is_xsl(&c, "catch") {
                        seen_catch = true;
                        let csc = self.sc_for(&c, base);
                        let mut errors = vec![];
                        for tok in get_attr(&c, "errors")
                            .unwrap_or_else(|| "*".into())
                            .split_whitespace()
                        {
                            errors.push(parse_name_test(tok, &csc)?);
                        }
                        let m = scope.mark();
                        let errq = |l: &str| QName::new(Some("err"), Some(ERR_NS), l);
                        let slots = [
                            scope.declare(errq("code")),
                            scope.declare(errq("description")),
                            scope.declare(errq("value")),
                            scope.declare(errq("module")),
                            scope.declare(errq("line-number")),
                            scope.declare(errq("column-number")),
                            scope.declare(errq("additional")),
                        ];
                        let cb = match self.expr_attr(&c, "select", base, scope)? {
                            Some(s) => vec![Instr::Sequence(s)],
                            None => self.compile_body(&c, base, scope)?,
                        };
                        scope.release(m);
                        catches.push(CatchClause {
                            errors,
                            body: cb,
                            slots,
                        });
                    } else if seen_catch && c.kind() == NodeKind::Element && !is_xsl(&c, "fallback")
                    {
                        return serr("XTSE0010", "Only xsl:catch may follow xsl:catch");
                    } else if c.kind() == NodeKind::Element && !is_xsl(&c, "fallback") {
                        tmp_body_elems.push(c);
                    } else if c.kind() == NodeKind::Text
                        && !c.value().trim().is_empty()
                        && !seen_catch
                    {
                        tmp_body_elems.push(c);
                    }
                }
                scope.release(mark);
                if catches.is_empty() {
                    return serr("XTSE0010", "xsl:try requires at least one xsl:catch");
                }
                if !body.is_empty() && !tmp_body_elems.is_empty() {
                    return serr("XTSE3140", "xsl:try must not have both select and content");
                }
                // compile try body (excluding catches)
                if body.is_empty() {
                    body = self.compile_body_skip(e, base, scope, &["catch"])?;
                }
                let rollback = get_attr(e, "rollback-output")
                    .map(|v| parse_yes_no(&v, "rollback-output"))
                    .transpose()?
                    .unwrap_or(true);
                Instr::Try {
                    body,
                    catches,
                    rollback,
                }
            }
            "iterate" => {
                let select = self
                    .expr_attr(e, "select", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:iterate requires select"))?;
                let mark = scope.mark();
                let mut params = vec![];
                for c in elem_children(e) {
                    if is_xsl(&c, "param") {
                        let p = self.compile_param(&c, base, scope)?;
                        params.push((p.slot, p.value));
                    }
                }
                let mut on_completion = None;
                for c in elem_children(e) {
                    if is_xsl(&c, "on-completion") {
                        on_completion = Some(match self.expr_attr(&c, "select", base, scope)? {
                            Some(s) => vec![Instr::Sequence(s)],
                            None => self.compile_body(&c, base, scope)?,
                        });
                    }
                }
                let body = self.compile_body_skip(e, base, scope, &["param", "on-completion"])?;
                scope.release(mark);
                Instr::Iterate {
                    select,
                    params,
                    body,
                    on_completion,
                }
            }
            "next-iteration" => {
                let mut params = vec![];
                for c in elem_children(e) {
                    if is_xsl(&c, "with-param") {
                        let csc = self.sc_for(&c, base);
                        let name =
                            resolve_qname(&get_attr(&c, "name").unwrap_or_default(), &csc, false)?;
                        let slot = scope.resolve(&name).ok_or_else(|| {
                            XError::new(
                                "XTSE3130",
                                format!(
                                    "xsl:next-iteration parameter {} is not declared",
                                    name.lexical()
                                ),
                            )
                        })?;
                        let as_type = match get_attr(&c, "as") {
                            Some(t) => Some(parse_sequence_type(&t, &csc)?),
                            None => None,
                        };
                        let v = self.var_value(&c, &csc, base, scope, as_type)?;
                        params.push((slot, v));
                    }
                }
                Instr::NextIteration { params }
            }
            "break" => {
                let body = match self.expr_attr(e, "select", base, scope)? {
                    Some(s) => vec![Instr::Sequence(s)],
                    None => self.compile_body(e, base, scope)?,
                };
                Instr::Break { body }
            }
            "where-populated" => Instr::WherePopulated {
                body: self.compile_body(e, base, scope)?,
            },
            "on-empty" => Instr::OnEmpty {
                body: match self.expr_attr(e, "select", base, scope)? {
                    Some(s) => vec![Instr::Sequence(s)],
                    None => self.compile_body(e, base, scope)?,
                },
            },
            "on-non-empty" => Instr::OnNonEmpty {
                body: match self.expr_attr(e, "select", base, scope)? {
                    Some(s) => vec![Instr::Sequence(s)],
                    None => self.compile_body(e, base, scope)?,
                },
            },
            "map" => Instr::Map {
                body: self.compile_body(e, base, scope)?,
            },
            "map-entry" => {
                let key = self
                    .expr_attr(e, "key", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:map-entry requires key"))?;
                let value = match self.expr_attr(e, "select", base, scope)? {
                    Some(s) => VarValue::Select(s, None),
                    None => VarValue::Seq(self.compile_body(e, base, scope)?, SeqType::any()),
                };
                Instr::MapEntry { key, value }
            }
            "evaluate" => {
                let xpath = self
                    .expr_attr(e, "xpath", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:evaluate requires xpath"))?;
                let context_item = self.expr_attr(e, "context-item", base, scope)?;
                let params_map = self.expr_attr(e, "with-params", base, scope)?;
                let ns_context_expr = self.expr_attr(e, "namespace-context", base, scope)?;
                let as_type = match get_attr(e, "as") {
                    Some(t) => Some(parse_sequence_type(&t, &sc)?),
                    None => None,
                };
                let mut with_params = vec![];
                for c in elem_children(e) {
                    if is_xsl(&c, "with-param") {
                        let csc = self.sc_for(&c, base);
                        let name =
                            resolve_qname(&get_attr(&c, "name").unwrap_or_default(), &csc, false)?;
                        let v = self.var_value(&c, &csc, base, scope, None)?;
                        with_params.push((name, v));
                    }
                }
                Instr::Evaluate {
                    xpath,
                    context_item,
                    with_params,
                    params_map,
                    ns_ctx: self.ns_ctx(e),
                    default_ns: inherited_attr(e, "xpath-default-namespace"),
                    base_uri: e.base_uri(),
                    as_type,
                    ns_context_expr,
                }
            }
            "assert" => {
                let test = self
                    .expr_attr(e, "test", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:assert requires test"))?;
                let select = self.expr_attr(e, "select", base, scope)?;
                Instr::Assert {
                    test,
                    select,
                    body: self.compile_body(e, base, scope)?,
                    code: self.avt(e, "error-code", base, scope)?,
                }
            }
            "perform-sort" => {
                let select = self.expr_attr(e, "select", base, scope)?;
                let sorts = self.sorts(e, base, scope)?;
                if sorts.is_empty() {
                    return serr("XTSE0010", "xsl:perform-sort requires xsl:sort");
                }
                let body = self.compile_body_skip(e, base, scope, &["sort"])?;
                if select.is_some() && !body.is_empty() {
                    return serr(
                        "XTSE1040",
                        "xsl:perform-sort must not have both select and content",
                    );
                }
                Instr::PerformSort {
                    select,
                    sorts,
                    body,
                }
            }
            "source-document" | "stream" => {
                let href = self
                    .avt(e, "href", base, scope)?
                    .ok_or_else(|| XError::new("XTSE0010", "xsl:source-document requires href"))?;
                Instr::SourceDocument {
                    href,
                    body: self.compile_body(e, base, scope)?,
                }
            }
            "fork" => {
                let mut body = vec![];
                for c in elem_children(e) {
                    if is_xsl(&c, "sequence") || is_xsl(&c, "for-each-group") {
                        body.push(self.compile_instr(&c, base, scope)?);
                    }
                }
                Instr::Fork { body }
            }
            "merge" => {
                let mut sources = vec![];
                let mut action = vec![];
                for c in elem_children(e) {
                    if is_xsl(&c, "merge-source") {
                        let for_each_item = self.expr_attr(&c, "for-each-item", base, scope)?;
                        let for_each_source = self.expr_attr(&c, "for-each-source", base, scope)?;
                        let select =
                            self.expr_attr(&c, "select", base, scope)?.ok_or_else(|| {
                                XError::new("XTSE0010", "merge-source requires select")
                            })?;
                        let mut keys = vec![];
                        for k in elem_children(&c) {
                            if is_xsl(&k, "merge-key") {
                                let select = self.expr_attr(&k, "select", base, scope)?;
                                let body = if select.is_none() {
                                    Some(self.compile_body(&k, base, scope)?)
                                } else {
                                    None
                                };
                                keys.push(SortKey {
                                    select,
                                    body,
                                    order: self.avt(&k, "order", base, scope)?,
                                    data_type: self.avt(&k, "data-type", base, scope)?,
                                    case_order: self.avt(&k, "case-order", base, scope)?,
                                    lang: self.avt(&k, "lang", base, scope)?,
                                    collation: self.avt(&k, "collation", base, scope)?,
                                    stable: None,
                                });
                            }
                        }
                        let sort_before_merge = get_attr(&c, "sort-before-merge")
                            .map(|v| parse_yes_no(&v, "sort-before-merge"))
                            .transpose()?
                            .unwrap_or(false);
                        sources.push(MergeSource {
                            name: get_attr(&c, "name"),
                            for_each_item,
                            for_each_source,
                            select,
                            keys,
                            sort_before_merge,
                        });
                    } else if is_xsl(&c, "merge-action") {
                        action = self.compile_body(&c, base, scope)?;
                    }
                }
                Instr::Merge { sources, action }
            }
            "fallback" => Instr::Fallback,
            "variable" => unreachable!(),
            other => {
                if forwards_compatible(e) {
                    let fbs: Vec<NodeRef> = elem_children(e)
                        .into_iter()
                        .filter(|c| is_xsl(c, "fallback"))
                        .collect();
                    if fbs.is_empty() {
                        return Ok(Instr::Error(
                            "XTDE1450".into(),
                            format!("Unknown XSLT instruction xsl:{}", other),
                        ));
                    }
                    let mut body = vec![];
                    for f in fbs {
                        body.extend(self.compile_body(&f, base, scope)?);
                    }
                    return Ok(Instr::SequenceBody(body));
                }
                return serr(
                    "XTSE0010",
                    format!("Unknown XSLT instruction xsl:{}", other),
                );
            }
        })
    }
}

fn forwards_compatible(e: &NodeRef) -> bool {
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            let v = if xsl_local(&n).is_some() {
                n.attr_value("version")
            } else {
                n.attribute(XSL, "version").map(|a| a.value())
            };
            if let Some(v) = v {
                return v.trim().parse::<f64>().map(|f| f > 3.0).unwrap_or(false);
            }
        }
        cur = n.parent();
    }
    false
}

fn is_extension_ns(e: &NodeRef, ns: &str) -> bool {
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            let v = if xsl_local(&n).is_some() {
                n.attr_value("extension-element-prefixes")
            } else {
                n.attribute(XSL, "extension-element-prefixes")
                    .map(|a| a.value())
            };
            if let Some(v) = v {
                for p in v.split_whitespace() {
                    let u = if p == "#default" {
                        n.lookup_prefix("")
                    } else {
                        n.lookup_prefix(p)
                    };
                    if u.as_deref() == Some(ns) {
                        return true;
                    }
                }
            }
        }
        cur = n.parent();
    }
    false
}

fn excluded_namespaces(e: &NodeRef) -> XResult<HashSet<String>> {
    let mut out = HashSet::new();
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            for attr in ["exclude-result-prefixes", "extension-element-prefixes"] {
                let v = if xsl_local(&n).is_some() {
                    n.attr_value(attr)
                } else {
                    n.attribute(XSL, attr).map(|a| a.value())
                };
                if let Some(v) = v {
                    for p in v.split_whitespace() {
                        if p == "#all" {
                            for (_, u) in n.in_scope_namespaces() {
                                out.insert(u.to_string());
                            }
                        } else {
                            let u = if p == "#default" {
                                n.lookup_prefix("")
                            } else {
                                n.lookup_prefix(p)
                            };
                            match u {
                                Some(u) => {
                                    out.insert(u.to_string());
                                }
                                None => {
                                    return serr(
                                        "XTSE0808",
                                        format!("Undeclared prefix '{}' in {}", p, attr),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
        cur = n.parent();
    }
    Ok(out)
}

/// Find an inherited standard attribute ([xsl:]name on ancestors)
pub fn inherited_attr(e: &NodeRef, name: &str) -> Option<String> {
    let mut cur = Some(e.clone());
    while let Some(n) = cur {
        if n.kind() == NodeKind::Element {
            let v = if xsl_local(&n).is_some() {
                get_attr(&n, name)
            } else {
                n.attribute(XSL, name).map(|a| a.value().to_string())
            };
            if let Some(v) = v {
                return Some(v.trim().to_string());
            }
        }
        cur = n.parent();
    }
    None
}

fn inherited_default_mode(e: &NodeRef, sc: &StaticContext) -> XResult<Option<QName>> {
    match inherited_attr(e, "default-mode") {
        None => Ok(None),
        Some(m) if m == "#unnamed" => Ok(None),
        Some(m) => Ok(Some(resolve_qname(&m, sc, false)?)),
    }
}

fn expand_text(e: &NodeRef) -> bool {
    inherited_attr(e, "expand-text")
        .map(|v| matches!(v.as_str(), "yes" | "true" | "1"))
        .unwrap_or(false)
}

fn parse_name_test(tok: &str, sc: &StaticContext) -> XResult<NameTest> {
    if tok == "*" {
        return Ok(NameTest::Any);
    }
    if let Some(p) = tok.strip_suffix(":*") {
        let u = sc
            .namespaces
            .get(p)
            .ok_or_else(|| XError::new("XTSE0280", format!("Undeclared prefix {}", p)))?;
        return Ok(NameTest::AnyLocal(Some(Rc::from(u.as_str()))));
    }
    if let Some(l) = tok.strip_prefix("*:") {
        return Ok(NameTest::AnyNs(Rc::from(l)));
    }
    if let Some(rest) = tok.strip_prefix("Q{") {
        let e = rest.find('}').unwrap_or(0);
        if &rest[e + 1..] == "*" {
            return Ok(NameTest::AnyLocal(Some(Rc::from(&rest[..e]))));
        }
    }
    Ok(NameTest::Name(resolve_qname(tok, sc, false)?))
}

/// Parse an attribute value template (or text value template).
pub fn parse_avt(
    s: &str,
    sc: &StaticContext,
    scope: &mut VarScope,
    tvt: bool,
) -> XResult<Vec<AvtPart>> {
    let code = if tvt { "XTSE0350" } else { "XTSE0350" };
    let mut parts = vec![];
    let mut lit = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'{' {
            if i + 1 < b.len() && b[i + 1] == b'{' {
                lit.push('{');
                i += 2;
                continue;
            }
            if !lit.is_empty() {
                parts.push(AvtPart::Lit(Rc::from(lit.as_str())));
                lit.clear();
            }
            let (e, end) = parse_xpath_until_brace(s, i + 1, sc, scope).map_err(|e| {
                if e.is("XPST0003") {
                    XError::new(if tvt { "XTSE0350" } else { "XTSE0350" }, e.msg)
                } else {
                    e
                }
            })?;
            parts.push(AvtPart::Expr(e));
            i = end + 1;
        } else if c == b'}' {
            if i + 1 < b.len() && b[i + 1] == b'}' {
                lit.push('}');
                i += 2;
                continue;
            }
            return serr(
                code,
                format!("Unmatched '}}' in attribute value template '{}'", s),
            );
        } else {
            let ch = s[i..].chars().next().unwrap();
            lit.push(ch);
            i += ch.len_utf8();
        }
    }
    if !lit.is_empty() || parts.is_empty() {
        parts.push(AvtPart::Lit(Rc::from(lit.as_str())));
    }
    Ok(parts)
}

pub fn build_ser_params(
    attrs: &HashMap<String, String>,
    char_maps: &HashMap<QName, HashMap<char, String>>,
) -> XResult<SerParams> {
    let mut sp = SerParams::default();
    if let Some(pd) = attrs.get("#parameter-document") {
        let path = crate::uri::to_file_path(pd)
            .ok_or_else(|| XError::new("XTSE0090", "Cannot resolve parameter-document"))?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            XError::new("SEPM0017", format!("Cannot read parameter document: {}", e))
        })?;
        let d = parse_document(
            &text,
            &ParseOptions {
                namespaces: true,
                ..Default::default()
            },
        )
        .map_err(|e| XError::new("SEPM0017", e.to_string()))?;
        sp = crate::xpath::lib_misc::ser_params_from_node(&d.root())?;
        sp.omit_xml_declaration = attrs
            .get("omit-xml-declaration")
            .map(|v| matches!(v.trim(), "yes" | "true" | "1"))
            .unwrap_or(sp.omit_xml_declaration);
    }
    let mut method_set = false;
    for (k, v) in attrs {
        let v = v.trim();
        let yn = |x: &str| -> XResult<bool> {
            parse_yes_no(x, k)
                .map_err(|_| XError::new("XTSE0020", format!("Invalid value for {}", k)))
        };
        match k.as_str() {
            "method" => {
                sp.method = method_from_str(v).ok_or_else(|| {
                    if v.contains(':') {
                        XError::new("SEPM0016", "Unsupported output method")
                    } else {
                        XError::new("XTSE1570", format!("Invalid output method '{}'", v))
                    }
                })?;
                method_set = true;
                sp.method_explicit = true;
            }
            "indent" => sp.indent = yn(v)?,
            "omit-xml-declaration" => sp.omit_xml_declaration = yn(v)?,
            "standalone" => {
                sp.standalone = match v {
                    "omit" => None,
                    _ => Some(if yn(v)? { "yes".into() } else { "no".into() }),
                }
            }
            "doctype-public" => sp.doctype_public = Some(v.to_string()),
            "doctype-system" => sp.doctype_system = Some(v.to_string()),
            "encoding" => sp.encoding = v.to_string(),
            "item-separator" => sp.item_separator = Some(attrs[k].clone()),
            "html-version" => sp.html_version = v.parse().unwrap_or(5.0),
            "include-content-type" => sp.include_content_type = yn(v)?,
            "escape-uri-attributes" => sp.escape_uri_attributes = yn(v)?,
            "undeclare-prefixes" => sp.undeclare_prefixes = yn(v)?,
            "normalization-form" => sp.normalization_form = Some(v.to_string()),
            "media-type" => sp.media_type = Some(v.to_string()),
            "byte-order-mark" => sp.byte_order_mark = yn(v)?,
            "version" => sp.version = v.to_string(),
            "json-node-output-method" => {
                sp.json_node_output_method = method_from_str(v).unwrap_or(Method::Xml)
            }
            "allow-duplicate-names" => sp.allow_duplicate_names = yn(v)?,
            "build-tree" | "parameter-document" | "#parameter-document" => {}
            "cdata-section-elements" | "suppress-indentation" => {
                let mut qs = vec![];
                for tok in v.split_whitespace() {
                    if let Some(rest) = tok.strip_prefix("Q{") {
                        let e = rest.find('}').unwrap_or(0);
                        qs.push(QName::new(None, Some(&rest[..e]), &rest[e + 1..]));
                    }
                }
                if k == "cdata-section-elements" {
                    sp.cdata_section_elements = qs;
                } else {
                    sp.suppress_indentation = qs;
                }
            }
            "use-character-maps" => {
                for tok in v.split_whitespace() {
                    if let Some(rest) = tok.strip_prefix("Q{") {
                        let e = rest.find('}').unwrap_or(0);
                        let q = QName::new(None, Some(&rest[..e]), &rest[e + 1..]);
                        let m = char_maps.get(&q).ok_or_else(|| {
                            XError::new("XTSE1590", format!("Unknown character map {}", tok))
                        })?;
                        for (c, s) in m {
                            sp.character_map.insert(*c, s.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let _ = method_set;
    if sp.method == Method::Html && !attrs.contains_key("indent") {
        sp.indent = true;
    }
    if sp.method == Method::Xhtml && !attrs.contains_key("indent") {
        sp.indent = false;
    }
    let _ = Atomic::Boolean(true);
    Ok(sp)
}
