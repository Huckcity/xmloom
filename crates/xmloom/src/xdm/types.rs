//! Sequence types, item types and node tests.

use super::atomic::AT;
use super::item::Item;
use crate::xml::tree::{NodeKind, NodeRef, QName};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum NameTest {
    Name(QName),
    /// prefix:* or Q{uri}*  (None = no namespace)
    AnyLocal(Option<Rc<str>>),
    /// *:local
    AnyNs(Rc<str>),
    Any,
}

impl NameTest {
    pub fn matches(&self, q: Option<&QName>) -> bool {
        let q = match q {
            Some(q) => q,
            None => return false,
        };
        match self {
            NameTest::Any => true,
            NameTest::Name(n) => n.local == q.local && n.ns_str() == q.ns_str(),
            NameTest::AnyLocal(ns) => ns.as_deref().unwrap_or("") == q.ns_str(),
            NameTest::AnyNs(l) => *l == q.local,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum KindTest {
    AnyKind,
    Document(Option<Box<KindTest>>),
    Element(Option<NameTest>, Option<QName>, bool),
    Attribute(Option<NameTest>, Option<QName>),
    SchemaElement(QName),
    SchemaAttribute(QName),
    PI(Option<Rc<str>>),
    Comment,
    Text,
    Namespace,
}

fn type_ok_element(t: &Option<QName>) -> bool {
    match t {
        None => true,
        Some(q) => q.ns_str() == super::atomic::XS && matches!(&*q.local, "untyped" | "anyType"),
    }
}
fn type_ok_attr(t: &Option<QName>) -> bool {
    match t {
        None => true,
        Some(q) => {
            q.ns_str() == super::atomic::XS
                && matches!(
                    &*q.local,
                    "untypedAtomic" | "anyAtomicType" | "anySimpleType" | "anyType"
                )
        }
    }
}

impl KindTest {
    pub fn matches(&self, n: &NodeRef) -> bool {
        let k = n.kind();
        match self {
            KindTest::AnyKind => true,
            KindTest::Document(inner) => {
                if k != NodeKind::Document {
                    return false;
                }
                match inner {
                    None => true,
                    Some(t) => {
                        // exactly one element child, no text children
                        let mut elems = 0;
                        let mut ok = true;
                        for c in n.children() {
                            match c.kind() {
                                NodeKind::Element => {
                                    elems += 1;
                                    if !t.matches(&c) {
                                        ok = false;
                                    }
                                }
                                NodeKind::Text => ok = false,
                                _ => {}
                            }
                        }
                        ok && elems == 1
                    }
                }
            }
            KindTest::Element(name, ty, _) => {
                k == NodeKind::Element
                    && name
                        .as_ref()
                        .map(|t| t.matches(n.name_ref()))
                        .unwrap_or(true)
                    && type_ok_element(ty)
            }
            KindTest::Attribute(name, ty) => {
                k == NodeKind::Attribute
                    && name
                        .as_ref()
                        .map(|t| t.matches(n.name_ref()))
                        .unwrap_or(true)
                    && type_ok_attr(ty)
            }
            KindTest::SchemaElement(_) | KindTest::SchemaAttribute(_) => false,
            KindTest::PI(name) => {
                k == NodeKind::PI
                    && name
                        .as_ref()
                        .map(|nm| *nm == n.local_name())
                        .unwrap_or(true)
            }
            KindTest::Comment => k == NodeKind::Comment,
            KindTest::Text => k == NodeKind::Text,
            KindTest::Namespace => k == NodeKind::Namespace,
        }
    }
    pub fn node_kind(&self) -> Option<NodeKind> {
        Some(match self {
            KindTest::AnyKind => return None,
            KindTest::Document(_) => NodeKind::Document,
            KindTest::Element(..) | KindTest::SchemaElement(_) => NodeKind::Element,
            KindTest::Attribute(..) | KindTest::SchemaAttribute(_) => NodeKind::Attribute,
            KindTest::PI(_) => NodeKind::PI,
            KindTest::Comment => NodeKind::Comment,
            KindTest::Text => NodeKind::Text,
            KindTest::Namespace => NodeKind::Namespace,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occ {
    Zero,
    One,
    Opt,
    Star,
    Plus,
}

impl Occ {
    pub fn allows(self, n: usize) -> bool {
        match self {
            Occ::Zero => n == 0,
            Occ::One => n == 1,
            Occ::Opt => n <= 1,
            Occ::Star => true,
            Occ::Plus => n >= 1,
        }
    }
    pub fn allows_empty(self) -> bool {
        matches!(self, Occ::Zero | Occ::Opt | Occ::Star)
    }
    pub fn allows_many(self) -> bool {
        matches!(self, Occ::Star | Occ::Plus)
    }
    pub fn subsumed_by(self, o: Occ) -> bool {
        match (self, o) {
            (_, Occ::Star) => true,
            (Occ::Zero, x) => x.allows_empty(),
            (Occ::One, _) => true,
            (Occ::Opt, Occ::Opt) => true,
            (Occ::Plus, Occ::Plus) => true,
            _ => false,
        }
    }
    pub fn suffix(self) -> &'static str {
        match self {
            Occ::Opt => "?",
            Occ::Star => "*",
            Occ::Plus => "+",
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncType {
    pub params: Vec<SeqType>,
    pub ret: SeqType,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemType {
    Item,
    Atomic(AT),
    /// atomic or union type that is unknown/user-defined (matches nothing)
    Unknown(QName),
    Kind(KindTest),
    AnyFunction,
    Function(Rc<FuncType>),
    AnyMap,
    Map(AT, Box<SeqType>),
    AnyArray,
    Array(Box<SeqType>),
    /// union of item types (XSLT/XPath 4 style; used internally)
    Choice(Vec<ItemType>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeqType {
    pub item: ItemType,
    pub occ: Occ,
}

impl SeqType {
    pub fn new(item: ItemType, occ: Occ) -> SeqType {
        SeqType { item, occ }
    }
    pub fn empty() -> SeqType {
        SeqType {
            item: ItemType::Item,
            occ: Occ::Zero,
        }
    }
    pub fn any() -> SeqType {
        SeqType {
            item: ItemType::Item,
            occ: Occ::Star,
        }
    }
    pub fn atomic(t: AT, occ: Occ) -> SeqType {
        SeqType {
            item: ItemType::Atomic(t),
            occ,
        }
    }
    pub fn is_any(&self) -> bool {
        self.item == ItemType::Item && self.occ == Occ::Star
    }
    pub fn matches(&self, seq: &[Item]) -> bool {
        if !self.occ.allows(seq.len()) {
            return false;
        }
        seq.iter().all(|i| self.item.matches(i))
    }
    pub fn subtype_of(&self, o: &SeqType) -> bool {
        if self.occ == Occ::Zero {
            return o.occ.allows_empty();
        }
        self.occ.subsumed_by(o.occ) && self.item.subtype_of(&o.item)
    }
    pub fn display(&self) -> String {
        if self.occ == Occ::Zero {
            return "empty-sequence()".into();
        }
        let s = self.item.display();
        let s = if matches!(self.item, ItemType::Function(_)) && self.occ != Occ::One {
            format!("({})", s)
        } else {
            s
        };
        format!("{}{}", s, self.occ.suffix())
    }
}

impl ItemType {
    pub fn matches(&self, it: &Item) -> bool {
        match self {
            ItemType::Item => true,
            ItemType::Atomic(t) => match it {
                Item::Atomic(a) => a.type_of().derives_from(*t),
                _ => false,
            },
            ItemType::Unknown(_) => false,
            ItemType::Kind(k) => match it {
                Item::Node(n) => k.matches(n),
                _ => false,
            },
            ItemType::AnyFunction => it.is_function(),
            ItemType::Function(ft) => match it {
                Item::Function(f) => {
                    let sig = f.signature();
                    if sig.params.len() != ft.params.len() {
                        return false;
                    }
                    // contravariant params, covariant result
                    ft.params
                        .iter()
                        .zip(sig.params.iter())
                        .all(|(req, have)| req.subtype_of(have))
                        && sig.ret.subtype_of(&ft.ret)
                }
                Item::Map(m) => {
                    if ft.params.len() != 1 {
                        return false;
                    }
                    let p = &ft.params[0];
                    if !matches!(p.item, ItemType::Atomic(_)) || p.occ != Occ::One {
                        return false;
                    }
                    if !ft.ret.occ.allows_empty() {
                        return false;
                    }
                    m.entries.iter().all(|(_, v)| ft.ret.matches(v))
                }
                Item::Array(a) => {
                    if ft.params.len() != 1 {
                        return false;
                    }
                    let p = &ft.params[0];
                    if !SeqType::atomic(AT::Integer, Occ::One).subtype_of(p) {
                        return false;
                    }
                    a.members.iter().all(|v| ft.ret.matches(v))
                }
                _ => false,
            },
            ItemType::AnyMap => matches!(it, Item::Map(_)),
            ItemType::Map(k, v) => match it {
                Item::Map(m) => m
                    .entries
                    .iter()
                    .all(|(key, val)| key.type_of().derives_from(*k) && v.matches(val)),
                _ => false,
            },
            ItemType::AnyArray => matches!(it, Item::Array(_)),
            ItemType::Array(t) => match it {
                Item::Array(a) => a.members.iter().all(|m| t.matches(m)),
                _ => false,
            },
            ItemType::Choice(v) => v.iter().any(|t| t.matches(it)),
        }
    }
    pub fn subtype_of(&self, o: &ItemType) -> bool {
        use ItemType::*;
        match (self, o) {
            (_, Item) => true,
            (Atomic(a), Atomic(b)) => a.derives_from(*b),
            (Kind(a), Kind(b)) => kind_subtype(a, b),
            (Function(_) | AnyMap | Map(..) | AnyArray | Array(_) | AnyFunction, AnyFunction) => {
                true
            }
            (Function(a), Function(b)) => {
                a.params.len() == b.params.len()
                    && b.params
                        .iter()
                        .zip(a.params.iter())
                        .all(|(x, y)| x.subtype_of(y))
                    && a.ret.subtype_of(&b.ret)
            }
            (Map(..), AnyMap) => true,
            (Map(k1, v1), Map(k2, v2)) => k1.derives_from(*k2) && v1.subtype_of(v2),
            (AnyMap, Function(b)) => {
                b.params.len() == 1
                    && SeqType::atomic(AT::AnyAtomic, Occ::One).subtype_of(&b.params[0])
                    && SeqType::any().subtype_of(&b.ret)
            }
            (Map(_, v), Function(b)) => {
                b.params.len() == 1
                    && SeqType::atomic(AT::AnyAtomic, Occ::One).subtype_of(&b.params[0])
                    && SeqType {
                        item: v.item.clone(),
                        occ: if v.occ.allows_many() {
                            Occ::Star
                        } else {
                            Occ::Opt
                        },
                    }
                    .subtype_of(&b.ret)
            }
            (Array(_), AnyArray) => true,
            (Array(a), Array(b)) => a.subtype_of(b),
            (AnyArray, Function(b)) => {
                b.params.len() == 1
                    && SeqType::atomic(AT::Integer, Occ::One).subtype_of(&b.params[0])
                    && SeqType::any().subtype_of(&b.ret)
            }
            (Array(t), Function(b)) => {
                b.params.len() == 1
                    && SeqType::atomic(AT::Integer, Occ::One).subtype_of(&b.params[0])
                    && t.subtype_of(&b.ret)
            }
            (Choice(v), x) => v.iter().all(|t| t.subtype_of(x)),
            (x, Choice(v)) => v.iter().any(|t| x.subtype_of(t)),
            (a, b) => a == b,
        }
    }
    pub fn display(&self) -> String {
        match self {
            ItemType::Item => "item()".into(),
            ItemType::Atomic(t) => format!("xs:{}", t.local_name()),
            ItemType::Unknown(q) => q.lexical(),
            ItemType::Kind(k) => kind_display(k),
            ItemType::AnyFunction => "function(*)".into(),
            ItemType::Function(f) => format!(
                "function({}) as {}",
                f.params
                    .iter()
                    .map(|p| p.display())
                    .collect::<Vec<_>>()
                    .join(", "),
                f.ret.display()
            ),
            ItemType::AnyMap => "map(*)".into(),
            ItemType::Map(k, v) => format!("map(xs:{}, {})", k.local_name(), v.display()),
            ItemType::AnyArray => "array(*)".into(),
            ItemType::Array(t) => format!("array({})", t.display()),
            ItemType::Choice(v) => v
                .iter()
                .map(|t| t.display())
                .collect::<Vec<_>>()
                .join(" | "),
        }
    }
}

fn kind_subtype(a: &KindTest, b: &KindTest) -> bool {
    use KindTest::*;
    match (a, b) {
        (_, AnyKind) => true,
        (Document(_), Document(None)) => true,
        (Element(..), Element(None, None, _)) => true,
        (Element(n1, t1, _), Element(n2, t2, _)) => {
            (n2.is_none() || n1 == n2 || matches!(n2, Some(NameTest::Any)))
                && (t2.is_none() || t1 == t2)
        }
        (Attribute(..), Attribute(None, None)) => true,
        (Attribute(n1, t1), Attribute(n2, t2)) => {
            (n2.is_none() || n1 == n2 || matches!(n2, Some(NameTest::Any)))
                && (t2.is_none() || t1 == t2)
        }
        (PI(_), PI(None)) => true,
        (x, y) => x == y,
    }
}

fn kind_display(k: &KindTest) -> String {
    match k {
        KindTest::AnyKind => "node()".into(),
        KindTest::Document(None) => "document-node()".into(),
        KindTest::Document(Some(e)) => format!("document-node({})", kind_display(e)),
        KindTest::Element(None, _, _) => "element()".into(),
        KindTest::Element(Some(n), _, _) => format!("element({})", nt_display(n)),
        KindTest::Attribute(None, _) => "attribute()".into(),
        KindTest::Attribute(Some(n), _) => format!("attribute({})", nt_display(n)),
        KindTest::SchemaElement(q) => format!("schema-element({})", q.lexical()),
        KindTest::SchemaAttribute(q) => format!("schema-attribute({})", q.lexical()),
        KindTest::PI(None) => "processing-instruction()".into(),
        KindTest::PI(Some(n)) => format!("processing-instruction({})", n),
        KindTest::Comment => "comment()".into(),
        KindTest::Text => "text()".into(),
        KindTest::Namespace => "namespace-node()".into(),
    }
}

fn nt_display(n: &NameTest) -> String {
    match n {
        NameTest::Any => "*".into(),
        NameTest::Name(q) => q.lexical(),
        NameTest::AnyLocal(ns) => format!("Q{{{}}}*", ns.as_deref().unwrap_or("")),
        NameTest::AnyNs(l) => format!("*:{}", l),
    }
}
