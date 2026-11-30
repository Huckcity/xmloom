//! XSLT-specific functions.

use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::item::*;
use crate::xml::tree::*;
use crate::xpath::eval::*;
use crate::xpath::func::*;
use std::rc::Rc;

fn resolve_runtime_qname(c: &Ctx, s: &str, code: &str) -> XResult<QName> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("Q{") {
        let e = rest
            .find('}')
            .ok_or_else(|| XError::new(code, "Invalid EQName"))?;
        return Ok(QName::new(None, Some(&rest[..e]), &rest[e + 1..]));
    }
    if !crate::xml::parser::is_qname(s) {
        return Err(XError::new(code, format!("'{}' is not a valid QName", s)));
    }
    match s.find(':') {
        Some(i) => {
            let p = &s[..i];
            let u = if p == "xml" {
                Some(XML_NS.to_string())
            } else {
                c.env.namespaces.borrow().get(p).cloned()
            };
            match u {
                Some(u) => Ok(QName::new(Some(p), Some(&u), &s[i + 1..])),
                None => Err(XError::new(code, format!("Undeclared prefix '{}'", p))),
            }
        }
        None => Ok(QName::local(s)),
    }
}

const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

pub fn register(r: &mut Reg) {
    r.f("fn:current() as item()", |c, _| {
        c.xs.current_item
            .clone()
            .map(|i| vec![i])
            .ok_or_else(|| XError::new("XTDE1360", "current() is not available here"))
    })
    .xslt_only = true;
    {
        let d = r.f(
            "fn:key($name as xs:string, $v as xs:anyAtomicType*) as node()*",
            |c, a| {
                let name = resolve_runtime_qname(c, &arg_str(a, 0), "XTDE1260")?;
                let n = match c.focus.as_ref().map(|f| &f.item) {
                    Some(Item::Node(n)) => n.clone(),
                    Some(_) => {
                        return Err(XError::new(
                            "XTDE1270",
                            "key() requires a node context item",
                        ))
                    }
                    None => return Err(XError::new("XTDE1270", "key() requires a context item")),
                };
                if n.root().kind() != NodeKind::Document {
                    return Err(XError::new(
                        "XTDE1270",
                        "key() requires the context node to be in a tree rooted at a document node",
                    ));
                }
                let vals: Vec<Atomic> = a[1]
                    .iter()
                    .filter_map(|i| {
                        if let Item::Atomic(x) = i {
                            Some(x.clone())
                        } else {
                            None
                        }
                    })
                    .collect();
                Ok(crate::xslt::exec::key_lookup(c, &name, &vals, &n.root())?
                    .into_iter()
                    .map(Item::Node)
                    .collect())
            },
        );
        d.xslt_only = true;
        d.focus = true;
    }
    r.f(
        "fn:key($name as xs:string, $v as xs:anyAtomicType*, $top as node()) as node()*",
        |c, a| {
            let name = resolve_runtime_qname(c, &arg_str(a, 0), "XTDE1260")?;
            let top = match a[2].first() {
                Some(Item::Node(n)) => n.clone(),
                _ => unreachable!(),
            };
            if top.root().kind() != NodeKind::Document {
                return Err(XError::new(
                    "XTDE1270",
                    "key() requires a tree rooted at a document node",
                ));
            }
            let vals: Vec<Atomic> = a[1]
                .iter()
                .filter_map(|i| {
                    if let Item::Atomic(x) = i {
                        Some(x.clone())
                    } else {
                        None
                    }
                })
                .collect();
            Ok(crate::xslt::exec::key_lookup(c, &name, &vals, &top)?
                .into_iter()
                .map(Item::Node)
                .collect())
        },
    )
    .xslt_only = true;
    r.f("fn:document($uris as item()*) as node()*", |c, a| {
        document(c, &a[0], None)
    })
    .xslt_only = true;
    r.f(
        "fn:document($uris as item()*, $base as node()) as node()*",
        |c, a| {
            let b = match a[1].first() {
                Some(Item::Node(n)) => n.base_uri(),
                _ => None,
            };
            document(c, &a[0], Some(b.unwrap_or_default()))
        },
    )
    .xslt_only = true;
    r.f(
        "fn:unparsed-entity-uri($n as xs:string) as xs:anyURI",
        |c, a| {
            let n = context_doc(c)?;
            Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(
                n.doc
                    .unparsed_entities
                    .get(&*arg_str(a, 0))
                    .map(|(u, _)| u.clone())
                    .unwrap_or_default()
                    .as_str(),
            )))])
        },
    )
    .xslt_only = true;
    r.f(
        "fn:unparsed-entity-uri($n as xs:string, $d as node()) as xs:anyURI",
        |_, a| {
            let n = match a[1].first() {
                Some(Item::Node(n)) => n.clone(),
                _ => unreachable!(),
            };
            if n.root().kind() != NodeKind::Document {
                return Err(XError::new(
                    "XTDE1370",
                    "unparsed-entity-uri requires a document node",
                ));
            }
            Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(
                n.doc
                    .unparsed_entities
                    .get(&*arg_str(a, 0))
                    .map(|(u, _)| u.clone())
                    .unwrap_or_default()
                    .as_str(),
            )))])
        },
    )
    .xslt_only = true;
    r.f(
        "fn:unparsed-entity-public-id($n as xs:string) as xs:string",
        |c, a| {
            let n = context_doc(c)?;
            s(n.doc
                .unparsed_entities
                .get(&*arg_str(a, 0))
                .and_then(|(_, p)| p.clone())
                .unwrap_or_default())
        },
    )
    .xslt_only = true;
    r.f(
        "fn:unparsed-entity-public-id($n as xs:string, $d as node()) as xs:string",
        |_, a| {
            let n = match a[1].first() {
                Some(Item::Node(n)) => n.clone(),
                _ => unreachable!(),
            };
            if n.root().kind() != NodeKind::Document {
                return Err(XError::new(
                    "XTDE1380",
                    "unparsed-entity-public-id requires a document node",
                ));
            }
            s(n.doc
                .unparsed_entities
                .get(&*arg_str(a, 0))
                .and_then(|(_, p)| p.clone())
                .unwrap_or_default())
        },
    )
    .xslt_only = true;
    r.f(
        "fn:system-property($n as xs:string) as xs:string",
        |c, a| {
            let q = resolve_runtime_qname(c, &arg_str(a, 0), "XTDE1390")?;
            if q.ns_str() != XSL {
                return s(String::new());
            }
            s(match &*q.local {
                "version" => "3.0",
                "vendor" => "xmloom",
                "vendor-url" => "https://github.com/Huckcity/xmloom",
                "product-name" => "xmloom",
                "product-version" => env!("CARGO_PKG_VERSION"),
                "is-schema-aware" => "no",
                "supports-serialization" => "yes",
                "supports-backwards-compatibility" => "yes",
                "supports-namespace-axis" => "yes",
                "supports-streaming" => "no",
                "supports-dynamic-evaluation" => "yes",
                "supports-higher-order-functions" => "yes",
                "xpath-version" => "3.1",
                "xsd-version" => "1.1",
                _ => "",
            }
            .to_string())
        },
    )
    .xslt_only = true;
    r.f(
        "fn:element-available($n as xs:string) as xs:boolean",
        |c, a| {
            let q = resolve_runtime_qname(c, &arg_str(a, 0), "XTDE1440")?;
            let known = [
                "analyze-string",
                "apply-imports",
                "apply-templates",
                "assert",
                "attribute",
                "break",
                "call-template",
                "choose",
                "comment",
                "copy",
                "copy-of",
                "document",
                "element",
                "evaluate",
                "fallback",
                "for-each",
                "for-each-group",
                "fork",
                "if",
                "iterate",
                "map",
                "map-entry",
                "merge",
                "message",
                "namespace",
                "next-iteration",
                "next-match",
                "number",
                "on-empty",
                "on-non-empty",
                "perform-sort",
                "processing-instruction",
                "result-document",
                "sequence",
                "source-document",
                "text",
                "try",
                "value-of",
                "variable",
                "where-populated",
            ];
            b(q.ns_str() == XSL && known.contains(&&*q.local))
        },
    )
    .xslt_only = true;
    r.f(
        "fn:function-available($n as xs:string) as xs:boolean",
        |c, a| function_available(c, &arg_str(a, 0), None),
    )
    .xslt_only = true;
    r.f(
        "fn:function-available($n as xs:string, $arity as xs:integer) as xs:boolean",
        |c, a| function_available(c, &arg_str(a, 0), arg_int(a, 1).map(|x| x as usize)),
    )
    .xslt_only = true;
    r.f(
        "fn:type-available($n as xs:string) as xs:boolean",
        |c, a| {
            let q = resolve_runtime_qname(c, &arg_str(a, 0), "XTDE1428")?;
            b(q.ns_str() == XS && AT::from_local(&q.local).is_some())
        },
    )
    .xslt_only = true;
    r.f("fn:current-group() as item()*", |c, _| {
        c.xs.current_group
            .as_ref()
            .map(|g| (**g).clone())
            .ok_or_else(|| XError::new("XTDE1061", "current-group() is absent"))
    })
    .xslt_only = true;
    r.f("fn:current-grouping-key() as xs:anyAtomicType*", |c, _| {
        c.xs.current_key
            .as_ref()
            .map(|g| (**g).clone())
            .ok_or_else(|| XError::new("XTDE1071", "current-grouping-key() is absent"))
    })
    .xslt_only = true;
    r.f("fn:current-merge-group() as item()*", |c, _| {
        c.xs.merge_group
            .as_ref()
            .map(|g| g.get("").cloned().unwrap_or_default())
            .ok_or_else(|| XError::new("XTDE3480", "current-merge-group() is absent"))
    })
    .xslt_only = true;
    r.f(
        "fn:current-merge-group($s as xs:string) as item()*",
        |c, a| {
            let n = arg_str(a, 0);
            match &c.xs.merge_group {
                Some(g) => Ok(g.get(&*n).cloned().unwrap_or_default()),
                None => Err(XError::new("XTDE3480", "current-merge-group() is absent")),
            }
        },
    )
    .xslt_only = true;
    r.f("fn:current-merge-key() as xs:anyAtomicType*", |c, _| {
        c.xs.merge_key
            .as_ref()
            .map(|g| (**g).clone())
            .ok_or_else(|| XError::new("XTDE3510", "current-merge-key() is absent"))
    })
    .xslt_only = true;
    r.f("fn:regex-group($n as xs:integer) as xs:string", |c, a| {
        let n = arg_int(a, 0).unwrap_or(0);
        let g = match &c.xs.regex_groups {
            Some(g) => g,
            None => return s(String::new()),
        };
        if n < 0 {
            return s(String::new());
        }
        s(g.get(n as usize).cloned().flatten().unwrap_or_default())
    })
    .xslt_only = true;
    r.f("fn:copy-of() as item()", |c, _| {
        let i = c.context_item()?.clone();
        Ok(deep_copy(&[i]))
    })
    .xslt_only = true;
    r.f("fn:copy-of($s as item()*) as item()*", |_, a| {
        Ok(deep_copy(&a[0]))
    })
    .xslt_only = true;
    r.f("fn:snapshot() as item()", |c, _| {
        let i = c.context_item()?.clone();
        Ok(deep_copy(&[i]))
    })
    .xslt_only = true;
    r.f("fn:snapshot($s as item()*) as item()*", |_, a| {
        Ok(deep_copy(&a[0]))
    })
    .xslt_only = true;
    r.f("fn:current-output-uri() as xs:anyURI?", |c, _| {
        if c.xs.in_function > 0 || c.xs.temp_output > 0 {
            return none();
        }
        Ok(c.xs
            .current_output_uri
            .clone()
            .map(|u| Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str()))))
            .into_iter()
            .collect())
    })
    .xslt_only = true;
    r.f(
        "fn:accumulator-before($n as xs:string) as item()*",
        |c, a| crate::xslt::exec::accumulator_value(c, &arg_str(a, 0), false),
    )
    .xslt_only = true;
    r.f(
        "fn:accumulator-after($n as xs:string) as item()*",
        |c, a| crate::xslt::exec::accumulator_value(c, &arg_str(a, 0), true),
    )
    .xslt_only = true;
    r.f(
        "fn:stream-available($u as xs:string?) as xs:boolean",
        |_, _| b(false),
    )
    .xslt_only = true;
    r.f("fn:available-system-properties() as xs:QName*", |_, _| {
        Ok([
            "version",
            "vendor",
            "vendor-url",
            "product-name",
            "product-version",
        ]
        .iter()
        .map(|l| Item::Atomic(Atomic::QName(QName::new(Some("xsl"), Some(XSL), l))))
        .collect())
    })
    .xslt_only = true;
}

fn context_doc(c: &Ctx) -> XResult<NodeRef> {
    match c.focus.as_ref().map(|f| &f.item) {
        Some(Item::Node(n)) => {
            let r = n.root();
            if r.kind() != NodeKind::Document {
                return Err(XError::new("XTDE1370", "Context node is not in a document"));
            }
            Ok(r)
        }
        _ => Err(XError::new("XTDE1370", "No context node")),
    }
}

fn deep_copy(v: &[Item]) -> Seq {
    let mut out = vec![];
    for i in v {
        match i {
            Item::Node(n) => {
                let mut b = TreeBuilder::new();
                b.fixup = true;
                match n.kind() {
                    NodeKind::Document => {
                        b.start_document();
                        for ch in n.children() {
                            b.copy_node(&ch, true).ok();
                        }
                        b.end_document();
                        out.push(Item::Node(b.finish().root()));
                    }
                    NodeKind::Attribute => {
                        let idx = b.free_attribute(n.name().unwrap(), n.value());
                        out.push(Item::Node(b.finish().node(idx)));
                    }
                    NodeKind::Namespace => {
                        let idx = b.free_namespace(n.local_name(), n.value());
                        out.push(Item::Node(b.finish().node(idx)));
                    }
                    _ => {
                        b.copy_node(n, true).ok();
                        let (d, roots) = b.finish_with_roots();
                        out.push(Item::Node(d.node(roots[0])));
                    }
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

fn function_available(c: &Ctx, name: &str, arity: Option<usize>) -> XResult<Seq> {
    let q = resolve_runtime_qname(c, name, "XTDE1400")?;
    let q = if q.ns.is_none() && !name.contains(':') {
        QName::new(None, Some(crate::xpath::parser::FN_NS), &q.local)
    } else {
        q
    };
    if q.ns_str() == XS {
        return b(AT::from_local(&q.local)
            .map(|t| t.is_atomic() && arity.map(|a| a == 1).unwrap_or(true))
            .unwrap_or(false));
    }
    if let Some(ss) = &c.xslt {
        let _ = ss;
    }
    if let Some(ss) = &c.xslt {
        if ss
            .fn_index
            .keys()
            .any(|(n, a)| *n == q && arity.map(|x| x == *a).unwrap_or(true))
        {
            return b(true);
        }
    }
    let reg = registry();
    let found = reg
        .map
        .keys()
        .any(|(n, a)| *n == q && arity.map(|x| x == *a).unwrap_or(true))
        || reg
            .variadic
            .get(&q)
            .map(|d| arity.map(|x| x >= d.params.len()).unwrap_or(true))
            .unwrap_or(false);
    b(found)
}

fn document(c: &mut Ctx, uris: &[Item], base: Option<String>) -> XResult<Seq> {
    let mut out: Vec<NodeRef> = vec![];
    for i in uris {
        let (u, b0) = match i {
            Item::Node(n) => (n.string_value(), base.clone().or_else(|| n.base_uri())),
            Item::Atomic(a) => (
                a.to_str().to_string(),
                base.clone().or_else(|| c.static_base_uri()),
            ),
            _ => {
                return Err(XError::new(
                    "XPTY0004",
                    "document() argument must be nodes or strings",
                ))
            }
        };
        let u = match u.find('#') {
            Some(p) => u[..p].to_string(),
            None => u,
        };
        let abs = match &b0 {
            Some(b) if !b.is_empty() => crate::uri::resolve(&u, b).unwrap_or(u.clone()),
            _ => u.clone(),
        };
        let d = crate::xpath::lib_misc::load_doc(c, &abs)
            .map_err(|e| XError::new("FODC0002", e.msg))?;
        let d = crate::xslt::exec::maybe_strip(c, d);
        out.push(d.root());
    }
    sort_dedup(&mut out);
    Ok(out.into_iter().map(Item::Node).collect())
}
