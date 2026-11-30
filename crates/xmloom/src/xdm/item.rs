//! XDM items: nodes, atomic values, function items, maps and arrays.

use super::atomic::*;
use super::datetime::DtKind;
use super::decimal::Decimal;
use crate::xml::tree::{NodeKind, NodeRef};
use crate::xpath::func::Function;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub enum Item {
    Node(NodeRef),
    Atomic(Atomic),
    Function(Rc<Function>),
    Map(Rc<XMap>),
    Array(Rc<XArray>),
}

pub type Seq = Vec<Item>;

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Item::Node(n) => write!(f, "{:?}", n),
            Item::Atomic(a) => write!(f, "{:?}", a),
            Item::Function(_) => write!(f, "function"),
            Item::Map(m) => write!(f, "map({})", m.len()),
            Item::Array(a) => write!(f, "array({})", a.members.len()),
        }
    }
}

impl Item {
    pub fn str(s: &str) -> Item {
        Item::Atomic(Atomic::str(s))
    }
    pub fn string(s: String) -> Item {
        Item::Atomic(Atomic::string(s))
    }
    pub fn int(i: i128) -> Item {
        Item::Atomic(Atomic::int(i))
    }
    pub fn bool(b: bool) -> Item {
        Item::Atomic(Atomic::Boolean(b))
    }
    pub fn double(d: f64) -> Item {
        Item::Atomic(Atomic::Double(d))
    }
    pub fn decimal(d: Decimal) -> Item {
        Item::Atomic(Atomic::Decimal(d))
    }
    pub fn as_node(&self) -> Option<&NodeRef> {
        match self {
            Item::Node(n) => Some(n),
            _ => None,
        }
    }
    pub fn is_node(&self) -> bool {
        matches!(self, Item::Node(_))
    }
    pub fn is_function(&self) -> bool {
        matches!(self, Item::Function(_) | Item::Map(_) | Item::Array(_))
    }
}

/// Normalised key used for map lookups (op:same-key semantics).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum MapKey {
    Str(Rc<str>),
    Dec(i128, u32),
    Bits(u64),
    NaN,
    Bool(bool),
    Dt(u8, bool, i128, u32),
    Dur(i64, i128, u32),
    QName(Rc<str>, Rc<str>),
    Bin(u8, Rc<[u8]>),
}

/// Exact decimal value of a finite double, if it fits in our Decimal.
pub fn f64_exact_decimal(f: f64) -> Option<Decimal> {
    if !f.is_finite() {
        return None;
    }
    if f == 0.0 {
        return Some(Decimal::ZERO);
    }
    let bits = f.to_bits();
    let sign = if bits >> 63 == 1 { -1i128 } else { 1 };
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let frac = (bits & ((1u64 << 52) - 1)) as i128;
    let (mant, e) = if exp == 0 {
        (frac, -1074)
    } else {
        (frac | (1i128 << 52), exp - 1075)
    };
    if e >= 0 {
        if e > 70 {
            return None;
        }
        let v = mant.checked_mul(1i128.checked_shl(e as u32)?)?;
        return Some(Decimal::new(sign * v, 0));
    }
    // mant * 2^e = mant * 5^-e / 10^-e
    let k = (-e) as u32;
    if k > 38 {
        // strip trailing zero bits first
        let tz = mant.trailing_zeros().min(k);
        let mant2 = mant >> tz;
        let k2 = k - tz;
        if k2 > 38 {
            return None;
        }
        let p5 = 5i128.checked_pow(k2)?;
        return Some(Decimal::new(sign * mant2.checked_mul(p5)?, k2));
    }
    let tz = mant.trailing_zeros().min(k);
    let mant2 = mant >> tz;
    let k2 = k - tz;
    let p5 = 5i128.checked_pow(k2)?;
    Some(Decimal::new(sign * mant2.checked_mul(p5)?, k2))
}

fn num_key(d: Option<Decimal>, bits: u64) -> MapKey {
    match d {
        Some(d) => {
            let d = d.norm();
            MapKey::Dec(d.m, d.s)
        }
        None => MapKey::Bits(bits),
    }
}

pub fn map_key(a: &Atomic) -> MapKey {
    match a {
        Atomic::String(s, _) | Atomic::Untyped(s) | Atomic::AnyURI(s) => MapKey::Str(s.clone()),
        Atomic::Boolean(b) => MapKey::Bool(*b),
        Atomic::Integer(i, _) => MapKey::Dec(*i, 0),
        Atomic::Decimal(d) => {
            let d = d.norm();
            MapKey::Dec(d.m, d.s)
        }
        Atomic::Double(f) => {
            if f.is_nan() {
                MapKey::NaN
            } else if *f == 0.0 {
                MapKey::Dec(0, 0)
            } else {
                num_key(f64_exact_decimal(*f), f.to_bits())
            }
        }
        Atomic::Float(f) => {
            let d = *f as f64;
            if d.is_nan() {
                MapKey::NaN
            } else if d == 0.0 {
                MapKey::Dec(0, 0)
            } else {
                num_key(f64_exact_decimal(d), d.to_bits())
            }
        }
        Atomic::DateTime(dt, t) => {
            let kind = match t.primitive() {
                AT::DateTime => DtKind::DateTime,
                AT::Date => DtKind::Date,
                AT::Time => DtKind::Time,
                AT::GYearMonth => DtKind::GYearMonth,
                AT::GYear => DtKind::GYear,
                AT::GMonthDay => DtKind::GMonthDay,
                AT::GDay => DtKind::GDay,
                _ => DtKind::GMonth,
            } as u8;
            let tl = dt.timeline(0).norm();
            MapKey::Dt(kind, dt.tz.is_some(), tl.m, tl.s)
        }
        Atomic::Duration(d, _) => {
            let s = d.secs.norm();
            MapKey::Dur(d.months, s.m, s.s)
        }
        Atomic::QName(q) | Atomic::Notation(q) => MapKey::QName(
            q.ns.clone().unwrap_or_else(|| Rc::from("")),
            q.local.clone(),
        ),
        Atomic::HexBinary(b) => MapKey::Bin(0, b.clone()),
        Atomic::Base64Binary(b) => MapKey::Bin(1, b.clone()),
    }
}

#[derive(Clone, Default)]
pub struct XMap {
    pub entries: Vec<(Atomic, Seq)>,
    pub index: HashMap<MapKey, usize>,
}

impl XMap {
    pub fn new() -> XMap {
        XMap::default()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(&self, k: &Atomic) -> Option<&Seq> {
        self.index.get(&map_key(k)).map(|&i| &self.entries[i].1)
    }
    pub fn contains(&self, k: &Atomic) -> bool {
        self.index.contains_key(&map_key(k))
    }
    pub fn insert(&mut self, k: Atomic, v: Seq) {
        let mk = map_key(&k);
        if let Some(&i) = self.index.get(&mk) {
            self.entries[i] = (k, v);
        } else {
            self.index.insert(mk, self.entries.len());
            self.entries.push((k, v));
        }
    }
    pub fn remove(&mut self, k: &Atomic) {
        let mk = map_key(k);
        if let Some(i) = self.index.remove(&mk) {
            self.entries.remove(i);
            for v in self.index.values_mut() {
                if *v > i {
                    *v -= 1;
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct XArray {
    pub members: Vec<Seq>,
}

/// Is a node an element/document etc. — helper
pub fn node_kind_name(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Document => "document-node()",
        NodeKind::Element => "element()",
        NodeKind::Attribute => "attribute()",
        NodeKind::Text => "text()",
        NodeKind::Comment => "comment()",
        NodeKind::PI => "processing-instruction()",
        NodeKind::Namespace => "namespace-node()",
    }
}
