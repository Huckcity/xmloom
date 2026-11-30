//! Value comparison, general comparison helpers, deep-equal and arithmetic.

use super::atomic::*;
use super::datetime::*;
use super::decimal::Decimal;
use super::item::*;
use crate::error::*;
use crate::xml::tree::{NodeKind, NodeRef};
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    pub fn test(self, o: Ordering) -> bool {
        match self {
            CmpOp::Eq => o == Ordering::Equal,
            CmpOp::Ne => o != Ordering::Equal,
            CmpOp::Lt => o == Ordering::Less,
            CmpOp::Le => o != Ordering::Greater,
            CmpOp::Gt => o == Ordering::Greater,
            CmpOp::Ge => o != Ordering::Less,
        }
    }
    pub fn inverse(self) -> CmpOp {
        match self {
            CmpOp::Lt => CmpOp::Gt,
            CmpOp::Le => CmpOp::Ge,
            CmpOp::Gt => CmpOp::Lt,
            CmpOp::Ge => CmpOp::Le,
            x => x,
        }
    }
}

/// Collation abstraction: codepoint by default.
#[derive(Clone, Debug, PartialEq)]
pub enum Collation {
    Codepoint,
    /// ASCII case-insensitive (HTML)
    AsciiCI,
    /// UCA approximation with strength (primary = ignore case & accents, secondary = ignore case)
    Uca {
        strength: u8,
        numeric: bool,
    },
}

pub const CODEPOINT: &str = "http://www.w3.org/2005/xpath-functions/collation/codepoint";
pub const HTML_CI: &str =
    "http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive";
pub const UCA: &str = "http://www.w3.org/2013/collation/UCA";

impl Collation {
    pub fn from_uri(u: &str) -> Option<Collation> {
        if u == CODEPOINT {
            return Some(Collation::Codepoint);
        }
        if u == HTML_CI {
            return Some(Collation::AsciiCI);
        }
        if let Some(rest) = u.strip_prefix(UCA) {
            let params = rest.strip_prefix('?').unwrap_or("");
            let mut strength = 3;
            let mut numeric = false;
            let mut fallback = true;
            for kv in params.split([';', '&']) {
                if let Some((k, v)) = kv.split_once('=') {
                    match k {
                        "strength" => {
                            strength = match v {
                                "primary" | "1" => 1,
                                "secondary" | "2" => 2,
                                "tertiary" | "3" => 3,
                                "quaternary" | "4" => 4,
                                "identical" | "5" => 5,
                                _ => 3,
                            }
                        }
                        "numeric" => numeric = v == "yes",
                        "fallback" => fallback = v != "no",
                        "lang" | "caseFirst" | "alternate" | "backwards" | "normalization"
                        | "caseLevel" | "maxVariable" | "reorder" | "version" => {}
                        _ => {
                            if !fallback {
                                return None;
                            }
                        }
                    }
                }
            }
            return Some(Collation::Uca { strength, numeric });
        }
        None
    }
    pub fn key(&self, s: &str) -> String {
        match self {
            Collation::Codepoint => s.to_string(),
            Collation::AsciiCI => s.to_ascii_lowercase(),
            Collation::Uca { strength, .. } => {
                use unicode_normalization::UnicodeNormalization;
                let s: String = s
                    .chars()
                    .flat_map(|c| match c {
                        'ß' => vec!['s', 's'],
                        'æ' => vec!['a', 'e'],
                        'Æ' => vec!['A', 'E'],
                        'œ' => vec!['o', 'e'],
                        'Œ' => vec!['O', 'E'],
                        'ﬁ' => vec!['f', 'i'],
                        'ﬂ' => vec!['f', 'l'],
                        c => vec![c],
                    })
                    .collect();
                let s = s.as_str();
                if *strength <= 1 {
                    s.nfd()
                        .filter(|c| !is_combining(*c))
                        .flat_map(|c| c.to_lowercase())
                        .collect()
                } else if *strength == 2 {
                    s.nfd().flat_map(|c| c.to_lowercase()).collect()
                } else {
                    s.nfc().collect()
                }
            }
        }
    }
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        match self {
            Collation::Codepoint => a.chars().cmp(b.chars()),
            Collation::Uca { numeric: true, .. } => {
                let ka = self.key(a);
                let kb = self.key(b);
                numeric_cmp(&ka, &kb)
            }
            Collation::Uca { strength: 3.., .. } => {
                let ka = self.key(a);
                let kb = self.key(b);
                // tertiary: compare case-insensitively first, then lower before upper
                let la: String = ka.to_lowercase();
                let lb: String = kb.to_lowercase();
                match la.cmp(&lb) {
                    Ordering::Equal => kb.cmp(&ka).then(Ordering::Equal),
                    o => o,
                }
            }
            _ => self.key(a).cmp(&self.key(b)),
        }
    }
    pub fn equal(&self, a: &str, b: &str) -> bool {
        match self {
            Collation::Codepoint => a == b,
            _ => self.key(a) == self.key(b),
        }
    }
}

fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

fn numeric_cmp(a: &str, b: &str) -> Ordering {
    let (ac, bc): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < ac.len() && j < bc.len() {
        if ac[i].is_ascii_digit() && bc[j].is_ascii_digit() {
            let si = i;
            while i < ac.len() && ac[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < bc.len() && bc[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = ac[si..i]
                .iter()
                .collect::<String>()
                .trim_start_matches('0')
                .to_string();
            let nb: String = bc[sj..j]
                .iter()
                .collect::<String>()
                .trim_start_matches('0')
                .to_string();
            let o = na.len().cmp(&nb.len()).then(na.cmp(&nb));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = ac[i].cmp(&bc[j]);
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (ac.len() - i).cmp(&(bc.len() - j))
}

#[derive(Clone, Copy)]
pub enum Num {
    I(i128),
    D(Decimal),
    F(f32),
    Db(f64),
}

pub fn to_num(a: &Atomic) -> Option<Num> {
    Some(match a {
        Atomic::Integer(i, _) => Num::I(*i),
        Atomic::Decimal(d) => Num::D(*d),
        Atomic::Float(f) => Num::F(*f),
        Atomic::Double(d) => Num::Db(*d),
        _ => return None,
    })
}

fn rank(n: &Num) -> u8 {
    match n {
        Num::I(_) => 0,
        Num::D(_) => 1,
        Num::F(_) => 2,
        Num::Db(_) => 3,
    }
}

fn promote(n: Num, r: u8) -> Num {
    match (n, r) {
        (Num::I(i), 1) => Num::D(Decimal::from_i128(i)),
        (Num::I(i), 2) => Num::F(i as f32),
        (Num::I(i), 3) => Num::Db(i as f64),
        (Num::D(d), 2) => Num::F(d.to_string().parse().unwrap_or(f32::NAN)),
        (Num::D(d), 3) => Num::Db(d.to_f64()),
        (Num::F(f), 3) => Num::Db(f as f64),
        (x, _) => x,
    }
}

pub fn num_compare(a: &Atomic, b: &Atomic) -> Option<Ordering> {
    let (x, y) = (to_num(a)?, to_num(b)?);
    let r = rank(&x).max(rank(&y));
    match (promote(x, r), promote(y, r)) {
        (Num::I(a), Num::I(b)) => Some(a.cmp(&b)),
        (Num::D(a), Num::D(b)) => Some(a.cmp(&b)),
        (Num::F(a), Num::F(b)) => a.partial_cmp(&b),
        (Num::Db(a), Num::Db(b)) => a.partial_cmp(&b),
        _ => None,
    }
}

pub struct CmpCtx<'a> {
    pub collation: &'a Collation,
    pub implicit_tz: i16,
}

fn type_err(a: &Atomic, b: &Atomic) -> XError {
    XError::new(
        "XPTY0004",
        format!(
            "Cannot compare xs:{} with xs:{}",
            a.type_of().local_name(),
            b.type_of().local_name()
        ),
    )
}

/// Value comparison of two atomic values (untypedAtomic already cast as needed by caller:
/// for value comparisons untypedAtomic is treated as xs:string).
pub fn compare_atomic(a: &Atomic, b: &Atomic, op: CmpOp, cx: &CmpCtx) -> XResult<bool> {
    // NaN handling
    if a.is_numeric() && b.is_numeric() {
        return Ok(match num_compare(a, b) {
            Some(o) => op.test(o),
            None => op == CmpOp::Ne,
        });
    }
    let o = compare_order(a, b, op, cx)?;
    Ok(match o {
        Some(o) => op.test(o),
        None => op == CmpOp::Ne,
    })
}

/// Returns ordering (None = incomparable such as NaN)
pub fn compare_order(a: &Atomic, b: &Atomic, op: CmpOp, cx: &CmpCtx) -> XResult<Option<Ordering>> {
    let ordered = !matches!(op, CmpOp::Eq | CmpOp::Ne);
    match (a, b) {
        (
            Atomic::String(..) | Atomic::Untyped(_) | Atomic::AnyURI(_),
            Atomic::String(..) | Atomic::Untyped(_) | Atomic::AnyURI(_),
        ) => {
            let (x, y) = (a.to_str(), b.to_str());
            if !ordered {
                return Ok(Some(if cx.collation.equal(&x, &y) {
                    Ordering::Equal
                } else {
                    Ordering::Less
                }));
            }
            Ok(Some(cx.collation.compare(&x, &y)))
        }
        _ if a.is_numeric() && b.is_numeric() => Ok(num_compare(a, b)),
        (Atomic::Boolean(x), Atomic::Boolean(y)) => Ok(Some(x.cmp(y))),
        (Atomic::Duration(x, tx), Atomic::Duration(y, ty)) => {
            if ordered {
                match (tx, ty) {
                    (AT::YearMonthDuration, AT::YearMonthDuration) => {
                        Ok(Some(x.months.cmp(&y.months)))
                    }
                    (AT::DayTimeDuration, AT::DayTimeDuration) => Ok(Some(x.secs.cmp(&y.secs))),
                    _ => Err(type_err(a, b)),
                }
            } else {
                Ok(Some(if x.months == y.months && x.secs == y.secs {
                    Ordering::Equal
                } else {
                    Ordering::Less
                }))
            }
        }
        (Atomic::DateTime(x, tx), Atomic::DateTime(y, ty)) => {
            if tx.primitive() != ty.primitive() {
                return Err(type_err(a, b));
            }
            let p = tx.primitive();
            if ordered
                && matches!(
                    p,
                    AT::GYearMonth | AT::GYear | AT::GMonthDay | AT::GDay | AT::GMonth
                )
            {
                return Err(type_err(a, b));
            }
            Ok(Some(dt_compare(x, y, p, cx.implicit_tz)))
        }
        (Atomic::QName(x), Atomic::QName(y)) | (Atomic::Notation(x), Atomic::Notation(y)) => {
            if ordered {
                return Err(type_err(a, b));
            }
            Ok(Some(if x == y {
                Ordering::Equal
            } else {
                Ordering::Less
            }))
        }
        (Atomic::HexBinary(x), Atomic::HexBinary(y))
        | (Atomic::Base64Binary(x), Atomic::Base64Binary(y)) => Ok(Some(x.cmp(y))),
        _ => Err(type_err(a, b)),
    }
}

pub fn dt_compare(x: &DT, y: &DT, prim: AT, implicit_tz: i16) -> Ordering {
    match prim {
        AT::Time => {
            // times compared on reference date 1972-12-31
            let mut a = *x;
            let mut b = *y;
            a.year = 1972;
            a.month = 12;
            a.day = 31;
            b.year = 1972;
            b.month = 12;
            b.day = 31;
            a.compare(&b, implicit_tz)
        }
        _ => x.compare(y, implicit_tz),
    }
}

/// Typed value (atomization) of a node: schema-less, so untypedAtomic (or string for
/// comments/PIs, anyURI-less namespace nodes as string).
pub fn node_typed_value(n: &NodeRef) -> Atomic {
    match n.kind() {
        NodeKind::Comment | NodeKind::PI | NodeKind::Namespace => {
            Atomic::String(n.string_value_rc(), AT::String)
        }
        _ => Atomic::Untyped(n.string_value_rc()),
    }
}

/// deep-equal per F&O 3.1
pub fn deep_equal(a: &[Item], b: &[Item], cx: &CmpCtx) -> XResult<bool> {
    if a.len() != b.len() {
        return Ok(false);
    }
    for (x, y) in a.iter().zip(b.iter()) {
        if !deep_equal_item(x, y, cx)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn atomic_deep_eq(x: &Atomic, y: &Atomic, cx: &CmpCtx) -> bool {
    if x.is_nan() && y.is_nan() {
        return true;
    }
    match compare_order(x, y, CmpOp::Eq, cx) {
        Ok(Some(o)) => o == Ordering::Equal,
        _ => false,
    }
}

pub fn deep_equal_item(x: &Item, y: &Item, cx: &CmpCtx) -> XResult<bool> {
    match (x, y) {
        (Item::Atomic(a), Item::Atomic(b)) => Ok(atomic_deep_eq(a, b, cx)),
        (Item::Node(a), Item::Node(b)) => Ok(deep_equal_node(a, b, cx)),
        (Item::Map(a), Item::Map(b)) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for (k, v) in &a.entries {
                match b.get(k) {
                    Some(v2) => {
                        if !deep_equal(v, v2, cx)? {
                            return Ok(false);
                        }
                    }
                    None => return Ok(false),
                }
            }
            Ok(true)
        }
        (Item::Array(a), Item::Array(b)) => {
            if a.members.len() != b.members.len() {
                return Ok(false);
            }
            for (m1, m2) in a.members.iter().zip(b.members.iter()) {
                if !deep_equal(m1, m2, cx)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Item::Function(_), _) | (_, Item::Function(_)) => Err(XError::new(
            "FOTY0015",
            "deep-equal applied to a function item",
        )),
        _ => Ok(false),
    }
}

fn significant_children(n: &NodeRef) -> Vec<NodeRef> {
    n.children()
        .filter(|c| !matches!(c.kind(), NodeKind::Comment | NodeKind::PI))
        .collect()
}

pub fn deep_equal_node(a: &NodeRef, b: &NodeRef, cx: &CmpCtx) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        NodeKind::Document => children_eq(a, b, cx),
        NodeKind::Element => {
            if a.name() != b.name() {
                return false;
            }
            let aa: Vec<NodeRef> = a.attributes().collect();
            let ba: Vec<NodeRef> = b.attributes().collect();
            if aa.len() != ba.len() {
                return false;
            }
            for x in &aa {
                match ba.iter().find(|y| y.name() == x.name()) {
                    Some(y) => {
                        if !cx.collation.equal(&x.value(), &y.value()) {
                            return false;
                        }
                    }
                    None => return false,
                }
            }
            children_eq(a, b, cx)
        }
        NodeKind::Attribute => a.name() == b.name() && cx.collation.equal(&a.value(), &b.value()),
        NodeKind::PI | NodeKind::Namespace => a.name() == b.name() && a.value() == b.value(),
        NodeKind::Text | NodeKind::Comment => cx.collation.equal(&a.value(), &b.value()),
    }
}

fn children_eq(a: &NodeRef, b: &NodeRef, cx: &CmpCtx) -> bool {
    let ca = significant_children(a);
    let cb = significant_children(b);
    if ca.len() != cb.len() {
        return false;
    }
    ca.iter()
        .zip(cb.iter())
        .all(|(x, y)| deep_equal_node(x, y, cx))
}

// ---------------- arithmetic ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
}

fn overflow() -> XError {
    XError::new("FOAR0002", "Numeric overflow")
}

fn dec_result(d: Option<Decimal>) -> XResult<Atomic> {
    d.map(Atomic::Decimal).ok_or_else(overflow)
}

pub fn arith_numeric(a: &Atomic, b: &Atomic, op: ArithOp) -> XResult<Atomic> {
    let (x, y) = (to_num(a).unwrap(), to_num(b).unwrap());
    let r = rank(&x).max(rank(&y));
    match (promote(x, r), promote(y, r)) {
        (Num::I(a), Num::I(b)) => match op {
            ArithOp::Add => a.checked_add(b).map(Atomic::int).ok_or_else(overflow),
            ArithOp::Sub => a.checked_sub(b).map(Atomic::int).ok_or_else(overflow),
            ArithOp::Mul => a.checked_mul(b).map(Atomic::int).ok_or_else(overflow),
            ArithOp::Div => {
                if b == 0 {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                dec_result(Decimal::from_i128(a).div(Decimal::from_i128(b)))
            }
            ArithOp::IDiv => {
                if b == 0 {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                Ok(Atomic::int(a / b))
            }
            ArithOp::Mod => {
                if b == 0 {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                Ok(Atomic::int(a % b))
            }
        },
        (Num::D(a), Num::D(b)) => match op {
            ArithOp::Add => dec_result(a.add(b)),
            ArithOp::Sub => dec_result(a.sub(b)),
            ArithOp::Mul => dec_result(a.mul(b)),
            ArithOp::Div => {
                if b.is_zero() {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                dec_result(a.div(b))
            }
            ArithOp::IDiv => {
                if b.is_zero() {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                a.idiv(b).map(Atomic::int).ok_or_else(overflow)
            }
            ArithOp::Mod => {
                if b.is_zero() {
                    return Err(XError::new("FOAR0001", "Division by zero"));
                }
                dec_result(a.rem(b))
            }
        },
        (Num::F(a), Num::F(b)) => match op {
            ArithOp::Add => Ok(Atomic::Float(a + b)),
            ArithOp::Sub => Ok(Atomic::Float(a - b)),
            ArithOp::Mul => Ok(Atomic::Float(a * b)),
            ArithOp::Div => Ok(Atomic::Float(a / b)),
            ArithOp::Mod => Ok(Atomic::Float(a % b)),
            ArithOp::IDiv => float_idiv(a as f64, b as f64),
        },
        (Num::Db(a), Num::Db(b)) => match op {
            ArithOp::Add => Ok(Atomic::Double(a + b)),
            ArithOp::Sub => Ok(Atomic::Double(a - b)),
            ArithOp::Mul => Ok(Atomic::Double(a * b)),
            ArithOp::Div => Ok(Atomic::Double(a / b)),
            ArithOp::Mod => Ok(Atomic::Double(a % b)),
            ArithOp::IDiv => float_idiv(a, b),
        },
        _ => unreachable!(),
    }
}

fn float_idiv(a: f64, b: f64) -> XResult<Atomic> {
    if b == 0.0 {
        return Err(XError::new("FOAR0001", "Division by zero"));
    }
    if a.is_nan() || b.is_nan() || a.is_infinite() {
        return Err(XError::new("FOAR0002", "Invalid operand for idiv"));
    }
    let q = (a / b).trunc();
    if q.abs() >= 1.7e38 {
        return Err(overflow());
    }
    // use decimal for exactness where possible
    if let (Some(da), Some(db)) = (Decimal::from_f64(a), Decimal::from_f64(b)) {
        if let Some(i) = da.idiv(db) {
            return Ok(Atomic::int(i));
        }
    }
    Ok(Atomic::int(q as i128))
}

/// Arithmetic on atomic operands (already atomized; untypedAtomic cast to double by caller).
pub fn arith(a: &Atomic, b: &Atomic, op: ArithOp, implicit_tz: i16) -> XResult<Atomic> {
    if a.is_numeric() && b.is_numeric() {
        return arith_numeric(a, b, op);
    }
    let terr = || {
        XError::new(
            "XPTY0004",
            format!(
                "Arithmetic {:?} not defined on xs:{} and xs:{}",
                op,
                a.type_of().local_name(),
                b.type_of().local_name()
            ),
        )
    };
    match (a, b) {
        (Atomic::Duration(x, tx), Atomic::Duration(y, ty)) => match (tx, ty, op) {
            (AT::YearMonthDuration, AT::YearMonthDuration, ArithOp::Add) => Ok(Atomic::Duration(
                Duration {
                    months: x
                        .months
                        .checked_add(y.months)
                        .ok_or_else(|| XError::new("FODT0002", "duration overflow"))?,
                    secs: Decimal::ZERO,
                },
                AT::YearMonthDuration,
            )),
            (AT::YearMonthDuration, AT::YearMonthDuration, ArithOp::Sub) => Ok(Atomic::Duration(
                Duration {
                    months: x
                        .months
                        .checked_sub(y.months)
                        .ok_or_else(|| XError::new("FODT0002", "duration overflow"))?,
                    secs: Decimal::ZERO,
                },
                AT::YearMonthDuration,
            )),
            (AT::YearMonthDuration, AT::YearMonthDuration, ArithOp::Div) => {
                if y.months == 0 {
                    return Err(XError::new("FOAR0001", "Division by zero duration"));
                }
                dec_result(
                    Decimal::from_i128(x.months as i128).div(Decimal::from_i128(y.months as i128)),
                )
            }
            (AT::DayTimeDuration, AT::DayTimeDuration, ArithOp::Add) => Ok(Atomic::Duration(
                Duration {
                    months: 0,
                    secs: x
                        .secs
                        .add(y.secs)
                        .ok_or_else(|| XError::new("FODT0002", "duration overflow"))?,
                },
                AT::DayTimeDuration,
            )),
            (AT::DayTimeDuration, AT::DayTimeDuration, ArithOp::Sub) => Ok(Atomic::Duration(
                Duration {
                    months: 0,
                    secs: x
                        .secs
                        .sub(y.secs)
                        .ok_or_else(|| XError::new("FODT0002", "duration overflow"))?,
                },
                AT::DayTimeDuration,
            )),
            (AT::DayTimeDuration, AT::DayTimeDuration, ArithOp::Div) => {
                if y.secs.is_zero() {
                    return Err(XError::new("FOAR0001", "Division by zero duration"));
                }
                dec_result(x.secs.div(y.secs))
            }
            _ => Err(terr()),
        },
        (Atomic::Duration(x, tx), n) | (n, Atomic::Duration(x, tx))
            if n.is_numeric() && matches!(tx, AT::YearMonthDuration | AT::DayTimeDuration) =>
        {
            let dur_first = matches!(a, Atomic::Duration(..));
            match op {
                ArithOp::Mul => {}
                ArithOp::Div if dur_first => {}
                _ => return Err(terr()),
            }
            let f = n.to_f64();
            if f.is_nan() {
                return Err(XError::new("FOCA0005", "NaN in duration arithmetic"));
            }
            if op == ArithOp::Div && f == 0.0 {
                return Err(XError::new("FODT0002", "Duration division by zero"));
            }
            if f.is_infinite() && op == ArithOp::Mul {
                return Err(XError::new("FODT0002", "Duration overflow"));
            }
            let factor: Option<Decimal> = match n {
                Atomic::Integer(i, _) => Some(Decimal::from_i128(*i)),
                Atomic::Decimal(d) => Some(*d),
                _ => Decimal::from_f64(f),
            };
            if *tx == AT::YearMonthDuration {
                let m = Decimal::from_i128(x.months as i128);
                let r = if op == ArithOp::Mul {
                    match factor {
                        Some(fd) => m.mul(fd),
                        None => Decimal::from_f64(x.months as f64 * f),
                    }
                } else {
                    match (factor, f) {
                        (_, f) if f.is_infinite() => Some(Decimal::ZERO),
                        (Some(fd), _) => m.div(fd),
                        (None, f) => Decimal::from_f64(x.months as f64 / f),
                    }
                }
                .ok_or_else(|| XError::new("FODT0002", "Duration overflow"))?;
                let months = r
                    .round(0, false)
                    .ok_or_else(|| XError::new("FODT0002", "overflow"))?
                    .m;
                if months.abs() > i64::MAX as i128 {
                    return Err(XError::new("FODT0002", "Duration overflow"));
                }
                Ok(Atomic::Duration(
                    Duration {
                        months: months as i64,
                        secs: Decimal::ZERO,
                    },
                    AT::YearMonthDuration,
                ))
            } else {
                let r = if op == ArithOp::Mul {
                    match factor {
                        Some(fd) => x.secs.mul(fd),
                        None => Decimal::from_f64(x.secs.to_f64() * f),
                    }
                } else if f.is_infinite() {
                    Some(Decimal::ZERO)
                } else {
                    match factor {
                        Some(fd) => x.secs.div(fd),
                        None => Decimal::from_f64(x.secs.to_f64() / f),
                    }
                }
                .ok_or_else(|| XError::new("FODT0002", "Duration overflow"))?;
                // round to microsecond precision? keep up to 6 fractional digits
                let r = r.round_to_scale(6).norm();
                Ok(Atomic::Duration(
                    Duration { months: 0, secs: r },
                    AT::DayTimeDuration,
                ))
            }
        }
        (Atomic::DateTime(x, tx), Atomic::DateTime(y, ty)) if op == ArithOp::Sub => {
            let p = tx.primitive();
            if p != ty.primitive() || !matches!(p, AT::DateTime | AT::Date | AT::Time) {
                return Err(terr());
            }
            let (mut x2, mut y2) = (*x, *y);
            if p == AT::Time {
                x2.year = 1972;
                x2.month = 12;
                x2.day = 31;
                y2.year = 1972;
                y2.month = 12;
                y2.day = 31;
            }
            let d = x2
                .timeline(implicit_tz)
                .sub(y2.timeline(implicit_tz))
                .ok_or_else(overflow)?;
            Ok(Atomic::Duration(
                Duration { months: 0, secs: d },
                AT::DayTimeDuration,
            ))
        }
        (Atomic::DateTime(x, tx), Atomic::Duration(d, td))
        | (Atomic::Duration(d, td), Atomic::DateTime(x, tx)) => {
            let dt_first = matches!(a, Atomic::DateTime(..));
            if !(op == ArithOp::Add || (op == ArithOp::Sub && dt_first)) {
                return Err(terr());
            }
            let p = tx.primitive();
            if !matches!(p, AT::DateTime | AT::Date | AT::Time)
                || !matches!(td, AT::YearMonthDuration | AT::DayTimeDuration)
            {
                return Err(terr());
            }
            if p == AT::Time && *td == AT::YearMonthDuration {
                return Err(terr());
            }
            let dd = if op == ArithOp::Sub {
                Duration {
                    months: -d.months,
                    secs: d.secs.neg(),
                }
            } else {
                *d
            };
            let mut r = add_duration(x, &dd)
                .ok_or_else(|| XError::new("FODT0001", "Date/time overflow"))?;
            if p == AT::Date {
                r.hour = 0;
                r.minute = 0;
                r.sec = Decimal::ZERO;
                // date + dayTimeDuration: drop time part (round down)
            }
            if p == AT::Time {
                r.year = 1972;
                r.month = 12;
                r.day = 31;
            }
            if r.year.abs() > 999_999_999 {
                return Err(XError::new("FODT0001", "Date/time overflow"));
            }
            Ok(Atomic::DateTime(r, *tx))
        }
        _ => Err(terr()),
    }
}

pub fn rc(s: &str) -> Rc<str> {
    Rc::from(s)
}
