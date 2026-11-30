//! Higher-order functions, maps and arrays.

use super::eval::*;
use super::func::*;
use super::lib::get_collation;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::compare::*;
use crate::xdm::item::*;
use crate::xml::tree::QName;
use std::cmp::Ordering;
use std::rc::Rc;

fn fitem(a: &[Seq], i: usize) -> Item {
    a[i][0].clone()
}

fn map_arg(a: &[Seq], i: usize) -> Rc<XMap> {
    match &a[i][0] {
        Item::Map(m) => m.clone(),
        _ => unreachable!(),
    }
}

fn arr_arg(a: &[Seq], i: usize) -> Rc<XArray> {
    match &a[i][0] {
        Item::Array(m) => m.clone(),
        _ => unreachable!(),
    }
}

fn arr(members: Vec<Seq>) -> XResult<Seq> {
    Ok(vec![Item::Array(Rc::new(XArray { members }))])
}

fn map(m: XMap) -> XResult<Seq> {
    Ok(vec![Item::Map(Rc::new(m))])
}

fn idx(a: &[Seq], i: usize, len: usize, allow_end: bool) -> XResult<usize> {
    let v = arg_int(a, i).unwrap_or(0);
    let max = if allow_end { len + 1 } else { len } as i128;
    if v < 1 || v > max {
        return Err(XError::new(
            "FOAY0001",
            format!("Array index {} out of bounds (1..{})", v, len),
        ));
    }
    Ok(v as usize - 1)
}

pub fn register(r: &mut Reg) {
    r.f(
        "fn:for-each($s as item()*, $f as function(item()) as item()*) as item()*",
        |c, a| {
            let f = fitem(a, 1);
            let mut out = vec![];
            for it in &a[0] {
                out.extend(c.call_item(&f, vec![vec![it.clone()]])?);
            }
            Ok(out)
        },
    );
    r.f(
        "fn:filter($s as item()*, $f as function(item()) as xs:boolean) as item()*",
        |c, a| {
            let f = fitem(a, 1);
            let mut out = vec![];
            for it in &a[0] {
                let r = c.call_item(&f, vec![vec![it.clone()]])?;
                match r.as_slice() {
                    [Item::Atomic(Atomic::Boolean(true))] => out.push(it.clone()),
                    [Item::Atomic(Atomic::Boolean(false))] => {}
                    _ => {
                        return Err(XError::new(
                            "XPTY0004",
                            "fn:filter predicate must return a single boolean",
                        ))
                    }
                }
            }
            Ok(out)
        },
    );
    r.f("fn:fold-left($s as item()*, $zero as item()*, $f as function(item()*, item()) as item()*) as item()*", |c, a| {
        let f = fitem(a, 2);
        let mut acc = a[1].clone();
        for it in &a[0] {
            acc = c.call_item(&f, vec![acc, vec![it.clone()]])?;
        }
        Ok(acc)
    });
    r.f("fn:fold-right($s as item()*, $zero as item()*, $f as function(item(), item()*) as item()*) as item()*", |c, a| {
        let f = fitem(a, 2);
        let mut acc = a[1].clone();
        for it in a[0].iter().rev() {
            acc = c.call_item(&f, vec![vec![it.clone()], acc])?;
        }
        Ok(acc)
    });
    r.f("fn:for-each-pair($a as item()*, $b as item()*, $f as function(item(), item()) as item()*) as item()*", |c, a| {
        let f = fitem(a, 2);
        let mut out = vec![];
        for (x, y) in a[0].iter().zip(a[1].iter()) {
            out.extend(c.call_item(&f, vec![vec![x.clone()], vec![y.clone()]])?);
        }
        Ok(out)
    });
    r.f("fn:sort($s as item()*) as item()*", |c, a| {
        sort_fn(c, &a[0], None, None)
    });
    r.f(
        "fn:sort($s as item()*, $coll as xs:string?) as item()*",
        |c, a| {
            let coll = arg_opt_str(a, 1);
            let coll = match coll {
                Some(u) => Some(get_collation(c, Some(&u))?),
                None => None,
            };
            sort_fn(c, &a[0], coll, None)
        },
    );
    r.f("fn:sort($s as item()*, $coll as xs:string?, $key as function(item()) as xs:anyAtomicType*) as item()*", |c, a| {
        let coll = match arg_opt_str(a, 1) {
            Some(u) => Some(get_collation(c, Some(&u))?),
            None => None,
        };
        sort_fn(c, &a[0], coll, Some(fitem(a, 2)))
    });
    r.f(
        "fn:apply($f as function(*), $args as array(*)) as item()*",
        |c, a| {
            let f = fitem(a, 0);
            let args = arr_arg(a, 1);
            if function_arity(&f) != args.members.len() {
                return Err(XError::new(
                    "FOAP0001",
                    format!(
                        "fn:apply: function arity {} does not match {} arguments",
                        function_arity(&f),
                        args.members.len()
                    ),
                ));
            }
            c.call_item(&f, args.members.clone())
        },
    );
    r.f(
        "fn:function-lookup($name as xs:QName, $arity as xs:integer) as function(*)?",
        |c, a| {
            let q = match arg_atomic(a, 0) {
                Some(Atomic::QName(q)) => q.clone(),
                _ => return none(),
            };
            let ar = arg_int(a, 1).unwrap_or(0);
            if ar < 0 {
                return none();
            }
            let ar = ar as usize;
            if q.ns_str() == XS {
                if ar == 1 {
                    if let Some(t) = AT::from_local(&q.local) {
                        if (t.is_atomic() && !t.is_abstract()
                            || t == AT::Numeric
                            || matches!(t, AT::NMTOKENS | AT::IDREFS | AT::ENTITIES))
                            && t != AT::Notation
                        {
                            let d = constructor_def(t);
                            return Ok(vec![Item::Function(Rc::new(
                                super::func::Function::builtin(d, 1, None),
                            ))]);
                        }
                    }
                }
                return none();
            }
            if let Some(i) = crate::xslt::exec::lookup_user_function(c, &q, ar) {
                return Ok(vec![Item::Function(Rc::new(
                    crate::xslt::exec::user_function_item(c, i)?,
                ))]);
            }
            match lookup_builtin(&q, ar) {
                Some(b) if !b.xslt_only || c.xslt.is_some() || c.env.xslt_functions.get() => {
                    let focus = if b.focus { c.focus.clone() } else { None };
                    Ok(vec![Item::Function(Rc::new(
                        super::func::Function::builtin(b, ar, focus),
                    ))])
                }
                _ => none(),
            }
        },
    )
    .focus = true;
    r.f(
        "fn:function-name($f as function(*)) as xs:QName?",
        |_, a| match &a[0][0] {
            Item::Function(f) => Ok(f
                .name
                .clone()
                .map(|q| Item::Atomic(Atomic::QName(q)))
                .into_iter()
                .collect()),
            _ => none(),
        },
    );
    r.f(
        "fn:function-arity($f as function(*)) as xs:integer",
        |_, a| Ok(vec![Item::int(function_arity(&a[0][0]) as i128)]),
    );

    // ---------------- maps ----------------
    r.f("map:merge($maps as map(*)*) as map(*)", |_, a| {
        merge(&a[0], None)
    });
    r.f(
        "map:merge($maps as map(*)*, $options as map(*)) as map(*)",
        |_, a| merge(&a[0], Some(map_arg(a, 1))),
    );
    r.f("map:size($m as map(*)) as xs:integer", |_, a| {
        Ok(vec![Item::int(map_arg(a, 0).len() as i128)])
    });
    r.f("map:keys($m as map(*)) as xs:anyAtomicType*", |_, a| {
        Ok(map_arg(a, 0)
            .entries
            .iter()
            .map(|(k, _)| Item::Atomic(k.clone()))
            .collect())
    });
    r.f(
        "map:contains($m as map(*), $k as xs:anyAtomicType) as xs:boolean",
        |_, a| b(map_arg(a, 0).contains(arg_atomic(a, 1).unwrap())),
    );
    r.f(
        "map:get($m as map(*), $k as xs:anyAtomicType) as item()*",
        |_, a| {
            Ok(map_arg(a, 0)
                .get(arg_atomic(a, 1).unwrap())
                .cloned()
                .unwrap_or_default())
        },
    );
    r.f(
        "map:find($in as item()*, $k as xs:anyAtomicType) as array(*)",
        |_, a| {
            let k = arg_atomic(a, 1).unwrap().clone();
            let mut out = vec![];
            fn walk(i: &Item, k: &Atomic, out: &mut Vec<Seq>) {
                match i {
                    Item::Map(m) => {
                        if let Some(v) = m.get(k) {
                            out.push(v.clone());
                        }
                        for (_, v) in &m.entries {
                            for x in v {
                                walk(x, k, out);
                            }
                        }
                    }
                    Item::Array(a) => {
                        for m in &a.members {
                            for x in m {
                                walk(x, k, out);
                            }
                        }
                    }
                    _ => {}
                }
            }
            for i in &a[0] {
                walk(i, &k, &mut out);
            }
            arr(out)
        },
    );
    r.f(
        "map:put($m as map(*), $k as xs:anyAtomicType, $v as item()*) as map(*)",
        |_, a| {
            let mut m = (*map_arg(a, 0)).clone();
            m.insert(arg_atomic(a, 1).unwrap().clone(), a[2].clone());
            map(m)
        },
    );
    r.f(
        "map:entry($k as xs:anyAtomicType, $v as item()*) as map(*)",
        |_, a| {
            let mut m = XMap::new();
            m.insert(arg_atomic(a, 0).unwrap().clone(), a[1].clone());
            map(m)
        },
    );
    r.f(
        "map:remove($m as map(*), $k as xs:anyAtomicType*) as map(*)",
        |_, a| {
            let mut m = (*map_arg(a, 0)).clone();
            for k in &a[1] {
                if let Item::Atomic(k) = k {
                    m.remove(k);
                }
            }
            map(m)
        },
    );
    r.f("map:for-each($m as map(*), $f as function(xs:anyAtomicType, item()*) as item()*) as item()*", |c, a| {
        let m = map_arg(a, 0);
        let f = fitem(a, 1);
        let mut out = vec![];
        for (k, v) in &m.entries {
            out.extend(c.call_item(&f, vec![vec![Item::Atomic(k.clone())], v.clone()])?);
        }
        Ok(out)
    });

    // ---------------- arrays ----------------
    r.f("array:size($a as array(*)) as xs:integer", |_, a| {
        Ok(vec![Item::int(arr_arg(a, 0).members.len() as i128)])
    });
    r.f(
        "array:get($a as array(*), $i as xs:integer) as item()*",
        |_, a| {
            let ar = arr_arg(a, 0);
            let i = idx(a, 1, ar.members.len(), false)?;
            Ok(ar.members[i].clone())
        },
    );
    r.f(
        "array:put($a as array(*), $i as xs:integer, $v as item()*) as array(*)",
        |_, a| {
            let ar = arr_arg(a, 0);
            let i = idx(a, 1, ar.members.len(), false)?;
            let mut m = ar.members.clone();
            m[i] = a[2].clone();
            arr(m)
        },
    );
    r.f(
        "array:append($a as array(*), $v as item()*) as array(*)",
        |_, a| {
            let mut m = arr_arg(a, 0).members.clone();
            m.push(a[1].clone());
            arr(m)
        },
    );
    r.f(
        "array:subarray($a as array(*), $start as xs:integer) as array(*)",
        |_, a| {
            let ar = arr_arg(a, 0);
            let s = idx(a, 1, ar.members.len(), true)?;
            arr(ar.members[s..].to_vec())
        },
    );
    r.f(
        "array:subarray($a as array(*), $start as xs:integer, $len as xs:integer) as array(*)",
        |_, a| {
            let ar = arr_arg(a, 0);
            let s = idx(a, 1, ar.members.len(), true)?;
            let l = arg_int(a, 2).unwrap_or(0);
            if l < 0 {
                return Err(XError::new("FOAY0002", "Negative length in array:subarray"));
            }
            let l = l as usize;
            if s + l > ar.members.len() {
                return Err(XError::new("FOAY0001", "array:subarray out of bounds"));
            }
            arr(ar.members[s..s + l].to_vec())
        },
    );
    r.f(
        "array:remove($a as array(*), $i as xs:integer*) as array(*)",
        |_, a| {
            let ar = arr_arg(a, 0);
            let mut rm = vec![];
            for i in &a[1] {
                if let Item::Atomic(Atomic::Integer(v, _)) = i {
                    if *v < 1 || *v as usize > ar.members.len() {
                        return Err(XError::new("FOAY0001", "array:remove index out of bounds"));
                    }
                    rm.push(*v as usize - 1);
                }
            }
            arr(ar
                .members
                .iter()
                .enumerate()
                .filter(|(i, _)| !rm.contains(i))
                .map(|(_, m)| m.clone())
                .collect())
        },
    );
    r.f(
        "array:insert-before($a as array(*), $i as xs:integer, $v as item()*) as array(*)",
        |_, a| {
            let ar = arr_arg(a, 0);
            let i = idx(a, 1, ar.members.len(), true)?;
            let mut m = ar.members.clone();
            m.insert(i, a[2].clone());
            arr(m)
        },
    );
    r.f("array:head($a as array(*)) as item()*", |_, a| {
        let ar = arr_arg(a, 0);
        ar.members
            .first()
            .cloned()
            .ok_or_else(|| XError::new("FOAY0001", "array:head of empty array"))
    });
    r.f("array:tail($a as array(*)) as array(*)", |_, a| {
        let ar = arr_arg(a, 0);
        if ar.members.is_empty() {
            return Err(XError::new("FOAY0001", "array:tail of empty array"));
        }
        arr(ar.members[1..].to_vec())
    });
    r.f("array:reverse($a as array(*)) as array(*)", |_, a| {
        let mut m = arr_arg(a, 0).members.clone();
        m.reverse();
        arr(m)
    });
    r.f("array:join($a as array(*)*) as array(*)", |_, a| {
        let mut m = vec![];
        for x in &a[0] {
            if let Item::Array(ar) = x {
                m.extend(ar.members.iter().cloned());
            }
        }
        arr(m)
    });
    r.f(
        "array:for-each($a as array(*), $f as function(item()*) as item()*) as array(*)",
        |c, a| {
            let f = fitem(a, 1);
            let mut m = vec![];
            for x in &arr_arg(a, 0).members {
                m.push(c.call_item(&f, vec![x.clone()])?);
            }
            arr(m)
        },
    );
    r.f(
        "array:filter($a as array(*), $f as function(item()*) as xs:boolean) as array(*)",
        |c, a| {
            let f = fitem(a, 1);
            let mut m = vec![];
            for x in &arr_arg(a, 0).members {
                let r = c.call_item(&f, vec![x.clone()])?;
                match r.as_slice() {
                    [Item::Atomic(Atomic::Boolean(true))] => m.push(x.clone()),
                    [Item::Atomic(Atomic::Boolean(false))] => {}
                    _ => {
                        return Err(XError::new(
                            "XPTY0004",
                            "array:filter predicate must return a single boolean",
                        ))
                    }
                }
            }
            arr(m)
        },
    );
    r.f("array:fold-left($a as array(*), $zero as item()*, $f as function(item()*, item()*) as item()*) as item()*", |c, a| {
        let f = fitem(a, 2);
        let mut acc = a[1].clone();
        for x in &arr_arg(a, 0).members {
            acc = c.call_item(&f, vec![acc, x.clone()])?;
        }
        Ok(acc)
    });
    r.f("array:fold-right($a as array(*), $zero as item()*, $f as function(item()*, item()*) as item()*) as item()*", |c, a| {
        let f = fitem(a, 2);
        let mut acc = a[1].clone();
        for x in arr_arg(a, 0).members.iter().rev() {
            acc = c.call_item(&f, vec![x.clone(), acc])?;
        }
        Ok(acc)
    });
    r.f("array:for-each-pair($a as array(*), $b as array(*), $f as function(item()*, item()*) as item()*) as array(*)", |c, a| {
        let f = fitem(a, 2);
        let mut m = vec![];
        for (x, y) in arr_arg(a, 0).members.iter().zip(arr_arg(a, 1).members.iter()) {
            m.push(c.call_item(&f, vec![x.clone(), y.clone()])?);
        }
        arr(m)
    });
    r.f("array:sort($a as array(*)) as array(*)", |c, a| {
        sort_array(c, a, None, None)
    });
    r.f(
        "array:sort($a as array(*), $coll as xs:string?) as array(*)",
        |c, a| {
            let coll = match arg_opt_str(a, 1) {
                Some(u) => Some(get_collation(c, Some(&u))?),
                None => None,
            };
            sort_array(c, a, coll, None)
        },
    );
    r.f("array:sort($a as array(*), $coll as xs:string?, $key as function(item()*) as xs:anyAtomicType*) as array(*)", |c, a| {
        let coll = match arg_opt_str(a, 1) {
            Some(u) => Some(get_collation(c, Some(&u))?),
            None => None,
        };
        sort_array(c, a, coll, Some(fitem(a, 2)))
    });
    r.f("array:flatten($a as item()*) as item()*", |_, a| {
        fn fl(i: &Item, out: &mut Seq) {
            match i {
                Item::Array(a) => {
                    for m in &a.members {
                        for x in m {
                            fl(x, out);
                        }
                    }
                }
                x => out.push(x.clone()),
            }
        }
        let mut out = vec![];
        for i in &a[0] {
            fl(i, &mut out);
        }
        Ok(out)
    });
}

fn merge(maps: &[Item], opts: Option<Rc<XMap>>) -> XResult<Seq> {
    let mut dup = "use-first".to_string();
    if let Some(o) = opts {
        if let Some(v) = o.get(&Atomic::str("duplicates")) {
            if v.len() != 1 {
                return Err(XError::new("FOJS0005", "Invalid duplicates option"));
            }
            dup = match &v[0] {
                Item::Atomic(Atomic::String(s, _)) | Item::Atomic(Atomic::Untyped(s)) => {
                    s.to_string()
                }
                _ => {
                    return Err(XError::new(
                        "XPTY0004",
                        "duplicates option must be a string",
                    ))
                }
            };
            if !matches!(
                dup.as_str(),
                "use-first" | "use-last" | "combine" | "reject" | "use-any"
            ) {
                return Err(XError::new(
                    "FOJS0005",
                    format!("Invalid duplicates option '{}'", dup),
                ));
            }
        }
    }
    let mut out = XMap::new();
    for m in maps {
        if let Item::Map(m) = m {
            for (k, v) in &m.entries {
                if out.contains(k) {
                    match dup.as_str() {
                        "use-first" | "use-any" => {}
                        "use-last" => {
                            out.remove(k);
                            out.insert(k.clone(), v.clone());
                        }
                        "combine" => {
                            let mut nv = out.get(k).unwrap().clone();
                            nv.extend(v.iter().cloned());
                            out.insert(k.clone(), nv);
                        }
                        _ => {
                            return Err(XError::new(
                                "FOJS0003",
                                format!("Duplicate key '{}' in map:merge", k.to_str()),
                            ))
                        }
                    }
                } else {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
    }
    map(out)
}

pub fn sort_key_compare(
    a: &[Atomic],
    b: &[Atomic],
    coll: &Collation,
    tz: i16,
) -> XResult<Ordering> {
    let cx = CmpCtx {
        collation: coll,
        implicit_tz: tz,
    };
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(x), Some(y)) => {
                let x = untyped_to_string(x.clone());
                let y = untyped_to_string(y.clone());
                let xn = x.is_nan();
                let yn = y.is_nan();
                if xn && yn {
                    continue;
                }
                if xn {
                    return Ok(Ordering::Less);
                }
                if yn {
                    return Ok(Ordering::Greater);
                }
                let o = compare_order(&x, &y, CmpOp::Lt, &cx)?;
                match o {
                    Some(Ordering::Equal) | None => continue,
                    Some(o) => return Ok(o),
                }
            }
        }
    }
    Ok(Ordering::Equal)
}

fn sort_fn(
    c: &mut Ctx,
    items: &[Item],
    coll: Option<Collation>,
    key: Option<Item>,
) -> XResult<Seq> {
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let mut keyed: Vec<(Vec<Atomic>, Item)> = Vec::with_capacity(items.len());
    for it in items {
        let k = match &key {
            Some(f) => atomize(&c.call_item(f, vec![vec![it.clone()]])?)?,
            None => atomize(std::slice::from_ref(it))?,
        };
        keyed.push((k, it.clone()));
    }
    let tz = c.env.implicit_tz;
    let mut err = None;
    // stable merge sort
    keyed.sort_by(|x, y| match sort_key_compare(&x.0, &y.0, &coll, tz) {
        Ok(o) => o,
        Err(e) => {
            if err.is_none() {
                err = Some(e);
            }
            Ordering::Equal
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    Ok(keyed.into_iter().map(|(_, i)| i).collect())
}

fn sort_array(c: &mut Ctx, a: &[Seq], coll: Option<Collation>, key: Option<Item>) -> XResult<Seq> {
    let ar = arr_arg(a, 0);
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let mut keyed: Vec<(Vec<Atomic>, Seq)> = vec![];
    for m in &ar.members {
        let k = match &key {
            Some(f) => atomize(&c.call_item(f, vec![m.clone()])?)?,
            None => atomize(m)?,
        };
        keyed.push((k, m.clone()));
    }
    let tz = c.env.implicit_tz;
    let mut err = None;
    keyed.sort_by(|x, y| match sort_key_compare(&x.0, &y.0, &coll, tz) {
        Ok(o) => o,
        Err(e) => {
            err.get_or_insert(e);
            Ordering::Equal
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    arr(keyed.into_iter().map(|(_, m)| m).collect())
}

pub fn qn(ns: &str, l: &str) -> QName {
    QName::new(None, Some(ns), l)
}
