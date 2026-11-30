//! xsl:number

use super::exec::*;
use super::pattern;
use super::*;
use crate::error::*;
use crate::xdm::atomic::Atomic;
use crate::xdm::item::*;
use crate::xml::tree::*;
use crate::xpath::eval::*;
use crate::xpath::format::*;

fn avt_s(c: &mut Ctx, a: &Option<Avt>) -> XResult<Option<String>> {
    match a {
        None => Ok(None),
        Some(a) => {
            let mut s = String::new();
            for p in &a.parts {
                match p {
                    AvtPart::Lit(l) => s.push_str(l),
                    AvtPart::Expr(e) => {
                        let v = c.eval(e)?;
                        let at = atomize(&v)?;
                        s.push_str(
                            &at.iter()
                                .map(|x| x.to_str().to_string())
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    }
                }
            }
            Ok(Some(s))
        }
    }
}

fn default_count_matches(n: &NodeRef, target: &NodeRef) -> bool {
    if n.kind() != target.kind() {
        return false;
    }
    match target.kind() {
        NodeKind::Element | NodeKind::Attribute => n.name() == target.name(),
        NodeKind::PI | NodeKind::Namespace => n.local_name() == target.local_name(),
        _ => true,
    }
}

fn count_ok(c: &mut Ctx, spec: &NumberSpec, n: &NodeRef, target: &NodeRef) -> XResult<bool> {
    match &spec.count {
        Some(p) => pattern::matches(c, &p.expr, &Item::Node(n.clone())),
        None => Ok(default_count_matches(n, target)),
    }
}

fn from_ok(c: &mut Ctx, spec: &NumberSpec, n: &NodeRef) -> XResult<bool> {
    match &spec.from {
        Some(p) => pattern::matches(c, &p.expr, &Item::Node(n.clone())),
        None => Ok(false),
    }
}

fn sibling_number(c: &mut Ctx, spec: &NumberSpec, n: &NodeRef, target: &NodeRef) -> XResult<i128> {
    let mut k = 1;
    let mut cur = n.prev_sibling();
    while let Some(s) = cur {
        if count_ok(c, spec, &s, target)? {
            k += 1;
        }
        cur = s.prev_sibling();
    }
    Ok(k)
}

pub fn xsl_number(c: &mut Ctx, spec: &NumberSpec) -> XResult<String> {
    let mut nums: Vec<Result<i128, String>> = vec![];
    if let Some(v) = &spec.value {
        let vals = c.eval(v)?;
        let at = atomize(&vals)?;
        for a in at {
            let f = match &a {
                Atomic::Integer(i, _) => {
                    nums.push(Ok(*i));
                    continue;
                }
                x if x.is_numeric() => x.to_f64(),
                Atomic::Untyped(s) | Atomic::String(s, _) => {
                    crate::xdm::atomic::parse_double(s).unwrap_or(f64::NAN)
                }
                Atomic::Boolean(b) => *b as i32 as f64,
                _ => f64::NAN,
            };
            if f.is_nan() || f.is_infinite() {
                nums.push(Err(crate::xdm::atomic::format_double(f)));
                continue;
            }
            let r = (f + 0.5).floor();
            if r < 0.0 {
                return Err(XError::new(
                    "XTDE0980",
                    format!("xsl:number value {} is negative", f),
                ));
            }
            nums.push(Ok(r as i128));
        }
    } else {
        let node = match &spec.select {
            Some(s) => {
                let v = c.eval(s)?;
                match v.as_slice() {
                    [Item::Node(n)] => n.clone(),
                    _ => {
                        return Err(XError::new(
                            "XTTE1000",
                            "xsl:number select must yield a single node",
                        ))
                    }
                }
            }
            None => match c.context_item() {
                Ok(Item::Node(n)) => n.clone(),
                Ok(_) => {
                    return Err(XError::new(
                        "XTTE0990",
                        "xsl:number requires a node context item",
                    ))
                }
                Err(_) => {
                    return Err(XError::new(
                        "XTDE0980",
                        "xsl:number requires a context item",
                    ))
                }
            },
        };
        match spec.level.as_str() {
            "single" => {
                let mut cur = Some(node.clone());
                while let Some(x) = cur {
                    if count_ok(c, spec, &x, &node)? {
                        nums.push(Ok(sibling_number(c, spec, &x, &node)?));
                        break;
                    }
                    if from_ok(c, spec, &x)? {
                        break;
                    }
                    cur = x.parent();
                }
                // ensure the counted node is below a 'from' ancestor if from given
                if spec.from.is_some() && !nums.is_empty() {
                    let mut ok = false;
                    let mut cur = Some(node.clone());
                    while let Some(x) = cur {
                        if from_ok(c, spec, &x)? {
                            ok = true;
                            break;
                        }
                        cur = x.parent();
                    }
                    if !ok {
                        nums.clear();
                    }
                }
            }
            "multiple" => {
                let mut v = vec![];
                let mut cur = Some(node.clone());
                while let Some(x) = cur {
                    if from_ok(c, spec, &x)? {
                        break;
                    }
                    if count_ok(c, spec, &x, &node)? {
                        v.push(sibling_number(c, spec, &x, &node)?);
                    }
                    cur = x.parent();
                }
                v.reverse();
                nums.extend(v.into_iter().map(Ok));
            }
            _ => {
                // any
                let root = node.root();
                let mut all: Vec<NodeRef> = vec![root.clone()];
                for d in root.descendants() {
                    let e = d.kind() == NodeKind::Element;
                    all.push(d.clone());
                    if e {
                        all.extend(d.attributes());
                        all.extend(
                            d.namespace_nodes()
                                .into_iter()
                                .filter(|_| node.kind() == NodeKind::Namespace),
                        );
                    }
                }
                let mut count = 0;
                for x in all {
                    if x > node {
                        break;
                    }
                    if from_ok(c, spec, &x)? {
                        count = 0;
                        if count_ok(c, spec, &x, &node)? {
                            count += 1;
                        }
                        continue;
                    }
                    if count_ok(c, spec, &x, &node)? {
                        count += 1;
                    }
                }
                if count > 0 {
                    nums.push(Ok(count));
                }
            }
        }
    }
    // start-at
    if let Some(sa) = avt_s(c, &spec.start_at)? {
        let starts: Vec<i128> = sa
            .split_whitespace()
            .map(|t| {
                t.parse::<i128>()
                    .map_err(|_| XError::new("XTDE0030", format!("Invalid start-at '{}'", sa)))
            })
            .collect::<XResult<_>>()?;
        if starts.is_empty() {
            return Err(XError::new("XTDE0030", "Invalid start-at"));
        }
        for (i, n) in nums.iter_mut().enumerate() {
            if let Ok(v) = n {
                let s = *starts.get(i).unwrap_or(starts.last().unwrap());
                *v = *v - 1 + s;
            }
        }
    }
    let fmt = avt_s(c, &Some(spec.format.clone()))?.unwrap_or_else(|| "1".into());
    let gsep = avt_s(c, &spec.grouping_separator)?;
    let gsize = avt_s(c, &spec.grouping_size)?;
    let ordinal = avt_s(c, &spec.ordinal)?
        .map(|o| !o.is_empty() && o != "no")
        .unwrap_or(false);
    let lang = avt_s(c, &spec.lang)?;
    let _ = avt_s(c, &spec.letter_value)?;
    format_number_list(
        &nums,
        &fmt,
        gsep.as_deref(),
        gsize.as_deref(),
        ordinal,
        lang.as_deref(),
    )
}

fn split_format(fmt: &str) -> (String, Vec<(String, String)>, String) {
    // returns prefix, [(separator-before, token)], suffix
    let chars: Vec<char> = fmt.chars().collect();
    let is_alnum = |c: char| c.is_alphanumeric();
    let mut i = 0;
    let mut prefix = String::new();
    while i < chars.len() && !is_alnum(chars[i]) {
        prefix.push(chars[i]);
        i += 1;
    }
    let mut toks = vec![];
    let mut sep = String::new();
    let mut suffix = String::new();
    while i < chars.len() {
        let mut tok = String::new();
        while i < chars.len() && is_alnum(chars[i]) {
            tok.push(chars[i]);
            i += 1;
        }
        let mut s = String::new();
        while i < chars.len() && !is_alnum(chars[i]) {
            s.push(chars[i]);
            i += 1;
        }
        toks.push((sep.clone(), tok));
        if i >= chars.len() {
            suffix = s;
        } else {
            sep = s;
        }
    }
    (prefix, toks, suffix)
}

pub fn format_number_list(
    nums: &[Result<i128, String>],
    fmt: &str,
    gsep: Option<&str>,
    gsize: Option<&str>,
    ordinal: bool,
    lang: Option<&str>,
) -> XResult<String> {
    let (prefix, toks, suffix) = split_format(fmt);
    let toks = if toks.is_empty() {
        vec![(String::new(), "1".to_string())]
    } else {
        toks
    };
    let mut out = String::new();
    if nums.is_empty() {
        return Ok(format!("{}{}", prefix, suffix));
    }
    out.push_str(&prefix);
    for (i, n) in nums.iter().enumerate() {
        let (sep, tok) = if i < toks.len() {
            toks[i].clone()
        } else {
            (
                toks.last()
                    .map(|t| {
                        if toks.len() > 1 {
                            t.0.clone()
                        } else {
                            ".".to_string()
                        }
                    })
                    .unwrap_or(".".into()),
                toks.last().unwrap().1.clone(),
            )
        };
        if i > 0 {
            out.push_str(if sep.is_empty() { "." } else { &sep });
        }
        match n {
            Err(s) => out.push_str(s),
            Ok(v) => {
                let mut s =
                    format_int_token(*v, &tok, ordinal, lang).unwrap_or_else(|_| v.to_string());
                if let (Some(gs), Some(gz)) = (gsep, gsize) {
                    if let Ok(size) = gz.trim().parse::<usize>() {
                        if size > 0
                            && !gs.is_empty()
                            && s.chars()
                                .all(|c| c.is_ascii_digit() || digit_value(c).is_some())
                        {
                            let cs: Vec<char> = s.chars().collect();
                            let mut o: Vec<char> = vec![];
                            for (k, ch) in cs.iter().rev().enumerate() {
                                if k > 0 && k % size == 0 {
                                    o.extend(gs.chars().rev());
                                }
                                o.push(*ch);
                            }
                            o.reverse();
                            s = o.into_iter().collect();
                        }
                    }
                }
                out.push_str(&s);
            }
        }
    }
    out.push_str(&suffix);
    Ok(out)
}

pub fn unused(_: &XsltState) {}
