//! XSLT runtime.

use super::output::*;
use super::pattern;
use super::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::compare::*;
use crate::xdm::item::*;
use crate::xdm::types::*;
use crate::xml::serialize::SerParams;
use crate::xml::tree::*;
use crate::xpath::eval::*;
use crate::xpath::format::DecimalFormat;
use crate::xpath::func::{FnKind, Function};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Default)]
pub enum IterSignal {
    #[default]
    None,
    Next(Vec<(usize, Seq)>),
    Break,
}

#[derive(Default)]
pub struct XsltState {
    pub out: Out,
    pub current_template: Option<usize>,
    pub current_rule: Option<usize>,
    pub current_mode: Option<QName>,
    pub tunnel: Rc<HashMap<QName, Rc<Seq>>>,
    pub current_group: Option<Rc<Seq>>,
    pub current_key: Option<Rc<Seq>>,
    pub regex_groups: Option<Rc<Vec<Option<String>>>>,
    pub key_index: HashMap<(QName, u64, u32), Rc<HashMap<KeyVal, Vec<NodeRef>>>>,
    pub result_docs: Vec<(String, Seq, SerParams)>,
    pub current_item: Option<Item>,
    pub iter_signal: IterSignal,
    pub global_context: Option<Item>,
    pub params: HashMap<QName, Seq>,
    pub strip_cache: HashMap<u64, Rc<Document>>,
    pub in_function: usize,
    pub temp_output: usize,
    pub base_output_uri: Option<String>,
    pub current_output_uri: Option<String>,
    pub fn_cache: HashMap<(usize, Vec<String>), Seq>,
    pub keys_building: Vec<QName>,
    pub merge_group: Option<Rc<HashMap<String, Seq>>>,
    pub merge_key: Option<Rc<Seq>>,
    pub accumulators: HashMap<(QName, u64), Rc<HashMap<u32, (Seq, Seq)>>>,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum KeyVal {
    One(MapKey),
    Composite(Vec<MapKey>),
}

fn ss_of(c: &Ctx) -> XResult<Rc<Stylesheet>> {
    c.xslt
        .clone()
        .ok_or_else(|| XError::new("XTDE0000", "No stylesheet"))
}

// ---------------------------------------------------------------------------
// Public API

pub struct Transform {
    pub ss: Rc<Stylesheet>,
    pub params: Vec<(QName, Seq)>,
    pub initial_mode: Option<QName>,
    pub initial_mode_set: bool,
    pub initial_template: Option<QName>,
    pub initial_function: Option<(QName, Vec<Seq>)>,
    pub source: Option<Item>,
    pub initial_match_selection: Option<Seq>,
    pub global_context_item: Option<Item>,
    pub env: Option<DynEnv>,
    pub base_output_uri: Option<String>,
    pub template_params: Vec<(QName, Seq, bool)>,
    pub raw_result: bool,
}

pub struct TransformResult {
    pub principal: Seq,
    pub ser: SerParams,
    pub secondary: Vec<(String, Seq, SerParams)>,
    pub messages: Vec<String>,
    pub build_tree: bool,
}

impl TransformResult {
    pub fn serialize(&self) -> XResult<String> {
        if !self.ser.method_explicit && self.ser.method == crate::xml::serialize::Method::Xml {
            // default output method depends on the first element of the result
            if let Some(Item::Node(d)) = self.principal.first() {
                let first = if d.kind() == NodeKind::Document {
                    d.children()
                        .find(|c| matches!(c.kind(), NodeKind::Element | NodeKind::Text))
                } else {
                    None
                };
                if let Some(e) = first.filter(|e| e.kind() == NodeKind::Element) {
                    let q = e.name().unwrap();
                    let preceding_text = d
                        .children()
                        .take_while(|c| c != &e)
                        .any(|c| c.kind() == NodeKind::Text && !c.value().trim().is_empty());
                    if q.local.eq_ignore_ascii_case("html") && !preceding_text {
                        let mut sp = self.ser.clone();
                        if q.ns.is_none() {
                            sp.method = crate::xml::serialize::Method::Html;
                            sp.indent = true;
                        } else if q.ns_str() == "http://www.w3.org/1999/xhtml" {
                            sp.method = crate::xml::serialize::Method::Xhtml;
                        }
                        return crate::xml::serialize::serialize(&self.principal, &sp);
                    }
                }
            }
        }
        crate::xml::serialize::serialize(&self.principal, &self.ser)
    }
}

impl Transform {
    pub fn new(ss: Rc<Stylesheet>) -> Transform {
        Transform {
            ss,
            params: vec![],
            initial_mode: None,
            initial_mode_set: false,
            initial_template: None,
            initial_function: None,
            source: None,
            initial_match_selection: None,
            global_context_item: None,
            env: None,
            base_output_uri: None,
            template_params: vec![],
            raw_result: false,
        }
    }

    pub fn run(self) -> XResult<TransformResult> {
        let ss = self.ss.clone();
        let mut env = self.env.unwrap_or_default();
        if env.static_base_uri.is_none() {
            env.static_base_uri = ss.base_uri.clone();
        }
        for (k, v) in &ss.decimal_formats {
            env.decimal_formats
                .borrow_mut()
                .insert(k.clone(), v.clone());
        }
        *env.namespaces.borrow_mut() = ss.namespaces.clone();
        let env = Rc::new(env);
        let mut ctx = Ctx::new(env.clone());
        ctx.xslt = Some(ss.clone());
        ctx.globals = ss
            .globals
            .iter()
            .map(|g| match &g.static_value {
                Some(v) => GlobalSlot::Done(v.clone()),
                None => GlobalSlot::Pending,
            })
            .collect();
        for (q, v) in self.params {
            ctx.xs.params.insert(q, v);
        }
        ctx.xs.base_output_uri = self.base_output_uri.clone();
        ctx.xs.current_output_uri = self.base_output_uri.clone();
        // source with whitespace stripping
        let source = match self.source {
            Some(Item::Node(n)) => {
                let d = strip_doc(&mut ctx, &n.doc);
                Some(Item::Node(if Rc::ptr_eq(&d, &n.doc) {
                    n
                } else {
                    d.root()
                }))
            }
            other => other,
        };
        let gci = self.global_context_item.clone().or(source.clone());
        let gci = match gci {
            Some(Item::Node(n)) if n.idx == 0 => {
                let d = strip_doc(&mut ctx, &n.doc);
                Some(Item::Node(d.root()))
            }
            other => other,
        };
        if ss.global_context_item_use.as_deref() == Some("absent") {
            ctx.xs.global_context = None;
        } else {
            ctx.xs.global_context = gci.clone();
        }
        if let (Some(t), Some(g)) = (&ss.global_context_item_type, &ctx.xs.global_context) {
            if !t.matches(std::slice::from_ref(g)) {
                return Err(XError::new(
                    "XTTE0590",
                    "Global context item does not match required type",
                ));
            }
        }
        if ss.global_context_item_use.as_deref() == Some("required")
            && ctx.xs.global_context.is_none()
        {
            return Err(XError::new("XTDE3086", "A global context item is required"));
        }
        // check required params early
        for (i, g) in ss.globals.iter().enumerate() {
            if g.is_param
                && g.required
                && !ctx.xs.params.contains_key(&g.name)
                && g.static_value.is_none()
            {
                let _ = i;
                return Err(XError::new(
                    "XTDE0050",
                    format!("Required parameter ${} not supplied", g.name.lexical()),
                ));
            }
        }
        let ser = ss.outputs.get(&None).cloned().unwrap_or_default();
        let build_tree = !self.raw_result
            && !matches!(
                ser.method,
                crate::xml::serialize::Method::Json | crate::xml::serialize::Method::Adaptive
            );
        if build_tree {
            ctx.xs.out.push_document();
        } else {
            ctx.xs.out.push_seq();
        }
        if let Some((fname, args)) = &self.initial_function {
            let idx = ss
                .fn_index
                .get(&(fname.clone(), args.len()))
                .copied()
                .ok_or_else(|| {
                    XError::new(
                        "XTDE0041",
                        format!("No function {}#{}", fname.lexical(), args.len()),
                    )
                })?;
            let r = call_user_function(&mut ctx, idx, args.clone())?;
            ctx.xs.out.items(r)?;
        } else if let Some(t) = &self.initial_template {
            if let Some(pubs) = &ss.public_templates {
                if !pubs.contains(t) {
                    return Err(XError::new(
                        "XTDE0040",
                        format!(
                            "Template {} is not public and cannot be used as an initial template",
                            t.lexical()
                        ),
                    ));
                }
            }
            let ti = *ss.named.get(t).ok_or_else(|| {
                XError::new("XTDE0040", format!("No template named {}", t.lexical()))
            })?;
            let focus = ctx.xs.global_context.clone().map(|i| Focus {
                item: i,
                pos: 1,
                size: 1,
            });
            ctx.focus = focus;
            ctx.xs.current_item = ctx.focus.as_ref().map(|f| f.item.clone());
            let params: Vec<(QName, Rc<Seq>, bool)> = self
                .template_params
                .iter()
                .map(|(q, v, t)| (q.clone(), Rc::new(v.clone()), *t))
                .collect();
            invoke_template(&mut ctx, ti, params, None)?;
        } else {
            let sel = match &self.initial_match_selection {
                Some(s) => s.clone(),
                None => source.clone().into_iter().collect(),
            };
            if sel.is_empty() && self.initial_match_selection.is_none() {
                if ss.has_initial_template {
                    let ti =
                        ss.named[&QName::new(Some("xsl"), Some(compile::XSL), "initial-template")];
                    ctx.focus = ctx.xs.global_context.clone().map(|i| Focus {
                        item: i,
                        pos: 1,
                        size: 1,
                    });
                    invoke_template(&mut ctx, ti, vec![], None)?;
                } else {
                    return Err(XError::new(
                        "XTDE0040",
                        "No source document and no initial template",
                    ));
                }
            } else {
                let mode = if self.initial_mode_set {
                    self.initial_mode.clone()
                } else {
                    ss.default_mode.clone()
                };
                if let Some(m) = &mode {
                    if !ss.modes.contains_key(&Some(m.clone())) {
                        return Err(XError::new(
                            "XTDE0045",
                            format!("Initial mode {} does not exist", m.lexical()),
                        ));
                    }
                }
                let params: Vec<(QName, Rc<Seq>, bool)> = self
                    .template_params
                    .iter()
                    .map(|(q, v, t)| (q.clone(), Rc::new(v.clone()), *t))
                    .collect();
                apply_templates_to(&mut ctx, sel, &mode, &params, &Rc::new(HashMap::new()))?;
            }
        }
        let principal = if build_tree {
            let d = ctx.xs.out.pop_document();
            vec![Item::Node(d.root())]
        } else {
            ctx.xs.out.pop_seq()
        };
        let msgs = env.messages.borrow().clone();
        let mut secondary = std::mem::take(&mut ctx.xs.result_docs);
        let (principal, ser) = match secondary.iter().position(|(u, _, _)| u.is_empty()) {
            Some(i) => {
                let empty_principal = principal.iter().all(|it| matches!(it, Item::Node(n) if n.kind() == NodeKind::Document && n.first_child().is_none()));
                if !empty_principal {
                    return Err(XError::new("XTDE1490", "The principal result was written both implicitly and by xsl:result-document"));
                }
                let (_, v, sp) = secondary.remove(i);
                (v, sp)
            }
            None => (principal, ser),
        };
        Ok(TransformResult {
            principal,
            ser,
            secondary,
            messages: msgs,
            build_tree,
        })
    }
}

// ---------------------------------------------------------------------------
// whitespace stripping

fn strip_decision(ss: &Stylesheet, q: &QName) -> bool {
    let mut best: Option<(i32, f64, bool)> = None;
    for (nt, strip, prec, prio) in &ss.strip.rules {
        if nt.matches(Some(q)) {
            let cand = (*prec, *prio, *strip);
            best = match best {
                None => Some(cand),
                Some(b) => {
                    if (cand.0, cand.1) >= (b.0, b.1) {
                        Some(cand)
                    } else {
                        Some(b)
                    }
                }
            };
        }
    }
    best.map(|b| b.2).unwrap_or(false)
}

pub fn strip_doc(c: &mut Ctx, d: &Rc<Document>) -> Rc<Document> {
    let ss = match &c.xslt {
        Some(s) => s.clone(),
        None => return d.clone(),
    };
    if ss.strip.rules.iter().all(|r| !r.1) || d.stripped.get() {
        return d.clone();
    }
    if let Some(x) = c.xs.strip_cache.get(&d.id) {
        return x.clone();
    }
    let mut b = TreeBuilder::new();
    fn rec(b: &mut TreeBuilder, n: &NodeRef, ss: &Stylesheet, preserve: bool) {
        match n.kind() {
            NodeKind::Document => {
                b.start_document();
                for ch in n.children() {
                    rec(b, &ch, ss, preserve);
                }
                b.end_document();
            }
            NodeKind::Element => {
                let pres = match n.attribute(XML_NS, "space") {
                    Some(a) => &*a.value() == "preserve",
                    None => preserve,
                };
                b.start_element(n.name().unwrap(), n.data().ns_decls.clone());
                for a in n.attributes() {
                    if let Ok(i) = b.attribute(a.name().unwrap(), a.value()) {
                        b.set_attr_flags(i, a.data().is_id, a.data().is_idrefs);
                    }
                }
                let strip_here = !pres && strip_decision(ss, n.name_ref().unwrap());
                for ch in n.children() {
                    if strip_here
                        && ch.kind() == NodeKind::Text
                        && ch
                            .value()
                            .chars()
                            .all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
                    {
                        continue;
                    }
                    rec(b, &ch, ss, pres);
                }
                b.end_element();
            }
            NodeKind::Text => b.text_rc(n.value()),
            NodeKind::Comment => b.comment(&n.value()),
            NodeKind::PI => b.pi(&n.local_name(), &n.value()),
            _ => {}
        }
    }
    rec(&mut b, &d.root(), &ss, false);
    let nd = b.finish();
    *nd.uri.borrow_mut() = d.uri.borrow().clone();
    *nd.base_uri.borrow_mut() = d.base_uri.borrow().clone();
    nd.stripped.set(true);
    let nd = {
        let mut x = nd;
        if let Some(m) = Rc::get_mut(&mut x) {
            m.unparsed_entities = d.unparsed_entities.clone();
        }
        x
    };
    c.xs.strip_cache.insert(d.id, nd.clone());
    nd
}

pub fn maybe_strip(c: &mut Ctx, d: Rc<Document>) -> Rc<Document> {
    if c.xslt.is_some() {
        strip_doc(c, &d)
    } else {
        d
    }
}

// ---------------------------------------------------------------------------
// globals, functions

pub fn eval_global(c: &mut Ctx, idx: usize) -> XResult<Rc<Seq>> {
    let ss = match &c.xslt {
        Some(s) => s.clone(),
        None => {
            return Err(XError::new(
                "XPDY0002",
                format!("Global variable {} has no value", idx),
            ))
        }
    };
    let g = &ss.globals[idx];
    if let Some(v) = &g.static_value {
        return Ok(v.clone());
    }
    if g.is_param {
        if let Some(v) = c.xs.params.get(&g.name).cloned() {
            let v = match &g.as_type {
                Some(t) => c
                    .coerce(v, t, || format!("parameter ${}", g.name.lexical()))
                    .map_err(|e| XError::new("XTTE0590", e.msg))?,
                None => v,
            };
            return Ok(Rc::new(v));
        }
        if g.required {
            return Err(XError::new(
                "XTDE0050",
                format!("Required parameter ${} not supplied", g.name.lexical()),
            ));
        }
    }
    let saved_frame = std::mem::replace(&mut c.frame, vec![empty_rc(); g.frame_size.max(1)]);
    let saved_focus = std::mem::replace(
        &mut c.focus,
        c.xs.global_context.clone().map(|i| Focus {
            item: i,
            pos: 1,
            size: 1,
        }),
    );
    let saved_cur = std::mem::replace(&mut c.xs.current_item, c.xs.global_context.clone());
    let saved_tmpl = c.xs.current_template.take();
    let saved_group = c.xs.current_group.take();
    let r = eval_var_value(c, &g.value, true).map_err(|e| {
        if e.is("XPDY0002") && c.xs.global_context.is_none() {
            XError::new("XPDY0002", e.msg)
        } else {
            e
        }
    });
    c.frame = saved_frame;
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    c.xs.current_template = saved_tmpl;
    c.xs.current_group = saved_group;
    let v = r?;
    let v = match &g.as_type {
        Some(t) if matches!(g.value, VarValue::Select(..)) => v,
        _ => v,
    };
    Ok(Rc::new(v))
}

pub fn call_user_function(c: &mut Ctx, i: usize, args: Vec<Seq>) -> XResult<Seq> {
    let ss = ss_of(c)?;
    let f = &ss.functions[i];
    let mut frame = vec![empty_rc(); f.frame_size.max(1)];
    let mut key = vec![];
    for (k, a) in args.into_iter().enumerate() {
        let (slot, t) = &f.params[k];
        let v = if t.is_any() {
            a
        } else {
            c.coerce(a, t, || {
                format!("argument {} of {}()", k + 1, f.name.lexical())
            })
            .map_err(|e| {
                if e.is("XPTY0004") {
                    XError::new("XPTY0004", e.msg)
                } else {
                    e
                }
            })?
        };
        if f.cache {
            key.push(format!("{:?}", v));
        }
        frame[*slot] = Rc::new(v);
    }
    if f.cache {
        if let Some(v) = c.xs.fn_cache.get(&(i, key.clone())) {
            return Ok(v.clone());
        }
    }
    c.depth += 1;
    if c.depth > 5000 {
        c.depth -= 1;
        return Err(XError::new("XTDE0000", "Too many nested function calls"));
    }
    let saved_frame = std::mem::replace(&mut c.frame, frame);
    let saved_focus = c.focus.take();
    let saved_cur = c.xs.current_item.take();
    let saved_tmpl = c.xs.current_template.take();
    let saved_rule = c.xs.current_rule.take();
    let saved_mode = c.xs.current_mode.take();
    let saved_group = c.xs.current_group.take();
    let saved_key = c.xs.current_key.take();
    let saved_rx = c.xs.regex_groups.take();
    c.xs.in_function += 1;
    c.xs.out.push_seq();
    let r = exec_body(c, &f.body);
    let out = c.xs.out.pop_seq();
    c.xs.in_function -= 1;
    c.frame = saved_frame;
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    c.xs.current_template = saved_tmpl;
    c.xs.current_rule = saved_rule;
    c.xs.current_mode = saved_mode;
    c.xs.current_group = saved_group;
    c.xs.current_key = saved_key;
    c.xs.regex_groups = saved_rx;
    c.depth -= 1;
    r?;
    let out = if f.ret.is_any() {
        out
    } else {
        c.coerce(out, &f.ret, || format!("result of {}()", f.name.lexical()))
            .map_err(|e| XError::new("XTTE0780", e.msg))?
    };
    if f.cache {
        c.xs.fn_cache.insert((i, key), out.clone());
    }
    Ok(out)
}

pub fn user_function_item(c: &mut Ctx, i: usize) -> XResult<Function> {
    let ss = ss_of(c)?;
    let f = &ss.functions[i];
    Ok(Function {
        kind: FnKind::User(i),
        name: Some(f.name.clone()),
        arity: f.params.len(),
        sig: Rc::new(FuncType {
            params: f.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: f.ret.clone(),
        }),
    })
}

pub fn lookup_user_function(c: &Ctx, q: &QName, arity: usize) -> Option<usize> {
    c.xslt
        .as_ref()
        .and_then(|s| s.fn_index.get(&(q.clone(), arity)).copied())
}

pub fn eval_xslt_expr(_c: &mut Ctx, _i: usize) -> XResult<Seq> {
    Err(XError::new("XTDE0000", "unsupported"))
}

pub fn decimal_format(c: &Ctx, name: Option<&str>) -> XResult<DecimalFormat> {
    let key = match name {
        None => String::new(),
        Some(n) => {
            let n = n.trim();
            if let Some(rest) = n.strip_prefix("Q{") {
                let e = rest
                    .find('}')
                    .ok_or_else(|| XError::new("FODF1280", "Invalid EQName"))?;
                format!("Q{{{}}}{}", &rest[..e], &rest[e + 1..])
            } else if let Some(i) = n.find(':') {
                let ns = c
                    .env
                    .namespaces
                    .borrow()
                    .get(&n[..i])
                    .cloned()
                    .ok_or_else(|| {
                        XError::new(
                            "FODF1280",
                            format!("Undeclared prefix in decimal format name '{}'", n),
                        )
                    })?;
                format!("Q{{{}}}{}", ns, &n[i + 1..])
            } else {
                if !crate::xml::parser::is_ncname(n) {
                    return Err(XError::new(
                        "FODF1280",
                        format!("Invalid decimal format name '{}'", n),
                    ));
                }
                format!("Q{{}}{}", n)
            }
        }
    };
    if let Some(df) = c.env.decimal_formats.borrow().get(&key) {
        return Ok(df.clone());
    }
    if key.is_empty() {
        return Ok(DecimalFormat::default());
    }
    Err(XError::new(
        "FODF1280",
        format!("Unknown decimal format '{}'", name.unwrap_or("")),
    ))
}

pub fn fn_transform(_c: &mut Ctx, _o: &Item) -> XResult<Seq> {
    Err(XError::new("FOXT0001", "fn:transform is not supported"))
}

// ---------------------------------------------------------------------------
// templates

fn set_focus(c: &mut Ctx, item: Item, pos: usize, size: usize) {
    c.xs.current_item = Some(item.clone());
    c.focus = Some(Focus { item, pos, size });
}

fn mode_name_of(c: &Ctx, m: &ModeRef) -> Option<QName> {
    match m {
        ModeRef::Named(q) => Some(q.clone()),
        ModeRef::Unnamed => None,
        ModeRef::Current => c.xs.current_mode.clone(),
        ModeRef::Default => None,
    }
}

fn find_rule(
    c: &mut Ctx,
    md: &ModeDef,
    item: &Item,
    after: Option<usize>,
    max_prec: Option<i32>,
) -> XResult<Option<usize>> {
    let (kind, name): (Option<u8>, Option<Rc<str>>) = match item {
        Item::Node(n) => (
            Some(n.kind() as u8),
            n.name_ref().map(|q| q.local.clone()).or_else(|| {
                if n.kind() == NodeKind::PI || n.kind() == NodeKind::Namespace {
                    Some(n.local_name())
                } else {
                    None
                }
            }),
        ),
        _ => (None, None),
    };
    let empty: Vec<usize> = vec![];
    let named: &Vec<usize> = match (kind, &name) {
        (Some(k), Some(nm)) => md.buckets.get(&(k, nm.clone())).unwrap_or(&empty),
        _ => &empty,
    };
    let kindb: &Vec<usize> = match kind {
        Some(k) => md.kind_buckets.get(&k).unwrap_or(&empty),
        None => &empty,
    };
    let generic = &md.generic;
    let (mut i, mut j, mut k) = (0, 0, 0);
    let saved_cur = c.xs.current_item.replace(item.clone());
    let mut result = Ok(None);
    loop {
        let a = named.get(i).copied().unwrap_or(usize::MAX);
        let b = kindb.get(j).copied().unwrap_or(usize::MAX);
        let g = generic.get(k).copied().unwrap_or(usize::MAX);
        let m = a.min(b).min(g);
        if m == usize::MAX {
            break;
        }
        if m == a {
            i += 1;
        } else if m == b {
            j += 1;
        } else {
            k += 1;
        }
        if let Some(af) = after {
            if m <= af {
                continue;
            }
        }
        let r = &md.rules[m];
        if let Some(mp) = max_prec {
            if r.precedence >= mp {
                continue;
            }
        }
        match pattern::matches(c, &r.pattern, item) {
            Ok(true) => {
                if md.on_multiple_match == "fail" {
                    // check for an equally ranked competitor
                }
                result = Ok(Some(m));
                break;
            }
            Ok(false) => {}
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    c.xs.current_item = saved_cur;
    result
}

type Params = Vec<(QName, Rc<Seq>, bool)>;

pub fn apply_templates_to(
    c: &mut Ctx,
    items: Seq,
    mode: &Option<QName>,
    params: &Params,
    _tunnel: &Rc<HashMap<QName, Rc<Seq>>>,
) -> XResult<()> {
    let ss = ss_of(c)?;
    let empty_mode = ModeDef {
        on_no_match: "text-only-copy".into(),
        ..Default::default()
    };
    let md = ss.modes.get(mode).unwrap_or(&empty_mode);
    let n = items.len();
    for (i, item) in items.into_iter().enumerate() {
        let rule = find_rule(c, md, &item, None, None)?;
        let saved_focus = c.focus.take();
        let saved_cur = c.xs.current_item.take();
        set_focus(c, item.clone(), i + 1, n);
        let r = match rule {
            Some(ri) => {
                let t = md.rules[ri].template;
                invoke_rule(c, t, ri, mode.clone(), params.clone())
            }
            None => builtin_rule(c, md, &item, mode, params),
        };
        c.focus = saved_focus;
        c.xs.current_item = saved_cur;
        r?;
    }
    Ok(())
}

fn builtin_rule(
    c: &mut Ctx,
    md: &ModeDef,
    item: &Item,
    mode: &Option<QName>,
    params: &Params,
) -> XResult<()> {
    let behaviour = md.on_no_match.as_str();
    let n = match item {
        Item::Node(n) => n.clone(),
        other => {
            return match behaviour {
                "deep-skip" | "shallow-skip" => Ok(()),
                "fail" => Err(XError::new("XTDE0555", "No matching template rule")),
                _ => c.xs.out.item(other.clone()),
            };
        }
    };
    let tunnel_only: Params = params.clone();
    match behaviour {
        "text-only-copy" | "" => match n.kind() {
            NodeKind::Document | NodeKind::Element => {
                let kids: Seq = n.children().map(Item::Node).collect();
                apply_templates_to(c, kids, mode, &tunnel_only, &Rc::new(HashMap::new()))
            }
            NodeKind::Text | NodeKind::Attribute => c.xs.out.text(&n.string_value()),
            _ => Ok(()),
        },
        "shallow-copy" | "shallow-copy-all" => match n.kind() {
            NodeKind::Document => {
                let kids: Seq = n.children().map(Item::Node).collect();
                if c.xs.out.in_tree() {
                    apply_templates_to(c, kids, mode, &tunnel_only, &Rc::new(HashMap::new()))
                } else {
                    c.xs.out.push_document();
                    let r =
                        apply_templates_to(c, kids, mode, &tunnel_only, &Rc::new(HashMap::new()));
                    let d = c.xs.out.pop_document();
                    r?;
                    c.xs.out.item(Item::Node(d.root()))
                }
            }
            NodeKind::Element => {
                c.xs.out.start_element(
                    n.name().unwrap(),
                    n.in_scope_namespaces()
                        .into_iter()
                        .filter(|(p, _)| &**p != "xml")
                        .collect(),
                )?;
                let mut kids: Seq = n.attributes().map(Item::Node).collect();
                kids.extend(n.children().map(Item::Node));
                apply_templates_to(c, kids, mode, &tunnel_only, &Rc::new(HashMap::new()))?;
                c.xs.out.end_element()
            }
            _ => c.xs.out.copy_node(&n, true),
        },
        "deep-copy" => c.xs.out.copy_node(&n, true),
        "shallow-skip" => match n.kind() {
            NodeKind::Document | NodeKind::Element => {
                let mut kids: Seq = n.attributes().map(Item::Node).collect();
                kids.extend(n.children().map(Item::Node));
                apply_templates_to(c, kids, mode, &tunnel_only, &Rc::new(HashMap::new()))
            }
            _ => Ok(()),
        },
        "deep-skip" => Ok(()),
        "fail" => Err(XError::new(
            "XTDE0555",
            format!(
                "No matching template rule for {:?} in mode {:?}",
                n.kind(),
                mode
            ),
        )),
        _ => Ok(()),
    }
}

fn invoke_rule(
    c: &mut Ctx,
    t: usize,
    rule: usize,
    mode: Option<QName>,
    params: Params,
) -> XResult<()> {
    let saved_rule = c.xs.current_rule.replace(rule);
    let saved_mode = std::mem::replace(&mut c.xs.current_mode, mode);
    let r = invoke_template(c, t, params, None);
    c.xs.current_rule = saved_rule;
    c.xs.current_mode = saved_mode;
    r
}

/// Invoke a template with the current focus. params: (name, value, tunnel)
pub fn invoke_template(c: &mut Ctx, t: usize, params: Params, _x: Option<()>) -> XResult<()> {
    let ss = ss_of(c)?;
    let tpl = &ss.templates[t];
    c.depth += 1;
    if c.depth > 5000 {
        c.depth -= 1;
        return Err(XError::new(
            "XTDE0000",
            "Too many nested template calls (infinite recursion?)",
        ));
    }
    if tpl.context_item_absent {
        // focus becomes absent
    } else if let Some(ct) = &tpl.context_item_type {
        match &c.focus {
            Some(f) => {
                if !ct.matches(std::slice::from_ref(&f.item)) {
                    c.depth -= 1;
                    return Err(XError::new(
                        "XTTE3090",
                        "Context item does not match the required type of the template",
                    ));
                }
            }
            None => {
                if !ct.occ.allows_empty() {
                    c.depth -= 1;
                    return Err(XError::new("XTDE3090", "Template requires a context item"));
                }
            }
        }
    }
    // new tunnel map (shared unless tunnel params are added)
    let mut direct: HashMap<QName, Rc<Seq>> = HashMap::new();
    let tunnel = if params.iter().any(|(_, _, t)| *t) {
        let mut tm = (*c.xs.tunnel).clone();
        for (q, v, is_tunnel) in &params {
            if *is_tunnel {
                tm.insert(q.clone(), v.clone());
            }
        }
        Rc::new(tm)
    } else {
        c.xs.tunnel.clone()
    };
    for (q, v, is_tunnel) in &params {
        if !*is_tunnel {
            direct.insert(q.clone(), v.clone());
        }
    }
    let frame = vec![empty_rc(); tpl.frame_size.max(1)];
    let saved_frame = std::mem::replace(&mut c.frame, frame);
    let saved_tunnel = std::mem::replace(&mut c.xs.tunnel, tunnel.clone());
    let saved_tmpl = c.xs.current_template.replace(t);
    let saved_group = c.xs.current_group.take();
    let saved_key = c.xs.current_key.take();
    let saved_focus = if tpl.context_item_absent {
        Some(c.focus.take())
    } else {
        None
    };
    let r = (|| -> XResult<()> {
        for p in &tpl.params {
            let supplied = if p.tunnel {
                tunnel.get(&p.name).cloned()
            } else {
                direct.get(&p.name).cloned()
            };
            let v: Seq = match supplied {
                Some(v) => (*v).clone(),
                None => {
                    if p.required {
                        return Err(XError::new(
                            "XTDE0700",
                            format!("Required parameter ${} not supplied", p.name.lexical()),
                        ));
                    }
                    eval_var_value(c, &p.value, false)?
                }
            };
            let v = match &p.as_type {
                Some(ty) => c
                    .coerce(v, ty, || format!("parameter ${}", p.name.lexical()))
                    .map_err(|e| XError::new("XTTE0590", e.msg))?,
                None => v,
            };
            c.frame[p.slot] = Rc::new(v);
        }
        if let Some(ty) = &tpl.as_type {
            c.xs.out.push_seq();
            let r = exec_body(c, &tpl.body);
            let v = c.xs.out.pop_seq();
            r?;
            let v = c
                .coerce(v, ty, || "template result".to_string())
                .map_err(|e| XError::new("XTTE0505", e.msg))?;
            c.xs.out.items(v)?;
            Ok(())
        } else {
            exec_body(c, &tpl.body)
        }
    })();
    c.frame = saved_frame;
    c.xs.tunnel = saved_tunnel;
    c.xs.current_template = saved_tmpl;
    c.xs.current_group = saved_group;
    c.xs.current_key = saved_key;
    if let Some(f) = saved_focus {
        c.focus = f;
    }
    c.depth -= 1;
    r
}

fn eval_params(c: &mut Ctx, ps: &[WithParam]) -> XResult<Params> {
    let mut out = Vec::with_capacity(ps.len());
    for p in ps {
        let v = eval_var_value(c, &p.value, false)?;
        out.push((p.name.clone(), Rc::new(v), p.tunnel));
    }
    Ok(out)
}

pub fn eval_var_value(c: &mut Ctx, v: &VarValue, _global: bool) -> XResult<Seq> {
    match v {
        VarValue::Select(e, t) => {
            let r = c.eval(e)?;
            match t {
                Some(t) => c.coerce(r, t, || "variable".to_string()).map_err(|e| {
                    if e.is("XPTY0004") {
                        XError::new("XTTE0570", e.msg)
                    } else {
                        e
                    }
                }),
                None => Ok(r),
            }
        }
        VarValue::Tree(body, base) => {
            c.xs.out.push_document();
            c.xs.temp_output += 1;
            let r = exec_body(c, body);
            c.xs.temp_output -= 1;
            let d = c.xs.out.pop_document();
            r?;
            match base {
                Some(b) => *d.base_uri.borrow_mut() = Some(b.clone()),
                None => {
                    if let Some(b) = c.env.static_base_uri.clone() {
                        *d.base_uri.borrow_mut() = Some(Rc::from(b.as_str()));
                    }
                }
            }
            Ok(vec![Item::Node(d.root())])
        }
        VarValue::Seq(body, t) => {
            c.xs.out.push_seq();
            c.xs.temp_output += 1;
            let r = exec_body(c, body);
            c.xs.temp_output -= 1;
            let v = c.xs.out.pop_seq();
            r?;
            if t.is_any() {
                Ok(v)
            } else {
                c.coerce(v, t, || "variable".to_string()).map_err(|e| {
                    if e.is("XPTY0004") {
                        XError::new("XTTE0570", e.msg)
                    } else {
                        e
                    }
                })
            }
        }
        VarValue::Empty(t) => match t {
            Some(t) => {
                if t.occ.allows_empty() {
                    Ok(vec![])
                } else {
                    c.coerce(vec![], t, || "variable".to_string())
                        .map_err(|e| XError::new("XTTE0570", e.msg))
                }
            }
            None => Ok(vec![Item::str("")]),
        },
    }
}

// ---------------------------------------------------------------------------
// instruction execution

fn avt(c: &mut Ctx, a: &Avt) -> XResult<String> {
    let mut s = String::new();
    for p in &a.parts {
        match p {
            AvtPart::Lit(l) => s.push_str(l),
            AvtPart::Expr(e) => {
                let v = c.eval(e)?;
                let at = atomize(&v)?;
                for (i, x) in at.iter().enumerate() {
                    if i > 0 {
                        s.push(' ');
                    }
                    s.push_str(&x.to_str());
                }
            }
        }
    }
    Ok(s)
}

fn opt_avt(c: &mut Ctx, a: &Option<Avt>) -> XResult<Option<String>> {
    match a {
        Some(a) => Ok(Some(avt(c, a)?)),
        None => Ok(None),
    }
}

fn is_vacuous(i: &Item) -> bool {
    match i {
        Item::Atomic(a) => {
            matches!(
                a,
                Atomic::String(..) | Atomic::Untyped(_) | Atomic::AnyURI(_)
            ) && a.to_str().is_empty()
        }
        Item::Node(n) => match n.kind() {
            NodeKind::Text => n.value().is_empty(),
            NodeKind::Document => n.first_child().is_none(),
            _ => false,
        },
        Item::Map(m) => m.is_empty(),
        Item::Array(a) => a.members.is_empty(),
        _ => false,
    }
}

pub fn exec_body(c: &mut Ctx, body: &[Instr]) -> XResult<()> {
    let has_cond = body
        .iter()
        .any(|i| matches!(i, Instr::OnEmpty { .. } | Instr::OnNonEmpty { .. }));
    if has_cond {
        return exec_body_conditional(c, body);
    }
    for i in body {
        exec(c, i)?;
        if !matches!(c.xs.iter_signal, IterSignal::None) {
            break;
        }
    }
    Ok(())
}

fn exec_body_conditional(c: &mut Ctx, body: &[Instr]) -> XResult<()> {
    // evaluate ordinary instructions into a buffer, remembering positions of on-non-empty
    let mut parts: Vec<(usize, Seq)> = vec![];
    c.xs.out.push_seq();
    let mut res = Ok(());
    for (k, i) in body.iter().enumerate() {
        match i {
            Instr::OnEmpty { .. } | Instr::OnNonEmpty { .. } => {
                let cur = c.xs.out.pop_seq();
                parts.push((k, cur));
                c.xs.out.push_seq();
            }
            _ => {
                if let Err(e) = exec(c, i) {
                    res = Err(e);
                    break;
                }
            }
        }
    }
    let last = c.xs.out.pop_seq();
    res?;
    parts.push((usize::MAX, last));
    let all: Vec<&Item> = parts.iter().flat_map(|(_, v)| v.iter()).collect();
    let empty = all.iter().all(|i| is_vacuous(i));
    for (k, v) in parts {
        if !empty {
            c.xs.out.items(v)?;
        }
        if k != usize::MAX {
            match &body[k] {
                Instr::OnNonEmpty { body: b } if !empty => exec_body(c, b)?,
                Instr::OnEmpty { body: b } if empty => exec_body(c, b)?,
                _ => {}
            }
        }
    }
    Ok(())
}

fn string_join_items(v: &[Item], sep: &str) -> XResult<String> {
    let at = atomize(v)?;
    Ok(at
        .iter()
        .map(|a| a.to_str().to_string())
        .collect::<Vec<_>>()
        .join(sep))
}

/// Evaluate a sequence constructor to a string (text nodes concatenated, atomics separated)
fn body_string(c: &mut Ctx, body: &[Instr], sep: Option<&str>) -> XResult<String> {
    c.xs.out.push_seq();
    let r = exec_body(c, body);
    let v = c.xs.out.pop_seq();
    r?;
    let mut s = String::new();
    // adjacent text nodes are merged (no separator); separators between other items
    let mut first = true;
    let mut prev_text = false;
    for it in &v {
        let is_text = matches!(it, Item::Node(n) if n.kind() == NodeKind::Text);
        let piece = match it {
            Item::Node(n) => n.string_value(),
            Item::Atomic(a) => a.to_str().to_string(),
            _ => return Err(XError::new("XTDE0450", "Function item in text content")),
        };
        if is_text && piece.is_empty() {
            continue;
        }
        if !first && !(is_text && prev_text) {
            s.push_str(sep.unwrap_or(""));
        }
        s.push_str(&piece);
        first = false;
        prev_text = is_text;
    }
    Ok(s)
}

fn resolve_lexical_qname(
    c: &mut Ctx,
    lex: &str,
    ns: Option<String>,
    ns_ctx: &[(String, String)],
    default_ns: Option<&str>,
    code: &str,
    is_attr: bool,
) -> XResult<QName> {
    let lex = lex.trim();
    if let Some(rest) = lex.strip_prefix("Q{") {
        let e = rest
            .find('}')
            .ok_or_else(|| XError::new(code, format!("Invalid name '{}'", lex)))?;
        let local = &rest[e + 1..];
        if !crate::xml::parser::is_ncname(local) {
            return Err(XError::new(code, format!("Invalid name '{}'", lex)));
        }
        let uri = &rest[..e];
        let _ = c;
        return Ok(QName::new(None, Some(uri), local));
    }
    if !crate::xml::parser::is_qname(lex) {
        return Err(XError::new(code, format!("Invalid name '{}'", lex)));
    }
    let (p, l) = match lex.find(':') {
        Some(i) => (&lex[..i], &lex[i + 1..]),
        None => ("", lex),
    };
    match ns {
        Some(u) => {
            if !u.is_empty() && !crate::uri::is_valid_uri_ref(&u) {
                return Err(XError::new(
                    if is_attr { "XTDE0865" } else { "XTDE0835" },
                    format!("Invalid namespace URI '{}'", u),
                ));
            }
            if u.is_empty() {
                return Ok(QName::new(None, None, l));
            }
            if p == "xmlns" {
                return Ok(QName::new(None, Some(&u), l));
            }
            Ok(QName::new(Some(p), Some(&u), l))
        }
        None => {
            if p.is_empty() {
                if is_attr {
                    return Ok(QName::local(l));
                }
                return Ok(QName::new(None, default_ns.filter(|d| !d.is_empty()), l));
            }
            if p == "xml" {
                return Ok(QName::new(Some("xml"), Some(XML_NS), l));
            }
            let u = ns_ctx
                .iter()
                .find(|(pp, _)| pp == p)
                .map(|(_, u)| u.clone());
            match u {
                Some(u) => Ok(QName::new(Some(p), Some(&u), l)),
                None => Err(XError::new(
                    if is_attr { "XTDE0860" } else { "XTDE0830" },
                    format!("Undeclared namespace prefix '{}'", p),
                )),
            }
        }
    }
}

fn apply_attr_sets(c: &mut Ctx, sets: &[QName], seen: &mut Vec<QName>) -> XResult<()> {
    let ss = ss_of(c)?;
    for s in sets {
        if seen.contains(s) {
            return Err(XError::new(
                "XTSE0720",
                format!("Circular attribute set {}", s.lexical()),
            ));
        }
        let set = ss.attribute_sets.get(s).ok_or_else(|| {
            XError::new("XTSE0710", format!("Unknown attribute set {}", s.lexical()))
        })?;
        seen.push(s.clone());
        let saved_frame = std::mem::replace(&mut c.frame, vec![empty_rc(); set.frame_size.max(1)]);
        let mut r = Ok(());
        for p in &set.parts {
            r = match p {
                AttrSetPart::Use(q) => apply_attr_sets(c, std::slice::from_ref(q), seen),
                AttrSetPart::Attr(i) => exec(c, i),
            };
            if r.is_err() {
                break;
            }
        }
        c.frame = saved_frame;
        seen.pop();
        r?;
    }
    Ok(())
}

fn exec(c: &mut Ctx, ins: &Instr) -> XResult<()> {
    match ins {
        Instr::Text(t) => c.xs.out.text(t),
        Instr::Tvt(parts) => {
            let mut s = String::new();
            for p in parts {
                match p {
                    AvtPart::Lit(l) => s.push_str(l),
                    AvtPart::Expr(e) => {
                        let v = c.eval(e)?;
                        s.push_str(&string_join_items(&v, " ")?);
                    }
                }
            }
            c.xs.out.text(&s)
        }
        Instr::ValueOf { select, body, sep } => {
            let sepv = opt_avt(c, sep)?;
            let s = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    string_join_items(&v, sepv.as_deref().unwrap_or(" "))?
                }
                None => body_string(
                    c,
                    body.as_deref().unwrap_or(&[]),
                    Some(sepv.as_deref().unwrap_or("")),
                )?,
            };
            c.xs.out.text(&s)
        }
        Instr::Sequence(e) => {
            let v = c.eval(e)?;
            c.xs.out.items(v)
        }
        Instr::SequenceBody(b) => exec_body(c, b),
        Instr::Lre {
            name,
            ns,
            attrs,
            attr_sets,
            body,
        } => {
            c.xs.out.start_element(name.clone(), ns.clone())?;
            if !attr_sets.is_empty() {
                apply_attr_sets(c, attr_sets, &mut vec![])?;
            }
            for (an, av) in attrs {
                let v = match av.as_literal() {
                    Some(l) => Rc::from(l),
                    None => Rc::from(avt(c, av)?.as_str()),
                };
                c.xs.out.attribute(an.clone(), v)?;
            }
            exec_body(c, body)?;
            c.xs.out.end_element()
        }
        Instr::Element {
            name,
            ns,
            attr_sets,
            body,
            ns_ctx,
            default_ns,
            inherit: _,
        } => {
            let n = avt(c, name)?;
            let nsv = opt_avt(c, ns)?;
            let q = resolve_lexical_qname(
                c,
                &n,
                nsv,
                ns_ctx,
                default_ns.as_deref(),
                "XTDE0820",
                false,
            )?;
            c.xs.out.start_element(q, vec![])?;
            if !attr_sets.is_empty() {
                apply_attr_sets(c, attr_sets, &mut vec![])?;
            }
            exec_body(c, body)?;
            c.xs.out.end_element()
        }
        Instr::Attribute {
            name,
            ns,
            select,
            body,
            sep,
            ns_ctx,
        } => {
            let n = avt(c, name)?;
            let nsv = opt_avt(c, ns)?;
            let nt = n.trim();
            if nt == "xmlns" && nsv.is_none() || nt.starts_with("xmlns:") && nsv.is_none() && false
            {
                return Err(XError::new(
                    "XTDE0855",
                    "Attribute name 'xmlns' is not allowed",
                ));
            }
            let mut q = resolve_lexical_qname(c, &n, nsv.clone(), ns_ctx, None, "XTDE0850", true)?;
            if &*q.local == "xmlns" && q.ns.is_none() {
                return Err(XError::new(
                    "XTDE0855",
                    "Attribute name 'xmlns' is not allowed",
                ));
            }
            if q.ns_str() == crate::xml::tree::XMLNS_NS {
                return Err(XError::new(
                    "XTDE0865",
                    "Attributes cannot be in the xmlns namespace",
                ));
            }
            if q.prefix_str() == "xmlns" {
                q = q.with_prefix(None);
            }
            if q.ns.is_some() && q.prefix.is_none() {
                // need a prefix: let fixup choose
            }
            let sepv = opt_avt(c, sep)?;
            let v = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    string_join_items(&v, sepv.as_deref().unwrap_or(" "))?
                }
                None => body_string(
                    c,
                    body.as_deref().unwrap_or(&[]),
                    Some(sepv.as_deref().unwrap_or("")),
                )?,
            };
            if c.xs.out.in_tree() && !c.xs.out.is_start_open() && !c.xs.out.parent_is_document() {
                return Err(XError::new(
                    "XTDE0410",
                    "Attribute created after children of the containing element",
                ));
            }
            c.xs.out.attribute(q, Rc::from(v.as_str()))
        }
        Instr::Comment { select, body } => {
            let mut s = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    string_join_items(&v, " ")?
                }
                None => body_string(c, body.as_deref().unwrap_or(&[]), Some(""))?,
            };
            while s.contains("--") {
                s = s.replace("--", "- -");
            }
            if s.ends_with('-') {
                s.push(' ');
            }
            c.xs.out.comment(&s)
        }
        Instr::PI { name, select, body } => {
            let n = avt(c, name)?;
            let n = n.trim();
            if !crate::xml::parser::is_ncname(n) || n.eq_ignore_ascii_case("xml") {
                return Err(XError::new(
                    "XTDE0890",
                    format!("Invalid processing-instruction name '{}'", n),
                ));
            }
            let mut s = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    string_join_items(&v, " ")?
                }
                None => body_string(c, body.as_deref().unwrap_or(&[]), Some(""))?,
            };
            while s.contains("?>") {
                s = s.replace("?>", "? >");
            }
            let s = s.trim_start().to_string();
            c.xs.out.pi(n, &s)
        }
        Instr::Namespace { name, select, body } => {
            let n = avt(c, name)?;
            let n = n.trim().to_string();
            let v = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    string_join_items(&v, " ")?
                }
                None => body_string(c, body.as_deref().unwrap_or(&[]), Some(""))?,
            };
            if !n.is_empty() && !crate::xml::parser::is_ncname(&n) {
                return Err(XError::new(
                    "XTDE0920",
                    format!("Invalid namespace prefix '{}'", n),
                ));
            }
            if n == "xmlns" || v == crate::xml::tree::XMLNS_NS || (n == "xml") != (v == XML_NS) {
                return Err(XError::new("XTDE0925", "Invalid namespace node"));
            }
            if v.is_empty() {
                return Err(XError::new("XTDE0930", "Namespace URI must not be empty"));
            }
            c.xs.out
                .namespace(Rc::from(n.as_str()), Rc::from(v.as_str()))
        }
        Instr::Document { body } => {
            c.xs.out.push_document();
            let r = exec_body(c, body);
            let d = c.xs.out.pop_document();
            r?;
            c.xs.out.item(Item::Node(d.root()))
        }
        Instr::Copy {
            select,
            body,
            copy_ns,
            attr_sets,
        } => {
            let item = match select {
                Some(e) => {
                    let v = c.eval(e)?;
                    if v.len() > 1 {
                        return Err(XError::new(
                            "XTTE3180",
                            "xsl:copy select must yield at most one item",
                        ));
                    }
                    match v.into_iter().next() {
                        Some(i) => i,
                        None => return Ok(()),
                    }
                }
                None => c
                    .context_item()
                    .map_err(|_| XError::new("XTTE0945", "xsl:copy with no context item"))?
                    .clone(),
            };
            let saved = if select.is_some() {
                let s = (c.focus.clone(), c.xs.current_item.clone());
                set_focus(c, item.clone(), 1, 1);
                Some(s)
            } else {
                None
            };
            let r = (|| -> XResult<()> {
                match &item {
                    Item::Node(n) => match n.kind() {
                        NodeKind::Element => {
                            let ns: Vec<(Rc<str>, Rc<str>)> = if *copy_ns {
                                n.in_scope_namespaces()
                                    .into_iter()
                                    .filter(|(p, _)| &**p != "xml")
                                    .collect()
                            } else {
                                vec![]
                            };
                            c.xs.out.start_element(n.name().unwrap(), ns)?;
                            if !attr_sets.is_empty() {
                                apply_attr_sets(c, attr_sets, &mut vec![])?;
                            }
                            exec_body(c, body)?;
                            c.xs.out.end_element()
                        }
                        NodeKind::Document => {
                            if c.xs.out.in_tree() {
                                exec_body(c, body)
                            } else {
                                c.xs.out.push_document();
                                let r = exec_body(c, body);
                                let d = c.xs.out.pop_document();
                                r?;
                                c.xs.out.item(Item::Node(d.root()))
                            }
                        }
                        _ => c.xs.out.copy_node(n, true),
                    },
                    other => c.xs.out.item(other.clone()),
                }
            })();
            if let Some((f, ci)) = saved {
                c.focus = f;
                c.xs.current_item = ci;
            }
            r
        }
        Instr::CopyOf { select, copy_ns } => {
            let v = c.eval(select)?;
            for i in v {
                match &i {
                    Item::Node(n) => c.xs.out.copy_node(n, *copy_ns)?,
                    _ => c.xs.out.item(i)?,
                }
            }
            Ok(())
        }
        Instr::ApplyTemplates {
            select,
            mode,
            sorts,
            params,
        } => {
            let items = match select {
                Some(e) => c.eval(e)?,
                None => {
                    let n = match c.context_item() {
                        Ok(Item::Node(n)) => n.clone(),
                        Ok(_) => {
                            return Err(XError::new(
                                "XTTE0510",
                                "apply-templates with no select requires a node context item",
                            ))
                        }
                        Err(_) => {
                            return Err(XError::new(
                                "XTDE0510",
                                "apply-templates with no select requires a context item",
                            ))
                        }
                    };
                    n.children().map(Item::Node).collect()
                }
            };
            let items = if sorts.is_empty() {
                items
            } else {
                sort_items(c, items, sorts)?
            };
            let ps = eval_params(c, params)?;
            let m = mode_name_of(c, mode);
            let saved_group = c.xs.current_group.clone();
            let r = apply_templates_to(c, items, &m, &ps, &Rc::new(HashMap::new()));
            c.xs.current_group = saved_group;
            r
        }
        Instr::ApplyImports { params } | Instr::NextMatch { params } => {
            let ss = ss_of(c)?;
            let (rule, t) = match (c.xs.current_rule, c.xs.current_template) {
                (Some(r), Some(t)) => (r, t),
                _ => {
                    return Err(XError::new(
                        "XTDE0560",
                        "No current template rule for apply-imports/next-match",
                    ))
                }
            };
            let item = c
                .context_item()
                .map_err(|_| XError::new("XTDE0560", "No context item"))?
                .clone();
            let ps = eval_params(c, params)?;
            let mode = c.xs.current_mode.clone();
            let empty_mode = ModeDef {
                on_no_match: "text-only-copy".into(),
                ..Default::default()
            };
            let md = ss.modes.get(&mode).unwrap_or(&empty_mode);
            let next = if matches!(ins, Instr::NextMatch { .. }) {
                find_rule(c, md, &item, Some(rule), None)?
            } else {
                // apply-imports: rules from modules imported by the current template's module
                let cur_mod = ss.templates[t].module;
                let imported = imported_modules(&ss, cur_mod);
                let mut found = None;
                let mut after = None;
                loop {
                    match find_rule(c, md, &item, after, Some(ss.templates[t].precedence))? {
                        Some(r) => {
                            if imported.contains(&ss.templates[md.rules[r].template].module) {
                                found = Some(r);
                                break;
                            }
                            after = Some(r);
                        }
                        None => break,
                    }
                }
                found
            };
            match next {
                Some(r) => invoke_rule(c, md.rules[r].template, r, mode, ps),
                None => builtin_rule(c, md, &item, &mode, &ps),
            }
        }
        Instr::CallTemplate {
            name,
            params,
            compat,
        } => {
            let ss = ss_of(c)?;
            let t = *ss.named.get(name).ok_or_else(|| {
                XError::new("XTSE0650", format!("No template named {}", name.lexical()))
            })?;
            let ps = eval_params(c, params)?;
            for (q, _, tunnel) in &ps {
                if !*compat
                    && !tunnel
                    && !ss.templates[t]
                        .params
                        .iter()
                        .any(|p| &p.name == q && !p.tunnel)
                {
                    return Err(XError::new(
                        "XTSE0680",
                        format!(
                            "Template {} has no parameter {}",
                            name.lexical(),
                            q.lexical()
                        ),
                    ));
                }
            }
            for p in &ss.templates[t].params {
                if p.required && !p.tunnel && !ps.iter().any(|(q, _, tun)| q == &p.name && !tun) {
                    return Err(XError::new(
                        "XTSE0690",
                        format!(
                            "Required parameter {} not supplied to template {}",
                            p.name.lexical(),
                            name.lexical()
                        ),
                    ));
                }
            }
            invoke_template(c, t, ps, None)
        }
        Instr::ForEach {
            select,
            sorts,
            body,
        } => {
            let items = c.eval(select)?;
            let items = if sorts.is_empty() {
                items
            } else {
                sort_items(c, items, sorts)?
            };
            let n = items.len();
            let saved_focus = c.focus.take();
            let saved_cur = c.xs.current_item.take();
            let mut r = Ok(());
            for (i, it) in items.into_iter().enumerate() {
                set_focus(c, it, i + 1, n);
                r = exec_body(c, body);
                if r.is_err() {
                    break;
                }
            }
            c.focus = saved_focus;
            c.xs.current_item = saved_cur;
            r
        }
        Instr::ForEachGroup {
            select,
            kind,
            sorts,
            body,
            collation,
            composite,
        } => for_each_group(c, select, kind, sorts, body, collation, *composite),
        Instr::If { test, body } => {
            if c.ebv(test)? {
                exec_body(c, body)
            } else {
                Ok(())
            }
        }
        Instr::Choose { whens, otherwise } => {
            for (t, b) in whens {
                if c.ebv(t)? {
                    return exec_body(c, b);
                }
            }
            if let Some(o) = otherwise {
                exec_body(c, o)?;
            }
            Ok(())
        }
        Instr::Variable { slot, value } => {
            let v = eval_var_value(c, value, false)?;
            c.frame[*slot] = Rc::new(v);
            Ok(())
        }
        Instr::Message {
            select,
            body,
            terminate,
            code,
        } => {
            c.xs.out.push_seq();
            let mut r = Ok(());
            if let Some(s) = select {
                match c.eval(s) {
                    Ok(v) => {
                        if let Err(e) = c.xs.out.items(v) {
                            r = Err(e);
                        }
                    }
                    Err(e) => r = Err(e),
                }
            }
            if r.is_ok() {
                r = exec_body(c, body);
            }
            let v = c.xs.out.pop_seq();
            r?;
            let p = SerParams {
                omit_xml_declaration: true,
                ..Default::default()
            };
            let text = crate::xml::serialize::serialize(&v, &p).unwrap_or_default();
            c.env.messages.borrow_mut().push(text.clone());
            let term = match terminate {
                Some(t) => {
                    let s = avt(c, t)?;
                    match s.trim() {
                        "yes" | "true" | "1" => true,
                        "no" | "false" | "0" => false,
                        _ => {
                            return Err(XError::new(
                                "XTDE0030",
                                format!("Invalid terminate value '{}'", s),
                            ))
                        }
                    }
                }
                None => false,
            };
            if term {
                let codeq = match code {
                    Some(a) => {
                        let s = avt(c, a)?;
                        parse_error_code(&s)
                    }
                    None => QName::new(Some("err"), Some(ERR_NS), "XTMM9000"),
                };
                let mut e = XError::with_qname(codeq, text);
                e.value = Some(v);
                return Err(e);
            }
            Ok(())
        }
        Instr::Number(spec) => {
            let s = super::number::xsl_number(c, spec)?;
            c.xs.out.text(&s)
        }
        Instr::AnalyzeString {
            select,
            regex,
            flags,
            matching,
            non_matching,
        } => {
            let v = c.eval(select)?;
            if v.len() > 1 {
                return Err(XError::new(
                    "XPTY0004",
                    "xsl:analyze-string select must be a single string",
                ));
            }
            let input = match v.first() {
                Some(i) => string_value(i)?.to_string(),
                None => String::new(),
            };
            let pat = avt(c, regex)?;
            let fl = opt_avt(c, flags)?.unwrap_or_default();
            let re = crate::xpath::regex::Regex::new(&pat, &fl).map_err(|e| {
                if e.is("FORX0001") {
                    XError::new("XTDE1145", e.msg)
                } else {
                    XError::new("XTDE1140", e.msg)
                }
            })?;
            if re.matches_empty() {
                return Err(XError::new("XTDE1150", "Regex matches the empty string"));
            }
            let text: Vec<char> = input.chars().collect();
            // collect segments
            let mut segs: Vec<(bool, String, Option<Rc<Vec<Option<String>>>>)> = vec![];
            let mut pos = 0;
            let mut last = 0;
            while pos <= text.len() {
                match re.find_at(&text, pos) {
                    Some(caps) => {
                        let (s, e) = (caps[0].unwrap(), caps[1].unwrap());
                        if s > last {
                            segs.push((false, text[last..s].iter().collect(), None));
                        }
                        let groups: Vec<Option<String>> = (0..=re.ngroups)
                            .map(|g| match (caps[2 * g], caps[2 * g + 1]) {
                                (Some(a), Some(b)) => Some(text[a..b].iter().collect()),
                                _ => None,
                            })
                            .collect();
                        segs.push((true, text[s..e].iter().collect(), Some(Rc::new(groups))));
                        last = e;
                        pos = if e == s { e + 1 } else { e };
                    }
                    None => break,
                }
            }
            if last < text.len() {
                segs.push((false, text[last..].iter().collect(), None));
            }
            let n = segs.len();
            let saved_focus = c.focus.take();
            let saved_cur = c.xs.current_item.take();
            let saved_rx = c.xs.regex_groups.take();
            let mut r = Ok(());
            for (i, (is_match, s, groups)) in segs.into_iter().enumerate() {
                set_focus(c, Item::string(s), i + 1, n);
                if is_match {
                    c.xs.regex_groups = groups;
                    if let Some(b) = matching {
                        r = exec_body(c, b);
                    }
                } else {
                    c.xs.regex_groups = Some(Rc::new(vec![]));
                    if let Some(b) = non_matching {
                        r = exec_body(c, b);
                    }
                }
                if r.is_err() {
                    break;
                }
            }
            c.focus = saved_focus;
            c.xs.current_item = saved_cur;
            c.xs.regex_groups = saved_rx;
            r
        }
        Instr::ResultDocument {
            href,
            format,
            props,
            body,
            ns_ctx,
        } => {
            if c.xs.in_function > 0 || c.xs.temp_output > 0 {
                return Err(XError::new(
                    "XTDE1480",
                    "xsl:result-document is not allowed when evaluating a variable or function",
                ));
            }
            let ss = ss_of(c)?;
            let h = opt_avt(c, href)?.unwrap_or_default();
            let mut sp = match opt_avt(c, format)? {
                Some(f) => {
                    let q = resolve_lexical_qname(c, &f, None, ns_ctx, None, "XTDE1460", true)?;
                    ss.outputs.get(&Some(q)).cloned().ok_or_else(|| {
                        XError::new("XTDE1460", format!("Unknown output format {}", f))
                    })?
                }
                None => ss.outputs.get(&None).cloned().unwrap_or_default(),
            };
            let mut attrs = HashMap::new();
            for (k, v) in props {
                let s = avt(c, v)?;
                if k == "cdata-section-elements"
                    || k == "suppress-indentation"
                    || k == "use-character-maps"
                {
                    let mut toks = vec![];
                    for t in s.split_whitespace() {
                        let q = resolve_lexical_qname(c, t, None, ns_ctx, None, "XTDE0820", false)?;
                        toks.push(q.eqname());
                    }
                    attrs.insert(k.clone(), toks.join(" "));
                } else {
                    attrs.insert(k.clone(), s);
                }
            }
            if !attrs.is_empty() {
                let over = super::compile::build_ser_params(&attrs, &ss.character_maps)
                    .map_err(|e| XError::new("XTDE0030", e.msg))?;
                for k in attrs.keys() {
                    match k.as_str() {
                        "method" => sp.method = over.method.clone(),
                        "indent" => sp.indent = over.indent,
                        "omit-xml-declaration" => {
                            sp.omit_xml_declaration = over.omit_xml_declaration
                        }
                        "standalone" => sp.standalone = over.standalone.clone(),
                        "doctype-public" => sp.doctype_public = over.doctype_public.clone(),
                        "doctype-system" => sp.doctype_system = over.doctype_system.clone(),
                        "encoding" => sp.encoding = over.encoding.clone(),
                        "item-separator" => sp.item_separator = over.item_separator.clone(),
                        "html-version" => sp.html_version = over.html_version,
                        "cdata-section-elements" => {
                            sp.cdata_section_elements = over.cdata_section_elements.clone()
                        }
                        "use-character-maps" => sp.character_map = over.character_map.clone(),
                        "media-type" => sp.media_type = over.media_type.clone(),
                        _ => {}
                    }
                }
            }
            let abs = match &c.xs.base_output_uri {
                Some(b) => crate::uri::resolve(&h, b).unwrap_or(h.clone()),
                None => h.clone(),
            };
            if c.xs.result_docs.iter().any(|(u, _, _)| *u == abs) {
                return Err(XError::new(
                    "XTDE1490",
                    format!("Result document {} written twice", abs),
                ));
            }
            let build = !matches!(
                sp.method,
                crate::xml::serialize::Method::Json | crate::xml::serialize::Method::Adaptive
            );
            let saved_frames = std::mem::take(&mut c.xs.out.frames);
            let saved_cur_uri = c.xs.current_output_uri.replace(abs.clone());
            if build {
                c.xs.out.push_document();
            } else {
                c.xs.out.push_seq();
            }
            let r = exec_body(c, body);
            let v = if build {
                vec![Item::Node(c.xs.out.pop_document().root())]
            } else {
                c.xs.out.pop_seq()
            };
            c.xs.out.frames = saved_frames;
            c.xs.current_output_uri = saved_cur_uri;
            r?;
            if h.is_empty() {
                if c.xs.result_docs.iter().any(|(u, _, _)| u.is_empty()) {
                    return Err(XError::new("XTDE1490", "Principal result written twice"));
                }
                c.xs.result_docs.push((String::new(), v, sp));
                return Ok(());
            }
            if abs.is_empty() && c.xs.result_docs.iter().any(|(u, _, _)| u.is_empty()) {
                return Err(XError::new("XTDE1490", "Principal result written twice"));
            }
            c.xs.result_docs.push((abs, v, sp));
            Ok(())
        }
        Instr::Try {
            body,
            catches,
            rollback: _,
        } => {
            let depth = c.xs.out.frames.len();
            c.xs.out.push_seq();
            let saved_focus = c.focus.clone();
            let saved_cur = c.xs.current_item.clone();
            let r = exec_body(c, body);
            match r {
                Ok(()) => {
                    let v = c.xs.out.pop_seq();
                    c.xs.out.items(v)
                }
                Err(e) => {
                    c.xs.out.frames.truncate(depth);
                    c.focus = saved_focus;
                    c.xs.current_item = saved_cur;
                    for cc in catches {
                        if cc.errors.iter().any(|t| t.matches(Some(&e.code))) {
                            let code_v = vec![Item::Atomic(Atomic::QName(e.code.clone()))];
                            let vals: [Seq; 7] = [
                                code_v,
                                vec![Item::string(e.msg.clone())],
                                e.value.clone().unwrap_or_default(),
                                vec![],
                                vec![],
                                vec![],
                                vec![],
                            ];
                            for (k, v) in vals.into_iter().enumerate() {
                                c.frame[cc.slots[k]] = Rc::new(v);
                            }
                            return exec_body(c, &cc.body);
                        }
                    }
                    Err(e)
                }
            }
        }
        Instr::Iterate {
            select,
            params,
            body,
            on_completion,
        } => {
            let items = c.eval(select)?;
            for (slot, v) in params {
                let val = eval_var_value(c, v, false)?;
                c.frame[*slot] = Rc::new(val);
            }
            let n = items.len();
            let saved_focus = c.focus.take();
            let saved_cur = c.xs.current_item.take();
            let saved_signal = std::mem::take(&mut c.xs.iter_signal);
            let mut broke = false;
            let mut r = Ok(());
            for (i, it) in items.into_iter().enumerate() {
                set_focus(c, it, i + 1, n);
                r = exec_body(c, body);
                if r.is_err() {
                    break;
                }
                match std::mem::take(&mut c.xs.iter_signal) {
                    IterSignal::Break => {
                        broke = true;
                        break;
                    }
                    IterSignal::Next(vals) => {
                        for (slot, v) in vals {
                            c.frame[slot] = Rc::new(v);
                        }
                    }
                    IterSignal::None => {}
                }
            }
            c.focus = None;
            c.xs.current_item = None;
            if r.is_ok() && !broke {
                if let Some(oc) = on_completion {
                    r = exec_body(c, oc);
                }
            }
            c.focus = saved_focus;
            c.xs.current_item = saved_cur;
            c.xs.iter_signal = saved_signal;
            r
        }
        Instr::NextIteration { params } => {
            let mut vals = vec![];
            for (slot, v) in params {
                vals.push((*slot, eval_var_value(c, v, false)?));
            }
            c.xs.iter_signal = IterSignal::Next(vals);
            Ok(())
        }
        Instr::Break { body } => {
            exec_body(c, body)?;
            c.xs.iter_signal = IterSignal::Break;
            Ok(())
        }
        Instr::WherePopulated { body } => {
            c.xs.out.push_seq();
            let r = exec_body(c, body);
            let v = c.xs.out.pop_seq();
            r?;
            for it in v {
                let keep = match &it {
                    Item::Node(n) => match n.kind() {
                        NodeKind::Element | NodeKind::Document => n.first_child().is_some(),
                        NodeKind::Text | NodeKind::Attribute => !n.value().is_empty(),
                        _ => true,
                    },
                    other => !is_vacuous(other),
                };
                if keep {
                    c.xs.out.item(it)?;
                }
            }
            Ok(())
        }
        Instr::OnEmpty { .. } | Instr::OnNonEmpty { .. } => Ok(()),
        Instr::Map { body } => {
            c.xs.out.push_seq();
            let r = exec_body(c, body);
            let v = c.xs.out.pop_seq();
            r?;
            let mut m = XMap::new();
            for it in v {
                match it {
                    Item::Map(x) => {
                        for (k, val) in &x.entries {
                            if m.contains(k) {
                                return Err(XError::new(
                                    "XTDE3365",
                                    format!("Duplicate key '{}' in xsl:map", k.to_str()),
                                ));
                            }
                            m.insert(k.clone(), val.clone());
                        }
                    }
                    _ => return Err(XError::new("XPTY0004", "xsl:map content must be maps")),
                }
            }
            c.xs.out.item(Item::Map(Rc::new(m)))
        }
        Instr::MapEntry { key, value } => {
            let k = c.eval(key)?;
            let ka = atomize(&k)?;
            if ka.len() != 1 {
                return Err(XError::new(
                    "XPTY0004",
                    "xsl:map-entry key must be a single atomic value",
                ));
            }
            let v = eval_var_value(c, value, false)?;
            let mut m = XMap::new();
            m.insert(ka.into_iter().next().unwrap(), v);
            c.xs.out.item(Item::Map(Rc::new(m)))
        }
        Instr::Evaluate {
            xpath,
            context_item,
            with_params,
            params_map,
            ns_ctx,
            default_ns,
            base_uri,
            as_type,
            ns_context_expr,
        } => {
            let src = c.eval(xpath)?;
            if src.len() != 1 {
                return Err(XError::new(
                    "XTDE3160",
                    "xsl:evaluate xpath must be a single string",
                ));
            }
            let src = string_value(&src[0])?.to_string();
            let ss = ss_of(c)?;
            let mut sc = crate::xpath::parser::StaticContext::default();
            sc.namespaces.clear();
            sc.namespaces.insert("xml".into(), XML_NS.into());
            match ns_context_expr {
                Some(e) => {
                    let v = c.eval(e)?;
                    match v.as_slice() {
                        [Item::Node(n)] => {
                            for (p, u) in n.in_scope_namespaces() {
                                if p.is_empty() {
                                    sc.default_elem_ns = Some(u.to_string());
                                } else {
                                    sc.namespaces.insert(p.to_string(), u.to_string());
                                }
                            }
                        }
                        _ => {
                            return Err(XError::new(
                                "XTTE3170",
                                "namespace-context must be a single node",
                            ))
                        }
                    }
                }
                None => {
                    for (p, u) in ns_ctx.iter() {
                        if !p.is_empty() {
                            sc.namespaces.insert(p.clone(), u.clone());
                        }
                    }
                    sc.default_elem_ns = default_ns.clone().filter(|s| !s.is_empty());
                }
            }
            sc.base_uri = base_uri.clone();
            sc.xslt = true;
            sc.user_fns = ss.sc.user_fns.clone();
            // parameters become globals of the evaluated expression
            let mut globals: HashMap<QName, usize> = HashMap::new();
            let mut vals: Vec<GlobalSlot> = vec![];
            if let Some(pm) = params_map {
                let v = c.eval(pm)?;
                if let Some(Item::Map(m)) = v.first() {
                    for (k, val) in &m.entries {
                        if let Atomic::QName(q) = k {
                            globals.insert(q.clone(), vals.len());
                            vals.push(GlobalSlot::Done(Rc::new(val.clone())));
                        } else {
                            return Err(XError::new(
                                "XTTE3165",
                                "with-params map keys must be QNames",
                            ));
                        }
                    }
                } else if !v.is_empty() {
                    return Err(XError::new("XTTE3165", "with-params must be a map"));
                }
            }
            for (q, val) in with_params {
                let v = eval_var_value(c, val, false)?;
                globals.insert(q.clone(), vals.len());
                vals.push(GlobalSlot::Done(Rc::new(v)));
            }
            sc.globals = Rc::new(globals);
            let x = crate::xpath::XPath::compile(&src, &sc)
                .map_err(|e| XError::new("XTDE3160", format!("xsl:evaluate: {}", e)))?;
            let ci = match context_item {
                Some(e) => {
                    let v = c.eval(e)?;
                    if v.len() > 1 {
                        return Err(XError::new(
                            "XTTE3210",
                            "context-item must be a single item",
                        ));
                    }
                    v.into_iter().next()
                }
                None => None,
            };
            let saved_globals = std::mem::replace(&mut c.globals, vals);
            let saved_frame = std::mem::take(&mut c.frame);
            let saved_focus = c.focus.take();
            let saved_cur = c.xs.current_item.take();
            let r = x.evaluate(c, ci);
            c.globals = saved_globals;
            c.frame = saved_frame;
            c.focus = saved_focus;
            c.xs.current_item = saved_cur;
            let v = r?;
            let v = match as_type {
                Some(t) => c.coerce(v, t, || "xsl:evaluate result".into())?,
                None => v,
            };
            c.xs.out.items(v)
        }
        Instr::Assert {
            test,
            select,
            body,
            code,
        } => {
            if c.ebv(test)? {
                return Ok(());
            }
            c.xs.out.push_seq();
            let mut r = Ok(());
            if let Some(s) = select {
                match c.eval(s) {
                    Ok(v) => r = c.xs.out.items(v),
                    Err(e) => r = Err(e),
                }
            }
            if r.is_ok() {
                r = exec_body(c, body);
            }
            let v = c.xs.out.pop_seq();
            r?;
            let codeq = match code {
                Some(a) => parse_error_code(&avt(c, a)?),
                None => QName::new(Some("err"), Some(ERR_NS), "XTMM9001"),
            };
            let mut e = XError::with_qname(codeq, "Assertion failed");
            e.value = Some(v);
            Err(e)
        }
        Instr::PerformSort {
            select,
            sorts,
            body,
        } => {
            let items = match select {
                Some(s) => c.eval(s)?,
                None => {
                    c.xs.out.push_seq();
                    let r = exec_body(c, body);
                    let v = c.xs.out.pop_seq();
                    r?;
                    v
                }
            };
            let sorted = sort_items(c, items, sorts)?;
            c.xs.out.items(sorted)
        }
        Instr::SourceDocument { href, body } => {
            let h = avt(c, href)?;
            let d = crate::xpath::lib_misc::load_doc(c, &h)
                .map_err(|e| XError::new("FODC0002", e.msg))?;
            let d = strip_doc(c, &d);
            let saved_focus = c.focus.take();
            let saved_cur = c.xs.current_item.take();
            set_focus(c, Item::Node(d.root()), 1, 1);
            let r = exec_body(c, body);
            c.focus = saved_focus;
            c.xs.current_item = saved_cur;
            r
        }
        Instr::Fork { body } => exec_body(c, body),
        Instr::Merge { sources, action } => merge(c, sources, action),
        Instr::Error(code, msg) => Err(XError::new(code, msg.clone())),
        Instr::Fallback => Ok(()),
    }
}

fn imported_modules(ss: &Stylesheet, m: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut stack = ss.module_imports.get(m).cloned().unwrap_or_default();
    while let Some(x) = stack.pop() {
        if !out.contains(&x) {
            out.push(x);
            stack.extend(ss.module_imports.get(x).cloned().unwrap_or_default());
        }
    }
    out
}

fn parse_error_code(s: &str) -> QName {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("Q{") {
        if let Some(e) = rest.find('}') {
            return QName::new(None, Some(&rest[..e]), &rest[e + 1..]);
        }
    }
    match s.find(':') {
        Some(i) => {
            let p = &s[..i];
            let ns = if p == "err" { ERR_NS } else { "" };
            QName::new(Some(p), Some(ns), &s[i + 1..])
        }
        None => QName::new(Some("err"), Some(ERR_NS), s),
    }
}

// ---------------------------------------------------------------------------
// sorting

struct SortSpec {
    descending: bool,
    number: bool,
    collation: Collation,
    upper_first: Option<bool>,
}

fn sort_specs(c: &mut Ctx, sorts: &[SortKey]) -> XResult<Vec<SortSpec>> {
    let mut v = vec![];
    for s in sorts {
        let order = opt_avt(c, &s.order)?;
        let descending = match order.as_deref().map(|x| x.trim()) {
            None | Some("ascending") => false,
            Some("descending") => true,
            Some(o) => {
                return Err(XError::new(
                    "XTDE0030",
                    format!("Invalid sort order '{}'", o),
                ))
            }
        };
        let dt = opt_avt(c, &s.data_type)?;
        let number = match dt.as_deref().map(|x| x.trim()) {
            None | Some("text") => false,
            Some("number") => true,
            Some(x) if x.contains(':') => false,
            Some(o) => {
                return Err(XError::new(
                    "XTDE0030",
                    format!("Invalid data-type '{}'", o),
                ))
            }
        };
        let coll = match opt_avt(c, &s.collation)? {
            Some(u) => crate::xpath::lib::get_collation(c, Some(&u))
                .map_err(|e| XError::new("XTDE1035", e.msg))?,
            None => {
                if s.lang.is_some() || s.case_order.is_some() {
                    Collation::Uca {
                        strength: 3,
                        numeric: false,
                    }
                } else {
                    c.env.default_collation.clone()
                }
            }
        };
        let co = opt_avt(c, &s.case_order)?;
        let upper_first = match co.as_deref().map(|x| x.trim()) {
            None => None,
            Some("upper-first") => Some(true),
            Some("lower-first") => Some(false),
            Some(o) => {
                return Err(XError::new(
                    "XTDE0030",
                    format!("Invalid case-order '{}'", o),
                ))
            }
        };
        if let Some(l) = opt_avt(c, &s.lang)? {
            if !l.is_empty() && !crate::xdm::atomic::validate_string_subtype(&l, AT::Language) {
                return Err(XError::new("XTDE0030", format!("Invalid lang '{}'", l)));
            }
        }
        v.push(SortSpec {
            descending,
            number,
            collation: coll,
            upper_first,
        });
    }
    Ok(v)
}

fn sort_key_value(c: &mut Ctx, k: &SortKey, spec: &SortSpec) -> XResult<Option<Atomic>> {
    let v = match (&k.select, &k.body) {
        (Some(e), _) => c.eval(e)?,
        (None, Some(b)) => {
            c.xs.out.push_seq();
            let r = exec_body(c, b);
            let v = c.xs.out.pop_seq();
            r?;
            v
        }
        (None, None) => vec![c.context_item()?.clone()],
    };
    let at = atomize(&v)?;
    if at.len() > 1 {
        return Err(XError::new(
            "XTTE1020",
            "A sort key evaluates to a sequence of more than one item",
        ));
    }
    let a = match at.into_iter().next() {
        Some(a) => a,
        None => return Ok(None),
    };
    if spec.number {
        let f = match &a {
            x if x.is_numeric() => x.to_f64(),
            other => parse_double(&other.to_str()).unwrap_or(f64::NAN),
        };
        return Ok(Some(Atomic::Double(f)));
    }
    Ok(Some(match a {
        Atomic::Untyped(s) => Atomic::String(s, AT::String),
        x => x,
    }))
}

fn compare_sort(
    a: &Option<Atomic>,
    b: &Option<Atomic>,
    spec: &SortSpec,
    tz: i16,
) -> XResult<std::cmp::Ordering> {
    use std::cmp::Ordering::*;
    let o = match (a, b) {
        (None, None) => Equal,
        (None, Some(_)) => Less,
        (Some(_), None) => Greater,
        (Some(x), Some(y)) => {
            let (xn, yn) = (x.is_nan(), y.is_nan());
            if xn && yn {
                Equal
            } else if xn {
                Less
            } else if yn {
                Greater
            } else if x.type_of().is_string_like() && y.type_of().is_string_like() {
                let (xs, ys) = (x.to_str(), y.to_str());
                match spec.upper_first {
                    Some(uf) => {
                        let o = spec
                            .collation
                            .compare(&xs.to_lowercase(), &ys.to_lowercase());
                        if o != Equal {
                            o
                        } else {
                            // differ only in case
                            let o2 = xs.cmp(&ys);
                            if uf {
                                o2
                            } else {
                                o2.reverse()
                            }
                        }
                    }
                    None => spec.collation.compare(&xs, &ys),
                }
            } else {
                let cx = CmpCtx {
                    collation: &spec.collation,
                    implicit_tz: tz,
                };
                match compare_order(x, y, CmpOp::Lt, &cx)
                    .map_err(|e| XError::new("XTDE1030", e.msg))?
                {
                    Some(o) => o,
                    None => Equal,
                }
            }
        }
    };
    Ok(if spec.descending { o.reverse() } else { o })
}

pub fn sort_items(c: &mut Ctx, items: Seq, sorts: &[SortKey]) -> XResult<Seq> {
    let specs = sort_specs(c, sorts)?;
    let n = items.len();
    let saved_focus = c.focus.take();
    let saved_cur = c.xs.current_item.take();
    let mut keyed: Vec<(Vec<Option<Atomic>>, Item)> = Vec::with_capacity(n);
    let mut err = None;
    for (i, it) in items.into_iter().enumerate() {
        set_focus(c, it.clone(), i + 1, n);
        let mut ks = vec![];
        for (k, s) in sorts.iter().zip(specs.iter()) {
            match sort_key_value(c, k, s) {
                Ok(v) => ks.push(v),
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        if err.is_some() {
            break;
        }
        keyed.push((ks, it));
    }
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    if let Some(e) = err {
        return Err(e);
    }
    // type check: all non-empty keys in a column must be comparable
    let tz = c.env.implicit_tz;
    let mut cerr = None;
    keyed.sort_by(|x, y| {
        for (k, s) in specs.iter().enumerate() {
            match compare_sort(&x.0[k], &y.0[k], s, tz) {
                Ok(std::cmp::Ordering::Equal) => continue,
                Ok(o) => return o,
                Err(e) => {
                    cerr.get_or_insert(e);
                    return std::cmp::Ordering::Equal;
                }
            }
        }
        std::cmp::Ordering::Equal
    });
    if let Some(e) = cerr {
        return Err(e);
    }
    Ok(keyed.into_iter().map(|(_, i)| i).collect())
}

// ---------------------------------------------------------------------------
// grouping

fn group_key(a: &Atomic, coll: &Collation) -> MapKey {
    match a {
        Atomic::String(s, _) | Atomic::Untyped(s) | Atomic::AnyURI(s)
            if *coll != Collation::Codepoint =>
        {
            MapKey::Str(Rc::from(coll.key(s).as_str()))
        }
        Atomic::Untyped(s) => MapKey::Str(s.clone()),
        other => map_key(other),
    }
}

fn for_each_group(
    c: &mut Ctx,
    select: &Expr,
    kind: &GroupKind,
    sorts: &[SortKey],
    body: &Body,
    collation: &Option<Avt>,
    composite: bool,
) -> XResult<()> {
    let pop = c.eval(select)?;
    let coll = match opt_avt(c, collation)? {
        Some(u) => crate::xpath::lib::get_collation(c, Some(&u))
            .map_err(|e| XError::new("XTDE1110", e.msg))?,
        None => c.env.default_collation.clone(),
    };
    let n = pop.len();
    let mut groups: Vec<(Seq, Seq)> = vec![]; // (key, members)
    let saved_focus = c.focus.take();
    let saved_cur = c.xs.current_item.take();
    let res = (|| -> XResult<()> {
        match kind {
            GroupKind::By(e) => {
                let mut index: HashMap<KeyVal, usize> = HashMap::new();
                for (i, it) in pop.iter().enumerate() {
                    set_focus(c, it.clone(), i + 1, n);
                    let kv = c.eval(e)?;
                    let keys = atomize(&kv)?;
                    if composite {
                        let k =
                            KeyVal::Composite(keys.iter().map(|a| group_key(a, &coll)).collect());
                        match index.get(&k) {
                            Some(&gi) => groups[gi].1.push(it.clone()),
                            None => {
                                index.insert(k, groups.len());
                                groups.push((
                                    keys.into_iter().map(Item::Atomic).collect(),
                                    vec![it.clone()],
                                ));
                            }
                        }
                    } else {
                        let mut seen_here: Vec<usize> = vec![];
                        for a in keys {
                            let k = KeyVal::One(group_key(&a, &coll));
                            let gi = match index.get(&k) {
                                Some(&gi) => gi,
                                None => {
                                    index.insert(k, groups.len());
                                    groups.push((vec![Item::Atomic(a)], vec![]));
                                    groups.len() - 1
                                }
                            };
                            if !seen_here.contains(&gi) {
                                seen_here.push(gi);
                                groups[gi].1.push(it.clone());
                            }
                        }
                    }
                }
            }
            GroupKind::Adjacent(e) => {
                let mut cur_key: Option<KeyVal> = None;
                for (i, it) in pop.iter().enumerate() {
                    set_focus(c, it.clone(), i + 1, n);
                    let kv = c.eval(e)?;
                    let keys = atomize(&kv)?;
                    if !composite && keys.len() != 1 {
                        return Err(XError::new(
                            "XTTE1100",
                            "group-adjacent key must be a single atomic value",
                        ));
                    }
                    let k = if composite {
                        KeyVal::Composite(keys.iter().map(|a| group_key(a, &coll)).collect())
                    } else {
                        KeyVal::One(group_key(&keys[0], &coll))
                    };
                    if cur_key.as_ref() == Some(&k) {
                        groups.last_mut().unwrap().1.push(it.clone());
                    } else {
                        groups.push((
                            keys.into_iter().map(Item::Atomic).collect(),
                            vec![it.clone()],
                        ));
                        cur_key = Some(k);
                    }
                }
            }
            GroupKind::StartingWith(p) => {
                for (i, it) in pop.iter().enumerate() {
                    set_focus(c, it.clone(), i + 1, n);
                    let starts = i > 0 && pattern::matches(c, &p.expr, it)?;
                    if i == 0 || starts {
                        groups.push((vec![], vec![it.clone()]));
                    } else {
                        groups.last_mut().unwrap().1.push(it.clone());
                    }
                }
            }
            GroupKind::EndingWith(p) => {
                let mut start_new = true;
                for (i, it) in pop.iter().enumerate() {
                    set_focus(c, it.clone(), i + 1, n);
                    if start_new {
                        groups.push((vec![], vec![]));
                    }
                    groups.last_mut().unwrap().1.push(it.clone());
                    start_new = pattern::matches(c, &p.expr, it)?;
                }
            }
        }
        Ok(())
    })();
    c.focus = saved_focus.clone();
    c.xs.current_item = saved_cur.clone();
    res?;
    let mut groups: Vec<(Rc<Seq>, Rc<Seq>)> = groups
        .into_iter()
        .map(|(k, m)| (Rc::new(k), Rc::new(m)))
        .collect();
    let saved_group = c.xs.current_group.take();
    let saved_key = c.xs.current_key.take();
    let has_key = matches!(kind, GroupKind::By(_) | GroupKind::Adjacent(_));
    if !sorts.is_empty() {
        let specs = sort_specs(c, sorts)?;
        let gn = groups.len();
        let mut keyed = vec![];
        for (i, g) in groups.iter().enumerate() {
            c.xs.current_group = Some(g.1.clone());
            c.xs.current_key = if has_key { Some(g.0.clone()) } else { None };
            set_focus(c, g.1[0].clone(), i + 1, gn);
            let mut ks = vec![];
            for (k, s) in sorts.iter().zip(specs.iter()) {
                ks.push(sort_key_value(c, k, s)?);
            }
            keyed.push((ks, g.clone()));
        }
        let tz = c.env.implicit_tz;
        let mut cerr = None;
        keyed.sort_by(|x, y| {
            for (k, s) in specs.iter().enumerate() {
                match compare_sort(&x.0[k], &y.0[k], s, tz) {
                    Ok(std::cmp::Ordering::Equal) => continue,
                    Ok(o) => return o,
                    Err(e) => {
                        cerr.get_or_insert(e);
                        return std::cmp::Ordering::Equal;
                    }
                }
            }
            std::cmp::Ordering::Equal
        });
        if let Some(e) = cerr {
            return Err(e);
        }
        groups = keyed.into_iter().map(|(_, g)| g).collect();
    }
    let gn = groups.len();
    let mut r = Ok(());
    for (i, (k, m)) in groups.into_iter().enumerate() {
        c.xs.current_group = Some(m.clone());
        c.xs.current_key = if has_key { Some(k) } else { None };
        set_focus(c, m[0].clone(), i + 1, gn);
        r = exec_body(c, body);
        if r.is_err() {
            break;
        }
    }
    c.xs.current_group = saved_group;
    c.xs.current_key = saved_key;
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    r
}

// ---------------------------------------------------------------------------
// merge (simple, non-streaming implementation)

fn merge(c: &mut Ctx, sources: &[MergeSource], action: &Body) -> XResult<()> {
    // collect all items with their merge keys and source names
    let mut all: Vec<(Vec<Option<Atomic>>, String, Item, usize)> = vec![];
    let mut specs_ref: Option<Vec<SortSpec>> = None;
    let mut seq_no = 0;
    for (si, s) in sources.iter().enumerate() {
        let name = s.name.clone().unwrap_or_else(|| format!("#{}", si));
        let anchors: Seq = if let Some(fe) = &s.for_each_item {
            c.eval(fe)?
        } else if let Some(fs) = &s.for_each_source {
            let uris = c.eval(fs)?;
            let mut v = vec![];
            for u in uris {
                let us = string_value(&u)?;
                let d = crate::xpath::lib_misc::load_doc(c, &us)?;
                v.push(Item::Node(d.root()));
            }
            v
        } else {
            vec![c.context_item().cloned().unwrap_or(Item::str(""))]
        };
        let specs = sort_specs(c, &s.keys)?;
        for a in anchors {
            let saved_focus = c.focus.take();
            set_focus(c, a.clone(), 1, 1);
            let items = c.eval(&s.select);
            c.focus = saved_focus;
            let items = items?;
            let n = items.len();
            let mut keyed = vec![];
            for (i, it) in items.into_iter().enumerate() {
                let sf = c.focus.take();
                set_focus(c, it.clone(), i + 1, n);
                let mut ks = vec![];
                for (k, sp) in s.keys.iter().zip(specs.iter()) {
                    ks.push(sort_key_value(c, k, sp)?);
                }
                c.focus = sf;
                keyed.push((ks, name.clone(), it, seq_no));
                seq_no += 1;
            }
            all.extend(keyed);
        }
        if specs_ref.is_none() {
            specs_ref = Some(specs);
        }
    }
    let specs = specs_ref.unwrap_or_default();
    let tz = c.env.implicit_tz;
    let mut cerr = None;
    all.sort_by(|x, y| {
        for (k, s) in specs.iter().enumerate() {
            match compare_sort(
                &x.0.get(k).cloned().flatten(),
                &y.0.get(k).cloned().flatten(),
                s,
                tz,
            ) {
                Ok(std::cmp::Ordering::Equal) => continue,
                Ok(o) => return o,
                Err(e) => {
                    cerr.get_or_insert(e);
                    return std::cmp::Ordering::Equal;
                }
            }
        }
        x.3.cmp(&y.3)
    });
    if let Some(e) = cerr {
        return Err(XError::new("XTDE2210", e.msg));
    }
    // group by equal keys
    let mut i = 0;
    let saved_mg = c.xs.merge_group.take();
    let saved_mk = c.xs.merge_key.take();
    let mut r = Ok(());
    while i < all.len() {
        let mut j = i + 1;
        while j < all.len() {
            let eq = specs.iter().enumerate().all(|(k, s)| {
                compare_sort(
                    &all[i].0.get(k).cloned().flatten(),
                    &all[j].0.get(k).cloned().flatten(),
                    s,
                    tz,
                )
                .map(|o| o == std::cmp::Ordering::Equal)
                .unwrap_or(false)
            });
            if !eq {
                break;
            }
            j += 1;
        }
        let mut groups: HashMap<String, Seq> = HashMap::new();
        for x in &all[i..j] {
            groups.entry(x.1.clone()).or_default().push(x.2.clone());
        }
        let mut all_items: Seq = all[i..j].iter().map(|x| x.2.clone()).collect();
        groups.insert(String::new(), std::mem::take(&mut all_items));
        let key: Seq = all[i]
            .0
            .iter()
            .flatten()
            .map(|a| Item::Atomic(a.clone()))
            .collect();
        c.xs.merge_group = Some(Rc::new(groups));
        c.xs.merge_key = Some(Rc::new(key));
        r = exec_body(c, action);
        if r.is_err() {
            break;
        }
        i = j;
    }
    c.xs.merge_group = saved_mg;
    c.xs.merge_key = saved_mk;
    r
}

// ---------------------------------------------------------------------------
// keys

pub fn key_lookup(
    c: &mut Ctx,
    name: &QName,
    values: &[Atomic],
    top: &NodeRef,
) -> XResult<Vec<NodeRef>> {
    let ss = ss_of(c)?;
    let defs = ss
        .keys
        .get(name)
        .ok_or_else(|| XError::new("XTDE1260", format!("No key named {}", name.lexical())))?;
    let root = top.root();
    let ikey = (name.clone(), root.doc.id, root.idx);
    let index = match c.xs.key_index.get(&ikey) {
        Some(i) => i.clone(),
        None => {
            if c.xs.keys_building.contains(name) {
                return Err(XError::new("XTDE0640", "Circular key definition"));
            }
            c.xs.keys_building.push(name.clone());
            let r = build_key_index(c, defs, &root);
            c.xs.keys_building.pop();
            let idx = Rc::new(r?);
            c.xs.key_index.insert(ikey, idx.clone());
            idx
        }
    };
    let coll = defs[0]
        .collation
        .as_deref()
        .map(|u| crate::xpath::lib::get_collation(c, Some(u)))
        .transpose()?
        .unwrap_or(Collation::Codepoint);
    let composite = defs[0].composite;
    let mut out: Vec<NodeRef> = vec![];
    if composite {
        let k = KeyVal::Composite(values.iter().map(|a| group_key(a, &coll)).collect());
        if let Some(v) = index.get(&k) {
            out.extend(v.iter().cloned());
        }
    } else {
        for a in values {
            if let Some(v) = index.get(&KeyVal::One(group_key(a, &coll))) {
                out.extend(v.iter().cloned());
            }
        }
    }
    // restrict to descendants-or-self of top
    if top.idx != root.idx || top.sub != 0 {
        out.retain(|n| n == top || top.is_ancestor_of(n));
    }
    sort_dedup(&mut out);
    Ok(out)
}

fn build_key_index(
    c: &mut Ctx,
    defs: &[KeyDef],
    root: &NodeRef,
) -> XResult<HashMap<KeyVal, Vec<NodeRef>>> {
    let mut idx: HashMap<KeyVal, Vec<NodeRef>> = HashMap::new();
    let mut nodes: Vec<NodeRef> = vec![root.clone()];
    for d in root.descendants() {
        let is_elem = d.kind() == NodeKind::Element;
        nodes.push(d.clone());
        if is_elem {
            nodes.extend(d.attributes());
        }
    }
    let saved_frame = std::mem::take(&mut c.frame);
    let saved_focus = c.focus.take();
    let saved_cur = c.xs.current_item.take();
    let mut res = Ok(());
    'outer: for def in defs {
        let coll = match def
            .collation
            .as_deref()
            .map(|u| crate::xpath::lib::get_collation(c, Some(u)))
            .transpose()
        {
            Ok(x) => x.unwrap_or(Collation::Codepoint),
            Err(e) => {
                res = Err(e);
                break;
            }
        };
        c.frame = vec![empty_rc(); def.frame_size.max(1)];
        for n in &nodes {
            let item = Item::Node(n.clone());
            match pattern::matches(c, &def.pattern.expr, &item) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => {
                    res = Err(e);
                    break 'outer;
                }
            }
            set_focus(c, item, 1, 1);
            let v = match (&def.use_expr, &def.body) {
                (Some(e), _) => c.eval(e),
                (None, Some(b)) => {
                    c.xs.out.push_seq();
                    let r = exec_body(c, b);
                    let v = c.xs.out.pop_seq();
                    r.map(|_| v)
                }
                _ => Ok(vec![]),
            };
            let v = match v.and_then(|v| atomize(&v)) {
                Ok(v) => v,
                Err(e) => {
                    res = Err(e);
                    break 'outer;
                }
            };
            if def.composite {
                let k = KeyVal::Composite(v.iter().map(|a| group_key(a, &coll)).collect());
                idx.entry(k).or_default().push(n.clone());
            } else {
                for a in v {
                    idx.entry(KeyVal::One(group_key(&a, &coll)))
                        .or_default()
                        .push(n.clone());
                }
            }
        }
    }
    c.frame = saved_frame;
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    res?;
    Ok(idx)
}

// ---------------------------------------------------------------------------
// accumulators (non-streaming: computed by a full traversal of the document)

pub fn accumulator_value(c: &mut Ctx, name: &str, after: bool) -> XResult<Seq> {
    let ss = ss_of(c)?;
    let q = {
        let s = name.trim();
        if let Some(rest) = s.strip_prefix("Q{") {
            let e = rest.find('}').unwrap_or(0);
            QName::new(None, Some(&rest[..e]), &rest[e + 1..])
        } else if let Some(i) = s.find(':') {
            let u = c
                .env
                .namespaces
                .borrow()
                .get(&s[..i])
                .cloned()
                .ok_or_else(|| XError::new("XTDE3340", "Undeclared prefix in accumulator name"))?;
            QName::new(Some(&s[..i]), Some(&u), &s[i + 1..])
        } else {
            QName::local(s)
        }
    };
    let acc = ss
        .accumulators
        .get(&q)
        .ok_or_else(|| XError::new("XTDE3340", format!("No accumulator named {}", name)))?;
    let n = match c.focus.as_ref().map(|f| &f.item) {
        Some(Item::Node(n)) => n.clone(),
        _ => {
            return Err(XError::new(
                "XTTE3360",
                "accumulator functions require a node context item",
            ))
        }
    };
    if matches!(n.kind(), NodeKind::Attribute | NodeKind::Namespace) {
        return Err(XError::new(
            "XTTE3360",
            "accumulator functions cannot be applied to attribute or namespace nodes",
        ));
    }
    let root = n.root();
    let key = (q.clone(), root.doc.id);
    let table = match c.xs.accumulators.get(&key) {
        Some(t) => t.clone(),
        None => {
            if c.xs.keys_building.contains(&q) {
                return Err(XError::new(
                    "XTDE3400",
                    format!("Circular dependency in accumulator {}", q.lexical()),
                ));
            }
            c.xs.keys_building.push(q.clone());
            let t = compute_accumulator(c, acc, &root);
            c.xs.keys_building.pop();
            let t = Rc::new(t?);
            c.xs.accumulators.insert(key, t.clone());
            t
        }
    };
    let (before, aft) = table.get(&n.idx).cloned().unwrap_or_default();
    Ok(if after { aft } else { before })
}

fn compute_accumulator(
    c: &mut Ctx,
    acc: &Accumulator,
    root: &NodeRef,
) -> XResult<HashMap<u32, (Seq, Seq)>> {
    let saved_frame = std::mem::replace(&mut c.frame, vec![empty_rc(); acc.frame_size.max(1)]);
    let saved_focus = c.focus.take();
    let saved_cur = c.xs.current_item.take();
    let mut table = HashMap::new();
    let r = (|| -> XResult<()> {
        set_focus(c, Item::Node(root.clone()), 1, 1);
        let mut value = c.eval(&acc.initial)?;
        fn walk(
            c: &mut Ctx,
            acc: &Accumulator,
            n: &NodeRef,
            value: &mut Seq,
            table: &mut HashMap<u32, (Seq, Seq)>,
        ) -> XResult<()> {
            // pre-descent
            for (p, post, v, slot) in &acc.rules {
                if !*post && pattern::matches(c, &p.expr, &Item::Node(n.clone()))? {
                    c.frame[*slot] = Rc::new(value.clone());
                    let sf = c.focus.replace(Focus {
                        item: Item::Node(n.clone()),
                        pos: 1,
                        size: 1,
                    });
                    let nv = eval_var_value(c, v, false);
                    c.focus = sf;
                    *value = nv?;
                    break;
                }
            }
            let before = value.clone();
            for ch in n.children() {
                walk(c, acc, &ch, value, table)?;
            }
            for (p, post, v, slot) in &acc.rules {
                if *post && pattern::matches(c, &p.expr, &Item::Node(n.clone()))? {
                    c.frame[*slot] = Rc::new(value.clone());
                    let sf = c.focus.replace(Focus {
                        item: Item::Node(n.clone()),
                        pos: 1,
                        size: 1,
                    });
                    let nv = eval_var_value(c, v, false);
                    c.focus = sf;
                    *value = nv?;
                    break;
                }
            }
            table.insert(n.idx, (before, value.clone()));
            Ok(())
        }
        walk(c, acc, root, &mut value, &mut table)
    })();
    c.frame = saved_frame;
    c.focus = saved_focus;
    c.xs.current_item = saved_cur;
    r?;
    Ok(table)
}
