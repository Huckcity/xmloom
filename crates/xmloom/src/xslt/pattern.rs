//! XSLT patterns: parsed with the XPath parser, matched right-to-left.

use crate::error::*;
use crate::xdm::item::*;
use crate::xdm::types::*;
use crate::xml::tree::*;
use crate::xpath::ast::*;
use crate::xpath::eval::*;
use crate::xpath::parser::*;

#[derive(Clone, Debug)]
pub struct Pattern {
    pub expr: Expr,
    pub text: String,
}

/// Validate that an expression is a legal pattern (XTSE0340)
fn validate(e: &Expr, top: bool) -> XResult<()> {
    let bad = || Err(XError::new("XTSE0340", "Invalid pattern"));
    match e {
        Expr::Union(a, b) | Expr::Intersect(a, b) | Expr::Except(a, b) => {
            validate(a, true)?;
            validate(b, true)
        }
        Expr::Root => Ok(()),
        Expr::ContextItem if top => Ok(()),
        Expr::Path(a, b) => {
            validate_left(a)?;
            validate_step(b)
        }
        Expr::Step(..) => validate_step(e),
        Expr::Filter(base, _) => match &**base {
            Expr::ContextItem if top => Ok(()),
            Expr::Union(..)
            | Expr::Intersect(..)
            | Expr::Except(..)
            | Expr::Step(..)
            | Expr::Path(..) => validate(base, true),
            Expr::Var(_) | Expr::Global(_) | Expr::Call(..) => validate_left(base),
            _ => bad(),
        },
        Expr::Var(_) | Expr::Global(_) | Expr::Call(..) => validate_left(e),
        _ => bad(),
    }
}

fn validate_step(e: &Expr) -> XResult<()> {
    match e {
        Expr::Step(axis, _, _) => match axis {
            Axis::Child
            | Axis::Descendant
            | Axis::Attribute
            | Axis::SelfAxis
            | Axis::DescendantOrSelf
            | Axis::Namespace => Ok(()),
            _ => Err(XError::new("XTSE0340", "Invalid axis in pattern")),
        },
        Expr::Filter(base, _) => validate(base, false),
        Expr::Path(a, b) => {
            validate_left(a)?;
            validate_step(b)
        }
        _ => Err(XError::new("XTSE0340", "Invalid step in pattern")),
    }
}

fn validate_left(e: &Expr) -> XResult<()> {
    match e {
        Expr::Root => Ok(()),
        Expr::Var(_) | Expr::Global(_) => Ok(()),
        Expr::Call(FnTarget::Builtin(b), args) => {
            let n = &*b.name.local;
            if b.name.ns_str() == FN_NS
                && matches!(n, "id" | "element-with-id" | "key" | "doc" | "root")
            {
                for a in args {
                    if !matches!(a, Expr::Literal(_) | Expr::Var(_) | Expr::Global(_)) {
                        return Err(XError::new(
                            "XTSE0340",
                            "Pattern function arguments must be literals or variable references",
                        ));
                    }
                }
                Ok(())
            } else {
                Err(XError::new(
                    "XTSE0340",
                    "Function not allowed at the start of a pattern",
                ))
            }
        }
        Expr::Filter(base, _) => validate_left(base).or_else(|_| validate(base, false)),
        Expr::Path(a, b) => {
            validate_left(a)?;
            validate_step(b)
        }
        Expr::Union(..) | Expr::Intersect(..) | Expr::Except(..) => validate(e, true),
        _ => validate_step(e),
    }
}

pub fn compile_pattern(src: &str, sc: &StaticContext, scope: &mut VarScope) -> XResult<Pattern> {
    let t = src.trim();
    if t.is_empty() {
        return Err(XError::new("XTSE0340", "Empty pattern"));
    }
    let e = parse_xpath(t, sc, scope).map_err(|e| {
        if e.is("XPST0003") {
            XError::new("XTSE0340", format!("Invalid pattern '{}': {}", src, e.msg))
        } else {
            e
        }
    })?;
    validate(&e, true)?;
    Ok(Pattern {
        expr: left_deep(e),
        text: src.to_string(),
    })
}

/// Re-associate path expressions into left-deep form: a/(b/c) -> (a/b)/c
pub fn left_deep(e: Expr) -> Expr {
    match e {
        Expr::Path(l, r) => {
            let l = left_deep(*l);
            match left_deep(*r) {
                Expr::Path(a, b) => left_deep(Expr::Path(Box::new(Expr::Path(Box::new(l), a)), b)),
                r => Expr::Path(Box::new(l), Box::new(r)),
            }
        }
        Expr::Union(a, b) => Expr::Union(Box::new(left_deep(*a)), Box::new(left_deep(*b))),
        Expr::Intersect(a, b) => Expr::Intersect(Box::new(left_deep(*a)), Box::new(left_deep(*b))),
        Expr::Except(a, b) => Expr::Except(Box::new(left_deep(*a)), Box::new(left_deep(*b))),
        Expr::Filter(b, p) => Expr::Filter(Box::new(left_deep(*b)), p),
        other => other,
    }
}

/// Default priority for a single (non-union) pattern alternative
pub fn default_priority(e: &Expr) -> f64 {
    match e {
        Expr::Root => -0.5,
        Expr::Step(axis, test, preds) if preds.is_empty() => {
            let _ = axis;
            match test {
                NodeTest::Name(NameTest::Name(_)) => 0.0,
                NodeTest::Name(NameTest::AnyLocal(_)) | NodeTest::Name(NameTest::AnyNs(_)) => -0.25,
                NodeTest::Name(NameTest::Any) => -0.5,
                NodeTest::Kind(k) => match k {
                    KindTest::PI(Some(_)) => 0.0,
                    KindTest::Element(Some(NameTest::Name(_)), None, _)
                    | KindTest::Attribute(Some(NameTest::Name(_)), None) => 0.0,
                    KindTest::Element(Some(NameTest::Name(_)), Some(_), _)
                    | KindTest::Attribute(Some(NameTest::Name(_)), Some(_)) => 0.25,
                    KindTest::Element(_, Some(_), _) | KindTest::Attribute(_, Some(_)) => 0.0,
                    KindTest::SchemaElement(_) | KindTest::SchemaAttribute(_) => 0.25,
                    KindTest::Document(Some(inner)) => match &**inner {
                        KindTest::Element(Some(NameTest::Name(_)), None, _) => 0.0,
                        KindTest::Element(Some(NameTest::Name(_)), Some(_), _) => 0.25,
                        KindTest::Element(_, Some(_), _) => 0.0,
                        KindTest::SchemaElement(_) => 0.25,
                        _ => -0.5,
                    },
                    _ => -0.5,
                },
            }
        }
        Expr::Filter(base, preds) if matches!(**base, Expr::ContextItem) => {
            if preds.is_empty() {
                -1.0
            } else {
                1.0
            }
        }
        Expr::ContextItem => -1.0,
        _ => 0.5,
    }
}

/// Split a pattern into union alternatives
pub fn alternatives(e: &Expr) -> Vec<Expr> {
    match e {
        Expr::Union(a, b) => {
            let mut v = alternatives(a);
            v.extend(alternatives(b));
            v
        }
        Expr::Filter(base, preds) if preds.is_empty() => alternatives(base),
        Expr::Filter(base, preds)
            if matches!(**base, Expr::Union(..)) && preds.iter().all(is_non_positional) =>
        {
            alternatives(base)
                .into_iter()
                .map(|a| Expr::Filter(Box::new(a), preds.clone()))
                .collect()
        }
        other => vec![other.clone()],
    }
}

/// Node kind/name index hint for a pattern alternative: (kind, local name)
pub fn index_hint(e: &Expr) -> Option<(NodeKind, Option<std::rc::Rc<str>>)> {
    match e {
        Expr::Root => Some((NodeKind::Document, None)),
        Expr::Step(axis, test, _) => step_hint(*axis, test),
        Expr::Path(_, b) => index_hint(b),
        Expr::Filter(base, _) if !matches!(**base, Expr::ContextItem) => index_hint(base),
        _ => None,
    }
}

fn step_hint(axis: Axis, test: &NodeTest) -> Option<(NodeKind, Option<std::rc::Rc<str>>)> {
    let principal = match axis {
        Axis::Attribute => NodeKind::Attribute,
        Axis::Namespace => NodeKind::Namespace,
        _ => NodeKind::Element,
    };
    match test {
        NodeTest::Name(NameTest::Name(q)) => Some((principal, Some(q.local.clone()))),
        NodeTest::Name(_) => Some((principal, None)),
        NodeTest::Kind(k) => match k {
            KindTest::Element(Some(NameTest::Name(q)), _, _) => {
                Some((NodeKind::Element, Some(q.local.clone())))
            }
            KindTest::Element(..) => Some((NodeKind::Element, None)),
            KindTest::Attribute(Some(NameTest::Name(q)), _) => {
                Some((NodeKind::Attribute, Some(q.local.clone())))
            }
            KindTest::Attribute(..) => Some((NodeKind::Attribute, None)),
            KindTest::Text => Some((NodeKind::Text, None)),
            KindTest::Comment => Some((NodeKind::Comment, None)),
            KindTest::PI(_) => Some((NodeKind::PI, None)),
            KindTest::Document(_) => Some((NodeKind::Document, None)),
            KindTest::Namespace => Some((NodeKind::Namespace, None)),
            _ => None,
        },
    }
}

fn node_test_ok(n: &NodeRef, axis: Axis, test: &NodeTest) -> bool {
    let k = n.kind();
    match test {
        NodeTest::Kind(KindTest::AnyKind) => match axis {
            Axis::Attribute => k == NodeKind::Attribute,
            Axis::Namespace => k == NodeKind::Namespace,
            Axis::SelfAxis | Axis::DescendantOrSelf => true,
            _ => !matches!(
                k,
                NodeKind::Attribute | NodeKind::Namespace | NodeKind::Document
            ),
        },
        NodeTest::Kind(KindTest::Document(_)) => {
            matches!(axis, Axis::Child | Axis::SelfAxis | Axis::DescendantOrSelf)
                && match test {
                    NodeTest::Kind(kt) => kt.matches(n),
                    _ => false,
                }
        }
        NodeTest::Kind(kt) => {
            if !kt.matches(n) {
                return false;
            }
            match axis {
                Axis::Attribute => k == NodeKind::Attribute,
                Axis::Namespace => k == NodeKind::Namespace,
                Axis::Child | Axis::Descendant => !matches!(
                    k,
                    NodeKind::Attribute | NodeKind::Namespace | NodeKind::Document
                ),
                _ => true,
            }
        }
        NodeTest::Name(nt) => {
            let principal = match axis {
                Axis::Attribute => NodeKind::Attribute,
                Axis::Namespace => NodeKind::Namespace,
                _ => NodeKind::Element,
            };
            if k != principal {
                return false;
            }
            if principal == NodeKind::Namespace {
                return match nt {
                    NameTest::Any => true,
                    NameTest::Name(q) => q.ns.is_none() && n.local_name() == q.local,
                    _ => false,
                };
            }
            nt.matches(n.name_ref())
        }
    }
}

/// Does `item` match the pattern expression?
pub fn matches(ctx: &mut Ctx, e: &Expr, item: &Item) -> XResult<bool> {
    match e {
        Expr::ContextItem => Ok(true),
        Expr::Union(a, b) => Ok(matches(ctx, a, item)? || matches(ctx, b, item)?),
        Expr::Intersect(a, b) => Ok(matches(ctx, a, item)? && matches(ctx, b, item)?),
        Expr::Except(a, b) => Ok(matches(ctx, a, item)? && !matches(ctx, b, item)?),
        Expr::Filter(base, preds) if matches!(**base, Expr::ContextItem) => {
            // predicate pattern: any item
            let saved = ctx.focus.replace(Focus {
                item: item.clone(),
                pos: 1,
                size: 1,
            });
            let mut ok = true;
            for p in preds {
                let r = ctx.eval(p);
                match r {
                    Ok(v) => {
                        let t =
                            if v.len() == 1 && matches!(&v[0], Item::Atomic(a) if a.is_numeric()) {
                                match &v[0] {
                                    Item::Atomic(a) => a.to_f64() == 1.0,
                                    _ => false,
                                }
                            } else {
                                match ebv_seq(&v) {
                                    Ok(b) => b,
                                    Err(e) => {
                                        ctx.focus = saved;
                                        return Err(e);
                                    }
                                }
                            };
                        if !t {
                            ok = false;
                            break;
                        }
                    }
                    Err(e) => {
                        ctx.focus = saved;
                        return Err(e);
                    }
                }
            }
            ctx.focus = saved;
            Ok(ok)
        }
        Expr::Filter(base, preds) if preds.is_empty() => matches(ctx, base, item),
        _ => {
            let n = match item {
                Item::Node(n) => n,
                _ => return Ok(false),
            };
            match_node(ctx, e, n)
        }
    }
}

fn match_node(ctx: &mut Ctx, e: &Expr, n: &NodeRef) -> XResult<bool> {
    match e {
        Expr::Root => Ok(n.kind() == NodeKind::Document),
        Expr::Union(..) | Expr::Intersect(..) | Expr::Except(..) => {
            matches(ctx, e, &Item::Node(n.clone()))
        }
        Expr::Step(axis, test, preds) => {
            if !node_test_ok(n, *axis, test) {
                return Ok(false);
            }
            if preds.is_empty() {
                return Ok(true);
            }
            let origin = match axis {
                Axis::SelfAxis => Some(n.clone()),
                _ => n.parent(),
            };
            check_preds(ctx, n, origin.as_ref(), *axis, test, preds)
        }
        Expr::Path(left, right) => {
            let (axis, test, preds) = match &**right {
                Expr::Step(a, t, p) => (*a, t, p),
                Expr::Filter(base, preds) => {
                    // (a|b)[pred] style step on the right: match base then preds positional within base
                    if !match_node(ctx, &Expr::Path(left.clone(), base.clone()), n)? {
                        return Ok(false);
                    }
                    let saved = ctx.focus.replace(Focus {
                        item: Item::Node(n.clone()),
                        pos: 1,
                        size: 1,
                    });
                    let mut ok = true;
                    for p in preds {
                        let v = ctx.eval(p);
                        let v = match v {
                            Ok(v) => v,
                            Err(e) => {
                                ctx.focus = saved;
                                return Err(e);
                            }
                        };
                        if !ebv_seq(&v).unwrap_or(false) {
                            ok = false;
                        }
                    }
                    ctx.focus = saved;
                    return Ok(ok);
                }
                Expr::Path(..) => {
                    // left/(path) - flatten
                    return fallback(ctx, e, n);
                }
                _ => return fallback(ctx, e, n),
            };
            if !node_test_ok(n, axis, test) {
                return Ok(false);
            }
            let origins: Vec<NodeRef> = match axis {
                Axis::Child | Axis::Attribute | Axis::Namespace => n.parent().into_iter().collect(),
                Axis::Descendant => {
                    let mut v = vec![];
                    let mut c = n.parent();
                    while let Some(p) = c {
                        c = p.parent();
                        v.push(p);
                    }
                    v
                }
                Axis::DescendantOrSelf => {
                    let mut v = vec![n.clone()];
                    let mut c = n.parent();
                    while let Some(p) = c {
                        c = p.parent();
                        v.push(p);
                    }
                    v
                }
                Axis::SelfAxis => vec![n.clone()],
                _ => return Err(XError::new("XTSE0340", "Invalid axis in pattern")),
            };
            for o in origins {
                if match_left(ctx, left, &o)?
                    && (preds.is_empty() || check_preds(ctx, n, Some(&o), axis, test, preds)?)
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Expr::Filter(base, preds)
            if !matches!(**base, Expr::Var(_) | Expr::Global(_) | Expr::Call(..))
                && preds.iter().all(is_non_positional) =>
        {
            if !match_node(ctx, base, n)? {
                return Ok(false);
            }
            check_preds(
                ctx,
                n,
                None,
                Axis::SelfAxis,
                &NodeTest::Kind(KindTest::AnyKind),
                preds,
            )
        }
        Expr::Filter(base, preds)
            if !matches!(**base, Expr::Var(_) | Expr::Global(_) | Expr::Call(..))
                && preds.iter().all(|p| !uses_position(p)) =>
        {
            // predicates that turn out to be non-numeric at runtime are position-independent
            if !match_node(ctx, base, n)? {
                return Ok(false);
            }
            let saved = ctx.focus.replace(Focus {
                item: Item::Node(n.clone()),
                pos: 1,
                size: 1,
            });
            let mut verdict = Some(true);
            for p in preds {
                match ctx.eval(p) {
                    Ok(v) => {
                        if v.len() == 1 && matches!(&v[0], Item::Atomic(a) if a.is_numeric()) {
                            verdict = None;
                            break;
                        }
                        match ebv_seq(&v) {
                            Ok(true) => {}
                            Ok(false) => {
                                verdict = Some(false);
                                break;
                            }
                            Err(e) => {
                                ctx.focus = saved;
                                return Err(e);
                            }
                        }
                    }
                    Err(e) => {
                        ctx.focus = saved;
                        return Err(e);
                    }
                }
            }
            ctx.focus = saved;
            match verdict {
                Some(b) => Ok(b),
                None => fallback(ctx, e, n),
            }
        }
        Expr::Filter(base, preds) => {
            // e.g. (a|b)[1] or $x[1]: fallback to evaluation
            let _ = (base, preds);
            fallback(ctx, e, n)
        }
        Expr::Var(_) | Expr::Global(_) | Expr::Call(..) => fallback(ctx, e, n),
        _ => fallback(ctx, e, n),
    }
}

/// Does `o` match the left part of a path pattern?
fn match_left(ctx: &mut Ctx, left: &Expr, o: &NodeRef) -> XResult<bool> {
    match left {
        Expr::Root => Ok(o.kind() == NodeKind::Document),
        Expr::Var(_) | Expr::Global(_) | Expr::Call(..) | Expr::Filter(..) => {
            // anchor: evaluate with context = root(o)
            let saved = ctx.focus.replace(Focus {
                item: Item::Node(o.root()),
                pos: 1,
                size: 1,
            });
            let r = ctx.eval(left);
            ctx.focus = saved;
            let v = r?;
            Ok(v.iter().any(|i| matches!(i, Item::Node(x) if x == o)))
        }
        _ => match_node(ctx, left, o),
    }
}

fn check_preds(
    ctx: &mut Ctx,
    n: &NodeRef,
    origin: Option<&NodeRef>,
    axis: Axis,
    test: &NodeTest,
    preds: &[Expr],
) -> XResult<bool> {
    let positional = preds.iter().any(|p| !is_non_positional(p));
    if !positional {
        let saved = ctx.focus.replace(Focus {
            item: Item::Node(n.clone()),
            pos: 1,
            size: 1,
        });
        for p in preds {
            let r = ctx.eval(p);
            let v = match r {
                Ok(v) => v,
                Err(e) => {
                    ctx.focus = saved;
                    return Err(e);
                }
            };
            match ebv_seq(&v) {
                Ok(true) => {}
                Ok(false) => {
                    ctx.focus = saved;
                    return Ok(false);
                }
                Err(e) => {
                    ctx.focus = saved;
                    return Err(e);
                }
            }
        }
        ctx.focus = saved;
        return Ok(true);
    }
    let cands: Vec<NodeRef> = match origin {
        Some(o) => {
            let ax = match axis {
                Axis::Child | Axis::Attribute | Axis::Namespace | Axis::SelfAxis => axis,
                Axis::Descendant => Axis::Descendant,
                Axis::DescendantOrSelf => Axis::DescendantOrSelf,
                a => a,
            };
            axis_nodes(o, ax, test)
        }
        None => vec![n.clone()],
    };
    let kept = ctx.apply_node_preds(cands, preds)?;
    Ok(kept.iter().any(|x| x == n))
}

fn fallback(ctx: &mut Ctx, e: &Expr, n: &NodeRef) -> XResult<bool> {
    // Evaluate the pattern as an expression from the root and test membership.
    let root = n.root();
    let saved = ctx.focus.replace(Focus {
        item: Item::Node(root.clone()),
        pos: 1,
        size: 1,
    });
    let r = ctx.eval(e);
    let mut found = match &r {
        Ok(v) => v.iter().any(|i| matches!(i, Item::Node(x) if x == n)),
        Err(_) => false,
    };
    if !found {
        // relative patterns: try evaluating with each ancestor as context
        let mut cur = n.parent();
        while let Some(p) = cur {
            ctx.focus = Some(Focus {
                item: Item::Node(p.clone()),
                pos: 1,
                size: 1,
            });
            if let Ok(v) = ctx.eval(e) {
                if v.iter().any(|i| matches!(i, Item::Node(x) if x == n)) {
                    found = true;
                    break;
                }
            }
            cur = p.parent();
        }
    }
    ctx.focus = saved;
    if let Err(err) = r {
        if !found && !err.is("XPDY0050") && !err.is("XPTY0020") {
            return Err(err);
        }
    }
    Ok(found)
}
