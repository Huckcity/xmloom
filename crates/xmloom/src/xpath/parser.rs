//! Hand-written scannerless recursive-descent parser for XPath 3.1.

use super::ast::*;
use super::func::{lookup_builtin, BuiltinDef};
use crate::error::*;
use crate::xdm::atomic::{Atomic, AT, XS};
use crate::xdm::compare::{ArithOp, CmpOp};
use crate::xdm::decimal::Decimal;
use crate::xdm::item::Item;
use crate::xdm::types::*;
use crate::xml::parser::{is_ncname_char, is_ncname_start};
use crate::xml::tree::QName;
use std::collections::HashMap;
use std::rc::Rc;

pub const FN_NS: &str = "http://www.w3.org/2005/xpath-functions";
pub const MATH_NS: &str = "http://www.w3.org/2005/xpath-functions/math";
pub const MAP_NS: &str = "http://www.w3.org/2005/xpath-functions/map";
pub const ARRAY_NS: &str = "http://www.w3.org/2005/xpath-functions/array";
pub const XSL_NS: &str = "http://www.w3.org/1999/XSL/Transform";
pub const SAXON_NS: &str = "http://saxon.sf.net/";

#[derive(Default, Clone)]
pub struct FrameScope {
    pub vars: Vec<(QName, usize)>,
    pub captured: Vec<(QName, usize)>,
    pub captures: Vec<(usize, usize)>,
    pub size: usize,
}

#[derive(Clone)]
pub struct VarScope {
    pub frames: Vec<FrameScope>,
}

impl Default for VarScope {
    fn default() -> Self {
        Self::new()
    }
}

impl VarScope {
    pub fn new() -> VarScope {
        VarScope {
            frames: vec![FrameScope::default()],
        }
    }
    pub fn declare(&mut self, name: QName) -> usize {
        let f = self.frames.last_mut().unwrap();
        let slot = f.size;
        f.size += 1;
        f.vars.push((name, slot));
        slot
    }
    pub fn mark(&self) -> usize {
        self.frames.last().unwrap().vars.len()
    }
    pub fn release(&mut self, m: usize) {
        self.frames.last_mut().unwrap().vars.truncate(m);
    }
    fn resolve_in(&mut self, fi: usize, name: &QName) -> Option<usize> {
        {
            let f = &self.frames[fi];
            if let Some((_, s)) = f.vars.iter().rev().find(|(n, _)| n == name) {
                return Some(*s);
            }
            if let Some((_, s)) = f.captured.iter().find(|(n, _)| n == name) {
                return Some(*s);
            }
        }
        if fi == 0 {
            return None;
        }
        let outer = self.resolve_in(fi - 1, name)?;
        let f = &mut self.frames[fi];
        let slot = f.size;
        f.size += 1;
        f.captured.push((name.clone(), slot));
        f.captures.push((outer, slot));
        Some(slot)
    }
    pub fn resolve(&mut self, name: &QName) -> Option<usize> {
        let fi = self.frames.len() - 1;
        self.resolve_in(fi, name)
    }
    pub fn push_frame(&mut self) {
        self.frames.push(FrameScope::default());
    }
    pub fn pop_frame(&mut self) -> FrameScope {
        self.frames.pop().unwrap()
    }
    pub fn frame_size(&self) -> usize {
        self.frames.last().unwrap().size
    }
}

/// Information about user-defined (stylesheet) functions visible to the parser.
#[derive(Clone)]
pub struct UserFnInfo {
    pub index: usize,
    pub arity: usize,
}

#[derive(Clone)]
pub struct StaticContext {
    pub namespaces: HashMap<String, String>,
    pub default_elem_ns: Option<String>,
    pub default_fn_ns: String,
    pub base_uri: Option<String>,
    pub globals: Rc<HashMap<QName, usize>>,
    pub user_fns: Rc<HashMap<(QName, usize), usize>>,
    pub xslt: bool,
    pub default_collation: Option<String>,
    pub xpath1_compat: bool,
    /// allow undeclared variables to be auto-declared as globals (used by test drivers)
    pub schema_aware: bool,
}

impl Default for StaticContext {
    fn default() -> Self {
        let mut ns = HashMap::new();
        ns.insert("xs".to_string(), XS.to_string());
        ns.insert("fn".to_string(), FN_NS.to_string());
        ns.insert("math".to_string(), MATH_NS.to_string());
        ns.insert("map".to_string(), MAP_NS.to_string());
        ns.insert("array".to_string(), ARRAY_NS.to_string());
        ns.insert("xml".to_string(), crate::xml::tree::XML_NS.to_string());
        ns.insert("err".to_string(), ERR_NS.to_string());
        ns.insert(
            "local".to_string(),
            "http://www.w3.org/2005/xquery-local-functions".to_string(),
        );
        ns.insert(
            "xsi".to_string(),
            "http://www.w3.org/2001/XMLSchema-instance".to_string(),
        );
        StaticContext {
            namespaces: ns,
            default_elem_ns: None,
            default_fn_ns: FN_NS.to_string(),
            base_uri: None,
            globals: Rc::new(HashMap::new()),
            user_fns: Rc::new(HashMap::new()),
            xslt: false,
            default_collation: None,
            xpath1_compat: false,
            schema_aware: false,
        }
    }
}

pub struct Parser<'a> {
    s: &'a str,
    pos: usize,
    pub sc: &'a StaticContext,
    pub scope: &'a mut VarScope,
}

fn perr<T>(msg: impl Into<String>) -> XResult<T> {
    Err(XError::new("XPST0003", msg))
}

const RESERVED_FN: &[&str] = &[
    "attribute",
    "comment",
    "document-node",
    "element",
    "empty-sequence",
    "function",
    "if",
    "item",
    "namespace-node",
    "node",
    "processing-instruction",
    "schema-attribute",
    "schema-element",
    "switch",
    "text",
    "typeswitch",
    "array",
    "map",
];

/// Parse a complete XPath expression.
pub fn parse_xpath(s: &str, sc: &StaticContext, scope: &mut VarScope) -> XResult<Expr> {
    let e = parse_xpath_raw(s, sc, scope)?;
    Ok(if sc.xpath1_compat {
        compat_rewrite(e)
    } else {
        e
    })
}

/// first item of a sequence (XPath 1.0 semantics)
pub fn compat_first(e: Expr) -> Expr {
    compat_call("compat-first", vec![e])
}

fn compat_call(name: &str, args: Vec<Expr>) -> Expr {
    let q = QName::new(None, Some("http://xmloom.dev/internal"), name);
    let b = lookup_builtin(&q, args.len()).expect("internal compat function");
    Expr::Call(FnTarget::Builtin(b), args)
}

/// XPath 1.0 backwards-compatibility rewrite (XSLT version < 2.0).
pub fn compat_rewrite(e: Expr) -> Expr {
    use crate::xdm::compare::CmpOp;
    let r = |x: Box<Expr>| Box::new(compat_rewrite(*x));
    let num = |x: Box<Expr>| Box::new(compat_call("compat-number", vec![compat_rewrite(*x)]));
    match e {
        Expr::Arith(op, a, b) => Expr::Arith(op, num(a), num(b)),
        Expr::Neg(a) => Expr::Neg(num(a)),
        Expr::Plus(a) => Expr::Plus(num(a)),
        Expr::GeneralComp(op, a, b) => {
            let o = match op {
                CmpOp::Eq => "=",
                CmpOp::Ne => "!=",
                CmpOp::Lt => "<",
                CmpOp::Le => "<=",
                CmpOp::Gt => ">",
                CmpOp::Ge => ">=",
            };
            compat_call(
                "compat-compare",
                vec![
                    Expr::Literal(Item::str(o)),
                    compat_rewrite(*a),
                    compat_rewrite(*b),
                ],
            )
        }
        Expr::Call(FnTarget::Builtin(bd), args) => {
            let args = args
                .into_iter()
                .enumerate()
                .map(|(i, a)| {
                    let a = compat_rewrite(a);
                    if bd.raw || bd.name.ns_str() == "http://xmloom.dev/internal" {
                        return a;
                    }
                    let pt = bd.param_type(i);
                    match (&pt.item, pt.occ) {
                        (ItemType::Kind(_), Occ::One | Occ::Opt) => {
                            compat_call("compat-first", vec![a])
                        }
                        (ItemType::Atomic(t), Occ::One | Occ::Opt) => {
                            if *t == AT::String {
                                compat_call("compat-string", vec![a])
                            } else if matches!(t, AT::Double | AT::Numeric) {
                                compat_call("compat-number", vec![a])
                            } else {
                                compat_call("compat-first", vec![a])
                            }
                        }
                        _ => a,
                    }
                })
                .collect();
            Expr::Call(FnTarget::Builtin(bd), args)
        }
        Expr::Call(t, args) => Expr::Call(t, args.into_iter().map(compat_rewrite).collect()),
        Expr::Seq(v) => Expr::Seq(v.into_iter().map(compat_rewrite).collect()),
        Expr::Concat(v) => Expr::Concat(v.into_iter().map(compat_rewrite).collect()),
        Expr::Path(a, b) => Expr::Path(r(a), r(b)),
        Expr::Step(ax, t, p) => Expr::Step(ax, t, p.into_iter().map(compat_rewrite).collect()),
        Expr::Filter(b, p) => Expr::Filter(r(b), p.into_iter().map(compat_rewrite).collect()),
        Expr::SimpleMap(a, b) => Expr::SimpleMap(r(a), r(b)),
        Expr::Or(a, b) => Expr::Or(r(a), r(b)),
        Expr::And(a, b) => Expr::And(r(a), r(b)),
        Expr::ValueComp(o, a, b) => Expr::ValueComp(o, r(a), r(b)),
        Expr::NodeComp(o, a, b) => Expr::NodeComp(o, r(a), r(b)),
        Expr::Range(a, b) => Expr::Range(r(a), r(b)),
        Expr::Union(a, b) => Expr::Union(r(a), r(b)),
        Expr::Intersect(a, b) => Expr::Intersect(r(a), r(b)),
        Expr::Except(a, b) => Expr::Except(r(a), r(b)),
        Expr::If(c, t, f) => Expr::If(r(c), r(t), r(f)),
        Expr::For(s, a, b) => Expr::For(s, r(a), r(b)),
        Expr::Let(s, a, b) => Expr::Let(s, r(a), r(b)),
        Expr::Quantified(q, binds, b) => Expr::Quantified(
            q,
            binds
                .into_iter()
                .map(|(s, x)| (s, compat_rewrite(x)))
                .collect(),
            r(b),
        ),
        Expr::InstanceOf(a, t) => Expr::InstanceOf(r(a), t),
        Expr::Treat(a, t) => Expr::Treat(r(a), t),
        Expr::Castable(a, t, o, n) => Expr::Castable(r(a), t, o, n),
        Expr::Cast(a, t, o, n) => Expr::Cast(r(a), t, o, n),
        Expr::WithBase(b, x) => Expr::WithBase(b, r(x)),
        other => other,
    }
}

fn parse_xpath_raw(s: &str, sc: &StaticContext, scope: &mut VarScope) -> XResult<Expr> {
    let mut p = Parser {
        s,
        pos: 0,
        sc,
        scope,
    };
    let e = p.expr()?;
    p.ws()?;
    if p.pos < p.s.len() {
        return perr(format!(
            "Unexpected text at position {}: '{}'",
            p.pos,
            p.snippet()
        ));
    }
    Ok(e)
}

/// Parse an expression that ends at an unmatched '}' (for AVTs); returns expression and end position.
pub fn parse_xpath_until_brace(
    s: &str,
    start: usize,
    sc: &StaticContext,
    scope: &mut VarScope,
) -> XResult<(Expr, usize)> {
    let mut p = Parser {
        s,
        pos: start,
        sc,
        scope,
    };
    p.ws()?;
    if p.peek() == Some('}') {
        return Ok((Expr::Empty, p.pos));
    }
    let e = p.expr()?;
    p.ws()?;
    if p.peek() != Some('}') {
        return perr(format!("Expected '}}' at position {}", p.pos));
    }
    let e = if sc.xpath1_compat {
        compat_call("compat-string", vec![compat_rewrite(e)])
    } else {
        e
    };
    Ok((e, p.pos))
}

pub fn parse_sequence_type(s: &str, sc: &StaticContext) -> XResult<SeqType> {
    let mut scope = VarScope::new();
    let mut p = Parser {
        s,
        pos: 0,
        sc,
        scope: &mut scope,
    };
    let t = p.sequence_type()?;
    p.ws()?;
    if p.pos < p.s.len() {
        return perr(format!(
            "Unexpected text in sequence type: '{}'",
            p.snippet()
        ));
    }
    Ok(t)
}

pub fn parse_item_type(s: &str, sc: &StaticContext) -> XResult<ItemType> {
    let mut scope = VarScope::new();
    let mut p = Parser {
        s,
        pos: 0,
        sc,
        scope: &mut scope,
    };
    let t = p.item_type()?;
    p.ws()?;
    if p.pos < p.s.len() {
        return perr("Unexpected text in item type");
    }
    Ok(t)
}

/// Resolve a lexical QName using the static context
pub fn resolve_qname(lex: &str, sc: &StaticContext, use_default_elem: bool) -> XResult<QName> {
    let lex = lex.trim();
    if let Some(rest) = lex.strip_prefix("Q{") {
        let e = rest
            .find('}')
            .ok_or_else(|| XError::new("XPST0003", "bad EQName"))?;
        return Ok(QName::new(None, Some(&rest[..e]), &rest[e + 1..]));
    }
    match lex.find(':') {
        Some(i) => {
            let p = &lex[..i];
            let l = &lex[i + 1..];
            let u = sc.namespaces.get(p).ok_or_else(|| {
                XError::new("XPST0081", format!("Undeclared namespace prefix '{}'", p))
            })?;
            Ok(QName::new(Some(p), Some(u), l))
        }
        None => {
            if use_default_elem {
                Ok(QName::new(None, sc.default_elem_ns.as_deref(), lex))
            } else {
                Ok(QName::local(lex))
            }
        }
    }
}

impl<'a> Parser<'a> {
    fn snippet(&self) -> &str {
        let end = (self.pos + 30).min(self.s.len());
        let mut e = end;
        while !self.s.is_char_boundary(e) {
            e -= 1;
        }
        &self.s[self.pos..e]
    }
    fn peek(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }
    fn peek_at(&self, n: usize) -> Option<char> {
        self.s[self.pos..].chars().nth(n)
    }
    fn rest(&self) -> &str {
        &self.s[self.pos..]
    }
    fn ws(&mut self) -> XResult<()> {
        loop {
            let r = self.rest();
            if let Some(c) = r.chars().next() {
                if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                    self.pos += 1;
                    continue;
                }
            }
            if r.starts_with("(:") {
                let mut depth = 0;
                let b = self.s.as_bytes();
                let mut i = self.pos;
                loop {
                    if i + 1 >= b.len() {
                        return perr("Unterminated comment");
                    }
                    if b[i] == b'(' && b[i + 1] == b':' {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b':' && b[i + 1] == b')' {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                self.pos = i;
                continue;
            }
            return Ok(());
        }
    }
    /// try a symbol (punctuation)
    fn sym(&mut self, t: &str) -> XResult<bool> {
        self.ws()?;
        if self.rest().starts_with(t) {
            self.pos += t.len();
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect(&mut self, t: &str) -> XResult<()> {
        if self.sym(t)? {
            Ok(())
        } else {
            perr(format!(
                "Expected '{}' at position {} near '{}'",
                t,
                self.pos,
                self.snippet()
            ))
        }
    }
    /// check keyword (whole NCName) without consuming
    fn at_kw(&mut self, kw: &str) -> XResult<bool> {
        self.ws()?;
        let r = self.rest();
        if r.starts_with(kw) {
            let after = r[kw.len()..].chars().next();
            if let Some(c) = after {
                if is_ncname_char(c)
                    || c == ':'
                        && !r[kw.len()..].starts_with("::")
                        && r[kw.len() + 1..]
                            .chars()
                            .next()
                            .map(is_ncname_start)
                            .unwrap_or(false)
                {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        Ok(false)
    }
    fn kw(&mut self, kw: &str) -> XResult<bool> {
        if self.at_kw(kw)? {
            self.pos += kw.len();
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect_kw(&mut self, kw: &str) -> XResult<()> {
        if self.kw(kw)? {
            Ok(())
        } else {
            perr(format!("Expected '{}' at position {}", kw, self.pos))
        }
    }
    fn ncname(&mut self) -> Option<String> {
        let r = self.rest();
        let mut it = r.char_indices();
        match it.next() {
            Some((_, c)) if is_ncname_start(c) => {}
            _ => return None,
        }
        let mut end = r.len();
        for (i, c) in it {
            if !is_ncname_char(c) {
                end = i;
                break;
            }
        }
        let n = r[..end].to_string();
        self.pos += end;
        Some(n)
    }
    /// Lexical (EQ)Name: returns (prefix, local) or EQName uri. Wildcards handled elsewhere.
    fn lex_qname(&mut self) -> XResult<Option<LexName>> {
        self.ws()?;
        let r = self.rest();
        if r.starts_with("Q{") {
            let e = r
                .find('}')
                .ok_or_else(|| XError::new("XPST0003", "Unterminated EQName"))?;
            let uri = r[2..e].to_string();
            if uri.contains('{') {
                return perr("Invalid character in EQName");
            }
            self.pos += e + 1;
            if self.peek() == Some('*') {
                self.pos += 1;
                return Ok(Some(LexName::UriWild(collapse_ws(&uri))));
            }
            let l = self
                .ncname()
                .ok_or_else(|| XError::new("XPST0003", "Expected local name in EQName"))?;
            return Ok(Some(LexName::Uri(collapse_ws(&uri), l)));
        }
        let save = self.pos;
        let first = match self.ncname() {
            Some(n) => n,
            None => return Ok(None),
        };
        if self.rest().starts_with(':') && !self.rest().starts_with("::") {
            let next = self.peek_at(1);
            if let Some(c) = next {
                if is_ncname_start(c) {
                    self.pos += 1;
                    let l = self.ncname().unwrap();
                    return Ok(Some(LexName::Pfx(first, l)));
                }
                if c == '*' {
                    self.pos += 2;
                    return Ok(Some(LexName::PfxWild(first)));
                }
            }
        }
        let _ = save;
        Ok(Some(LexName::Local(first)))
    }
    fn resolve_lex(&self, n: &LexName, default_ns: Option<&str>) -> XResult<QName> {
        match n {
            LexName::Local(l) => Ok(QName::new(None, default_ns, l)),
            LexName::Pfx(p, l) => {
                let u = self.sc.namespaces.get(p).ok_or_else(|| {
                    XError::new("XPST0081", format!("Undeclared namespace prefix '{}'", p))
                })?;
                Ok(QName::new(Some(p), Some(u), l))
            }
            LexName::Uri(u, l) => Ok(QName::new(None, Some(u), l)),
            _ => perr("Wildcard not allowed here"),
        }
    }

    // ---------------- expressions ----------------

    pub fn expr(&mut self) -> XResult<Expr> {
        let first = self.expr_single()?;
        if !self.at_sym(",")? {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.sym(",")? {
            v.push(self.expr_single()?);
        }
        Ok(Expr::Seq(v))
    }
    fn at_sym(&mut self, t: &str) -> XResult<bool> {
        self.ws()?;
        Ok(self.rest().starts_with(t))
    }
    fn lookahead_var(&mut self, kw: &str) -> XResult<bool> {
        // keyword followed by $
        self.ws()?;
        if !self.at_kw(kw)? {
            return Ok(false);
        }
        let save = self.pos;
        self.pos += kw.len();
        self.ws()?;
        let r = self.peek() == Some('$');
        self.pos = save;
        Ok(r)
    }
    fn lookahead_paren(&mut self, kw: &str) -> XResult<bool> {
        self.ws()?;
        if !self.at_kw(kw)? {
            return Ok(false);
        }
        let save = self.pos;
        self.pos += kw.len();
        self.ws()?;
        let r = self.peek() == Some('(');
        self.pos = save;
        Ok(r)
    }
    fn var_name(&mut self) -> XResult<QName> {
        self.expect("$")?;
        let n = self
            .lex_qname()?
            .ok_or_else(|| XError::new("XPST0003", "Expected variable name"))?;
        self.resolve_lex(&n, None)
    }
    fn expr_single(&mut self) -> XResult<Expr> {
        self.ws()?;
        if self.lookahead_var("for")? {
            return self.for_expr();
        }
        if self.lookahead_var("let")? {
            return self.let_expr();
        }
        if self.lookahead_var("some")? {
            return self.quantified(true);
        }
        if self.lookahead_var("every")? {
            return self.quantified(false);
        }
        if self.lookahead_paren("if")? {
            self.kw("if")?;
            self.expect("(")?;
            let c = self.expr()?;
            self.expect(")")?;
            self.expect_kw("then")?;
            let t = self.expr_single()?;
            self.expect_kw("else")?;
            let e = self.expr_single()?;
            return Ok(Expr::If(Box::new(c), Box::new(t), Box::new(e)));
        }
        self.or_expr()
    }
    fn for_expr(&mut self) -> XResult<Expr> {
        self.kw("for")?;
        let mark = self.scope.mark();
        let mut binds = vec![];
        loop {
            let name = self.var_name()?;
            self.expect_kw("in")?;
            let e = self.expr_single()?;
            let slot = self.scope.declare(name);
            binds.push((slot, e));
            if !self.sym(",")? {
                break;
            }
        }
        self.expect_kw("return")?;
        let mut body = self.expr_single()?;
        self.scope.release(mark);
        for (slot, e) in binds.into_iter().rev() {
            body = Expr::For(slot, Box::new(e), Box::new(body));
        }
        Ok(body)
    }
    fn let_expr(&mut self) -> XResult<Expr> {
        self.kw("let")?;
        let mark = self.scope.mark();
        let mut binds = vec![];
        loop {
            let name = self.var_name()?;
            self.expect(":=")?;
            let e = self.expr_single()?;
            let slot = self.scope.declare(name);
            binds.push((slot, e));
            if !self.sym(",")? {
                break;
            }
        }
        self.expect_kw("return")?;
        let mut body = self.expr_single()?;
        self.scope.release(mark);
        for (slot, e) in binds.into_iter().rev() {
            body = Expr::Let(slot, Box::new(e), Box::new(body));
        }
        Ok(body)
    }
    fn quantified(&mut self, some: bool) -> XResult<Expr> {
        self.kw(if some { "some" } else { "every" })?;
        let mark = self.scope.mark();
        let mut binds = vec![];
        loop {
            let name = self.var_name()?;
            self.expect_kw("in")?;
            let e = self.expr_single()?;
            let slot = self.scope.declare(name);
            binds.push((slot, e));
            if !self.sym(",")? {
                break;
            }
        }
        self.expect_kw("satisfies")?;
        let body = self.expr_single()?;
        self.scope.release(mark);
        Ok(Expr::Quantified(some, binds, Box::new(body)))
    }
    fn or_expr(&mut self) -> XResult<Expr> {
        let mut l = self.and_expr()?;
        while self.kw("or")? {
            let r = self.and_expr()?;
            l = Expr::Or(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn and_expr(&mut self) -> XResult<Expr> {
        let mut l = self.comparison()?;
        while self.kw("and")? {
            let r = self.comparison()?;
            l = Expr::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn comparison(&mut self) -> XResult<Expr> {
        let l = self.concat()?;
        self.ws()?;
        let r = self.rest();
        enum C {
            G(CmpOp),
            V(CmpOp),
            N(NodeCmp),
        }
        let (op, len) = if r.starts_with("!=") {
            (C::G(CmpOp::Ne), 2)
        } else if r.starts_with("<=") {
            (C::G(CmpOp::Le), 2)
        } else if r.starts_with(">=") {
            (C::G(CmpOp::Ge), 2)
        } else if r.starts_with("<<") {
            (C::N(NodeCmp::Precedes), 2)
        } else if r.starts_with(">>") {
            (C::N(NodeCmp::Follows), 2)
        } else if r.starts_with('=') && !r.starts_with("=>") {
            (C::G(CmpOp::Eq), 1)
        } else if r.starts_with('<') {
            (C::G(CmpOp::Lt), 1)
        } else if r.starts_with('>') {
            (C::G(CmpOp::Gt), 1)
        } else if self.at_kw("eq")? {
            (C::V(CmpOp::Eq), 2)
        } else if self.at_kw("ne")? {
            (C::V(CmpOp::Ne), 2)
        } else if self.at_kw("lt")? {
            (C::V(CmpOp::Lt), 2)
        } else if self.at_kw("le")? {
            (C::V(CmpOp::Le), 2)
        } else if self.at_kw("gt")? {
            (C::V(CmpOp::Gt), 2)
        } else if self.at_kw("ge")? {
            (C::V(CmpOp::Ge), 2)
        } else if self.at_kw("is")? {
            (C::N(NodeCmp::Is), 2)
        } else {
            return Ok(l);
        };
        self.pos += len;
        let r = self.concat()?;
        // comparisons are non-associative
        self.ws()?;
        Ok(match op {
            C::G(o) => Expr::GeneralComp(o, Box::new(l), Box::new(r)),
            C::V(o) => Expr::ValueComp(o, Box::new(l), Box::new(r)),
            C::N(o) => Expr::NodeComp(o, Box::new(l), Box::new(r)),
        })
    }
    fn concat(&mut self) -> XResult<Expr> {
        let first = self.range()?;
        if !self.at_sym("||")? {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.sym("||")? {
            v.push(self.range()?);
        }
        Ok(Expr::Concat(v))
    }
    fn range(&mut self) -> XResult<Expr> {
        let l = self.additive()?;
        if self.kw("to")? {
            let r = self.additive()?;
            return Ok(Expr::Range(Box::new(l), Box::new(r)));
        }
        Ok(l)
    }
    fn additive(&mut self) -> XResult<Expr> {
        let mut l = self.multiplicative()?;
        loop {
            self.ws()?;
            if self.rest().starts_with('+') {
                self.pos += 1;
                let r = self.multiplicative()?;
                l = Expr::Arith(ArithOp::Add, Box::new(l), Box::new(r));
            } else if self.rest().starts_with('-') {
                self.pos += 1;
                let r = self.multiplicative()?;
                l = Expr::Arith(ArithOp::Sub, Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }
    fn multiplicative(&mut self) -> XResult<Expr> {
        let mut l = self.union()?;
        loop {
            self.ws()?;
            let op = if self.rest().starts_with('*') {
                self.pos += 1;
                ArithOp::Mul
            } else if self.kw("div")? {
                ArithOp::Div
            } else if self.kw("idiv")? {
                ArithOp::IDiv
            } else if self.kw("mod")? {
                ArithOp::Mod
            } else {
                return Ok(l);
            };
            let r = self.union()?;
            l = Expr::Arith(op, Box::new(l), Box::new(r));
        }
    }
    fn union(&mut self) -> XResult<Expr> {
        let mut l = self.intersect()?;
        loop {
            self.ws()?;
            if self.rest().starts_with('|') && !self.rest().starts_with("||") {
                self.pos += 1;
            } else if !self.kw("union")? {
                return Ok(l);
            }
            let r = self.intersect()?;
            l = Expr::Union(Box::new(l), Box::new(r));
        }
    }
    fn intersect(&mut self) -> XResult<Expr> {
        let mut l = self.instance_of()?;
        loop {
            if self.kw("intersect")? {
                let r = self.instance_of()?;
                l = Expr::Intersect(Box::new(l), Box::new(r));
            } else if self.kw("except")? {
                let r = self.instance_of()?;
                l = Expr::Except(Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }
    fn two_kw(&mut self, a: &str, b: &str) -> XResult<bool> {
        if !self.at_kw(a)? {
            return Ok(false);
        }
        let save = self.pos;
        self.pos += a.len();
        if self.kw(b)? {
            return Ok(true);
        }
        self.pos = save;
        Ok(false)
    }
    fn instance_of(&mut self) -> XResult<Expr> {
        let l = self.treat()?;
        if self.two_kw("instance", "of")? {
            let t = self.sequence_type()?;
            return Ok(Expr::InstanceOf(Box::new(l), t));
        }
        Ok(l)
    }
    fn treat(&mut self) -> XResult<Expr> {
        let l = self.castable()?;
        if self.two_kw("treat", "as")? {
            let t = self.sequence_type()?;
            return Ok(Expr::Treat(Box::new(l), t));
        }
        Ok(l)
    }
    fn castable(&mut self) -> XResult<Expr> {
        let l = self.cast()?;
        if self.two_kw("castable", "as")? {
            let (t, opt) = self.single_type()?;
            let ns = self.ns_snapshot(t);
            return Ok(Expr::Castable(Box::new(l), t, opt, ns));
        }
        Ok(l)
    }
    fn cast(&mut self) -> XResult<Expr> {
        let l = self.arrow()?;
        if self.two_kw("cast", "as")? {
            let (t, opt) = self.single_type()?;
            let ns = self.ns_snapshot(t);
            return Ok(Expr::Cast(Box::new(l), t, opt, ns));
        }
        Ok(l)
    }
    fn ns_snapshot(&self, t: AT) -> Option<Rc<Vec<(String, String)>>> {
        if t == AT::QName || t == AT::Notation {
            let mut v: Vec<(String, String)> = self
                .sc
                .namespaces
                .iter()
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect();
            if let Some(d) = &self.sc.default_elem_ns {
                v.push((String::new(), d.clone()));
            }
            Some(Rc::new(v))
        } else {
            None
        }
    }
    fn single_type(&mut self) -> XResult<(AT, bool)> {
        let n = self
            .lex_qname()?
            .ok_or_else(|| XError::new("XPST0003", "Expected type name"))?;
        let q = self.resolve_lex(&n, None)?;
        let t = self.atomic_type_name(&q, true)?;
        let opt = self.sym("?")?;
        Ok((t, opt))
    }
    fn atomic_type_name(&self, q: &QName, for_cast: bool) -> XResult<AT> {
        if q.ns_str() == XS {
            if let Some(t) = AT::from_local(&q.local) {
                if for_cast && matches!(t, AT::AnyAtomic | AT::Notation | AT::AnySimpleType) {
                    return Err(XError::new(
                        "XPST0080",
                        format!("Cannot cast to abstract type {}", q.lexical()),
                    ));
                }
                if !for_cast && !t.is_atomic() && t != AT::Numeric {
                    return Err(XError::new(
                        "XPST0051",
                        format!("{} is not an atomic type", q.lexical()),
                    ));
                }
                if for_cast && matches!(t, AT::AnyType | AT::Untyped_) {
                    return Err(XError::new(
                        "XQST0052",
                        format!("{} is not a simple type", q.lexical()),
                    ));
                }
                return Ok(t);
            }
        }
        Err(XError::new(
            if for_cast { "XQST0052" } else { "XPST0051" },
            format!("Unknown atomic type {}", q.eqname()),
        ))
    }
    fn arrow(&mut self) -> XResult<Expr> {
        let mut l = self.unary()?;
        loop {
            if !self.sym("=>")? {
                return Ok(l);
            }
            self.ws()?;
            if self.peek() == Some('$') {
                let v = self.var_ref()?;
                let args = self.arg_list()?;
                let mut all = vec![Some(l)];
                all.extend(args);
                l = Expr::DynCall(Box::new(v), all);
            } else if self.peek() == Some('(') {
                self.pos += 1;
                let f = self.expr()?;
                self.expect(")")?;
                let args = self.arg_list()?;
                let mut all = vec![Some(l)];
                all.extend(args);
                l = Expr::DynCall(Box::new(f), all);
            } else {
                let n = self
                    .lex_qname()?
                    .ok_or_else(|| XError::new("XPST0003", "Expected function name after =>"))?;
                let args = self.arg_list()?;
                let mut all = vec![Some(l)];
                all.extend(args);
                l = self.make_call(&n, all)?;
            }
        }
    }
    fn unary(&mut self) -> XResult<Expr> {
        self.ws()?;
        let mut neg = 0;
        let mut any = false;
        loop {
            self.ws()?;
            if self.rest().starts_with('-') {
                self.pos += 1;
                neg += 1;
                any = true;
            } else if self.rest().starts_with('+') {
                self.pos += 1;
                any = true;
            } else {
                break;
            }
        }
        let e = self.simple_map()?;
        if !any {
            return Ok(e);
        }
        if neg % 2 == 1 {
            Ok(Expr::Neg(Box::new(e)))
        } else {
            Ok(Expr::Plus(Box::new(e)))
        }
    }
    fn simple_map(&mut self) -> XResult<Expr> {
        let mut l = self.path()?;
        loop {
            self.ws()?;
            if self.rest().starts_with('!') && !self.rest().starts_with("!=") {
                self.pos += 1;
                let r = self.path()?;
                l = Expr::SimpleMap(Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }
    fn starts_relative_path(&mut self) -> XResult<bool> {
        self.ws()?;
        match self.peek() {
            None => Ok(false),
            Some(c) => {
                if is_ncname_start(c)
                    || c == '*'
                    || c == '@'
                    || c == '.'
                    || c == '$'
                    || c == '('
                    || c == '"'
                    || c == '\''
                    || c.is_ascii_digit()
                    || c == '?' && false
                {
                    // exclude operator keywords which would follow a lone '/'
                    if is_ncname_start(c) {
                        let save = self.pos;
                        let n = self.ncname().unwrap_or_default();
                        self.ws()?;
                        let nxt = self.peek();
                        self.pos = save;
                        let is_op = matches!(
                            n.as_str(),
                            "div"
                                | "mod"
                                | "idiv"
                                | "and"
                                | "or"
                                | "eq"
                                | "ne"
                                | "lt"
                                | "le"
                                | "gt"
                                | "ge"
                                | "is"
                                | "union"
                                | "intersect"
                                | "except"
                                | "instance"
                                | "treat"
                                | "castable"
                                | "cast"
                                | "to"
                                | "return"
                                | "satisfies"
                                | "else"
                                | "then"
                                | "in"
                        );
                        if is_op {
                            // ambiguous: treat as name test only if followed by something that can't follow an operator
                            return Ok(matches!(
                                nxt,
                                None | Some(')')
                                    | Some(']')
                                    | Some(',')
                                    | Some('/')
                                    | Some('[')
                                    | Some('}')
                            ));
                        }
                    }
                    if c == '*' {
                        // "/ * 3" ambiguity: treat '*' as name test
                        return Ok(true);
                    }
                    return Ok(true);
                }
                if c == '<' {
                    return Ok(false);
                }
                Ok(false)
            }
        }
    }
    fn path(&mut self) -> XResult<Expr> {
        self.ws()?;
        if self.rest().starts_with("//") {
            self.pos += 2;
            let rel = self.relative_path()?;
            let dos = Expr::Step(
                Axis::DescendantOrSelf,
                NodeTest::Kind(KindTest::AnyKind),
                vec![],
            );
            return Ok(optimize_dslash(Expr::Root, dos, rel));
        }
        if self.rest().starts_with('/') {
            self.pos += 1;
            if self.starts_relative_path()? {
                let rel = self.relative_path()?;
                return Ok(Expr::Path(Box::new(Expr::Root), Box::new(rel)));
            }
            return Ok(Expr::Root);
        }
        self.relative_path()
    }
    fn relative_path(&mut self) -> XResult<Expr> {
        let mut l = self.step()?;
        loop {
            self.ws()?;
            if self.rest().starts_with("//") {
                self.pos += 2;
                let r = self.step()?;
                let dos = Expr::Step(
                    Axis::DescendantOrSelf,
                    NodeTest::Kind(KindTest::AnyKind),
                    vec![],
                );
                l = optimize_dslash(l, dos, r);
            } else if self.rest().starts_with('/') {
                self.pos += 1;
                let r = self.step()?;
                l = Expr::Path(Box::new(l), Box::new(r));
            } else {
                return Ok(l);
            }
        }
    }
    fn predicates(&mut self) -> XResult<Vec<Expr>> {
        let mut v = vec![];
        while self.sym("[")? {
            v.push(self.expr()?);
            self.expect("]")?;
        }
        Ok(v)
    }
    fn step(&mut self) -> XResult<Expr> {
        self.ws()?;
        let r = self.rest();
        // abbreviated steps
        if r.starts_with("..") {
            self.pos += 2;
            let preds = self.predicates()?;
            return Ok(Expr::Step(
                Axis::Parent,
                NodeTest::Kind(KindTest::AnyKind),
                preds,
            ));
        }
        if r.starts_with('@') {
            self.pos += 1;
            let t = self.node_test(Axis::Attribute)?;
            let preds = self.predicates()?;
            return Ok(Expr::Step(Axis::Attribute, t, preds));
        }
        // explicit axis
        if let Some(axis) = self.try_axis()? {
            let t = self.node_test(axis)?;
            let preds = self.predicates()?;
            return Ok(Expr::Step(axis, t, preds));
        }
        // primary expression or name test
        if self.is_primary_start()? {
            return self.postfix();
        }
        // name test / kind test on child axis
        let t = self.node_test(Axis::Child)?;
        let axis = match &t {
            NodeTest::Kind(KindTest::Attribute(..))
            | NodeTest::Kind(KindTest::SchemaAttribute(_)) => Axis::Attribute,
            NodeTest::Kind(KindTest::Namespace) => Axis::Namespace,
            _ => Axis::Child,
        };
        let preds = self.predicates()?;
        Ok(Expr::Step(axis, t, preds))
    }
    fn try_axis(&mut self) -> XResult<Option<Axis>> {
        self.ws()?;
        let save = self.pos;
        if let Some(n) = self.ncname() {
            self.ws()?;
            if self.rest().starts_with("::") {
                if let Some(a) = Axis::from_name(&n) {
                    self.pos += 2;
                    return Ok(Some(a));
                }
                self.pos = save;
                return perr(format!("Unknown axis '{}'", n));
            }
        }
        self.pos = save;
        Ok(None)
    }
    fn is_primary_start(&mut self) -> XResult<bool> {
        self.ws()?;
        let c = match self.peek() {
            Some(c) => c,
            None => return perr("Unexpected end of expression"),
        };
        if c == '$'
            || c == '('
            || c == '"'
            || c == '\''
            || c.is_ascii_digit()
            || c == '?'
            || c == '['
        {
            return Ok(true);
        }
        if c == '.' {
            // '.' context item, or '.5' decimal
            return Ok(true);
        }
        if c == '%' {
            return Ok(true);
        }
        // names: function call, named function ref, map/array constructors, inline function
        let save = self.pos;
        let n = self.lex_qname()?;
        let res = match n {
            None => false,
            Some(LexName::PfxWild(_)) | Some(LexName::UriWild(_)) => false,
            Some(n) => {
                self.ws()?;
                let nx = self.peek();
                let local_kw = match &n {
                    LexName::Local(l) => Some(l.clone()),
                    _ => None,
                };
                match nx {
                    Some('(') => {
                        // function call unless a kind test
                        match &local_kw {
                            Some(l) if RESERVED_FN.contains(&l.as_str()) => {
                                l == "function" || l == "map" && false || l == "array" && false
                            }
                            _ => true,
                        }
                    }
                    Some('#') => true,
                    Some('{') => matches!(local_kw.as_deref(), Some("map") | Some("array")),
                    _ => false,
                }
            }
        };
        self.pos = save;
        Ok(res)
    }
    fn node_test(&mut self, axis: Axis) -> XResult<NodeTest> {
        self.ws()?;
        if self.rest().starts_with('*') {
            self.pos += 1;
            if self.rest().starts_with(':') && self.peek_at(1).map(is_ncname_start).unwrap_or(false)
            {
                self.pos += 1;
                let l = self.ncname().unwrap();
                return Ok(NodeTest::Name(NameTest::AnyNs(Rc::from(l))));
            }
            return Ok(NodeTest::Name(NameTest::Any));
        }
        let save = self.pos;
        let n = self.lex_qname()?.ok_or_else(|| {
            XError::new(
                "XPST0003",
                format!(
                    "Expected node test at position {} near '{}'",
                    self.pos,
                    self.snippet()
                ),
            )
        })?;
        // kind test?
        if let LexName::Local(l) = &n {
            self.ws()?;
            if self.peek() == Some('(') {
                if let Some(k) = self.kind_test_after_name(l)? {
                    return Ok(NodeTest::Kind(k));
                }
                self.pos = save;
                return perr(format!(
                    "Unexpected function call or unknown kind test '{}'",
                    l
                ));
            }
        }
        match n {
            LexName::PfxWild(p) => {
                let u =
                    self.sc.namespaces.get(&p).ok_or_else(|| {
                        XError::new("XPST0081", format!("Undeclared prefix '{}'", p))
                    })?;
                Ok(NodeTest::Name(NameTest::AnyLocal(Some(Rc::from(
                    u.as_str(),
                )))))
            }
            LexName::UriWild(u) => Ok(NodeTest::Name(NameTest::AnyLocal(if u.is_empty() {
                None
            } else {
                Some(Rc::from(u.as_str()))
            }))),
            other => {
                let default = if axis == Axis::Attribute || axis == Axis::Namespace {
                    None
                } else {
                    self.sc.default_elem_ns.as_deref()
                };
                let q = self.resolve_lex(&other, default)?;
                Ok(NodeTest::Name(NameTest::Name(q)))
            }
        }
    }
    /// after having read a local name and seeing '(' : parse kind test
    fn kind_test_after_name(&mut self, l: &str) -> XResult<Option<KindTest>> {
        let k = match l {
            "node" => {
                self.expect("(")?;
                self.expect(")")?;
                KindTest::AnyKind
            }
            "text" => {
                self.expect("(")?;
                self.expect(")")?;
                KindTest::Text
            }
            "comment" => {
                self.expect("(")?;
                self.expect(")")?;
                KindTest::Comment
            }
            "namespace-node" => {
                self.expect("(")?;
                self.expect(")")?;
                KindTest::Namespace
            }
            "processing-instruction" => {
                self.expect("(")?;
                self.ws()?;
                let name = if self.peek() == Some(')') {
                    None
                } else if self.peek() == Some('"') || self.peek() == Some('\'') {
                    let s = self.string_literal()?;
                    let s = s.trim().to_string();
                    if !crate::xml::parser::is_ncname(&s) {
                        return Err(XError::new("XPTY0004", "Invalid PI name"));
                    }
                    Some(Rc::from(s.as_str()))
                } else {
                    Some(Rc::from(
                        self.ncname()
                            .ok_or_else(|| XError::new("XPST0003", "Expected PI name"))?
                            .as_str(),
                    ))
                };
                self.expect(")")?;
                KindTest::PI(name)
            }
            "document-node" => {
                self.expect("(")?;
                self.ws()?;
                let inner = if self.peek() == Some(')') {
                    None
                } else {
                    let n = self.ncname().ok_or_else(|| {
                        XError::new("XPST0003", "Expected element test in document-node()")
                    })?;
                    match self.kind_test_after_name(&n)? {
                        Some(k @ KindTest::Element(..)) | Some(k @ KindTest::SchemaElement(_)) => {
                            Some(Box::new(k))
                        }
                        _ => return perr("Invalid document-node() test"),
                    }
                };
                self.expect(")")?;
                KindTest::Document(inner)
            }
            "element" | "attribute" => {
                self.expect("(")?;
                self.ws()?;
                let mut name = None;
                let mut ty = None;
                let mut nillable = false;
                if self.peek() != Some(')') {
                    if self.sym("*")? {
                        name = Some(NameTest::Any);
                    } else {
                        let n = self
                            .lex_qname()?
                            .ok_or_else(|| XError::new("XPST0003", "Expected name"))?;
                        let q = self.resolve_lex(
                            &n,
                            if l == "element" {
                                self.sc.default_elem_ns.as_deref()
                            } else {
                                None
                            },
                        )?;
                        name = Some(NameTest::Name(q));
                    }
                    if self.sym(",")? {
                        let n = self
                            .lex_qname()?
                            .ok_or_else(|| XError::new("XPST0003", "Expected type name"))?;
                        let q = self.resolve_lex(&n, None)?;
                        if q.ns_str() != XS || AT::from_local(&q.local).is_none() {
                            return Err(XError::new(
                                "XPST0008",
                                format!("Unknown type {}", q.lexical()),
                            ));
                        }
                        ty = Some(q);
                        if l == "element" && self.sym("?")? {
                            nillable = true;
                        }
                    }
                }
                self.expect(")")?;
                if l == "element" {
                    KindTest::Element(name, ty, nillable)
                } else {
                    KindTest::Attribute(name, ty)
                }
            }
            "schema-element" | "schema-attribute" => {
                self.expect("(")?;
                let n = self
                    .lex_qname()?
                    .ok_or_else(|| XError::new("XPST0003", "Expected name"))?;
                let q = self.resolve_lex(
                    &n,
                    if l == "schema-element" {
                        self.sc.default_elem_ns.as_deref()
                    } else {
                        None
                    },
                )?;
                self.expect(")")?;
                return Err(XError::new(
                    "XPST0008",
                    format!("No schema declaration for {}", q.lexical()),
                ));
            }
            _ => return Ok(None),
        };
        Ok(Some(k))
    }
    fn postfix(&mut self) -> XResult<Expr> {
        let mut e = self.primary()?;
        loop {
            self.ws()?;
            if self.rest().starts_with('[') {
                let preds = self.predicates()?;
                e = match e {
                    Expr::Filter(b, mut p) => {
                        p.extend(preds);
                        Expr::Filter(b, p)
                    }
                    other => Expr::Filter(Box::new(other), preds),
                };
            } else if self.rest().starts_with('(') {
                let args = self.arg_list()?;
                e = Expr::DynCall(Box::new(e), args);
            } else if self.rest().starts_with('?') {
                self.pos += 1;
                let k = self.key_spec()?;
                e = Expr::Lookup(Box::new(e), k);
            } else {
                return Ok(e);
            }
        }
    }
    fn key_spec(&mut self) -> XResult<KeySpec> {
        self.ws()?;
        match self.peek() {
            Some('*') => {
                self.pos += 1;
                Ok(KeySpec::Wildcard)
            }
            Some('(') => {
                self.pos += 1;
                self.ws()?;
                if self.peek() == Some(')') {
                    self.pos += 1;
                    return Ok(KeySpec::Expr(Box::new(Expr::Empty)));
                }
                let e = self.expr()?;
                self.expect(")")?;
                Ok(KeySpec::Expr(Box::new(e)))
            }
            Some(c) if c.is_ascii_digit() => {
                let start = self.pos;
                while self.peek().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                    self.pos += 1;
                }
                let v: i128 = self.s[start..self.pos]
                    .parse()
                    .map_err(|_| XError::new("XPST0003", "bad integer"))?;
                Ok(KeySpec::Int(v))
            }
            Some(c) if is_ncname_start(c) => {
                let n = self.ncname().unwrap();
                Ok(KeySpec::Name(Rc::from(n.as_str())))
            }
            _ => perr("Invalid key specifier after '?'"),
        }
    }
    fn arg_list(&mut self) -> XResult<Vec<Option<Expr>>> {
        self.expect("(")?;
        let mut v = vec![];
        if self.sym(")")? {
            return Ok(v);
        }
        loop {
            self.ws()?;
            if self.rest().starts_with('?') {
                // placeholder unless followed by a key spec (unary lookup)
                let nx = self.peek_at(1);
                let is_placeholder = {
                    let save = self.pos;
                    self.pos += 1;
                    self.ws()?;
                    let nxt = self.peek();
                    self.pos = save;
                    matches!(nxt, Some(',') | Some(')'))
                };
                let _ = nx;
                if is_placeholder {
                    self.pos += 1;
                    v.push(None);
                } else {
                    v.push(Some(self.expr_single()?));
                }
            } else {
                v.push(Some(self.expr_single()?));
            }
            if self.sym(")")? {
                return Ok(v);
            }
            self.expect(",")?;
        }
    }
    fn var_ref(&mut self) -> XResult<Expr> {
        let name = self.var_name()?;
        if let Some(slot) = self.scope.resolve(&name) {
            return Ok(Expr::Var(slot));
        }
        if let Some(g) = self.sc.globals.get(&name) {
            return Ok(Expr::Global(*g));
        }
        Err(XError::new(
            "XPST0008",
            format!("Variable ${} has not been declared", name.lexical()),
        ))
    }
    fn string_literal(&mut self) -> XResult<String> {
        self.ws()?;
        let q = self
            .peek()
            .ok_or_else(|| XError::new("XPST0003", "Expected string literal"))?;
        self.pos += 1;
        let mut out = String::new();
        loop {
            let r = self.rest();
            let i = r
                .find(q)
                .ok_or_else(|| XError::new("XPST0003", "Unterminated string literal"))?;
            out.push_str(&r[..i]);
            self.pos += i + 1;
            if self.peek() == Some(q) {
                out.push(q);
                self.pos += 1;
            } else {
                break;
            }
        }
        Ok(out)
    }
    fn number_literal(&mut self) -> XResult<Expr> {
        let start = self.pos;
        let b = self.s.as_bytes();
        let mut i = self.pos;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let mut is_dec = false;
        if i < b.len() && b[i] == b'.' && !(i + 1 < b.len() && b[i + 1] == b'.') {
            is_dec = true;
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        let mut is_dbl = false;
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                is_dbl = true;
                i = j;
            } else {
                return perr("Invalid numeric literal");
            }
        }
        let text = &self.s[start..i];
        if text == "." {
            return perr("Invalid numeric literal");
        }
        self.pos = i;
        // a name char directly following a numeric literal is an error
        if let Some(c) = self.peek() {
            if is_ncname_start(c) || c == '.' && !is_dec {
                return perr(format!(
                    "Unexpected character after numeric literal: '{}'",
                    self.snippet()
                ));
            }
        }
        if is_dbl {
            let v: f64 = text
                .parse()
                .map_err(|_| XError::new("XPST0003", "bad double"))?;
            return Ok(Expr::Literal(Item::Atomic(Atomic::Double(v))));
        }
        if is_dec {
            let d = Decimal::parse(text)
                .ok_or_else(|| XError::new("FOAR0002", "Decimal literal out of range"))?;
            return Ok(Expr::Literal(Item::Atomic(Atomic::Decimal(d))));
        }
        let digits = text.trim_start_matches('0');
        if digits.len() > 38 {
            return Err(XError::new("FOAR0002", "Integer literal out of range"));
        }
        let v: i128 = if digits.is_empty() {
            0
        } else {
            digits
                .parse()
                .map_err(|_| XError::new("FOAR0002", "Integer literal out of range"))?
        };
        Ok(Expr::Literal(Item::int(v)))
    }
    fn primary(&mut self) -> XResult<Expr> {
        self.ws()?;
        let c = self
            .peek()
            .ok_or_else(|| XError::new("XPST0003", "Unexpected end of expression"))?;
        match c {
            '$' => self.var_ref(),
            '"' | '\'' => {
                let s = self.string_literal()?;
                Ok(Expr::Literal(Item::Atomic(Atomic::string(s))))
            }
            '0'..='9' => self.number_literal(),
            '.' => {
                if self.peek_at(1).map(|c| c.is_ascii_digit()).unwrap_or(false) {
                    self.number_literal()
                } else {
                    self.pos += 1;
                    Ok(Expr::ContextItem)
                }
            }
            '(' => {
                self.pos += 1;
                if self.sym(")")? {
                    return Ok(Expr::Empty);
                }
                let e = self.expr()?;
                self.expect(")")?;
                // parenthesize so that predicates apply to whole
                Ok(match e {
                    Expr::Step(..) | Expr::Path(..) => Expr::Filter(Box::new(e), vec![]),
                    other => other,
                })
            }
            '?' => {
                self.pos += 1;
                let k = self.key_spec()?;
                Ok(Expr::UnaryLookup(k))
            }
            '[' => {
                self.pos += 1;
                let mut v = vec![];
                if !self.sym("]")? {
                    loop {
                        v.push(self.expr_single()?);
                        if self.sym("]")? {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ok(Expr::ArraySquare(v))
            }
            '%' => perr("Annotations are not allowed in XPath"),
            _ => {
                let n = self.lex_qname()?.ok_or_else(|| {
                    XError::new("XPST0003", format!("Unexpected '{}'", self.snippet()))
                })?;
                self.ws()?;
                if let LexName::Local(l) = &n {
                    if self.peek() == Some('{') {
                        if l == "map" {
                            return self.map_ctor();
                        }
                        if l == "array" {
                            self.pos += 1;
                            if self.sym("}")? {
                                return Ok(Expr::ArrayCurly(Box::new(Expr::Empty)));
                            }
                            let e = self.expr()?;
                            self.expect("}")?;
                            return Ok(Expr::ArrayCurly(Box::new(e)));
                        }
                    }
                    if l == "function" && self.peek() == Some('(') {
                        return self.inline_function();
                    }
                }
                if self.peek() == Some('#') {
                    self.pos += 1;
                    let start = self.pos;
                    while self.peek().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                        self.pos += 1;
                    }
                    let arity: usize = self.s[start..self.pos]
                        .parse()
                        .map_err(|_| XError::new("XPST0003", "Expected arity after #"))?;
                    return self.named_fn_ref(&n, arity);
                }
                let args = self.arg_list()?;
                self.make_call(&n, args)
            }
        }
    }
    fn map_ctor(&mut self) -> XResult<Expr> {
        self.expect("{")?;
        let mut entries = vec![];
        if self.sym("}")? {
            return Ok(Expr::MapCtor(entries));
        }
        loop {
            let k = self.expr_single()?;
            self.expect(":")?;
            let v = self.expr_single()?;
            entries.push((k, v));
            if self.sym("}")? {
                break;
            }
            self.expect(",")?;
        }
        Ok(Expr::MapCtor(entries))
    }
    fn inline_function(&mut self) -> XResult<Expr> {
        self.expect("(")?;
        let mut params: Vec<(QName, SeqType)> = vec![];
        if !self.sym(")")? {
            loop {
                let name = self.var_name()?;
                let t = if self.kw("as")? {
                    self.sequence_type()?
                } else {
                    SeqType::any()
                };
                if params.iter().any(|(n, _)| *n == name) {
                    return Err(XError::new("XQST0039", "Duplicate parameter name"));
                }
                params.push((name, t));
                if self.sym(")")? {
                    break;
                }
                self.expect(",")?;
            }
        }
        let ret = if self.kw("as")? {
            self.sequence_type()?
        } else {
            SeqType::any()
        };
        self.expect("{")?;
        self.scope.push_frame();
        let mut ps = vec![];
        let mut names = vec![];
        for (n, t) in params {
            let slot = self.scope.declare(n.clone());
            ps.push((slot, t));
            names.push(n);
        }
        let body = if self.sym("}")? {
            Expr::Empty
        } else {
            let b = self.expr();
            let b = match b {
                Ok(b) => b,
                Err(e) => {
                    self.scope.pop_frame();
                    return Err(e);
                }
            };
            if let Err(e) = self.expect("}") {
                self.scope.pop_frame();
                return Err(e);
            }
            b
        };
        let frame = self.scope.pop_frame();
        Ok(Expr::Inline(Rc::new(InlineFn {
            name: None,
            params: ps,
            ret,
            body,
            frame_size: frame.size,
            captures: frame.captures,
            param_names: names,
        })))
    }
    fn fn_qname(&self, n: &LexName) -> XResult<QName> {
        match n {
            LexName::Local(l) => Ok(QName::new(None, Some(&self.sc.default_fn_ns), l)),
            other => self.resolve_lex(other, None),
        }
    }
    fn lookup_fn(&self, q: &QName, arity: usize) -> XResult<Option<FnTarget>> {
        if let Some(i) = self.sc.user_fns.get(&(q.clone(), arity)) {
            return Ok(Some(FnTarget::User(*i)));
        }
        if let Some(b) = lookup_builtin(q, arity) {
            if b.xslt_only && !self.sc.xslt {
                return Ok(None);
            }
            return Ok(Some(FnTarget::Builtin(b)));
        }
        Ok(None)
    }
    fn named_fn_ref(&mut self, n: &LexName, arity: usize) -> XResult<Expr> {
        let q = self.fn_qname(n)?;
        if q.ns_str() == XS {
            if let Some(t) = AT::from_local(&q.local) {
                if arity == 1 && t.is_atomic() && !t.is_abstract() || arity == 1 && t == AT::Numeric
                {
                    return Ok(Expr::FnRef(
                        FnTarget::Builtin(super::func::constructor_def(t)),
                        1,
                    ));
                }
            }
            return Err(XError::new(
                "XPST0017",
                format!("Unknown function {}#{}", q.lexical(), arity),
            ));
        }
        match self.lookup_fn(&q, arity)? {
            Some(t) => Ok(Expr::FnRef(t, arity)),
            None => Err(XError::new(
                "XPST0017",
                format!("Unknown function {}#{}", q.lexical(), arity),
            )),
        }
    }
    fn make_call(&mut self, n: &LexName, args: Vec<Option<Expr>>) -> XResult<Expr> {
        if let LexName::Local(l) = n {
            if RESERVED_FN.contains(&l.as_str()) {
                return perr(format!(
                    "'{}' is a reserved name and cannot be used as a function name",
                    l
                ));
            }
        }
        let q = self.fn_qname(n)?;
        let arity = args.len();
        let partial = args.iter().any(|a| a.is_none());
        // constructor functions
        if q.ns_str() == XS {
            match AT::from_local(&q.local) {
                Some(t) if arity == 1 => {
                    if t == AT::Notation
                        || t == AT::AnyAtomic
                        || t == AT::AnySimpleType
                        || t == AT::AnyType
                        || t == AT::Untyped_
                        || t == AT::Error && false
                    {
                        return Err(XError::new(
                            "XPST0017",
                            format!("No constructor function for {}", q.lexical()),
                        ));
                    }
                    if partial {
                        return Ok(Expr::Partial(
                            FnTarget::Builtin(super::func::constructor_def(t)),
                            args,
                        ));
                    }
                    let a = args.into_iter().next().unwrap().unwrap();
                    let ns = self.ns_snapshot(t);
                    return Ok(Expr::Cast(Box::new(a), t, true, ns));
                }
                _ => {
                    return Err(XError::new(
                        "XPST0017",
                        format!("Unknown function {}#{}", q.lexical(), arity),
                    ))
                }
            }
        }
        let target = match self.lookup_fn(&q, arity)? {
            Some(t) => t,
            None if self.sc.xslt
                && self.sc.xpath1_compat
                && !matches!(
                    q.ns_str(),
                    FN_NS
                        | MATH_NS
                        | MAP_NS
                        | ARRAY_NS
                        | XSL_NS
                        | "http://www.w3.org/2001/XMLSchema"
                        | ""
                ) =>
            {
                let msg = format!("Function {}#{} is not available", q.lexical(), arity);
                let mut argv: Vec<Expr> = vec![Expr::Literal(Item::string(msg))];
                argv.extend(args.into_iter().map(|a| a.unwrap_or(Expr::Empty)));
                let _ = argv.len();
                return Ok(compat_call(
                    "unavailable-function",
                    vec![Expr::Literal(Item::string(format!(
                        "Function {}#{} is not available",
                        q.lexical(),
                        arity
                    )))],
                ));
            }
            None => {
                return Err(XError::new(
                    "XPST0017",
                    format!("Unknown function {}#{}", q.lexical(), arity),
                ));
            }
        };
        if partial {
            return Ok(Expr::Partial(target, args));
        }
        let args: Vec<Expr> = args.into_iter().map(|a| a.unwrap()).collect();
        if let FnTarget::Builtin(b) = &target {
            if let Some(rw) = super::func::static_rewrite(b, &args, self.sc)? {
                return Ok(rw);
            }
            if b.name.ns_str() == FN_NS {
                if let Some(base) = &self.sc.base_uri {
                    let base_sensitive = matches!(
                        &*b.name.local,
                        "static-base-uri"
                            | "doc"
                            | "doc-available"
                            | "unparsed-text"
                            | "unparsed-text-lines"
                            | "unparsed-text-available"
                            | "json-doc"
                            | "collection"
                            | "uri-collection"
                            | "document"
                            | "parse-xml"
                            | "parse-xml-fragment"
                            | "transform"
                    ) || (&*b.name.local == "resolve-uri" && args.len() == 1);
                    if base_sensitive {
                        return Ok(Expr::WithBase(
                            Rc::from(base.as_str()),
                            Box::new(Expr::Call(target, args)),
                        ));
                    }
                }
            }
        }
        Ok(Expr::Call(target, args))
    }

    // ---------------- types ----------------

    pub fn sequence_type(&mut self) -> XResult<SeqType> {
        self.ws()?;
        if self.lookahead_paren("empty-sequence")? {
            self.kw("empty-sequence")?;
            self.expect("(")?;
            self.expect(")")?;
            return Ok(SeqType::empty());
        }
        let it = self.item_type()?;
        self.ws()?;
        let occ = match self.peek() {
            Some('?') => {
                self.pos += 1;
                Occ::Opt
            }
            Some('*') => {
                self.pos += 1;
                Occ::Star
            }
            Some('+') => {
                self.pos += 1;
                Occ::Plus
            }
            _ => Occ::One,
        };
        Ok(SeqType { item: it, occ })
    }
    pub fn item_type(&mut self) -> XResult<ItemType> {
        self.ws()?;
        if self.peek() == Some('(') {
            self.pos += 1;
            let t = self.item_type()?;
            self.expect(")")?;
            return Ok(t);
        }
        let save = self.pos;
        let n = self.lex_qname()?.ok_or_else(|| {
            XError::new(
                "XPST0003",
                format!("Expected item type near '{}'", self.snippet()),
            )
        })?;
        self.ws()?;
        if let LexName::Local(l) = &n {
            if self.peek() == Some('(') {
                match l.as_str() {
                    "item" => {
                        self.expect("(")?;
                        self.expect(")")?;
                        return Ok(ItemType::Item);
                    }
                    "function" => {
                        self.expect("(")?;
                        if self.sym("*")? {
                            self.expect(")")?;
                            return Ok(ItemType::AnyFunction);
                        }
                        let mut params = vec![];
                        if !self.sym(")")? {
                            loop {
                                params.push(self.sequence_type()?);
                                if self.sym(")")? {
                                    break;
                                }
                                self.expect(",")?;
                            }
                        }
                        self.expect_kw("as")?;
                        let ret = self.sequence_type()?;
                        return Ok(ItemType::Function(Rc::new(FuncType { params, ret })));
                    }
                    "map" => {
                        self.expect("(")?;
                        if self.sym("*")? {
                            self.expect(")")?;
                            return Ok(ItemType::AnyMap);
                        }
                        let kn = self
                            .lex_qname()?
                            .ok_or_else(|| XError::new("XPST0003", "Expected key type"))?;
                        let kq = self.resolve_lex(&kn, None)?;
                        let kt = self.atomic_type_name(&kq, false)?;
                        self.expect(",")?;
                        let vt = self.sequence_type()?;
                        self.expect(")")?;
                        return Ok(ItemType::Map(kt, Box::new(vt)));
                    }
                    "array" => {
                        self.expect("(")?;
                        if self.sym("*")? {
                            self.expect(")")?;
                            return Ok(ItemType::AnyArray);
                        }
                        let t = self.sequence_type()?;
                        self.expect(")")?;
                        return Ok(ItemType::Array(Box::new(t)));
                    }
                    "empty-sequence" => return perr("empty-sequence() is not an item type"),
                    _ => {
                        if let Some(k) = self.kind_test_after_name(l)? {
                            return Ok(ItemType::Kind(k));
                        }
                        self.pos = save;
                        return perr(format!("Unknown item type '{}'", l));
                    }
                }
            }
        }
        let q = self.resolve_lex(&n, None)?;
        if q.ns_str() == XS {
            if let Some(t) = AT::from_local(&q.local) {
                if matches!(
                    t,
                    AT::NMTOKENS
                        | AT::IDREFS
                        | AT::ENTITIES
                        | AT::AnySimpleType
                        | AT::AnyType
                        | AT::Untyped_
                ) {
                    return Err(XError::new(
                        "XPST0051",
                        format!("{} is not an atomic type", q.lexical()),
                    ));
                }
                if t == AT::Error {
                    return Ok(ItemType::Choice(vec![]));
                }
                return Ok(ItemType::Atomic(t));
            }
        }
        Err(XError::new(
            "XPST0051",
            format!("Unknown atomic type {}", q.lexical()),
        ))
    }
}

#[derive(Debug, Clone)]
pub enum LexName {
    Local(String),
    Pfx(String, String),
    Uri(String, String),
    PfxWild(String),
    UriWild(String),
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Rewrite E//step into E/descendant::step where safe.
fn optimize_dslash(l: Expr, dos: Expr, r: Expr) -> Expr {
    if let Expr::Step(Axis::Child, t, preds) = &r {
        if preds.is_empty() || preds.iter().all(is_non_positional) {
            return Expr::Path(
                Box::new(l),
                Box::new(Expr::Step(Axis::Descendant, t.clone(), preds.clone())),
            );
        }
    }
    if let Expr::Step(Axis::Attribute, _, preds) = &r {
        if preds.is_empty() {
            return Expr::Path(
                Box::new(Expr::Path(
                    Box::new(l),
                    Box::new(Expr::Step(
                        Axis::DescendantOrSelf,
                        NodeTest::Kind(KindTest::AnyKind),
                        vec![],
                    )),
                )),
                Box::new(r),
            );
        }
    }
    Expr::Path(
        Box::new(Expr::Path(Box::new(l), Box::new(dos))),
        Box::new(r),
    )
}

/// A predicate that is certainly boolean-valued and does not depend on position/last.
pub fn is_non_positional(e: &Expr) -> bool {
    match e {
        Expr::GeneralComp(_, a, b) | Expr::ValueComp(_, a, b) => {
            !uses_position(a) && !uses_position(b)
        }
        Expr::And(a, b) | Expr::Or(a, b) => !uses_position(a) && !uses_position(b),
        Expr::Step(..) | Expr::Path(..) => !uses_position(e),
        Expr::Call(FnTarget::Builtin(b), args) => {
            matches!(
                &*b.name.local,
                "not"
                    | "exists"
                    | "empty"
                    | "boolean"
                    | "contains"
                    | "starts-with"
                    | "ends-with"
                    | "matches"
            ) && args.iter().all(|a| !uses_position(a))
        }
        _ => false,
    }
}

pub fn uses_position(e: &Expr) -> bool {
    match e {
        Expr::Call(FnTarget::Builtin(b), args) => {
            matches!(&*b.name.local, "position" | "last") && b.name.ns_str() == FN_NS
                || args.iter().any(uses_position)
        }
        Expr::Call(_, args) => args.iter().any(uses_position),
        Expr::Step(_, _, _) => false,
        Expr::Path(a, _) => uses_position(a),
        Expr::Filter(a, _) => uses_position(a),
        Expr::GeneralComp(_, a, b)
        | Expr::ValueComp(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b)
        | Expr::Arith(_, a, b)
        | Expr::Range(a, b) => uses_position(a) || uses_position(b),
        Expr::Literal(_) | Expr::Var(_) | Expr::Global(_) | Expr::ContextItem | Expr::Root => false,
        Expr::Concat(v) | Expr::Seq(v) => v.iter().any(uses_position),
        Expr::Neg(a) | Expr::Plus(a) => uses_position(a),
        _ => true,
    }
}

pub fn builtin_name(b: &BuiltinDef) -> &QName {
    &b.name
}
