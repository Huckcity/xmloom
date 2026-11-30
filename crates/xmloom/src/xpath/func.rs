//! Built-in function registry and function items.

use super::ast::{Expr, InlineFn};
use super::eval::{Ctx, Focus};
use super::parser::*;
use crate::error::*;
use crate::xdm::atomic::{Atomic, AT, XS};
use crate::xdm::item::{Item, Seq};
use crate::xdm::types::*;
use crate::xml::tree::QName;
use std::collections::HashMap;
use std::rc::Rc;

pub type NativeFn = fn(&mut Ctx, &[Seq]) -> XResult<Seq>;

pub struct BuiltinDef {
    pub name: QName,
    pub params: Vec<SeqType>,
    pub ret: SeqType,
    pub imp: NativeFn,
    /// depends on the focus (context item/position/size)
    pub focus: bool,
    pub xslt_only: bool,
    /// skip argument coercion
    pub raw: bool,
    /// variadic (fn:concat): params[last] repeats
    pub variadic: bool,
    /// for constructor functions: target type
    pub ctor: Option<AT>,
}

impl BuiltinDef {
    pub fn param_type(&self, i: usize) -> &SeqType {
        if i < self.params.len() {
            &self.params[i]
        } else {
            self.params.last().unwrap()
        }
    }
    pub fn needs_focus_for_ref(&self, _arity: usize) -> bool {
        self.focus
    }
}

pub enum FnKind {
    Builtin(&'static BuiltinDef, Option<Focus>),
    Inline(Rc<InlineFn>, Vec<Rc<Seq>>),
    Partial(Item, Vec<Option<Seq>>),
    User(usize),
    Coerced(Item, Rc<FuncType>),
}

pub struct Function {
    pub kind: FnKind,
    pub name: Option<QName>,
    pub arity: usize,
    pub sig: Rc<FuncType>,
}

impl Function {
    pub fn signature(&self) -> &FuncType {
        &self.sig
    }
    pub fn builtin(b: &'static BuiltinDef, arity: usize, focus: Option<Focus>) -> Function {
        let params: Vec<SeqType> = (0..arity).map(|i| b.param_type(i).clone()).collect();
        Function {
            kind: FnKind::Builtin(b, focus),
            name: if b.ctor.is_some() || true {
                Some(b.name.clone())
            } else {
                None
            },
            arity,
            sig: Rc::new(FuncType {
                params,
                ret: b.ret.clone(),
            }),
        }
    }
    pub fn inline(def: Rc<InlineFn>, caps: Vec<Rc<Seq>>) -> Function {
        let sig = FuncType {
            params: def.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: def.ret.clone(),
        };
        Function {
            arity: def.params.len(),
            name: def.name.clone(),
            kind: FnKind::Inline(def, caps),
            sig: Rc::new(sig),
        }
    }
    pub fn partial(base: Item, bound: Vec<Option<Seq>>) -> XResult<Function> {
        let bsig = super::eval::function_sig(&base);
        let mut params = vec![];
        for (i, b) in bound.iter().enumerate() {
            if b.is_none() {
                params.push(bsig.params.get(i).cloned().unwrap_or_else(SeqType::any));
            }
        }
        let arity = params.len();
        Ok(Function {
            kind: FnKind::Partial(base, bound),
            name: None,
            arity,
            sig: Rc::new(FuncType {
                params,
                ret: bsig.ret.clone(),
            }),
        })
    }
    pub fn coerced(base: Item, ft: Rc<FuncType>, orig: Rc<FuncType>) -> Function {
        let name = match &base {
            Item::Function(f) => f.name.clone(),
            _ => None,
        };
        let _ = orig;
        Function {
            arity: ft.params.len(),
            name,
            kind: FnKind::Coerced(base, ft.clone()),
            sig: ft,
        }
    }
}

pub struct Registry {
    pub map: HashMap<(QName, usize), &'static BuiltinDef>,
    pub variadic: HashMap<QName, &'static BuiltinDef>,
    pub ctors: HashMap<AT, &'static BuiltinDef>,
}

thread_local! {
    static REG: &'static Registry = Box::leak(Box::new(build_registry()));
}

pub fn registry() -> &'static Registry {
    REG.with(|r| *r)
}

pub fn lookup_builtin(q: &QName, arity: usize) -> Option<&'static BuiltinDef> {
    let r = registry();
    if let Some(b) = r.map.get(&(q.clone(), arity)) {
        return Some(b);
    }
    if let Some(b) = r.variadic.get(q) {
        if arity >= b.params.len() {
            return Some(b);
        }
    }
    None
}

pub fn constructor_def(t: AT) -> &'static BuiltinDef {
    registry().ctors[&t]
}

fn ctor_imp(_ctx: &mut Ctx, _args: &[Seq]) -> XResult<Seq> {
    unreachable!()
}

pub struct Reg<'a> {
    defs: Vec<BuiltinDef>,
    sc: &'a StaticContext,
}

impl<'a> Reg<'a> {
    /// Register a function by signature string, e.g. "fn:abs($a as xs:numeric?) as xs:numeric?"
    pub fn f(&mut self, sig: &str, imp: NativeFn) -> &mut BuiltinDef {
        let (name, params, ret) = parse_sig(sig, self.sc);
        self.defs.push(BuiltinDef {
            name,
            params,
            ret,
            imp,
            focus: false,
            xslt_only: false,
            raw: false,
            variadic: false,
            ctor: None,
        });
        self.defs.last_mut().unwrap()
    }
}

fn parse_sig(sig: &str, sc: &StaticContext) -> (QName, Vec<SeqType>, SeqType) {
    let open = sig.find('(').unwrap();
    let name_s = sig[..open].trim();
    let name =
        resolve_qname(name_s, sc, false).unwrap_or_else(|e| panic!("bad sig {}: {:?}", sig, e));
    // find matching close paren
    let mut depth = 0;
    let mut close = open;
    for (i, c) in sig[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = open + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let params_s = &sig[open + 1..close];
    let mut params = vec![];
    if !params_s.trim().is_empty() {
        // split on commas at depth 0
        let mut d = 0;
        let mut start = 0;
        let bytes: Vec<char> = params_s.chars().collect();
        let mut parts = vec![];
        let mut cur = String::new();
        for (i, c) in bytes.iter().enumerate() {
            match c {
                '(' => d += 1,
                ')' => d -= 1,
                ',' if d == 0 => {
                    parts.push(cur.clone());
                    cur.clear();
                    start = i + 1;
                    continue;
                }
                _ => {}
            }
            cur.push(*c);
        }
        let _ = start;
        parts.push(cur);
        for p in parts {
            let p = p.trim();
            let t = match p.find(" as ") {
                Some(i) => parse_sequence_type(p[i + 4..].trim(), sc)
                    .unwrap_or_else(|e| panic!("bad param type in {}: {:?}", sig, e)),
                None => SeqType::any(),
            };
            params.push(t);
        }
    }
    let rest = sig[close + 1..].trim();
    let ret = match rest.strip_prefix("as ") {
        Some(t) => parse_sequence_type(t.trim(), sc)
            .unwrap_or_else(|e| panic!("bad return type in {}: {:?}", sig, e)),
        None => SeqType::any(),
    };
    (name, params, ret)
}

fn build_registry() -> Registry {
    let sc = StaticContext::default();
    let mut r = Reg {
        defs: Vec::new(),
        sc: &sc,
    };
    super::lib::register(&mut r);
    super::lib_str::register(&mut r);
    super::lib_dt::register(&mut r);
    super::lib_hof::register(&mut r);
    super::lib_misc::register(&mut r);
    super::lib_misc::register_internal(&mut r);
    crate::xslt::functions::register(&mut r);
    // constructor functions
    let mut ctors = vec![];
    for name in [
        "untypedAtomic",
        "string",
        "normalizedString",
        "token",
        "language",
        "NMTOKEN",
        "Name",
        "NCName",
        "ID",
        "IDREF",
        "ENTITY",
        "anyURI",
        "boolean",
        "decimal",
        "integer",
        "nonPositiveInteger",
        "negativeInteger",
        "long",
        "int",
        "short",
        "byte",
        "nonNegativeInteger",
        "unsignedLong",
        "unsignedInt",
        "unsignedShort",
        "unsignedByte",
        "positiveInteger",
        "float",
        "double",
        "duration",
        "yearMonthDuration",
        "dayTimeDuration",
        "dateTime",
        "dateTimeStamp",
        "date",
        "time",
        "gYearMonth",
        "gYear",
        "gMonthDay",
        "gDay",
        "gMonth",
        "QName",
        "hexBinary",
        "base64Binary",
        "numeric",
        "NMTOKENS",
        "IDREFS",
        "ENTITIES",
        "error",
    ] {
        let t = AT::from_local(name).unwrap();
        let ret_item = if matches!(t, AT::NMTOKENS | AT::IDREFS | AT::ENTITIES) {
            ItemType::Atomic(AT::AnyAtomic)
        } else {
            ItemType::Atomic(t)
        };
        ctors.push(BuiltinDef {
            name: QName::new(Some("xs"), Some(XS), name),
            params: vec![SeqType::atomic(AT::AnyAtomic, Occ::Opt)],
            ret: SeqType::new(
                ret_item,
                if matches!(t, AT::NMTOKENS | AT::IDREFS | AT::ENTITIES) {
                    Occ::Star
                } else {
                    Occ::Opt
                },
            ),
            imp: ctor_imp,
            focus: false,
            xslt_only: false,
            raw: true,
            variadic: false,
            ctor: Some(t),
        });
    }
    let defs: &'static mut Vec<BuiltinDef> = Box::leak(Box::new(r.defs));
    let ctors: &'static mut Vec<BuiltinDef> = Box::leak(Box::new(ctors));
    let mut map = HashMap::new();
    let mut variadic = HashMap::new();
    for d in defs.iter() {
        if d.variadic {
            variadic.insert(d.name.clone(), &*d);
        } else {
            map.insert((d.name.clone(), d.params.len()), &*d);
        }
    }
    let mut cm = HashMap::new();
    for d in ctors.iter() {
        cm.insert(d.ctor.unwrap(), &*d);
        if d.ctor.unwrap() != AT::Error {
            map.entry((d.name.clone(), 1)).or_insert(&*d);
        }
    }
    // constructor function implementation is a cast; patch imp via a generic function
    Registry {
        map,
        variadic,
        ctors: cm,
    }
}

/// constructor function call through a function item
pub fn call_ctor(t: AT, args: &[Seq]) -> XResult<Seq> {
    let a = super::eval::atomize(&args[0])?;
    if a.is_empty() {
        return Ok(vec![]);
    }
    if a.len() > 1 {
        return Err(XError::new(
            "XPTY0004",
            "Constructor function argument must be a single value",
        ));
    }
    if t == AT::Error {
        return Err(XError::new("FORG0001", "Cannot cast to xs:error"));
    }
    if matches!(t, AT::NMTOKENS | AT::IDREFS | AT::ENTITIES) {
        let it = match t {
            AT::NMTOKENS => AT::NMTOKEN,
            AT::IDREFS => AT::IDREF,
            _ => AT::ENTITY,
        };
        let s = a[0].to_str();
        let mut out = vec![];
        for tok in s.split_whitespace() {
            out.push(Item::Atomic(crate::xdm::atomic::cast_from_string(
                tok, it, None,
            )?));
        }
        return Ok(out);
    }
    if t == AT::Numeric {
        if a[0].is_numeric() {
            return Ok(vec![Item::Atomic(a[0].clone())]);
        }
        return Ok(vec![Item::Atomic(crate::xdm::atomic::cast(
            &a[0],
            AT::Double,
            None,
        )?)]);
    }
    if t == AT::QName && !matches!(a[0], Atomic::QName(_)) {
        return Err(XError::new(
            "XPTY0117",
            "Dynamic cast to xs:QName via constructor function item",
        ));
    }
    Ok(vec![Item::Atomic(crate::xdm::atomic::cast(
        &a[0], t, None,
    )?)])
}

/// Static rewrites at parse time (e.g. fn:position() etc.)
pub fn static_rewrite(
    b: &'static BuiltinDef,
    args: &[Expr],
    sc: &StaticContext,
) -> XResult<Option<Expr>> {
    let _ = (b, args, sc);
    Ok(None)
}

// ---------- helpers for implementations ----------

pub fn arg_str(args: &[Seq], i: usize) -> Rc<str> {
    match args.get(i).and_then(|v| v.first()) {
        Some(Item::Atomic(a)) => a.to_str(),
        Some(Item::Node(n)) => n.string_value_rc(),
        _ => Rc::from(""),
    }
}

pub fn arg_opt_str(args: &[Seq], i: usize) -> Option<Rc<str>> {
    match args.get(i).and_then(|v| v.first()) {
        Some(Item::Atomic(a)) => Some(a.to_str()),
        Some(Item::Node(n)) => Some(n.string_value_rc()),
        _ => None,
    }
}

pub fn arg_atomic(args: &[Seq], i: usize) -> Option<&Atomic> {
    match args.get(i).and_then(|v| v.first()) {
        Some(Item::Atomic(a)) => Some(a),
        _ => None,
    }
}

pub fn arg_int(args: &[Seq], i: usize) -> Option<i128> {
    match arg_atomic(args, i) {
        Some(Atomic::Integer(v, _)) => Some(*v),
        Some(a) if a.is_numeric() => Some(a.to_f64() as i128),
        _ => None,
    }
}

pub fn arg_f64(args: &[Seq], i: usize) -> Option<f64> {
    arg_atomic(args, i).map(|a| a.to_f64())
}

pub fn arg_bool(args: &[Seq], i: usize) -> bool {
    matches!(arg_atomic(args, i), Some(Atomic::Boolean(true)))
}

pub fn one(i: Item) -> XResult<Seq> {
    Ok(vec![i])
}

pub fn s(st: String) -> XResult<Seq> {
    Ok(vec![Item::string(st)])
}

pub fn b(v: bool) -> XResult<Seq> {
    Ok(vec![Item::bool(v)])
}

pub fn none() -> XResult<Seq> {
    Ok(vec![])
}
