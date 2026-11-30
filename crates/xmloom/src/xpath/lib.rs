//! Core function library: accessors, errors, numerics, booleans, sequences, nodes, QNames.

use super::eval::*;
use super::func::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::compare::*;
use crate::xdm::decimal::Decimal;
use crate::xdm::item::*;
use crate::xml::tree::*;
use std::rc::Rc;

pub fn register(r: &mut Reg) {
    // accessors
    r.f("fn:node-name() as xs:QName?", |c, _| {
        node_name(c.context_node_or_err()?)
    })
    .focus = true;
    r.f("fn:node-name($a as node()?) as xs:QName?", |_, a| {
        match a[0].first() {
            Some(Item::Node(n)) => node_name(n.clone()),
            _ => none(),
        }
    });
    r.f("fn:nilled() as xs:boolean?", |c, _| {
        nilled(&c.context_node_or_err()?)
    })
    .focus = true;
    r.f("fn:nilled($a as node()?) as xs:boolean?", |_, a| {
        match a[0].first() {
            Some(Item::Node(n)) => nilled(n),
            _ => none(),
        }
    });
    r.f("fn:string() as xs:string", |c, _| {
        let i = c.context_item()?.clone();
        s(string_value(&i)?.to_string())
    })
    .focus = true;
    r.f("fn:string($a as item()?) as xs:string", |_, a| {
        match a[0].first() {
            Some(i) => Ok(vec![Item::Atomic(Atomic::String(
                string_value(i)?,
                AT::String,
            ))]),
            None => s(String::new()),
        }
    });
    r.f("fn:data() as xs:anyAtomicType*", |c, _| {
        let i = c.context_item()?.clone();
        Ok(atomize(&[i])?.into_iter().map(Item::Atomic).collect())
    })
    .focus = true;
    r.f("fn:data($a as item()*) as xs:anyAtomicType*", |_, a| {
        Ok(atomize(&a[0])?.into_iter().map(Item::Atomic).collect())
    });
    r.f("fn:base-uri() as xs:anyURI?", |c, _| {
        base_uri(c, &c.context_node_or_err()?)
    })
    .focus = true;
    r.f("fn:base-uri($a as node()?) as xs:anyURI?", |c, a| {
        match a[0].first() {
            Some(Item::Node(n)) => base_uri(c, &n.clone()),
            _ => none(),
        }
    });
    r.f("fn:document-uri() as xs:anyURI?", |c, _| {
        doc_uri(&c.context_node_or_err()?)
    })
    .focus = true;
    r.f(
        "fn:document-uri($a as node()?) as xs:anyURI?",
        |_, a| match a[0].first() {
            Some(Item::Node(n)) => doc_uri(n),
            _ => none(),
        },
    );

    // errors and diagnostics
    r.f("fn:error() as item()*", |_, _| {
        Err(XError::new("FOER0000", "fn:error() called"))
    });
    r.f("fn:error($code as xs:QName?) as item()*", |_, a| {
        Err(make_error(a, 1))
    });
    r.f(
        "fn:error($code as xs:QName?, $desc as xs:string) as item()*",
        |_, a| Err(make_error(a, 2)),
    );
    r.f(
        "fn:error($code as xs:QName?, $desc as xs:string, $obj as item()*) as item()*",
        |_, a| Err(make_error(a, 3)),
    );
    r.f("fn:trace($v as item()*) as item()*", |c, a| {
        c.env.trace.borrow_mut().push(format!("{:?}", a[0]));
        Ok(a[0].clone())
    });
    r.f(
        "fn:trace($v as item()*, $label as xs:string) as item()*",
        |c, a| {
            c.env
                .trace
                .borrow_mut()
                .push(format!("{}: {:?}", arg_str(a, 1), a[0]));
            Ok(a[0].clone())
        },
    );

    // numeric
    r.f("fn:abs($a as xs:numeric?) as xs:numeric?", |_, a| {
        num1(a, |v| match v {
            Atomic::Integer(i, _) => Ok(Atomic::int(
                i.checked_abs()
                    .ok_or_else(|| XError::new("FOAR0002", "overflow"))?,
            )),
            Atomic::Decimal(d) => Ok(Atomic::Decimal(d.abs())),
            Atomic::Float(f) => Ok(Atomic::Float(f.abs())),
            Atomic::Double(f) => Ok(Atomic::Double(f.abs())),
            _ => unreachable!(),
        })
    });
    r.f("fn:ceiling($a as xs:numeric?) as xs:numeric?", |_, a| {
        num1(a, |v| match v {
            Atomic::Integer(i, _) => Ok(Atomic::int(*i)),
            Atomic::Decimal(d) => Ok(Atomic::Decimal(d.ceil())),
            Atomic::Float(f) => Ok(Atomic::Float(f.ceil())),
            Atomic::Double(f) => Ok(Atomic::Double(f.ceil())),
            _ => unreachable!(),
        })
    });
    r.f("fn:floor($a as xs:numeric?) as xs:numeric?", |_, a| {
        num1(a, |v| match v {
            Atomic::Integer(i, _) => Ok(Atomic::int(*i)),
            Atomic::Decimal(d) => Ok(Atomic::Decimal(d.floor())),
            Atomic::Float(f) => Ok(Atomic::Float(f.floor())),
            Atomic::Double(f) => Ok(Atomic::Double(f.floor())),
            _ => unreachable!(),
        })
    });
    r.f("fn:round($a as xs:numeric?) as xs:numeric?", |_, a| {
        num1(a, |v| round_num(v, 0, false))
    });
    r.f(
        "fn:round($a as xs:numeric?, $p as xs:integer) as xs:numeric?",
        |_, a| {
            let p = arg_int(a, 1).unwrap_or(0);
            num1(a, |v| round_num(v, p as i64, false))
        },
    );
    r.f(
        "fn:round-half-to-even($a as xs:numeric?) as xs:numeric?",
        |_, a| num1(a, |v| round_num(v, 0, true)),
    );
    r.f(
        "fn:round-half-to-even($a as xs:numeric?, $p as xs:integer) as xs:numeric?",
        |_, a| {
            let p = arg_int(a, 1).unwrap_or(0);
            num1(a, |v| round_num(v, p as i64, true))
        },
    );
    r.f("fn:number() as xs:double", |c, _| {
        let i = c.context_item()?.clone();
        Ok(vec![Item::double(to_number(&[i]))])
    })
    .focus = true;
    r.f("fn:number($a as xs:anyAtomicType?) as xs:double", |_, a| {
        Ok(vec![Item::double(to_number(&a[0]))])
    });

    // booleans
    r.f("fn:true() as xs:boolean", |_, _| b(true));
    r.f("fn:false() as xs:boolean", |_, _| b(false));
    r.f("fn:boolean($a as item()*) as xs:boolean", |_, a| {
        b(ebv_seq(&a[0])?)
    });
    r.f("fn:not($a as item()*) as xs:boolean", |_, a| {
        b(!ebv_seq(&a[0])?)
    });

    // sequences
    r.f("fn:empty($a as item()*) as xs:boolean", |_, a| {
        b(a[0].is_empty())
    });
    r.f("fn:exists($a as item()*) as xs:boolean", |_, a| {
        b(!a[0].is_empty())
    });
    r.f("fn:head($a as item()*) as item()?", |_, a| {
        Ok(a[0].first().cloned().into_iter().collect())
    });
    r.f("fn:tail($a as item()*) as item()*", |_, a| {
        Ok(if a[0].is_empty() {
            vec![]
        } else {
            a[0][1..].to_vec()
        })
    });
    r.f(
        "fn:insert-before($a as item()*, $pos as xs:integer, $ins as item()*) as item()*",
        |_, a| {
            let p = arg_int(a, 1).unwrap_or(1).max(1) as usize;
            let mut v = a[0].clone();
            let p = (p - 1).min(v.len());
            let tail = v.split_off(p);
            v.extend(a[2].iter().cloned());
            v.extend(tail);
            Ok(v)
        },
    );
    r.f(
        "fn:remove($a as item()*, $pos as xs:integer) as item()*",
        |_, a| {
            let p = arg_int(a, 1).unwrap_or(0);
            let mut v = a[0].clone();
            if p >= 1 && (p as usize) <= v.len() {
                v.remove(p as usize - 1);
            }
            Ok(v)
        },
    );
    r.f("fn:reverse($a as item()*) as item()*", |_, a| {
        let mut v = a[0].clone();
        v.reverse();
        Ok(v)
    });
    r.f(
        "fn:subsequence($a as item()*, $start as xs:double) as item()*",
        |_, a| subsequence(&a[0], arg_f64(a, 1).unwrap(), f64::INFINITY),
    );
    r.f(
        "fn:subsequence($a as item()*, $start as xs:double, $len as xs:double) as item()*",
        |_, a| subsequence(&a[0], arg_f64(a, 1).unwrap(), arg_f64(a, 2).unwrap()),
    );
    r.f("fn:unordered($a as item()*) as item()*", |_, a| {
        Ok(a[0].clone())
    });
    r.f(
        "fn:distinct-values($a as xs:anyAtomicType*) as xs:anyAtomicType*",
        |c, a| distinct_values(c, &a[0], None),
    );
    r.f(
        "fn:distinct-values($a as xs:anyAtomicType*, $coll as xs:string) as xs:anyAtomicType*",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 1)))?;
            distinct_values(c, &a[0], Some(coll))
        },
    );
    r.f(
        "fn:index-of($a as xs:anyAtomicType*, $s as xs:anyAtomicType) as xs:integer*",
        |c, a| index_of(c, a, None),
    );
    r.f("fn:index-of($a as xs:anyAtomicType*, $s as xs:anyAtomicType, $coll as xs:string) as xs:integer*", |c, a| {
        let coll = get_collation(c, Some(&arg_str(a, 2)))?;
        index_of(c, a, Some(coll))
    });
    r.f(
        "fn:deep-equal($a as item()*, $b as item()*) as xs:boolean",
        |c, a| b(deep_equal(&a[0], &a[1], &c.cmp_ctx())?),
    );
    r.f(
        "fn:deep-equal($a as item()*, $b as item()*, $coll as xs:string) as xs:boolean",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 2)))?;
            b(deep_equal(
                &a[0],
                &a[1],
                &CmpCtx {
                    collation: &coll,
                    implicit_tz: c.env.implicit_tz,
                },
            )?)
        },
    );
    r.f("fn:zero-or-one($a as item()*) as item()?", |_, a| {
        if a[0].len() > 1 {
            return Err(XError::new(
                "FORG0003",
                "fn:zero-or-one called with a sequence containing more than one item",
            ));
        }
        Ok(a[0].clone())
    });
    r.f("fn:one-or-more($a as item()*) as item()+", |_, a| {
        if a[0].is_empty() {
            return Err(XError::new(
                "FORG0004",
                "fn:one-or-more called with an empty sequence",
            ));
        }
        Ok(a[0].clone())
    });
    r.f("fn:exactly-one($a as item()*) as item()", |_, a| {
        if a[0].len() != 1 {
            return Err(XError::new(
                "FORG0005",
                "fn:exactly-one called with a sequence containing zero or more than one item",
            ));
        }
        Ok(a[0].clone())
    });
    r.f("fn:count($a as item()*) as xs:integer", |_, a| {
        Ok(vec![Item::int(a[0].len() as i128)])
    });
    r.f(
        "fn:avg($a as xs:anyAtomicType*) as xs:anyAtomicType?",
        |c, a| avg(c, &a[0]),
    );
    r.f(
        "fn:max($a as xs:anyAtomicType*) as xs:anyAtomicType?",
        |c, a| minmax(c, &a[0], true, None),
    );
    r.f(
        "fn:max($a as xs:anyAtomicType*, $coll as xs:string) as xs:anyAtomicType?",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 1)))?;
            minmax(c, &a[0], true, Some(coll))
        },
    );
    r.f(
        "fn:min($a as xs:anyAtomicType*) as xs:anyAtomicType?",
        |c, a| minmax(c, &a[0], false, None),
    );
    r.f(
        "fn:min($a as xs:anyAtomicType*, $coll as xs:string) as xs:anyAtomicType?",
        |c, a| {
            let coll = get_collation(c, Some(&arg_str(a, 1)))?;
            minmax(c, &a[0], false, Some(coll))
        },
    );
    r.f(
        "fn:sum($a as xs:anyAtomicType*) as xs:anyAtomicType",
        |c, a| sum(c, &a[0], Some(vec![Item::int(0)])),
    );
    r.f(
        "fn:sum($a as xs:anyAtomicType*, $zero as xs:anyAtomicType?) as xs:anyAtomicType?",
        |c, a| sum(c, &a[0], Some(a[1].clone())),
    );

    // context
    r.f("fn:position() as xs:integer", |c, _| {
        Ok(vec![Item::int(
            c.focus.as_ref().ok_or_else(xpdy0002)?.pos as i128,
        )])
    })
    .focus = true;
    r.f("fn:last() as xs:integer", |c, _| {
        Ok(vec![Item::int(
            c.focus.as_ref().ok_or_else(xpdy0002)?.size as i128,
        )])
    })
    .focus = true;
    r.f("fn:default-collation() as xs:string", |c, _| {
        s(match &c.env.default_collation {
            Collation::Codepoint => CODEPOINT.to_string(),
            Collation::AsciiCI => HTML_CI.to_string(),
            Collation::Uca { .. } => UCA.to_string(),
        })
    });
    r.f("fn:default-language() as xs:language", |c, _| {
        Ok(vec![Item::Atomic(Atomic::String(
            Rc::from(c.env.default_language.as_str()),
            AT::Language,
        ))])
    });
    r.f("fn:static-base-uri() as xs:anyURI?", |c, _| {
        Ok(c.static_base_uri()
            .map(|u| Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str()))))
            .into_iter()
            .collect())
    });

    // nodes
    r.f("fn:name() as xs:string", |c, _| {
        name_fn(Some(c.context_node_or_err()?))
    })
    .focus = true;
    r.f("fn:name($a as node()?) as xs:string", |_, a| {
        name_fn(first_node(&a[0]))
    });
    r.f("fn:local-name() as xs:string", |c, _| {
        local_name_fn(Some(c.context_node_or_err()?))
    })
    .focus = true;
    r.f("fn:local-name($a as node()?) as xs:string", |_, a| {
        local_name_fn(first_node(&a[0]))
    });
    r.f("fn:namespace-uri() as xs:anyURI", |c, _| {
        ns_uri_fn(Some(c.context_node_or_err()?))
    })
    .focus = true;
    r.f("fn:namespace-uri($a as node()?) as xs:anyURI", |_, a| {
        ns_uri_fn(first_node(&a[0]))
    });
    r.f("fn:lang($l as xs:string?) as xs:boolean", |c, a| {
        lang_fn(a, c.context_node_or_err()?)
    })
    .focus = true;
    r.f(
        "fn:lang($l as xs:string?, $n as node()) as xs:boolean",
        |_, a| lang_fn(a, first_node(&a[1]).unwrap()),
    );
    r.f("fn:root() as node()", |c, _| {
        Ok(vec![Item::Node(c.context_node_or_err()?.root())])
    })
    .focus = true;
    r.f("fn:root($a as node()?) as node()?", |_, a| {
        Ok(first_node(&a[0])
            .map(|n| Item::Node(n.root()))
            .into_iter()
            .collect())
    });
    r.f("fn:path() as xs:string?", |c, _| {
        path_fn(Some(c.context_node_or_err()?))
    })
    .focus = true;
    r.f("fn:path($a as node()?) as xs:string?", |_, a| {
        path_fn(first_node(&a[0]))
    });
    r.f("fn:has-children() as xs:boolean", |c, _| {
        b(c.context_node_or_err()?.first_child().is_some())
    })
    .focus = true;
    r.f("fn:has-children($a as node()?) as xs:boolean", |_, a| {
        b(first_node(&a[0])
            .map(|n| n.first_child().is_some())
            .unwrap_or(false))
    });
    r.f("fn:innermost($a as node()*) as node()*", |_, a| {
        let mut v = to_nodes(a[0].clone(), "innermost")?;
        sort_dedup(&mut v);
        let keep: Vec<NodeRef> = v
            .iter()
            .filter(|n| !v.iter().any(|m| n.is_ancestor_of(m)))
            .cloned()
            .collect();
        Ok(keep.into_iter().map(Item::Node).collect())
    });
    r.f("fn:outermost($a as node()*) as node()*", |_, a| {
        let mut v = to_nodes(a[0].clone(), "outermost")?;
        sort_dedup(&mut v);
        let keep: Vec<NodeRef> = v
            .iter()
            .filter(|n| !v.iter().any(|m| m.is_ancestor_of(n)))
            .cloned()
            .collect();
        Ok(keep.into_iter().map(Item::Node).collect())
    });
    r.f("fn:id($ids as xs:string*) as element()*", |c, a| {
        id_fn(&a[0], c.context_node_or_err()?, false)
    })
    .focus = true;
    r.f(
        "fn:id($ids as xs:string*, $n as node()) as element()*",
        |_, a| id_fn(&a[0], first_node(&a[1]).unwrap(), false),
    );
    r.f(
        "fn:element-with-id($ids as xs:string*) as element()*",
        |c, a| id_fn(&a[0], c.context_node_or_err()?, true),
    )
    .focus = true;
    r.f(
        "fn:element-with-id($ids as xs:string*, $n as node()) as element()*",
        |_, a| id_fn(&a[0], first_node(&a[1]).unwrap(), true),
    );
    r.f("fn:idref($ids as xs:string*) as node()*", |c, a| {
        idref_fn(&a[0], c.context_node_or_err()?)
    })
    .focus = true;
    r.f(
        "fn:idref($ids as xs:string*, $n as node()) as node()*",
        |_, a| idref_fn(&a[0], first_node(&a[1]).unwrap()),
    );
    r.f("fn:generate-id() as xs:string", |c, _| {
        s(c.context_node_or_err()?.gen_id())
    })
    .focus = true;
    r.f("fn:generate-id($a as node()?) as xs:string", |_, a| {
        s(first_node(&a[0]).map(|n| n.gen_id()).unwrap_or_default())
    });

    // QNames
    r.f(
        "fn:resolve-QName($q as xs:string?, $e as element()) as xs:QName?",
        |_, a| {
            let q = match arg_opt_str(a, 0) {
                Some(q) => q,
                None => return none(),
            };
            let e = first_node(&a[1]).unwrap();
            let q = q.trim();
            if !crate::xml::parser::is_qname(q) {
                return Err(XError::new(
                    "FOCA0002",
                    format!("'{}' is not a valid lexical QName", q),
                ));
            }
            let (p, l) = match q.find(':') {
                Some(i) => (&q[..i], &q[i + 1..]),
                None => ("", q),
            };
            let uri = e.lookup_prefix(p);
            if !p.is_empty() && uri.is_none() {
                return Err(XError::new(
                    "FONS0004",
                    format!("No namespace binding for prefix '{}'", p),
                ));
            }
            Ok(vec![Item::Atomic(Atomic::QName(QName::new(
                Some(p),
                uri.as_deref(),
                l,
            )))])
        },
    );
    r.f(
        "fn:QName($uri as xs:string?, $q as xs:string) as xs:QName",
        |_, a| {
            let uri = arg_opt_str(a, 0).unwrap_or_else(|| Rc::from(""));
            let q = arg_str(a, 1);
            if !crate::xml::parser::is_qname(&q) {
                return Err(XError::new(
                    "FOCA0002",
                    format!("'{}' is not a valid lexical QName", q),
                ));
            }
            let (p, l) = match q.find(':') {
                Some(i) => (&q[..i], &q[i + 1..]),
                None => ("", &q[..]),
            };
            if !p.is_empty() && uri.is_empty() {
                return Err(XError::new(
                    "FOCA0002",
                    "A prefixed QName requires a namespace URI",
                ));
            }
            Ok(vec![Item::Atomic(Atomic::QName(QName::new(
                Some(p),
                Some(&uri),
                l,
            )))])
        },
    );
    r.f(
        "fn:prefix-from-QName($q as xs:QName?) as xs:NCName?",
        |_, a| match arg_atomic(a, 0) {
            Some(Atomic::QName(q)) => Ok(q
                .prefix
                .clone()
                .filter(|p| !p.is_empty())
                .map(|p| Item::Atomic(Atomic::String(p, AT::NCName)))
                .into_iter()
                .collect()),
            _ => none(),
        },
    );
    r.f(
        "fn:local-name-from-QName($q as xs:QName?) as xs:NCName?",
        |_, a| match arg_atomic(a, 0) {
            Some(Atomic::QName(q)) => Ok(vec![Item::Atomic(Atomic::String(
                q.local.clone(),
                AT::NCName,
            ))]),
            _ => none(),
        },
    );
    r.f(
        "fn:namespace-uri-from-QName($q as xs:QName?) as xs:anyURI?",
        |_, a| match arg_atomic(a, 0) {
            Some(Atomic::QName(q)) => Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(q.ns_str())))]),
            _ => none(),
        },
    );
    r.f(
        "fn:namespace-uri-for-prefix($p as xs:string?, $e as element()) as xs:anyURI?",
        |_, a| {
            let p = arg_opt_str(a, 0).unwrap_or_else(|| Rc::from(""));
            let e = first_node(&a[1]).unwrap();
            Ok(e.lookup_prefix(&p)
                .map(|u| Item::Atomic(Atomic::AnyURI(u)))
                .into_iter()
                .collect())
        },
    );
    r.f(
        "fn:in-scope-prefixes($e as element()) as xs:string*",
        |_, a| {
            let e = first_node(&a[0]).unwrap();
            Ok(e.in_scope_namespaces()
                .into_iter()
                .map(|(p, _)| Item::Atomic(Atomic::String(p, AT::String)))
                .collect())
        },
    );

    // math
    r.f("math:pi() as xs:double", |_, _| {
        Ok(vec![Item::double(std::f64::consts::PI)])
    });
    r.f("math:exp($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::exp)
    });
    r.f("math:exp10($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, |x| 10f64.powf(x))
    });
    r.f("math:log($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::ln)
    });
    r.f("math:log10($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::log10)
    });
    r.f("math:sqrt($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::sqrt)
    });
    r.f("math:sin($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::sin)
    });
    r.f("math:cos($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::cos)
    });
    r.f("math:tan($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::tan)
    });
    r.f("math:asin($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::asin)
    });
    r.f("math:acos($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::acos)
    });
    r.f("math:atan($a as xs:double?) as xs:double?", |_, a| {
        dbl1(a, f64::atan)
    });
    r.f(
        "math:atan2($y as xs:double, $x as xs:double) as xs:double",
        |_, a| {
            Ok(vec![Item::double(
                arg_f64(a, 0).unwrap().atan2(arg_f64(a, 1).unwrap()),
            )])
        },
    );
    r.f(
        "math:pow($x as xs:double?, $y as xs:numeric) as xs:double?",
        |_, a| {
            let x = match arg_f64(a, 0) {
                Some(x) => x,
                None => return none(),
            };
            let y = arg_f64(a, 1).unwrap();
            let r = if x == -1.0 && y.is_infinite() {
                1.0
            } else if let Some(Atomic::Integer(i, _)) = arg_atomic(a, 1) {
                if i.abs() < i32::MAX as i128 {
                    x.powi(*i as i32)
                } else {
                    x.powf(y)
                }
            } else {
                x.powf(y)
            };
            Ok(vec![Item::double(r)])
        },
    );
}

trait CtxExt {
    fn context_node_or_err(&self) -> XResult<NodeRef>;
}
impl CtxExt for Ctx {
    fn context_node_or_err(&self) -> XResult<NodeRef> {
        match self.focus.as_ref().map(|f| &f.item) {
            Some(Item::Node(n)) => Ok(n.clone()),
            Some(_) => Err(XError::new("XPTY0004", "The context item is not a node")),
            None => Err(xpdy0002()),
        }
    }
}

pub fn context_node(c: &Ctx) -> XResult<NodeRef> {
    c.context_node_or_err()
}

pub fn first_node(v: &[Item]) -> Option<NodeRef> {
    match v.first() {
        Some(Item::Node(n)) => Some(n.clone()),
        _ => None,
    }
}

fn node_name(n: NodeRef) -> XResult<Seq> {
    match n.kind() {
        NodeKind::Element | NodeKind::Attribute => {
            Ok(vec![Item::Atomic(Atomic::QName(n.name().unwrap()))])
        }
        NodeKind::PI => Ok(vec![Item::Atomic(Atomic::QName(QName::local(
            &n.local_name(),
        )))]),
        NodeKind::Namespace => {
            let l = n.local_name();
            if l.is_empty() {
                none()
            } else {
                Ok(vec![Item::Atomic(Atomic::QName(QName::local(&l)))])
            }
        }
        _ => none(),
    }
}

fn nilled(n: &NodeRef) -> XResult<Seq> {
    if n.kind() == NodeKind::Element {
        b(false)
    } else {
        none()
    }
}

fn base_uri(c: &Ctx, n: &NodeRef) -> XResult<Seq> {
    let _ = c;
    match n.kind() {
        NodeKind::Namespace => none(),
        NodeKind::Text | NodeKind::Comment | NodeKind::PI | NodeKind::Attribute => {
            match n.parent() {
                Some(p) => Ok(p
                    .base_uri()
                    .map(|u| Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str()))))
                    .into_iter()
                    .collect()),
                None => {
                    if n.kind() == NodeKind::PI {
                        Ok(n.base_uri()
                            .map(|u| Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str()))))
                            .into_iter()
                            .collect())
                    } else {
                        none()
                    }
                }
            }
        }
        _ => Ok(n
            .base_uri()
            .map(|u| Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str()))))
            .into_iter()
            .collect()),
    }
}

fn doc_uri(n: &NodeRef) -> XResult<Seq> {
    Ok(n.document_uri()
        .map(|u| Item::Atomic(Atomic::AnyURI(u)))
        .into_iter()
        .collect())
}

fn make_error(a: &[Seq], n: usize) -> XError {
    let code = match arg_atomic(a, 0) {
        Some(Atomic::QName(q)) => q.clone(),
        _ => QName::new(Some("err"), Some(ERR_NS), "FOER0000"),
    };
    let msg = if n >= 2 {
        arg_str(a, 1).to_string()
    } else {
        format!("Error {}", code.lexical())
    };
    let mut e = XError::with_qname(code, msg);
    if n >= 3 {
        e.value = Some(a[2].clone());
    }
    e
}

fn num1(a: &[Seq], f: impl Fn(&Atomic) -> XResult<Atomic>) -> XResult<Seq> {
    match arg_atomic(a, 0) {
        Some(v) => Ok(vec![Item::Atomic(f(v)?)]),
        None => none(),
    }
}

fn dbl1(a: &[Seq], f: impl Fn(f64) -> f64) -> XResult<Seq> {
    match arg_f64(a, 0) {
        Some(v) => Ok(vec![Item::double(f(v))]),
        None => none(),
    }
}

pub fn round_num(v: &Atomic, p: i64, half_even: bool) -> XResult<Atomic> {
    match v {
        Atomic::Integer(i, _) => {
            if p >= 0 {
                return Ok(Atomic::int(*i));
            }
            let d = Decimal::from_i128(*i)
                .round(p, half_even)
                .ok_or_else(|| XError::new("FOAR0002", "overflow"))?;
            Ok(Atomic::int(d.to_i128()))
        }
        Atomic::Decimal(d) => Ok(Atomic::Decimal(
            d.round(p, half_even)
                .ok_or_else(|| XError::new("FOAR0002", "overflow"))?,
        )),
        Atomic::Double(f) => Ok(Atomic::Double(round_f64(*f, p, half_even))),
        Atomic::Float(f) => Ok(Atomic::Float(round_f64(*f as f64, p, half_even) as f32)),
        _ => unreachable!(),
    }
}

fn round_f64(f: f64, p: i64, half_even: bool) -> f64 {
    if !f.is_finite() || f == 0.0 {
        return f;
    }
    // use decimal arithmetic when possible for exactness
    if let Some(d) = Decimal::from_f64(f) {
        if let Some(r) = d.round(p, half_even) {
            let v = r.to_f64();
            if v == 0.0 && f < 0.0 {
                return -0.0;
            }
            return v;
        }
    }
    let m = 10f64.powi(p as i32);
    let x = f * m;
    let r = if half_even {
        let fl = x.floor();
        let diff = x - fl;
        if diff > 0.5 {
            fl + 1.0
        } else if diff < 0.5 {
            fl
        } else if fl % 2.0 == 0.0 {
            fl
        } else {
            fl + 1.0
        }
    } else {
        (x + 0.5).floor()
    };
    r / m
}

pub fn to_number(v: &[Item]) -> f64 {
    let a = match atomize(v) {
        Ok(a) => a,
        Err(_) => return f64::NAN,
    };
    match a.first() {
        None => f64::NAN,
        Some(x) => match x {
            Atomic::Boolean(b) => *b as i32 as f64,
            x if x.is_numeric() => x.to_f64(),
            Atomic::String(s, _) | Atomic::Untyped(s) => parse_double(s).unwrap_or(f64::NAN),
            _ => f64::NAN,
        },
    }
}

fn subsequence(v: &[Item], start: f64, len: f64) -> XResult<Seq> {
    let rs = start.round_ties_even_like();
    let end = if len.is_infinite() && len > 0.0 {
        f64::INFINITY
    } else {
        rs + len.round_ties_even_like()
    };
    if rs.is_nan() || end.is_nan() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for (i, it) in v.iter().enumerate() {
        let p = (i + 1) as f64;
        if p >= rs && p < end {
            out.push(it.clone());
        }
    }
    Ok(out)
}

trait RoundXPath {
    fn round_ties_even_like(self) -> f64;
}
impl RoundXPath for f64 {
    /// fn:round semantics (half up toward +inf)
    fn round_ties_even_like(self) -> f64 {
        if !self.is_finite() {
            return self;
        }
        (self + 0.5).floor()
    }
}

pub fn get_collation(c: &Ctx, uri: Option<&str>) -> XResult<Collation> {
    match uri {
        None => Ok(c.env.default_collation.clone()),
        Some(u) => {
            let resolved = if crate::uri::is_absolute(u) {
                u.to_string()
            } else {
                match &c.static_base_uri() {
                    Some(b) => crate::uri::resolve(u, b).unwrap_or(u.to_string()),
                    None => u.to_string(),
                }
            };
            Collation::from_uri(&resolved)
                .or_else(|| Collation::from_uri(u))
                .ok_or_else(|| XError::new("FOCH0002", format!("Unsupported collation '{}'", u)))
        }
    }
}

fn distinct_values(c: &Ctx, v: &[Item], coll: Option<Collation>) -> XResult<Seq> {
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let mut out: Vec<Atomic> = vec![];
    let mut seen = std::collections::HashSet::new();
    let cx = CmpCtx {
        collation: &coll,
        implicit_tz: c.env.implicit_tz,
    };
    for i in v {
        let a = match i {
            Item::Atomic(a) => a.clone(),
            _ => continue,
        };
        if coll == Collation::Codepoint && !matches!(a, Atomic::DateTime(..)) {
            let key = map_key(&a);
            if seen.insert(key) {
                out.push(a);
            }
            continue;
        }
        if !out.iter().any(|x| atomic_deep_eq(x, &a, &cx)) {
            out.push(a);
        }
    }
    Ok(out.into_iter().map(Item::Atomic).collect())
}

fn index_of(c: &Ctx, a: &[Seq], coll: Option<Collation>) -> XResult<Seq> {
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let cx = CmpCtx {
        collation: &coll,
        implicit_tz: c.env.implicit_tz,
    };
    let target = untyped_to_string(arg_atomic(a, 1).unwrap().clone());
    let mut out = vec![];
    for (i, it) in a[0].iter().enumerate() {
        if let Item::Atomic(x) = it {
            let x = untyped_to_string(x.clone());
            if let Ok(true) = compare_atomic(&x, &target, CmpOp::Eq, &cx) {
                out.push(Item::int(i as i128 + 1));
            }
        }
    }
    Ok(out)
}

fn avg(c: &Ctx, v: &[Item]) -> XResult<Seq> {
    if v.is_empty() {
        return none();
    }
    let total = sum(c, v, None)?;
    let t = match total.first() {
        Some(Item::Atomic(a)) => a.clone(),
        _ => return none(),
    };
    let n = Atomic::int(v.len() as i128);
    match &t {
        Atomic::Duration(..) => Ok(vec![Item::Atomic(arith(
            &t,
            &n,
            ArithOp::Div,
            c.env.implicit_tz,
        )?)]),
        _ => Ok(vec![Item::Atomic(arith(
            &t,
            &n,
            ArithOp::Div,
            c.env.implicit_tz,
        )?)]),
    }
}

fn sum(c: &Ctx, v: &[Item], zero: Option<Seq>) -> XResult<Seq> {
    if v.is_empty() {
        return Ok(zero.unwrap_or_default());
    }
    let mut acc: Option<Atomic> = None;
    for i in v {
        let a = match i {
            Item::Atomic(a) => untyped_to_double(a.clone())?,
            _ => continue,
        };
        match &a {
            x if x.is_numeric() => {}
            Atomic::Duration(_, t) if matches!(t, AT::YearMonthDuration | AT::DayTimeDuration) => {}
            _ => {
                return Err(XError::new(
                    "FORG0006",
                    format!("Cannot sum values of type xs:{}", a.type_of().local_name()),
                ))
            }
        }
        acc = Some(match acc {
            None => a,
            Some(x) => {
                if x.is_numeric() != a.is_numeric() {
                    return Err(XError::new(
                        "FORG0006",
                        "Cannot sum mixed numeric and duration values",
                    ));
                }
                arith(&x, &a, ArithOp::Add, c.env.implicit_tz).map_err(|e| {
                    if e.is("XPTY0004") {
                        XError::new("FORG0006", e.msg)
                    } else {
                        e
                    }
                })?
            }
        });
    }
    Ok(acc.map(Item::Atomic).into_iter().collect())
}

fn minmax(c: &Ctx, v: &[Item], max: bool, coll: Option<Collation>) -> XResult<Seq> {
    if v.is_empty() {
        return none();
    }
    let coll = coll.unwrap_or_else(|| c.env.default_collation.clone());
    let cx = CmpCtx {
        collation: &coll,
        implicit_tz: c.env.implicit_tz,
    };
    let mut best: Option<Atomic> = None;
    let mut saw_nan = false;
    let mut kinds_numeric = None;
    let mut has_double = false;
    let mut has_float = false;
    let mut has_decimal = false;
    for i in v {
        let a = match i {
            Item::Atomic(a) => untyped_to_double(a.clone())?,
            _ => continue,
        };
        match &a {
            Atomic::Double(_) => has_double = true,
            Atomic::Float(_) => has_float = true,
            Atomic::Decimal(_) => has_decimal = true,
            _ => {}
        }
        if matches!(
            a,
            Atomic::QName(_) | Atomic::Notation(_) | Atomic::HexBinary(_) | Atomic::Base64Binary(_)
        ) && false
        {
            return Err(XError::new("FORG0006", "Values are not ordered"));
        }
        if let Atomic::Duration(_, t) = &a {
            if *t == AT::Duration {
                return Err(XError::new(
                    "FORG0006",
                    "xs:duration values are not ordered",
                ));
            }
        }
        let isnum = a.is_numeric();
        match kinds_numeric {
            None => kinds_numeric = Some(isnum),
            Some(k) if k != isnum => {
                return Err(XError::new("FORG0006", "Incomparable values in min/max"))
            }
            _ => {}
        }
        if a.is_nan() {
            saw_nan = true;
        }
        best = Some(match best {
            None => {
                // check comparability with itself (e.g. QName)
                compare_order(&a, &a, CmpOp::Lt, &cx)
                    .map_err(|e| XError::new("FORG0006", e.msg))?;
                a
            }
            Some(b) => {
                let o = compare_order(&a, &b, CmpOp::Lt, &cx)
                    .map_err(|e| XError::new("FORG0006", e.msg))?;
                match o {
                    Some(std::cmp::Ordering::Greater) if max => a,
                    Some(std::cmp::Ordering::Less) if !max => a,
                    _ => b,
                }
            }
        });
    }
    let mut r = match best {
        Some(b) => b,
        None => return none(),
    };
    if saw_nan {
        r = if has_double || !has_float {
            Atomic::Double(f64::NAN)
        } else {
            Atomic::Float(f32::NAN)
        };
    } else if r.is_numeric() {
        // promote to the common type
        if has_double {
            r = Atomic::Double(r.to_f64());
        } else if has_float {
            r = cast(&r, AT::Float, None)?;
        } else if has_decimal {
            r = cast(&r, AT::Decimal, None)?;
        }
    } else if let Atomic::AnyURI(s) = &r {
        if v.iter()
            .any(|i| matches!(i, Item::Atomic(Atomic::String(..))))
        {
            r = Atomic::String(s.clone(), AT::String);
        }
    }
    if let Atomic::Untyped(s) = &r {
        r = Atomic::Double(parse_double(s).unwrap_or(f64::NAN));
    }
    Ok(vec![Item::Atomic(r)])
}

fn name_fn(n: Option<NodeRef>) -> XResult<Seq> {
    s(match n {
        Some(n) => match n.kind() {
            NodeKind::Element | NodeKind::Attribute => n.name().unwrap().lexical(),
            NodeKind::PI | NodeKind::Namespace => n.local_name().to_string(),
            _ => String::new(),
        },
        None => String::new(),
    })
}

fn local_name_fn(n: Option<NodeRef>) -> XResult<Seq> {
    s(n.map(|n| n.local_name().to_string()).unwrap_or_default())
}

fn ns_uri_fn(n: Option<NodeRef>) -> XResult<Seq> {
    let u = n
        .and_then(|n| {
            if matches!(n.kind(), NodeKind::Element | NodeKind::Attribute) {
                n.name().map(|q| q.ns_str().to_string())
            } else {
                None
            }
        })
        .unwrap_or_default();
    Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(u.as_str())))])
}

fn lang_fn(a: &[Seq], n: NodeRef) -> XResult<Seq> {
    let want = arg_opt_str(a, 0)
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let mut cur = Some(n);
    while let Some(x) = cur {
        if x.kind() == NodeKind::Element {
            if let Some(l) = x.attribute(XML_NS, "lang") {
                let v = l.value().to_lowercase();
                return b(v == want || v.starts_with(&format!("{}-", want)));
            }
        }
        cur = x.parent();
    }
    b(false)
}

fn path_fn(n: Option<NodeRef>) -> XResult<Seq> {
    let n = match n {
        Some(n) => n,
        None => return none(),
    };
    let mut parts: Vec<String> = vec![];
    let mut cur = n.clone();
    loop {
        let parent = cur.parent();
        match cur.kind() {
            NodeKind::Document => break,
            NodeKind::Element => {
                let q = cur.name().unwrap();
                let pos = match &parent {
                    Some(p) => {
                        p.children()
                            .filter(|c| {
                                c.kind() == NodeKind::Element && c.name() == Some(q.clone())
                            })
                            .position(|c| c == cur)
                            .unwrap()
                            + 1
                    }
                    None => 1,
                };
                parts.push(format!("Q{{{}}}{}[{}]", q.ns_str(), q.local, pos));
            }
            NodeKind::Attribute => {
                let q = cur.name().unwrap();
                if q.ns.is_none() {
                    parts.push(format!("@{}", q.local));
                } else {
                    parts.push(format!("@Q{{{}}}{}", q.ns_str(), q.local));
                }
            }
            NodeKind::Text => {
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::Text)
                            .position(|c| c == cur)
                            .unwrap()
                            + 1
                    })
                    .unwrap_or(1);
                parts.push(format!("text()[{}]", pos));
            }
            NodeKind::Comment => {
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::Comment)
                            .position(|c| c == cur)
                            .unwrap()
                            + 1
                    })
                    .unwrap_or(1);
                parts.push(format!("comment()[{}]", pos));
            }
            NodeKind::PI => {
                let ln = cur.local_name();
                let pos = parent
                    .as_ref()
                    .map(|p| {
                        p.children()
                            .filter(|c| c.kind() == NodeKind::PI && c.local_name() == ln)
                            .position(|c| c == cur)
                            .unwrap()
                            + 1
                    })
                    .unwrap_or(1);
                parts.push(format!("processing-instruction({})[{}]", ln, pos));
            }
            NodeKind::Namespace => {
                let ln = cur.local_name();
                if ln.is_empty() {
                    parts.push(
                        "namespace::*[Q{http://www.w3.org/2005/xpath-functions}local-name()=\"\"]"
                            .into(),
                    );
                } else {
                    parts.push(format!("namespace::{}", ln));
                }
            }
        }
        match parent {
            Some(p) => cur = p,
            None => {
                // root is not a document node
                parts.reverse();
                return s(format!(
                    "Q{{http://www.w3.org/2005/xpath-functions}}root(){}",
                    parts.iter().map(|p| format!("/{}", p)).collect::<String>()
                ));
            }
        }
    }
    parts.reverse();
    if parts.is_empty() {
        return s("/".into());
    }
    s(parts.iter().map(|p| format!("/{}", p)).collect())
}

fn id_fn(ids: &[Item], n: NodeRef, _with: bool) -> XResult<Seq> {
    let root = n.root();
    if root.kind() != NodeKind::Document {
        return Err(XError::new(
            "FODC0001",
            "fn:id requires a tree rooted at a document node",
        ));
    }
    let doc = n.doc.clone();
    doc.build_ids();
    let mut out = vec![];
    let idsmap = doc.ids.borrow();
    let m = idsmap.as_ref().unwrap();
    for i in ids {
        let s = string_value(i)?;
        for tok in s.split_whitespace() {
            if let Some(&e) = m.get(tok) {
                let node = doc.node(e);
                if node.root() == root {
                    out.push(node);
                }
            }
        }
    }
    sort_dedup(&mut out);
    Ok(out.into_iter().map(Item::Node).collect())
}

fn idref_fn(ids: &[Item], n: NodeRef) -> XResult<Seq> {
    let root = n.root();
    if root.kind() != NodeKind::Document {
        return Err(XError::new(
            "FODC0001",
            "fn:idref requires a tree rooted at a document node",
        ));
    }
    let wanted: Vec<String> = ids
        .iter()
        .filter_map(|i| string_value(i).ok())
        .map(|s| s.trim().to_string())
        .collect();
    let mut out = vec![];
    for d in root.descendants() {
        if d.kind() == NodeKind::Element {
            for a in d.attributes() {
                if a.is_idrefs()
                    && a.value()
                        .split_whitespace()
                        .any(|t| wanted.iter().any(|w| w == t))
                {
                    out.push(a);
                }
            }
        }
    }
    sort_dedup(&mut out);
    Ok(out.into_iter().map(Item::Node).collect())
}
