//! Tree-walking evaluator for compiled XPath expressions.

use super::ast::*;
use super::func::{BuiltinDef, FnKind, Function};
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::compare::*;
use crate::xdm::item::*;
use crate::xdm::types::*;
use crate::xml::tree::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub struct Focus {
    pub item: Item,
    pub pos: usize,
    pub size: usize,
}

pub enum GlobalSlot {
    Pending,
    InProgress,
    Done(Rc<Seq>),
}

/// Resolves resources (documents, text) for fn:doc, unparsed-text etc.
pub trait ResourceResolver {
    fn resolve_doc(&self, uri: &str) -> Option<XResult<Rc<Document>>> {
        let _ = uri;
        None
    }
    fn resolve_text(&self, uri: &str) -> Option<XResult<String>> {
        let _ = uri;
        None
    }
    fn resolve_collection(&self, uri: Option<&str>) -> Option<XResult<Seq>> {
        let _ = uri;
        None
    }
}

pub struct NoResolver;
impl ResourceResolver for NoResolver {}

/// Environment shared across a whole evaluation (documents, time, configuration).
pub struct DynEnv {
    pub docs: RefCell<HashMap<String, Rc<Document>>>,
    pub now: crate::xdm::datetime::DT,
    pub implicit_tz: i16,
    pub default_collation: Collation,
    pub static_base_uri: Option<String>,
    pub resolver: Box<dyn ResourceResolver>,
    pub allow_file_access: bool,
    pub env_vars: Vec<(String, String)>,
    pub default_language: String,
    pub messages: RefCell<Vec<String>>,
    pub decimal_formats: RefCell<HashMap<String, crate::xpath::format::DecimalFormat>>,
    pub namespaces: RefCell<HashMap<String, String>>,
    /// XSLT-only functions are available (in transformations and static stylesheet evaluation)
    pub xslt_functions: std::cell::Cell<bool>,
    pub trace: RefCell<Vec<String>>,
    pub id_counter: std::cell::Cell<u64>,
}

impl DynEnv {
    pub fn new() -> DynEnv {
        let (now, tz) = current_datetime();
        DynEnv {
            docs: RefCell::new(HashMap::new()),
            now,
            implicit_tz: tz,
            default_collation: Collation::Codepoint,
            static_base_uri: None,
            resolver: Box::new(NoResolver),
            allow_file_access: true,
            env_vars: vec![],
            default_language: "en".into(),
            messages: RefCell::new(vec![]),
            decimal_formats: RefCell::new(HashMap::new()),
            namespaces: RefCell::new(HashMap::new()),
            xslt_functions: std::cell::Cell::new(false),
            trace: RefCell::new(vec![]),
            id_counter: std::cell::Cell::new(0),
        }
    }
}

impl Default for DynEnv {
    fn default() -> Self {
        Self::new()
    }
}

pub fn current_datetime() -> (crate::xdm::datetime::DT, i16) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i128)
            .unwrap_or(0);
        let secs = crate::xdm::decimal::Decimal::new(now, 3);
        let dt = crate::xdm::datetime::DT::from_timeline(secs, Some(0));
        (dt, 0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let secs = crate::xdm::decimal::Decimal::new(1_767_225_600_000, 3);
        (crate::xdm::datetime::DT::from_timeline(secs, Some(0)), 0)
    }
}

pub struct Ctx {
    pub focus: Option<Focus>,
    pub frame: Vec<Rc<Seq>>,
    pub globals: Vec<GlobalSlot>,
    pub env: Rc<DynEnv>,
    pub xslt: Option<Rc<crate::xslt::Stylesheet>>,
    pub xs: crate::xslt::exec::XsltState,
    pub depth: usize,
    /// static base URI override for the expression being evaluated
    pub static_base: Option<Rc<str>>,
}

thread_local! {
    static EMPTY_SEQ: Rc<Seq> = Rc::new(Vec::new());
}

pub fn empty_rc() -> Rc<Seq> {
    EMPTY_SEQ.with(|e| e.clone())
}

pub fn xpdy0002() -> XError {
    XError::new("XPDY0002", "The context item is absent")
}

impl Ctx {
    pub fn new(env: Rc<DynEnv>) -> Ctx {
        Ctx {
            focus: None,
            frame: Vec::new(),
            globals: Vec::new(),
            env,
            xslt: None,
            xs: Default::default(),
            depth: 0,
            static_base: None,
        }
    }
    pub fn set_frame_size(&mut self, n: usize) {
        let e = empty_rc();
        self.frame.clear();
        self.frame.resize(n, e);
    }
    pub fn ensure_frame(&mut self, n: usize) {
        if self.frame.len() < n {
            let e = empty_rc();
            self.frame.resize(n, e);
        }
    }
    pub fn context_item(&self) -> XResult<&Item> {
        self.focus.as_ref().map(|f| &f.item).ok_or_else(xpdy0002)
    }
    pub fn context_node(&self) -> XResult<NodeRef> {
        match self.context_item()? {
            Item::Node(n) => Ok(n.clone()),
            _ => Err(XError::new("XPTY0004", "The context item is not a node")),
        }
    }
    pub fn static_base_uri(&self) -> Option<String> {
        match &self.static_base {
            Some(b) => Some(b.to_string()),
            None => self.env.static_base_uri.clone(),
        }
    }
    pub fn cmp_ctx(&self) -> CmpCtx<'_> {
        CmpCtx {
            collation: &self.env.default_collation,
            implicit_tz: self.env.implicit_tz,
        }
    }

    // ---------- global variables ----------
    pub fn global(&mut self, idx: usize) -> XResult<Rc<Seq>> {
        match self.globals.get(idx) {
            Some(GlobalSlot::Done(v)) => return Ok(v.clone()),
            Some(GlobalSlot::InProgress) => {
                return Err(XError::new(
                    "XTDE0640",
                    "Circular definition of global variable",
                ))
            }
            None => {
                return Err(XError::new(
                    "XPDY0002",
                    format!("Global variable {} has no value", idx),
                ))
            }
            Some(GlobalSlot::Pending) => {}
        }
        self.globals[idx] = GlobalSlot::InProgress;
        let r = crate::xslt::exec::eval_global(self, idx);
        match r {
            Ok(v) => {
                self.globals[idx] = GlobalSlot::Done(v.clone());
                Ok(v)
            }
            Err(e) => {
                self.globals[idx] = GlobalSlot::Pending;
                Err(e)
            }
        }
    }

    // ---------- evaluation ----------
    pub fn eval(&mut self, e: &Expr) -> XResult<Seq> {
        match e {
            Expr::Literal(i) => Ok(vec![i.clone()]),
            Expr::Empty => Ok(vec![]),
            Expr::Seq(v) => {
                let mut out = Vec::new();
                for x in v {
                    let r = self.eval(x)?;
                    if out.is_empty() {
                        out = r;
                    } else {
                        out.extend(r);
                    }
                }
                Ok(out)
            }
            Expr::Var(s) => Ok((*self.frame[*s]).clone()),
            Expr::Global(g) => Ok((*self.global(*g)?).clone()),
            Expr::ContextItem => Ok(vec![self.context_item()?.clone()]),
            Expr::Root => {
                let n = match self.context_item()? {
                    Item::Node(n) => n.clone(),
                    _ => {
                        return Err(XError::new(
                            "XPTY0020",
                            "Context item for '/' is not a node",
                        ))
                    }
                };
                let r = n.root();
                if r.kind() != NodeKind::Document {
                    return Err(XError::new(
                        "XPDY0050",
                        "The root of the tree containing the context node is not a document node",
                    ));
                }
                Ok(vec![Item::Node(r)])
            }
            Expr::Path(a, b) => self.eval_path(a, b),
            Expr::Step(axis, test, preds) => {
                let n = match self.context_item()? {
                    Item::Node(n) => n.clone(),
                    _ => {
                        return Err(XError::new(
                            "XPTY0020",
                            "The context item for an axis step is not a node",
                        ))
                    }
                };
                let nodes = axis_nodes(&n, *axis, test);
                let nodes = if preds.is_empty() {
                    nodes
                } else {
                    self.apply_node_preds(nodes, preds)?
                };
                let mut out: Seq = nodes.into_iter().map(Item::Node).collect();
                if axis.is_reverse() {
                    out.reverse();
                }
                Ok(out)
            }
            Expr::Filter(base, preds) => {
                let v = self.eval(base)?;
                if preds.is_empty() {
                    return Ok(v);
                }
                self.apply_preds(v, preds)
            }
            Expr::SimpleMap(a, b) => {
                let l = self.eval(a)?;
                let n = l.len();
                let saved = self.focus.take();
                let mut out = Vec::new();
                for (i, it) in l.into_iter().enumerate() {
                    self.focus = Some(Focus {
                        item: it,
                        pos: i + 1,
                        size: n,
                    });
                    match self.eval(b) {
                        Ok(r) => out.extend(r),
                        Err(e) => {
                            self.focus = saved;
                            return Err(e);
                        }
                    }
                }
                self.focus = saved;
                Ok(out)
            }
            Expr::Or(a, b) => Ok(vec![Item::bool(self.ebv(a)? || self.ebv(b)?)]),
            Expr::And(a, b) => Ok(vec![Item::bool(self.ebv(a)? && self.ebv(b)?)]),
            Expr::GeneralComp(op, a, b) => {
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                Ok(vec![Item::bool(self.general_compare(*op, &l, &r)?)])
            }
            Expr::ValueComp(op, a, b) => {
                let l = self.atomize_opt(a)?;
                let r = self.atomize_opt(b)?;
                match (l, r) {
                    (Some(x), Some(y)) => {
                        let x = untyped_to_string(x);
                        let y = untyped_to_string(y);
                        Ok(vec![Item::bool(compare_atomic(
                            &x,
                            &y,
                            *op,
                            &self.cmp_ctx(),
                        )?)])
                    }
                    _ => Ok(vec![]),
                }
            }
            Expr::NodeComp(op, a, b) => {
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                if l.is_empty() || r.is_empty() {
                    return Ok(vec![]);
                }
                if l.len() > 1 || r.len() > 1 {
                    return Err(XError::new(
                        "XPTY0004",
                        "Node comparison operand is a sequence of more than one item",
                    ));
                }
                let (x, y) = match (&l[0], &r[0]) {
                    (Item::Node(x), Item::Node(y)) => (x, y),
                    _ => {
                        return Err(XError::new(
                            "XPTY0004",
                            "Node comparison operand is not a node",
                        ))
                    }
                };
                Ok(vec![Item::bool(match op {
                    NodeCmp::Is => x == y,
                    NodeCmp::Precedes => x < y,
                    NodeCmp::Follows => x > y,
                })])
            }
            Expr::Concat(v) => {
                let mut s = String::new();
                for x in v {
                    let a = self.eval(x)?;
                    let at = atomize(&a)?;
                    if at.len() > 1 {
                        return Err(XError::new(
                            "XPTY0004",
                            "Operand of || is a sequence of more than one item",
                        ));
                    }
                    if let Some(a) = at.first() {
                        s.push_str(&a.to_str());
                    }
                }
                Ok(vec![Item::string(s)])
            }
            Expr::Range(a, b) => {
                let l = self.atomize_opt(a)?;
                let r = self.atomize_opt(b)?;
                let (l, r) = match (l, r) {
                    (Some(l), Some(r)) => (to_integer_operand(l)?, to_integer_operand(r)?),
                    _ => return Ok(vec![]),
                };
                if l > r {
                    return Ok(vec![]);
                }
                if r - l > 50_000_000 {
                    return Err(XError::new("XPDY0130", "Range too large"));
                }
                Ok((l..=r).map(Item::int).collect())
            }
            Expr::Arith(op, a, b) => {
                let l = self.atomize_opt(a)?;
                let r = self.atomize_opt(b)?;
                match (l, r) {
                    (Some(x), Some(y)) => {
                        let x = untyped_to_double(x)?;
                        let y = untyped_to_double(y)?;
                        Ok(vec![Item::Atomic(arith(
                            &x,
                            &y,
                            *op,
                            self.env.implicit_tz,
                        )?)])
                    }
                    _ => Ok(vec![]),
                }
            }
            Expr::Neg(a) | Expr::Plus(a) => {
                let v = self.atomize_opt(a)?;
                let v = match v {
                    Some(v) => untyped_to_double(v)?,
                    None => return Ok(vec![]),
                };
                if !v.is_numeric() {
                    return Err(XError::new(
                        "XPTY0004",
                        format!(
                            "Unary operator applied to non-numeric xs:{}",
                            v.type_of().local_name()
                        ),
                    ));
                }
                if matches!(e, Expr::Plus(_)) {
                    return Ok(vec![Item::Atomic(v)]);
                }
                Ok(vec![Item::Atomic(match v {
                    Atomic::Integer(i, _) => Atomic::int(
                        i.checked_neg()
                            .ok_or_else(|| XError::new("FOAR0002", "overflow"))?,
                    ),
                    Atomic::Decimal(d) => Atomic::Decimal(d.neg()),
                    Atomic::Float(f) => Atomic::Float(-f),
                    Atomic::Double(d) => Atomic::Double(-d),
                    _ => unreachable!(),
                })])
            }
            Expr::Union(a, b) | Expr::Intersect(a, b) | Expr::Except(a, b) => {
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                let mut ln = to_nodes(l, "union/intersect/except")?;
                let mut rn = to_nodes(r, "union/intersect/except")?;
                match e {
                    Expr::Union(..) => {
                        ln.extend(rn);
                        sort_dedup(&mut ln);
                        Ok(ln.into_iter().map(Item::Node).collect())
                    }
                    Expr::Intersect(..) => {
                        sort_dedup(&mut rn);
                        let set: std::collections::HashSet<NodeRef> = rn.into_iter().collect();
                        ln.retain(|n| set.contains(n));
                        sort_dedup(&mut ln);
                        Ok(ln.into_iter().map(Item::Node).collect())
                    }
                    _ => {
                        let set: std::collections::HashSet<NodeRef> = rn.into_iter().collect();
                        ln.retain(|n| !set.contains(n));
                        sort_dedup(&mut ln);
                        Ok(ln.into_iter().map(Item::Node).collect())
                    }
                }
            }
            Expr::InstanceOf(a, t) => {
                let v = self.eval(a)?;
                Ok(vec![Item::bool(t.matches(&v))])
            }
            Expr::Treat(a, t) => {
                let v = self.eval(a)?;
                if !t.matches(&v) {
                    return Err(XError::new(
                        "XPDY0050",
                        format!(
                            "Value does not match required type {} in treat as",
                            t.display()
                        ),
                    ));
                }
                Ok(v)
            }
            Expr::Castable(a, t, opt, ns) => {
                let v = self.eval(a)?;
                let at = match atomize(&v) {
                    Ok(x) => x,
                    Err(_) => return Ok(vec![Item::bool(false)]),
                };
                if at.is_empty() {
                    return Ok(vec![Item::bool(*opt)]);
                }
                if at.len() > 1 {
                    return Ok(vec![Item::bool(false)]);
                }
                let r = do_cast(&at[0], *t, ns.as_deref());
                Ok(vec![Item::bool(r.is_ok())])
            }
            Expr::Cast(a, t, opt, ns) => {
                let v = self.eval(a)?;
                let at = atomize(&v)?;
                if at.is_empty() {
                    if *opt {
                        return Ok(vec![]);
                    }
                    return Err(XError::new(
                        "XPTY0004",
                        format!("Empty sequence cannot be cast to xs:{}", t.local_name()),
                    ));
                }
                if at.len() > 1 {
                    return Err(XError::new(
                        "XPTY0004",
                        "Cast operand is a sequence of more than one item",
                    ));
                }
                if matches!(t, AT::NMTOKENS | AT::IDREFS | AT::ENTITIES) {
                    let s = at[0].to_str();
                    let item_t = match t {
                        AT::NMTOKENS => AT::NMTOKEN,
                        AT::IDREFS => AT::IDREF,
                        _ => AT::ENTITY,
                    };
                    if !at[0].type_of().is_string_like() {
                        return Err(XError::new("XPTY0004", "Cannot cast to list type"));
                    }
                    let mut out = vec![];
                    for tok in s.split_whitespace() {
                        out.push(Item::Atomic(cast_from_string(tok, item_t, None)?));
                    }
                    if out.is_empty() {
                        return Err(XError::new("FORG0001", "List type value must not be empty"));
                    }
                    return Ok(out);
                }
                Ok(vec![Item::Atomic(do_cast(&at[0], *t, ns.as_deref())?)])
            }
            Expr::For(slot, inp, ret) => {
                let v = self.eval(inp)?;
                let mut out = Vec::new();
                for it in v {
                    self.frame[*slot] = Rc::new(vec![it]);
                    let r = self.eval(ret)?;
                    out.extend(r);
                }
                Ok(out)
            }
            Expr::Let(slot, val, ret) => {
                let v = self.eval(val)?;
                self.frame[*slot] = Rc::new(v);
                self.eval(ret)
            }
            Expr::Quantified(some, binds, sat) => {
                let r = self.quantify(*some, binds, 0, sat)?;
                Ok(vec![Item::bool(r)])
            }
            Expr::If(c, t, f) => {
                if self.ebv(c)? {
                    self.eval(t)
                } else {
                    self.eval(f)
                }
            }
            Expr::Call(target, args) => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a)?);
                }
                match target {
                    FnTarget::Builtin(b) => self.call_builtin(b, vals),
                    FnTarget::User(i) => crate::xslt::exec::call_user_function(self, *i, vals),
                }
            }
            Expr::DynCall(f, args) => {
                let fv = self.eval(f)?;
                if fv.len() != 1 {
                    return Err(XError::new(
                        "XPTY0004",
                        "Dynamic function call requires exactly one function item",
                    ));
                }
                let fi = fv.into_iter().next().unwrap();
                if !fi.is_function() {
                    return Err(XError::new(
                        "XPTY0004",
                        "Dynamic function call on a value that is not a function",
                    ));
                }
                let arity = function_arity(&fi);
                if arity != args.len() {
                    return Err(XError::new(
                        "XPTY0004",
                        format!(
                            "Function expects {} arguments, {} supplied",
                            arity,
                            args.len()
                        ),
                    ));
                }
                if args.iter().any(|a| a.is_none()) {
                    let mut bound = Vec::with_capacity(args.len());
                    for a in args {
                        bound.push(match a {
                            Some(x) => Some(self.eval(x)?),
                            None => None,
                        });
                    }
                    return Ok(vec![Item::Function(Rc::new(Function::partial(fi, bound)?))]);
                }
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a.as_ref().unwrap())?);
                }
                self.call_item(&fi, vals)
            }
            Expr::Partial(target, args) => {
                let base = self.make_fn_ref(target, args.len())?;
                let mut bound = Vec::with_capacity(args.len());
                for a in args {
                    bound.push(match a {
                        Some(x) => Some(self.eval(x)?),
                        None => None,
                    });
                }
                Ok(vec![Item::Function(Rc::new(Function::partial(
                    base, bound,
                )?))])
            }
            Expr::FnRef(target, arity) => Ok(vec![self.make_fn_ref(target, *arity)?]),
            Expr::Inline(def) => {
                let caps: Vec<Rc<Seq>> = def
                    .captures
                    .iter()
                    .map(|(outer, _)| self.frame[*outer].clone())
                    .collect();
                Ok(vec![Item::Function(Rc::new(Function::inline(
                    def.clone(),
                    caps,
                )))])
            }
            Expr::MapCtor(entries) => {
                let mut m = XMap::new();
                for (k, v) in entries {
                    let kv = self.eval(k)?;
                    let ka = atomize(&kv)?;
                    if ka.len() != 1 {
                        return Err(XError::new(
                            "XPTY0004",
                            "Map key must be a single atomic value",
                        ));
                    }
                    let key = ka.into_iter().next().unwrap();
                    if m.contains(&key) {
                        return Err(XError::new(
                            "XQDY0137",
                            format!("Duplicate key '{}' in map constructor", key.to_str()),
                        ));
                    }
                    let val = self.eval(v)?;
                    m.insert(key, val);
                }
                Ok(vec![Item::Map(Rc::new(m))])
            }
            Expr::ArraySquare(v) => {
                let mut members = Vec::with_capacity(v.len());
                for x in v {
                    members.push(self.eval(x)?);
                }
                Ok(vec![Item::Array(Rc::new(XArray { members }))])
            }
            Expr::ArrayCurly(x) => {
                let v = self.eval(x)?;
                Ok(vec![Item::Array(Rc::new(XArray {
                    members: v.into_iter().map(|i| vec![i]).collect(),
                }))])
            }
            Expr::Lookup(base, key) => {
                let b = self.eval(base)?;
                let mut out = vec![];
                for it in &b {
                    self.lookup(it, key, &mut out)?;
                }
                Ok(out)
            }
            Expr::UnaryLookup(key) => {
                let it = self.context_item()?.clone();
                let mut out = vec![];
                self.lookup(&it, key, &mut out)?;
                Ok(out)
            }
            Expr::Xslt(i) => crate::xslt::exec::eval_xslt_expr(self, *i),
            Expr::WithBase(b, inner) => {
                let saved = self.static_base.replace(b.clone());
                let r = self.eval(inner);
                self.static_base = saved;
                r
            }
        }
    }

    fn quantify(
        &mut self,
        some: bool,
        binds: &[(usize, Expr)],
        i: usize,
        sat: &Expr,
    ) -> XResult<bool> {
        if i == binds.len() {
            return self.ebv(sat);
        }
        let (slot, e) = &binds[i];
        let v = self.eval(e)?;
        for it in v {
            self.frame[*slot] = Rc::new(vec![it]);
            let r = self.quantify(some, binds, i + 1, sat)?;
            if some && r {
                return Ok(true);
            }
            if !some && !r {
                return Ok(false);
            }
        }
        Ok(!some)
    }

    fn lookup(&mut self, it: &Item, key: &KeySpec, out: &mut Seq) -> XResult<()> {
        match it {
            Item::Map(m) => match key {
                KeySpec::Wildcard => {
                    for (_, v) in &m.entries {
                        out.extend(v.iter().cloned());
                    }
                }
                KeySpec::Name(n) => {
                    if let Some(v) = m.get(&Atomic::String(n.clone(), AT::String)) {
                        out.extend(v.iter().cloned());
                    }
                }
                KeySpec::Int(i) => {
                    if let Some(v) = m.get(&Atomic::int(*i)) {
                        out.extend(v.iter().cloned());
                    }
                }
                KeySpec::Expr(e) => {
                    let saved_focus = self.focus.clone();
                    let kv = self.eval(e)?;
                    self.focus = saved_focus;
                    for k in atomize(&kv)? {
                        if let Some(v) = m.get(&k) {
                            out.extend(v.iter().cloned());
                        }
                    }
                }
            },
            Item::Array(a) => {
                let idxs: Vec<i128> = match key {
                    KeySpec::Wildcard => {
                        for m in &a.members {
                            out.extend(m.iter().cloned());
                        }
                        return Ok(());
                    }
                    KeySpec::Int(i) => vec![*i],
                    KeySpec::Name(_) => {
                        return Err(XError::new(
                            "XPTY0004",
                            "Array lookup requires an integer key",
                        ))
                    }
                    KeySpec::Expr(e) => {
                        let kv = self.eval(e)?;
                        let mut v = vec![];
                        for k in atomize(&kv)? {
                            match k {
                                Atomic::Integer(i, _) => v.push(i),
                                _ => {
                                    return Err(XError::new(
                                        "XPTY0004",
                                        "Array lookup requires an integer key",
                                    ))
                                }
                            }
                        }
                        v
                    }
                };
                for i in idxs {
                    if i < 1 || i as usize > a.members.len() {
                        return Err(XError::new(
                            "FOAY0001",
                            format!("Array index {} out of bounds (1..{})", i, a.members.len()),
                        ));
                    }
                    out.extend(a.members[i as usize - 1].iter().cloned());
                }
            }
            _ => {
                return Err(XError::new(
                    "XPTY0004",
                    "Lookup operator applied to an item that is not a map or array",
                ))
            }
        }
        Ok(())
    }

    pub fn make_fn_ref(&mut self, target: &FnTarget, arity: usize) -> XResult<Item> {
        match target {
            FnTarget::Builtin(b) => {
                let focus = if b.focus { self.focus.clone() } else { None };
                if b.focus && b.needs_focus_for_ref(arity) && focus.is_none() {
                    // context-dependent function ref with absent focus: error raised at call time
                }
                Ok(Item::Function(Rc::new(Function::builtin(b, arity, focus))))
            }
            FnTarget::User(i) => Ok(Item::Function(Rc::new(
                crate::xslt::exec::user_function_item(self, *i)?,
            ))),
        }
    }

    pub fn call_builtin(&mut self, b: &'static BuiltinDef, mut args: Vec<Seq>) -> XResult<Seq> {
        if let Some(t) = b.ctor {
            return super::func::call_ctor(t, &args);
        }
        if !b.raw {
            for (i, a) in args.iter_mut().enumerate() {
                let pt = b.param_type(i);
                if !pt.is_any() {
                    let v = std::mem::take(a);
                    *a = self.coerce(v, pt, || {
                        format!("argument {} of {}()", i + 1, b.name.local)
                    })?;
                }
            }
        }
        (b.imp)(self, &args)
    }

    /// Call a function item with already-evaluated arguments.
    pub fn call_item(&mut self, f: &Item, args: Vec<Seq>) -> XResult<Seq> {
        self.depth += 1;
        if self.depth > 3000 {
            self.depth -= 1;
            return Err(XError::new(
                "XTDE0000",
                "Stack overflow: too many nested function calls",
            ));
        }
        let r = self.call_item_inner(f, args);
        self.depth -= 1;
        r
    }

    fn call_item_inner(&mut self, f: &Item, mut args: Vec<Seq>) -> XResult<Seq> {
        match f {
            Item::Map(m) => {
                if args.len() != 1 {
                    return Err(XError::new("XPTY0004", "A map is a function of arity 1"));
                }
                let k = atomize(&args[0])?;
                if k.len() != 1 {
                    return Err(XError::new(
                        "XPTY0004",
                        "Map lookup key must be a single atomic value",
                    ));
                }
                Ok(m.get(&k[0]).cloned().unwrap_or_default())
            }
            Item::Array(a) => {
                if args.len() != 1 {
                    return Err(XError::new("XPTY0004", "An array is a function of arity 1"));
                }
                let k = atomize(&args[0])?;
                if k.len() != 1 {
                    return Err(XError::new(
                        "XPTY0004",
                        "Array index must be a single integer",
                    ));
                }
                let k = untyped_cast(k.into_iter().next().unwrap(), AT::Integer)?;
                let i = match k {
                    Atomic::Integer(i, _) => i,
                    _ => return Err(XError::new("XPTY0004", "Array index must be an integer")),
                };
                if i < 1 || i as usize > a.members.len() {
                    return Err(XError::new(
                        "FOAY0001",
                        format!("Array index {} out of bounds", i),
                    ));
                }
                Ok(a.members[i as usize - 1].clone())
            }
            Item::Function(func) => match &func.kind {
                FnKind::Builtin(b, focus) => {
                    if b.focus {
                        let saved = std::mem::replace(&mut self.focus, focus.clone());
                        let r = self.call_builtin(b, args);
                        self.focus = saved;
                        r
                    } else {
                        let saved = self.focus.take();
                        let r = self.call_builtin(b, args);
                        self.focus = saved;
                        r
                    }
                }
                FnKind::Inline(def, caps) => {
                    let mut frame = vec![empty_rc(); def.frame_size.max(1)];
                    for ((_, inner), v) in def.captures.iter().zip(caps.iter()) {
                        frame[*inner] = v.clone();
                    }
                    for (i, a) in args.into_iter().enumerate() {
                        let (slot, t) = &def.params[i];
                        let v = if t.is_any() {
                            a
                        } else {
                            self.coerce(a, t, || format!("parameter {} of inline function", i + 1))?
                        };
                        frame[*slot] = Rc::new(v);
                    }
                    let saved_frame = std::mem::replace(&mut self.frame, frame);
                    let saved_focus = self.focus.take();
                    let r = self.eval(&def.body);
                    self.frame = saved_frame;
                    self.focus = saved_focus;
                    let r = r?;
                    if def.ret.is_any() {
                        Ok(r)
                    } else {
                        self.coerce(r, &def.ret, || "result of inline function".to_string())
                    }
                }
                FnKind::Partial(base, bound) => {
                    let mut it = args.into_iter();
                    let mut full = Vec::with_capacity(bound.len());
                    for b in bound {
                        match b {
                            Some(v) => full.push(v.clone()),
                            None => full.push(it.next().unwrap_or_default()),
                        }
                    }
                    self.call_item(base, full)
                }
                FnKind::User(i) => crate::xslt::exec::call_user_function(self, *i, args),
                FnKind::Coerced(base, ft) => {
                    for (i, a) in args.iter_mut().enumerate() {
                        if let Some(pt) = ft.params.get(i) {
                            let v = std::mem::take(a);
                            *a = self.coerce(v, pt, || {
                                format!("argument {} of coerced function", i + 1)
                            })?;
                        }
                    }
                    let r = self.call_item(base, args)?;
                    self.coerce(r, &ft.ret, || "result of coerced function".to_string())
                }
            },
            _ => Err(XError::new("XPTY0004", "Item is not a function")),
        }
    }

    /// Apply the function conversion rules to a value.
    pub fn coerce(&mut self, v: Seq, t: &SeqType, what: impl Fn() -> String) -> XResult<Seq> {
        if t.occ == Occ::Zero {
            if v.is_empty() {
                return Ok(v);
            }
            return Err(XError::new(
                "XPTY0004",
                format!("Required type of {} is empty-sequence()", what()),
            ));
        }
        let out = match &t.item {
            ItemType::Atomic(at) => {
                let at = *at;
                let mut out = Vec::with_capacity(v.len());
                // fast path: already matching atomics
                let mut needs = false;
                for i in &v {
                    match i {
                        Item::Atomic(a) if a.type_of().derives_from(at) => {}
                        _ => {
                            needs = true;
                            break;
                        }
                    }
                }
                if !needs {
                    v
                } else {
                    let atoms = atomize(&v).map_err(|e| if e.is("FOTY0013") { e } else { e })?;
                    for a in atoms {
                        let a = convert_atomic(a, at)?;
                        out.push(Item::Atomic(a));
                    }
                    out
                }
            }
            ItemType::Function(ft) => {
                let mut out = Vec::with_capacity(v.len());
                for i in v {
                    if i.is_function() {
                        let ar = function_arity(&i);
                        if ar != ft.params.len() {
                            return Err(XError::new("XPTY0004", format!("Function of arity {} supplied where arity {} is required for {}", ar, ft.params.len(), what())));
                        }
                        if ItemType::Function(ft.clone()).matches(&i) {
                            out.push(i);
                        } else {
                            let sig = function_sig(&i);
                            out.push(Item::Function(Rc::new(Function::coerced(
                                i,
                                ft.clone(),
                                sig,
                            ))));
                        }
                    } else {
                        out.push(i);
                    }
                }
                out
            }
            ItemType::Choice(alts) if alts.iter().all(|a| matches!(a, ItemType::Atomic(_))) => {
                let atoms = atomize(&v)?;
                let mut out = Vec::with_capacity(atoms.len());
                for a in atoms {
                    if alts.iter().any(|t| t.matches(&Item::Atomic(a.clone()))) {
                        out.push(Item::Atomic(a));
                    } else if let (Atomic::Untyped(_), Some(ItemType::Atomic(first))) =
                        (&a, alts.first())
                    {
                        out.push(Item::Atomic(cast(&a, *first, None)?));
                    } else {
                        out.push(Item::Atomic(a));
                    }
                }
                out
            }
            _ => v,
        };
        if !t.matches(&out) {
            let desc = describe_seq(&out);
            return Err(XError::new(
                "XPTY0004",
                format!(
                    "Required type of {} is {}; supplied value has type {}",
                    what(),
                    t.display(),
                    desc
                ),
            ));
        }
        Ok(out)
    }

    // ---------- paths and predicates ----------

    fn eval_path(&mut self, a: &Expr, b: &Expr) -> XResult<Seq> {
        let left = self.eval(a)?;
        if left.is_empty() {
            return Ok(left);
        }
        // fast path: right side is an axis step
        if let Expr::Step(axis, test, preds) = b {
            let mut out: Vec<NodeRef> = Vec::new();
            let single = left.len() == 1;
            for it in &left {
                let n = match it {
                    Item::Node(n) => n,
                    _ => {
                        return Err(XError::new(
                            "XPTY0019",
                            "The left operand of '/' contains a non-node item",
                        ))
                    }
                };
                let nodes = axis_nodes(n, *axis, test);
                let mut nodes = if preds.is_empty() {
                    nodes
                } else {
                    self.apply_node_preds(nodes, preds)?
                };
                if axis.is_reverse() {
                    nodes.reverse();
                }
                out.extend(nodes);
            }
            let need_sort = !single || axis.is_reverse();
            if need_sort
                && out.len() > 1
                && !(matches!(axis, Axis::Child | Axis::Attribute | Axis::SelfAxis)
                    && is_sorted_unique(&out))
            {
                sort_dedup(&mut out);
            }
            return Ok(out.into_iter().map(Item::Node).collect());
        }
        let n = left.len();
        let saved = self.focus.take();
        let mut nodes: Vec<NodeRef> = Vec::new();
        let mut atoms: Seq = Vec::new();
        let mut res = Ok(());
        for (i, it) in left.into_iter().enumerate() {
            if !it.is_node() {
                res = Err(XError::new(
                    "XPTY0019",
                    "The left operand of '/' contains a non-node item",
                ));
                break;
            }
            self.focus = Some(Focus {
                item: it,
                pos: i + 1,
                size: n,
            });
            match self.eval(b) {
                Ok(r) => {
                    for x in r {
                        match x {
                            Item::Node(nd) => nodes.push(nd),
                            other => atoms.push(other),
                        }
                    }
                }
                Err(e) => {
                    res = Err(e);
                    break;
                }
            }
        }
        self.focus = saved;
        res?;
        if !nodes.is_empty() && !atoms.is_empty() {
            return Err(XError::new(
                "XPTY0018",
                "The result of a path expression contains both nodes and non-nodes",
            ));
        }
        if !atoms.is_empty() {
            return Ok(atoms);
        }
        sort_dedup(&mut nodes);
        Ok(nodes.into_iter().map(Item::Node).collect())
    }

    pub fn apply_node_preds(
        &mut self,
        mut nodes: Vec<NodeRef>,
        preds: &[Expr],
    ) -> XResult<Vec<NodeRef>> {
        for p in preds {
            if nodes.is_empty() {
                break;
            }
            // positional shortcuts
            if let Expr::Literal(Item::Atomic(Atomic::Integer(k, _))) = p {
                let k = *k;
                nodes = if k >= 1 && (k as usize) <= nodes.len() {
                    vec![nodes.swap_remove(k as usize - 1)]
                } else {
                    vec![]
                };
                continue;
            }
            if let Expr::Call(FnTarget::Builtin(b), args) = p {
                if args.is_empty()
                    && &*b.name.local == "last"
                    && b.name.ns_str() == super::parser::FN_NS
                {
                    let l = nodes.pop().unwrap();
                    nodes = vec![l];
                    continue;
                }
            }
            let n = nodes.len();
            let saved = self.focus.take();
            let mut keep = Vec::with_capacity(n);
            let mut err = None;
            for (i, nd) in nodes.into_iter().enumerate() {
                self.focus = Some(Focus {
                    item: Item::Node(nd.clone()),
                    pos: i + 1,
                    size: n,
                });
                match self.pred_true(p, i + 1) {
                    Ok(true) => keep.push(nd),
                    Ok(false) => {}
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            self.focus = saved;
            if let Some(e) = err {
                return Err(e);
            }
            nodes = keep;
        }
        Ok(nodes)
    }

    pub fn apply_preds(&mut self, mut items: Seq, preds: &[Expr]) -> XResult<Seq> {
        for p in preds {
            if items.is_empty() {
                break;
            }
            if let Expr::Literal(Item::Atomic(Atomic::Integer(k, _))) = p {
                let k = *k;
                items = if k >= 1 && (k as usize) <= items.len() {
                    vec![items.swap_remove(k as usize - 1)]
                } else {
                    vec![]
                };
                continue;
            }
            let n = items.len();
            let saved = self.focus.take();
            let mut keep = Vec::with_capacity(n);
            let mut err = None;
            for (i, it) in items.into_iter().enumerate() {
                self.focus = Some(Focus {
                    item: it.clone(),
                    pos: i + 1,
                    size: n,
                });
                match self.pred_true(p, i + 1) {
                    Ok(true) => keep.push(it),
                    Ok(false) => {}
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            self.focus = saved;
            if let Some(e) = err {
                return Err(e);
            }
            items = keep;
        }
        Ok(items)
    }

    fn pred_true(&mut self, p: &Expr, pos: usize) -> XResult<bool> {
        let v = self.eval(p)?;
        if v.len() == 1 {
            if let Item::Atomic(a) = &v[0] {
                if a.is_numeric() {
                    return Ok(match a {
                        Atomic::Integer(i, _) => *i == pos as i128,
                        other => other.to_f64() == pos as f64,
                    });
                }
            }
        }
        ebv_seq(&v)
    }

    pub fn ebv(&mut self, e: &Expr) -> XResult<bool> {
        let v = self.eval(e)?;
        ebv_seq(&v)
    }

    fn atomize_opt(&mut self, e: &Expr) -> XResult<Option<Atomic>> {
        let v = self.eval(e)?;
        if v.is_empty() {
            return Ok(None);
        }
        if v.len() == 1 {
            return match &v[0] {
                Item::Atomic(a) => Ok(Some(a.clone())),
                Item::Node(n) => Ok(Some(node_typed_value(n))),
                Item::Array(a) => {
                    let at = atomize(&v)?;
                    let _ = a;
                    match at.len() {
                        0 => Ok(None),
                        1 => Ok(at.into_iter().next()),
                        _ => Err(XError::new(
                            "XPTY0004",
                            "A sequence of more than one item is not allowed here",
                        )),
                    }
                }
                _ => Err(XError::new("FOTY0013", "Cannot atomize a function item")),
            };
        }
        let at = atomize(&v)?;
        if at.len() > 1 {
            return Err(XError::new(
                "XPTY0004",
                "A sequence of more than one item is not allowed as an operand here",
            ));
        }
        Ok(at.into_iter().next())
    }

    pub fn general_compare(&self, op: CmpOp, l: &[Item], r: &[Item]) -> XResult<bool> {
        if l.is_empty() || r.is_empty() {
            return Ok(false);
        }
        let la = atomize(l)?;
        let ra = atomize(r)?;
        let cx = self.cmp_ctx();
        for a in &la {
            for b in &ra {
                let (x, y) = general_pair(a, b)?;
                if compare_atomic(&x, &y, op, &cx)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

pub fn general_pair(a: &Atomic, b: &Atomic) -> XResult<(Atomic, Atomic)> {
    match (a, b) {
        (Atomic::Untyped(_), Atomic::Untyped(_)) => {
            Ok((untyped_to_string(a.clone()), untyped_to_string(b.clone())))
        }
        (Atomic::Untyped(s), other) => {
            if other.is_numeric() {
                Ok((
                    Atomic::Double(parse_double(s).ok_or_else(|| {
                        XError::new("FORG0001", format!("Cannot convert '{}' to xs:double", s))
                    })?),
                    other.clone(),
                ))
            } else if other.type_of().is_string_like() {
                Ok((Atomic::String(s.clone(), AT::String), other.clone()))
            } else {
                Ok((cast(a, other.type_of().primitive(), None)?, other.clone()))
            }
        }
        (other, Atomic::Untyped(_)) => {
            let (y, x) = general_pair(b, other)?;
            Ok((x, y))
        }
        _ => Ok((a.clone(), b.clone())),
    }
}

pub fn untyped_to_string(a: Atomic) -> Atomic {
    match a {
        Atomic::Untyped(s) => Atomic::String(s, AT::String),
        x => x,
    }
}

pub fn untyped_to_double(a: Atomic) -> XResult<Atomic> {
    match a {
        Atomic::Untyped(s) => Ok(Atomic::Double(parse_double(&s).ok_or_else(|| {
            XError::new("FORG0001", format!("Cannot convert '{}' to xs:double", s))
        })?)),
        x => Ok(x),
    }
}

pub fn untyped_cast(a: Atomic, t: AT) -> XResult<Atomic> {
    match a {
        Atomic::Untyped(_) => cast(&a, t, None),
        x => Ok(x),
    }
}

fn to_integer_operand(a: Atomic) -> XResult<i128> {
    match a {
        Atomic::Integer(i, _) => Ok(i),
        Atomic::Untyped(s) => parse_integer(&s)
            .ok_or_else(|| XError::new("FORG0001", "Range operand is not an integer")),
        _ => Err(XError::new("XPTY0004", "Range operand must be an integer")),
    }
}

/// Convert an atomic value for the function conversion rules.
pub fn convert_atomic(a: Atomic, at: AT) -> XResult<Atomic> {
    let t = a.type_of();
    if t.derives_from(at) {
        return Ok(a);
    }
    if let Atomic::Untyped(_) = a {
        if at == AT::AnyAtomic {
            return Ok(a);
        }
        if at == AT::Numeric {
            return cast(&a, AT::Double, None);
        }
        return cast(&a, at, None);
    }
    // numeric promotion
    match at {
        AT::Double if a.is_numeric() => return Ok(Atomic::Double(a.to_f64())),
        AT::Float if matches!(a, Atomic::Integer(..) | Atomic::Decimal(_)) => {
            return cast(&a, AT::Float, None)
        }
        AT::String if matches!(a, Atomic::AnyURI(_)) => {
            return Ok(Atomic::String(a.to_str(), AT::String))
        }
        _ => {}
    }
    Ok(a)
}

fn do_cast(a: &Atomic, t: AT, ns: Option<&Vec<(String, String)>>) -> XResult<Atomic> {
    if matches!(t, AT::QName | AT::Notation) {
        if !matches!(
            a,
            Atomic::String(..) | Atomic::Untyped(_) | Atomic::QName(_) | Atomic::Notation(_)
        ) {
            return Err(XError::new(
                "XPTY0004",
                format!("Cannot cast xs:{} to xs:QName", a.type_of().local_name()),
            ));
        }
        let res = |p: &str| -> Option<String> {
            ns.and_then(|v| v.iter().find(|(k, _)| k == p).map(|(_, u)| u.clone()))
        };
        return cast(a, t, Some(&res));
    }
    if t == AT::Numeric {
        if a.is_numeric() {
            return Ok(a.clone());
        }
        return cast(a, AT::Double, None);
    }
    if t == AT::Error {
        return Err(XError::new("FORG0001", "No value can be cast to xs:error"));
    }
    cast(a, t, None)
}

pub fn describe_seq(v: &[Item]) -> String {
    if v.is_empty() {
        return "empty-sequence()".into();
    }
    let first = match &v[0] {
        Item::Atomic(a) => format!("xs:{}", a.type_of().local_name()),
        Item::Node(n) => node_kind_name(n.kind()).to_string(),
        Item::Function(_) => "function(*)".into(),
        Item::Map(_) => "map(*)".into(),
        Item::Array(_) => "array(*)".into(),
    };
    if v.len() > 1 {
        format!("{}+ (sequence of {} items)", first, v.len())
    } else {
        first
    }
}

pub fn function_arity(f: &Item) -> usize {
    match f {
        Item::Function(f) => f.arity,
        Item::Map(_) | Item::Array(_) => 1,
        _ => 0,
    }
}

pub fn function_sig(f: &Item) -> Rc<FuncType> {
    match f {
        Item::Function(f) => f.sig.clone(),
        Item::Map(_) => Rc::new(FuncType {
            params: vec![SeqType::atomic(AT::AnyAtomic, Occ::One)],
            ret: SeqType::any(),
        }),
        Item::Array(_) => Rc::new(FuncType {
            params: vec![SeqType::atomic(AT::Integer, Occ::One)],
            ret: SeqType::any(),
        }),
        _ => Rc::new(FuncType {
            params: vec![],
            ret: SeqType::any(),
        }),
    }
}

pub fn ebv_seq(v: &[Item]) -> XResult<bool> {
    if v.is_empty() {
        return Ok(false);
    }
    match &v[0] {
        Item::Node(_) => Ok(true),
        Item::Atomic(a) => {
            if v.len() > 1 {
                return Err(XError::new("FORG0006", "Effective boolean value is not defined for a sequence of two or more items starting with an atomic value"));
            }
            match a {
                Atomic::Boolean(b) => Ok(*b),
                Atomic::String(s, _) | Atomic::Untyped(s) | Atomic::AnyURI(s) => Ok(!s.is_empty()),
                Atomic::Integer(i, _) => Ok(*i != 0),
                Atomic::Decimal(d) => Ok(!d.is_zero()),
                Atomic::Float(f) => Ok(*f != 0.0 && !f.is_nan()),
                Atomic::Double(f) => Ok(*f != 0.0 && !f.is_nan()),
                _ => Err(XError::new(
                    "FORG0006",
                    format!(
                        "Effective boolean value is not defined for xs:{}",
                        a.type_of().local_name()
                    ),
                )),
            }
        }
        _ => Err(XError::new(
            "FORG0006",
            "Effective boolean value is not defined for a function item",
        )),
    }
}

pub fn atomize(v: &[Item]) -> XResult<Vec<Atomic>> {
    let mut out = Vec::with_capacity(v.len());
    for i in v {
        atomize_into(i, &mut out)?;
    }
    Ok(out)
}

pub fn atomize_into(i: &Item, out: &mut Vec<Atomic>) -> XResult<()> {
    match i {
        Item::Atomic(a) => out.push(a.clone()),
        Item::Node(n) => out.push(node_typed_value(n)),
        Item::Array(a) => {
            for m in &a.members {
                for x in m {
                    atomize_into(x, out)?;
                }
            }
        }
        Item::Map(_) => return Err(XError::new("FOTY0013", "Cannot atomize a map")),
        Item::Function(_) => return Err(XError::new("FOTY0013", "Cannot atomize a function item")),
    }
    Ok(())
}

pub fn to_nodes(v: Seq, what: &str) -> XResult<Vec<NodeRef>> {
    let mut out = Vec::with_capacity(v.len());
    for i in v {
        match i {
            Item::Node(n) => out.push(n),
            _ => {
                return Err(XError::new(
                    "XPTY0004",
                    format!("Operand of {} contains a non-node item", what),
                ))
            }
        }
    }
    Ok(out)
}

pub fn sort_dedup(v: &mut Vec<NodeRef>) {
    if v.len() < 2 {
        return;
    }
    if is_sorted_unique(v) {
        return;
    }
    v.sort();
    v.dedup();
}

fn is_sorted_unique(v: &[NodeRef]) -> bool {
    v.windows(2).all(|w| w[0] < w[1])
}

pub fn string_value(i: &Item) -> XResult<Rc<str>> {
    match i {
        Item::Node(n) => Ok(n.string_value_rc()),
        Item::Atomic(a) => Ok(a.to_str()),
        Item::Function(_) | Item::Map(_) => Err(XError::new(
            "FOTY0014",
            "Cannot take the string value of a function item",
        )),
        Item::Array(_) => Err(XError::new(
            "FOTY0014",
            "Cannot take the string value of an array",
        )),
    }
}

// ---------------- axes ----------------

fn test_matches(n: &NodeRef, test: &NodeTest, principal: NodeKind) -> bool {
    match test {
        NodeTest::Kind(k) => k.matches(n),
        NodeTest::Name(nt) => {
            if n.kind() != principal {
                return false;
            }
            match nt {
                NameTest::Any => true,
                _ => {
                    if principal == NodeKind::Namespace {
                        return match nt {
                            NameTest::Name(q) => q.ns.is_none() && n.local_name() == q.local,
                            NameTest::AnyNs(l) => n.local_name() == *l,
                            NameTest::AnyLocal(ns) => ns.is_none(),
                            NameTest::Any => true,
                        };
                    }
                    nt.matches(n.name_ref())
                }
            }
        }
    }
}

/// Fast name check for element tests on the child/descendant axes
#[inline]
fn quick_elem_match(doc: &Document, idx: u32, q: &QName) -> bool {
    let d = &doc.nodes[idx as usize];
    if d.kind != NodeKind::Element {
        return false;
    }
    match &d.name {
        Some(n) => n.local == q.local && n.ns_str() == q.ns_str(),
        None => false,
    }
}

pub fn axis_nodes(n: &NodeRef, axis: Axis, test: &NodeTest) -> Vec<NodeRef> {
    let principal = match axis {
        Axis::Attribute => NodeKind::Attribute,
        Axis::Namespace => NodeKind::Namespace,
        _ => NodeKind::Element,
    };
    let mut out = Vec::new();
    match axis {
        Axis::Child => {
            if n.sub > 0 {
                return out;
            }
            if let NodeTest::Name(NameTest::Name(q)) = test {
                let doc = &n.doc;
                let mut c = n.data().first_child;
                while c != NONE {
                    if quick_elem_match(doc, c, q) {
                        out.push(doc.node(c));
                    }
                    c = doc.nodes[c as usize].next_sibling;
                }
                return out;
            }
            for c in n.children() {
                if test_matches(&c, test, principal) {
                    out.push(c);
                }
            }
        }
        Axis::Descendant | Axis::DescendantOrSelf => {
            if axis == Axis::DescendantOrSelf && test_matches(n, test, principal) {
                out.push(n.clone());
            }
            if n.sub > 0 || n.kind() == NodeKind::Attribute {
                return out;
            }
            if let NodeTest::Name(NameTest::Name(q)) = test {
                let doc = &n.doc;
                let end = n.data().end;
                if end - n.idx > 64 {
                    let list = doc.elements_named(q.ns_str(), &q.local);
                    let start = list.partition_point(|&i| i <= n.idx);
                    for &i in &list[start..] {
                        if i >= end {
                            break;
                        }
                        out.push(doc.node(i));
                    }
                    return out;
                }
                for i in n.idx + 1..end {
                    if quick_elem_match(doc, i, q) {
                        out.push(doc.node(i));
                    }
                }
                return out;
            }
            for c in n.descendants() {
                if test_matches(&c, test, principal) {
                    out.push(c);
                }
            }
        }
        Axis::Attribute => {
            for a in n.attributes() {
                if test_matches(&a, test, principal) {
                    out.push(a);
                }
            }
        }
        Axis::SelfAxis => {
            if test_matches(n, test, principal) {
                out.push(n.clone());
            }
        }
        Axis::Parent => {
            if let Some(p) = n.parent() {
                if test_matches(&p, test, principal) {
                    out.push(p);
                }
            }
        }
        Axis::Ancestor | Axis::AncestorOrSelf => {
            if axis == Axis::AncestorOrSelf && test_matches(n, test, principal) {
                out.push(n.clone());
            }
            let mut cur = n.parent();
            while let Some(p) = cur {
                if test_matches(&p, test, principal) {
                    out.push(p.clone());
                }
                cur = p.parent();
            }
        }
        Axis::FollowingSibling => {
            let mut cur = n.next_sibling();
            while let Some(s) = cur {
                if test_matches(&s, test, principal) {
                    out.push(s.clone());
                }
                cur = s.next_sibling();
            }
        }
        Axis::PrecedingSibling => {
            let mut cur = n.prev_sibling();
            while let Some(s) = cur {
                if test_matches(&s, test, principal) {
                    out.push(s.clone());
                }
                cur = s.prev_sibling();
            }
        }
        Axis::Following => {
            let root = n.root();
            let rend = if root.kind() == NodeKind::Attribute || root.sub > 0 {
                root.idx + 1
            } else {
                root.data().end
            };
            let start = match n.kind() {
                NodeKind::Attribute | NodeKind::Namespace => {
                    // following of attribute: everything after the attribute that isn't an attribute
                    n.idx + 1
                }
                _ => n.data().end,
            };
            let doc = &n.doc;
            for i in start..rend {
                if doc.nodes[i as usize].kind == NodeKind::Attribute {
                    continue;
                }
                let c = doc.node(i);
                if test_matches(&c, test, principal) {
                    out.push(c);
                }
            }
        }
        Axis::Preceding => {
            let root = n.root();
            let anchor = match n.kind() {
                NodeKind::Attribute | NodeKind::Namespace => n.parent().unwrap_or(n.clone()),
                _ => n.clone(),
            };
            // ancestors of anchor (including anchor's parent chain) excluded
            let mut ancestors = std::collections::HashSet::new();
            let mut cur = Some(anchor.clone());
            while let Some(p) = cur {
                ancestors.insert(p.idx);
                cur = p.parent();
            }
            let doc = &n.doc;
            let mut i = anchor.idx;
            while i > root.idx {
                i -= 1;
                if doc.nodes[i as usize].kind == NodeKind::Attribute || ancestors.contains(&i) {
                    continue;
                }
                let c = doc.node(i);
                if test_matches(&c, test, principal) {
                    out.push(c);
                }
            }
            if root.kind() != NodeKind::Document && !ancestors.contains(&root.idx) && false {
                out.push(root);
            }
        }
        Axis::Namespace => {
            for ns in n.namespace_nodes() {
                if test_matches(&ns, test, principal) {
                    out.push(ns);
                }
            }
        }
    }
    out
}
