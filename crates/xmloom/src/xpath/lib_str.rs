//! String, regex and URI functions.

use super::eval::*;
use super::func::*;
use super::lib::get_collation;
use super::regex::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::compare::*;
use crate::xdm::item::*;
use crate::xml::tree::TreeBuilder;
use std::rc::Rc;

fn str0(c: &mut Ctx) -> XResult<Rc<str>> {
    let i = c.context_item()?.clone();
    string_value(&i)
}

pub fn register(r: &mut Reg) {
    {
        let d = r.f(
            "fn:concat($a as xs:anyAtomicType?, $b as xs:anyAtomicType?) as xs:string",
            |_, a| {
                let mut s = String::new();
                for v in a {
                    if v.len() > 1 {
                        return Err(XError::new(
                            "XPTY0004",
                            "fn:concat argument is a sequence of more than one item",
                        ));
                    }
                    if let Some(Item::Atomic(x)) = v.first() {
                        s.push_str(&x.to_str());
                    }
                }
                Ok(vec![Item::string(s)])
            },
        );
        d.variadic = true;
    }
    r.f(
        "fn:string-join($a as xs:anyAtomicType*) as xs:string",
        |_, a| {
            let mut s = String::new();
            for i in &a[0] {
                if let Item::Atomic(x) = i {
                    s.push_str(&x.to_str());
                }
            }
            Ok(vec![Item::string(s)])
        },
    );
    r.f(
        "fn:string-join($a as xs:anyAtomicType*, $sep as xs:string) as xs:string",
        |_, a| {
            let sep = arg_str(a, 1);
            let parts: Vec<Rc<str>> = a[0]
                .iter()
                .filter_map(|i| {
                    if let Item::Atomic(x) = i {
                        Some(x.to_str())
                    } else {
                        None
                    }
                })
                .collect();
            Ok(vec![Item::string(
                parts.iter().map(|p| &**p).collect::<Vec<&str>>().join(&sep),
            )])
        },
    );
    r.f(
        "fn:substring($s as xs:string?, $start as xs:double) as xs:string",
        |_, a| substring(&arg_str(a, 0), arg_f64(a, 1).unwrap(), f64::INFINITY),
    );
    r.f(
        "fn:substring($s as xs:string?, $start as xs:double, $len as xs:double) as xs:string",
        |_, a| {
            substring(
                &arg_str(a, 0),
                arg_f64(a, 1).unwrap(),
                arg_f64(a, 2).unwrap(),
            )
        },
    );
    r.f("fn:string-length() as xs:integer", |c, _| {
        Ok(vec![Item::int(str0(c)?.chars().count() as i128)])
    })
    .focus = true;
    r.f(
        "fn:string-length($s as xs:string?) as xs:integer",
        |_, a| Ok(vec![Item::int(arg_str(a, 0).chars().count() as i128)]),
    );
    r.f("fn:normalize-space() as xs:string", |c, _| {
        s(normalize_space(&str0(c)?))
    })
    .focus = true;
    r.f(
        "fn:normalize-space($s as xs:string?) as xs:string",
        |_, a| s(normalize_space(&arg_str(a, 0))),
    );
    r.f(
        "fn:normalize-unicode($s as xs:string?) as xs:string",
        |_, a| s(normalize_unicode(&arg_str(a, 0), "NFC")?),
    );
    r.f(
        "fn:normalize-unicode($s as xs:string?, $form as xs:string) as xs:string",
        |_, a| s(normalize_unicode(&arg_str(a, 0), arg_str(a, 1).trim())?),
    );
    r.f("fn:upper-case($s as xs:string?) as xs:string", |_, a| {
        s(arg_str(a, 0).to_uppercase())
    });
    r.f("fn:lower-case($s as xs:string?) as xs:string", |_, a| {
        s(arg_str(a, 0).to_lowercase())
    });
    r.f(
        "fn:translate($s as xs:string?, $map as xs:string, $trans as xs:string) as xs:string",
        |_, a| {
            let m: Vec<char> = arg_str(a, 1).chars().collect();
            let t: Vec<char> = arg_str(a, 2).chars().collect();
            let mut out = String::new();
            for ch in arg_str(a, 0).chars() {
                match m.iter().position(|x| *x == ch) {
                    Some(i) => {
                        if let Some(r) = t.get(i) {
                            out.push(*r);
                        }
                    }
                    None => out.push(ch),
                }
            }
            s(out)
        },
    );
    r.f(
        "fn:contains($a as xs:string?, $b as xs:string?) as xs:boolean",
        |_, a| b(arg_str(a, 0).contains(&*arg_str(a, 1))),
    );
    r.f(
        "fn:contains($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:boolean",
        |c, a| coll_op(c, a, |x, y| x.contains(y)),
    );
    r.f(
        "fn:starts-with($a as xs:string?, $b as xs:string?) as xs:boolean",
        |_, a| b(arg_str(a, 0).starts_with(&*arg_str(a, 1))),
    );
    r.f(
        "fn:starts-with($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:boolean",
        |c, a| coll_op(c, a, |x, y| x.starts_with(y)),
    );
    r.f(
        "fn:ends-with($a as xs:string?, $b as xs:string?) as xs:boolean",
        |_, a| b(arg_str(a, 0).ends_with(&*arg_str(a, 1))),
    );
    r.f(
        "fn:ends-with($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:boolean",
        |c, a| coll_op(c, a, |x, y| x.ends_with(y)),
    );
    r.f(
        "fn:substring-before($a as xs:string?, $b as xs:string?) as xs:string",
        |_, a| {
            let x = arg_str(a, 0);
            let y = arg_str(a, 1);
            s(match x.find(&*y) {
                Some(i) => x[..i].to_string(),
                None => String::new(),
            })
        },
    );
    r.f(
        "fn:substring-before($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:string",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 2)))?;
            let x = arg_str(a, 0);
            let y = arg_str(a, 1);
            if coll == Collation::Codepoint {
                return s(x.find(&*y).map(|i| x[..i].to_string()).unwrap_or_default());
            }
            s(coll_find(&coll, &x, &y)
                .map(|(i, _)| x[..i].to_string())
                .unwrap_or_default())
        },
    );
    r.f(
        "fn:substring-after($a as xs:string?, $b as xs:string?) as xs:string",
        |_, a| {
            let x = arg_str(a, 0);
            let y = arg_str(a, 1);
            s(match x.find(&*y) {
                Some(i) => x[i + y.len()..].to_string(),
                None => String::new(),
            })
        },
    );
    r.f(
        "fn:substring-after($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:string",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 2)))?;
            let x = arg_str(a, 0);
            let y = arg_str(a, 1);
            if coll == Collation::Codepoint {
                return s(x
                    .find(&*y)
                    .map(|i| x[i + y.len()..].to_string())
                    .unwrap_or_default());
            }
            s(coll_find(&coll, &x, &y)
                .map(|(_, e)| x[e..].to_string())
                .unwrap_or_default())
        },
    );
    r.f(
        "fn:codepoints-to-string($a as xs:integer*) as xs:string",
        |_, a| {
            let mut out = String::new();
            for i in &a[0] {
                if let Item::Atomic(Atomic::Integer(v, _)) = i {
                    let ch = u32::try_from(*v)
                        .ok()
                        .and_then(char::from_u32)
                        .filter(|c| crate::xml::parser::is_xml_char(*c, false));
                    match ch {
                        Some(c) => out.push(c),
                        None => {
                            return Err(XError::new(
                                "FOCH0001",
                                format!("Codepoint {} is not a valid XML character", v),
                            ))
                        }
                    }
                }
            }
            s(out)
        },
    );
    r.f(
        "fn:string-to-codepoints($a as xs:string?) as xs:integer*",
        |_, a| {
            Ok(arg_str(a, 0)
                .chars()
                .map(|c| Item::int(c as i128))
                .collect())
        },
    );
    r.f(
        "fn:compare($a as xs:string?, $b as xs:string?) as xs:integer?",
        |c, a| compare_fn(c, a, None),
    );
    r.f(
        "fn:compare($a as xs:string?, $b as xs:string?, $c as xs:string) as xs:integer?",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 2)))?;
            compare_fn(c, a, Some(coll))
        },
    );
    r.f(
        "fn:codepoint-equal($a as xs:string?, $b as xs:string?) as xs:boolean?",
        |_, a| {
            if a[0].is_empty() || a[1].is_empty() {
                return none();
            }
            b(arg_str(a, 0) == arg_str(a, 1))
        },
    );
    r.f(
        "fn:contains-token($in as xs:string*, $tok as xs:string) as xs:boolean",
        |c, a| contains_token(c, a, None),
    );
    r.f(
        "fn:contains-token($in as xs:string*, $tok as xs:string, $c as xs:string) as xs:boolean",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 2)))?;
            contains_token(c, a, Some(coll))
        },
    );
    r.f(
        "fn:collation-key($k as xs:string) as xs:base64Binary",
        |c, a| {
            let coll = c.env.default_collation.clone();
            Ok(vec![Item::Atomic(Atomic::Base64Binary(Rc::from(
                coll.key(&arg_str(a, 0)).into_bytes(),
            )))])
        },
    );
    r.f(
        "fn:collation-key($k as xs:string, $c as xs:string) as xs:base64Binary",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 1)))?;
            Ok(vec![Item::Atomic(Atomic::Base64Binary(Rc::from(
                coll.key(&arg_str(a, 0)).into_bytes(),
            )))])
        },
    );
    r.f(
        "fn:encode-for-uri($s as xs:string?) as xs:string",
        |_, a| s(crate::uri::encode_for_uri(&arg_str(a, 0))),
    );
    r.f("fn:iri-to-uri($s as xs:string?) as xs:string", |_, a| {
        s(crate::uri::iri_to_uri(&arg_str(a, 0)))
    });
    r.f(
        "fn:escape-html-uri($s as xs:string?) as xs:string",
        |_, a| s(crate::uri::escape_html_uri(&arg_str(a, 0))),
    );
    r.f("fn:resolve-uri($r as xs:string?) as xs:anyURI?", |c, a| {
        let base = c.static_base_uri();
        resolve_uri(a, base)
    });
    r.f(
        "fn:resolve-uri($r as xs:string?, $b as xs:string) as xs:anyURI?",
        |_, a| {
            let base = Some(arg_str(a, 1).to_string());
            resolve_uri(a, base)
        },
    );

    // regex
    r.f(
        "fn:matches($in as xs:string?, $p as xs:string) as xs:boolean",
        |_, a| {
            let re = Regex::new(&arg_str(a, 1), "")?;
            b(re.is_match(&arg_str(a, 0)))
        },
    );
    r.f(
        "fn:matches($in as xs:string?, $p as xs:string, $f as xs:string) as xs:boolean",
        |_, a| {
            let re = Regex::new(&arg_str(a, 1), &arg_str(a, 2))?;
            b(re.is_match(&arg_str(a, 0)))
        },
    );
    r.f(
        "fn:replace($in as xs:string?, $p as xs:string, $r as xs:string) as xs:string",
        |_, a| replace(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2), ""),
    );
    r.f("fn:replace($in as xs:string?, $p as xs:string, $r as xs:string, $f as xs:string) as xs:string", |_, a| replace(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2), &arg_str(a, 3)));
    r.f("fn:tokenize($in as xs:string?) as xs:string*", |_, a| {
        Ok(arg_str(a, 0)
            .split([' ', '\t', '\n', '\r'])
            .filter(|x| !x.is_empty())
            .map(|x| Item::str(x))
            .collect())
    });
    r.f(
        "fn:tokenize($in as xs:string?, $p as xs:string) as xs:string*",
        |_, a| tokenize(&arg_str(a, 0), &arg_str(a, 1), ""),
    );
    r.f(
        "fn:tokenize($in as xs:string?, $p as xs:string, $f as xs:string) as xs:string*",
        |_, a| tokenize(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2)),
    );
    r.f(
        "fn:analyze-string($in as xs:string?, $p as xs:string) as element()",
        |_, a| analyze_string(&arg_str(a, 0), &arg_str(a, 1), ""),
    );
    r.f(
        "fn:analyze-string($in as xs:string?, $p as xs:string, $f as xs:string) as element()",
        |_, a| analyze_string(&arg_str(a, 0), &arg_str(a, 1), &arg_str(a, 2)),
    );

    // formatting
    r.f(
        "fn:format-integer($v as xs:integer?, $pic as xs:string) as xs:string",
        |c, a| super::format::format_integer_fn(c, a, None),
    );
    r.f(
        "fn:format-integer($v as xs:integer?, $pic as xs:string, $lang as xs:string?) as xs:string",
        |c, a| {
            let l = arg_opt_str(a, 2);
            super::format::format_integer_fn(c, a, l)
        },
    );
    r.f(
        "fn:format-number($v as xs:numeric?, $pic as xs:string) as xs:string",
        |c, a| super::format::format_number_fn(c, a, None),
    );
    r.f(
        "fn:format-number($v as xs:numeric?, $pic as xs:string, $fmt as xs:string?) as xs:string",
        |c, a| {
            let f = arg_opt_str(a, 2);
            super::format::format_number_fn(c, a, f)
        },
    );
}

fn substring(s: &str, start: f64, len: f64) -> XResult<Seq> {
    let rs = xround(start);
    let end = if len.is_infinite() && len > 0.0 {
        f64::INFINITY
    } else {
        rs + xround(len)
    };
    if rs.is_nan() || end.is_nan() {
        return Ok(vec![Item::str("")]);
    }
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        let p = (i + 1) as f64;
        if p >= rs && p < end {
            out.push(ch);
        }
    }
    Ok(vec![Item::string(out)])
}

fn xround(f: f64) -> f64 {
    if !f.is_finite() {
        return f;
    }
    (f + 0.5).floor()
}

pub fn normalize_space(s: &str) -> String {
    s.split([' ', '\t', '\n', '\r'])
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_unicode(s: &str, form: &str) -> XResult<String> {
    use unicode_normalization::UnicodeNormalization;
    let f = form.to_uppercase();
    Ok(match f.as_str() {
        "NFC" => s.nfc().collect(),
        "NFD" => s.nfd().collect(),
        "NFKC" => s.nfkc().collect(),
        "NFKD" => s.nfkd().collect(),
        "" => s.to_string(),
        "FULLY-NORMALIZED" => s.nfc().collect(),
        _ => {
            return Err(XError::new(
                "FOCH0003",
                format!("Unsupported normalization form '{}'", form),
            ))
        }
    })
}

fn coll_op(c: &mut Ctx, a: &[Seq], f: fn(&str, &str) -> bool) -> XResult<Seq> {
    let coll = get_collation(c, Some(&arg_str(a, 2)))?;
    let x = coll.key(&arg_str(a, 0));
    let y = coll.key(&arg_str(a, 1));
    b(f(&x, &y))
}

fn coll_find(coll: &Collation, x: &str, y: &str) -> Option<(usize, usize)> {
    let ky = coll.key(y);
    // find smallest prefix end such that key contains ky
    let idxs: Vec<usize> = x
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(x.len()))
        .collect();
    for (si, &s) in idxs.iter().enumerate() {
        for &e in &idxs[si..] {
            if coll.key(&x[s..e]) == ky {
                return Some((s, e));
            }
        }
    }
    None
}

fn compare_fn(c: &Ctx, a: &[Seq], coll: Option<Collation>) -> XResult<Seq> {
    if a[0].is_empty() || a[1].is_empty() {
        return none();
    }
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let o = coll.compare(&arg_str(a, 0), &arg_str(a, 1));
    Ok(vec![Item::int(match o {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })])
}

fn contains_token(c: &Ctx, a: &[Seq], coll: Option<Collation>) -> XResult<Seq> {
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let tok = arg_str(a, 1);
    let tok = tok.trim_matches([' ', '\t', '\n', '\r']);
    if tok.is_empty() {
        return b(false);
    }
    for i in &a[0] {
        let s = string_value(i)?;
        for t in s.split([' ', '\t', '\n', '\r']) {
            if !t.is_empty() && coll.equal(t, tok) {
                return b(true);
            }
        }
    }
    b(false)
}

fn resolve_uri(a: &[Seq], base: Option<String>) -> XResult<Seq> {
    let rel = match arg_opt_str(a, 0) {
        Some(r) => r,
        None => return none(),
    };
    if crate::uri::is_absolute(&rel) {
        return Ok(vec![Item::Atomic(Atomic::AnyURI(rel))]);
    }
    let base = base.ok_or_else(|| XError::new("FONS0005", "No base URI available"))?;
    if base.contains('#') && false {
        return Err(XError::new("FORG0002", "Invalid base URI"));
    }
    if !crate::uri::is_absolute(&base) {
        return Err(XError::new(
            "FORG0002",
            format!("Base URI '{}' is not absolute", base),
        ));
    }
    if !crate::uri::is_valid_uri_ref(&rel) || rel.contains(':') && rel.starts_with(':') {
        return Err(XError::new(
            "FORG0002",
            format!("Invalid relative URI '{}'", rel),
        ));
    }
    match crate::uri::resolve(&rel, &base) {
        Some(r) => Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(r.as_str())))]),
        None => Err(XError::new("FORG0002", "Cannot resolve URI")),
    }
}

fn replace(input: &str, pat: &str, rep: &str, flags: &str) -> XResult<Seq> {
    let re = Regex::new(pat, flags)?;
    let literal = literal_flag(flags);
    check_replacement(rep, literal)?;
    if re.matches_empty() {
        return Err(XError::new(
            "FORX0003",
            "Regular expression matches the empty string",
        ));
    }
    let text: Vec<char> = input.chars().collect();
    let repc: Vec<char> = rep.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    while pos <= text.len() {
        match re.find_at(&text, pos) {
            Some(caps) => {
                let (s, e) = (caps[0].unwrap(), caps[1].unwrap());
                out.extend(text[pos..s].iter());
                out.push_str(&expand_replacement(
                    &repc, &caps, &text, re.ngroups, literal,
                )?);
                pos = if e == s { e + 1 } else { e };
                if e == s && s < text.len() {
                    out.push(text[s]);
                }
            }
            None => {
                out.extend(text[pos..].iter());
                break;
            }
        }
    }
    s(out)
}

fn tokenize(input: &str, pat: &str, flags: &str) -> XResult<Seq> {
    let re = Regex::new(pat, flags)?;
    if re.matches_empty() {
        return Err(XError::new(
            "FORX0003",
            "Regular expression matches the empty string",
        ));
    }
    if input.is_empty() {
        return none();
    }
    let text: Vec<char> = input.chars().collect();
    let mut out = vec![];
    let mut pos = 0;
    let mut tok_start = 0;
    while pos <= text.len() {
        match re.find_at(&text, pos) {
            Some(caps) => {
                let (s, e) = (caps[0].unwrap(), caps[1].unwrap());
                out.push(Item::string(text[tok_start..s].iter().collect()));
                tok_start = e;
                pos = if e == s { e + 1 } else { e };
            }
            None => break,
        }
    }
    out.push(Item::string(text[tok_start..].iter().collect()));
    Ok(out)
}

pub const FN_NS: &str = "http://www.w3.org/2005/xpath-functions";

fn analyze_string(input: &str, pat: &str, flags: &str) -> XResult<Seq> {
    let re = Regex::new(pat, flags)?;
    if re.matches_empty() {
        return Err(XError::new(
            "FORX0003",
            "Regular expression matches the empty string",
        ));
    }
    let text: Vec<char> = input.chars().collect();
    let mut b = TreeBuilder::new();
    b.start_document();
    let q = |l: &str| crate::xml::tree::QName::new(None, Some(FN_NS), l);
    b.start_element(
        q("analyze-string-result"),
        vec![(Rc::from(""), Rc::from(FN_NS))],
    );
    let mut pos = 0;
    let mut last = 0;
    while pos <= text.len() {
        match re.find_at(&text, pos) {
            Some(caps) => {
                let (s, e) = (caps[0].unwrap(), caps[1].unwrap());
                if s > last {
                    b.start_element(q("non-match"), vec![]);
                    b.text(&text[last..s].iter().collect::<String>());
                    b.end_element();
                }
                b.start_element(q("match"), vec![]);
                emit_groups(&mut b, &text, &caps, s, e, &re, &q);
                b.end_element();
                last = e;
                pos = if e == s { e + 1 } else { e };
            }
            None => break,
        }
    }
    if last < text.len() {
        b.start_element(q("non-match"), vec![]);
        b.text(&text[last..].iter().collect::<String>());
        b.end_element();
    }
    b.end_element();
    b.end_document();
    let doc = b.finish();
    let root = doc.root();
    Ok(vec![Item::Node(root.first_child().unwrap())])
}

/// Emit nested group elements for a match (groups nest by position)
fn emit_groups(
    b: &mut TreeBuilder,
    text: &[char],
    caps: &[Option<usize>],
    s: usize,
    e: usize,
    re: &Regex,
    q: &dyn Fn(&str) -> crate::xml::tree::QName,
) {
    // collect groups that participated
    let mut groups: Vec<(usize, usize, usize)> = vec![];
    for g in 1..=re.ngroups {
        if let (Some(gs), Some(ge)) = (caps[2 * g], caps[2 * g + 1]) {
            groups.push((g, gs, ge));
        }
    }
    fn rec(
        b: &mut TreeBuilder,
        text: &[char],
        groups: &[(usize, usize, usize)],
        from: usize,
        to: usize,
        idx: &mut usize,
        q: &dyn Fn(&str) -> crate::xml::tree::QName,
    ) {
        let mut pos = from;
        while *idx < groups.len() {
            let (g, gs, ge) = groups[*idx];
            if gs >= to && !(gs == to && ge == to && gs >= from) || gs < from {
                if gs < from {
                    *idx += 1;
                    continue;
                }
                break;
            }
            if ge > to {
                break;
            }
            if gs > pos {
                b.text(&text[pos..gs].iter().collect::<String>());
            }
            *idx += 1;
            b.start_element(q("group"), vec![]);
            b.attribute(
                crate::xml::tree::QName::local("nr"),
                Rc::from(g.to_string().as_str()),
            )
            .ok();
            rec(b, text, groups, gs, ge, idx, q);
            b.end_element();
            pos = ge.max(pos);
        }
        if to > pos {
            b.text(&text[pos..to].iter().collect::<String>());
        }
    }
    let mut idx = 0;
    rec(b, text, &groups, s, e, &mut idx, q);
}
