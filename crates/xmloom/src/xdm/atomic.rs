//! Atomic types, values, canonical lexical forms and casting.

use super::datetime::*;
use super::decimal::Decimal;
use crate::error::*;
use crate::xml::parser::{is_name, is_name_char, is_ncname};
use crate::xml::tree::QName;
use std::rc::Rc;

pub const XS: &str = "http://www.w3.org/2001/XMLSchema";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum AT {
    AnyAtomic,
    Untyped,
    String,
    NormalizedString,
    Token,
    Language,
    NMTOKEN,
    Name,
    NCName,
    ID,
    IDREF,
    ENTITY,
    AnyURI,
    Boolean,
    Decimal,
    Integer,
    NonPositiveInteger,
    NegativeInteger,
    Long,
    Int,
    Short,
    Byte,
    NonNegativeInteger,
    UnsignedLong,
    UnsignedInt,
    UnsignedShort,
    UnsignedByte,
    PositiveInteger,
    Float,
    Double,
    Duration,
    YearMonthDuration,
    DayTimeDuration,
    DateTime,
    DateTimeStamp,
    Date,
    Time,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
    QName,
    Notation,
    HexBinary,
    Base64Binary,
    /// union of numeric types (xs:numeric)
    Numeric,
    /// list types (only usable as cast targets)
    NMTOKENS,
    IDREFS,
    ENTITIES,
    Error,
    AnySimpleType,
    AnyType,
    Untyped_,
}

impl AT {
    pub fn parent(self) -> Option<AT> {
        use AT::*;
        Some(match self {
            AnyAtomic => AnySimpleType,
            AnySimpleType => AnyType,
            AnyType | Untyped_ => return None,
            NormalizedString => String,
            Token => NormalizedString,
            Language | NMTOKEN | Name => Token,
            NCName => Name,
            ID | IDREF | ENTITY => NCName,
            Integer => Decimal,
            NonPositiveInteger | Long | NonNegativeInteger => Integer,
            NegativeInteger => NonPositiveInteger,
            Int => Long,
            Short => Int,
            Byte => Short,
            UnsignedLong | PositiveInteger => NonNegativeInteger,
            UnsignedInt => UnsignedLong,
            UnsignedShort => UnsignedInt,
            UnsignedByte => UnsignedShort,
            YearMonthDuration | DayTimeDuration => Duration,
            DateTimeStamp => DateTime,
            NMTOKENS | IDREFS | ENTITIES | Numeric | Error => AnySimpleType,
            _ => AnyAtomic,
        })
    }
    pub fn derives_from(self, base: AT) -> bool {
        if base == AT::Numeric {
            return self.derives_from(AT::Decimal)
                || self == AT::Float
                || self == AT::Double
                || self == AT::Numeric;
        }
        let mut t = Some(self);
        while let Some(x) = t {
            if x == base {
                return true;
            }
            t = x.parent();
        }
        false
    }
    pub fn primitive(self) -> AT {
        use AT::*;
        let mut t = self;
        loop {
            match t.parent() {
                Some(AnyAtomic) | None => return t,
                Some(p) => {
                    if p == AnySimpleType {
                        return t;
                    }
                    t = p
                }
            }
        }
    }
    pub fn is_integer(self) -> bool {
        self.derives_from(AT::Integer)
    }
    pub fn is_numeric(self) -> bool {
        self.derives_from(AT::Numeric)
    }
    pub fn is_string_like(self) -> bool {
        self.derives_from(AT::String) || self == AT::Untyped || self == AT::AnyURI
    }
    pub fn local_name(self) -> &'static str {
        use AT::*;
        match self {
            AnyAtomic => "anyAtomicType",
            Untyped => "untypedAtomic",
            String => "string",
            NormalizedString => "normalizedString",
            Token => "token",
            Language => "language",
            NMTOKEN => "NMTOKEN",
            Name => "Name",
            NCName => "NCName",
            ID => "ID",
            IDREF => "IDREF",
            ENTITY => "ENTITY",
            AnyURI => "anyURI",
            Boolean => "boolean",
            Decimal => "decimal",
            Integer => "integer",
            NonPositiveInteger => "nonPositiveInteger",
            NegativeInteger => "negativeInteger",
            Long => "long",
            Int => "int",
            Short => "short",
            Byte => "byte",
            NonNegativeInteger => "nonNegativeInteger",
            UnsignedLong => "unsignedLong",
            UnsignedInt => "unsignedInt",
            UnsignedShort => "unsignedShort",
            UnsignedByte => "unsignedByte",
            PositiveInteger => "positiveInteger",
            Float => "float",
            Double => "double",
            Duration => "duration",
            YearMonthDuration => "yearMonthDuration",
            DayTimeDuration => "dayTimeDuration",
            DateTime => "dateTime",
            DateTimeStamp => "dateTimeStamp",
            Date => "date",
            Time => "time",
            GYearMonth => "gYearMonth",
            GYear => "gYear",
            GMonthDay => "gMonthDay",
            GDay => "gDay",
            GMonth => "gMonth",
            QName => "QName",
            Notation => "NOTATION",
            HexBinary => "hexBinary",
            Base64Binary => "base64Binary",
            Numeric => "numeric",
            NMTOKENS => "NMTOKENS",
            IDREFS => "IDREFS",
            ENTITIES => "ENTITIES",
            Error => "error",
            AnySimpleType => "anySimpleType",
            AnyType => "anyType",
            Untyped_ => "untyped",
        }
    }
    pub fn from_local(n: &str) -> Option<AT> {
        use AT::*;
        Some(match n {
            "anyAtomicType" => AnyAtomic,
            "untypedAtomic" => Untyped,
            "string" => String,
            "normalizedString" => NormalizedString,
            "token" => Token,
            "language" => Language,
            "NMTOKEN" => NMTOKEN,
            "Name" => Name,
            "NCName" => NCName,
            "ID" => ID,
            "IDREF" => IDREF,
            "ENTITY" => ENTITY,
            "anyURI" => AnyURI,
            "boolean" => Boolean,
            "decimal" => Decimal,
            "integer" => Integer,
            "nonPositiveInteger" => NonPositiveInteger,
            "negativeInteger" => NegativeInteger,
            "long" => Long,
            "int" => Int,
            "short" => Short,
            "byte" => Byte,
            "nonNegativeInteger" => NonNegativeInteger,
            "unsignedLong" => UnsignedLong,
            "unsignedInt" => UnsignedInt,
            "unsignedShort" => UnsignedShort,
            "unsignedByte" => UnsignedByte,
            "positiveInteger" => PositiveInteger,
            "float" => Float,
            "double" => Double,
            "duration" => Duration,
            "yearMonthDuration" => YearMonthDuration,
            "dayTimeDuration" => DayTimeDuration,
            "dateTime" => DateTime,
            "dateTimeStamp" => DateTimeStamp,
            "date" => Date,
            "time" => Time,
            "gYearMonth" => GYearMonth,
            "gYear" => GYear,
            "gMonthDay" => GMonthDay,
            "gDay" => GDay,
            "gMonth" => GMonth,
            "QName" => QName,
            "NOTATION" => Notation,
            "hexBinary" => HexBinary,
            "base64Binary" => Base64Binary,
            "numeric" => Numeric,
            "NMTOKENS" => NMTOKENS,
            "IDREFS" => IDREFS,
            "ENTITIES" => ENTITIES,
            "error" => Error,
            "anySimpleType" => AnySimpleType,
            "anyType" => AnyType,
            "untyped" => Untyped_,
            _ => return None,
        })
    }
    pub fn qname(self) -> QName {
        QName::new(Some("xs"), Some(XS), self.local_name())
    }
    /// Is this a type that may appear as an atomic type in a SequenceType
    pub fn is_atomic(self) -> bool {
        !matches!(
            self,
            AT::NMTOKENS
                | AT::IDREFS
                | AT::ENTITIES
                | AT::AnySimpleType
                | AT::AnyType
                | AT::Untyped_
                | AT::Error
        )
    }
    pub fn is_abstract(self) -> bool {
        matches!(
            self,
            AT::AnyAtomic
                | AT::Notation
                | AT::Numeric
                | AT::AnySimpleType
                | AT::AnyType
                | AT::Untyped_
        )
    }
    fn dt_kind(self) -> Option<DtKind> {
        Some(match self {
            AT::DateTime | AT::DateTimeStamp => DtKind::DateTime,
            AT::Date => DtKind::Date,
            AT::Time => DtKind::Time,
            AT::GYearMonth => DtKind::GYearMonth,
            AT::GYear => DtKind::GYear,
            AT::GMonthDay => DtKind::GMonthDay,
            AT::GDay => DtKind::GDay,
            AT::GMonth => DtKind::GMonth,
            _ => return None,
        })
    }
    fn dur_kind(self) -> Option<DurKind> {
        Some(match self {
            AT::Duration => DurKind::Duration,
            AT::YearMonthDuration => DurKind::YearMonth,
            AT::DayTimeDuration => DurKind::DayTime,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub enum Atomic {
    Untyped(Rc<str>),
    String(Rc<str>, AT),
    AnyURI(Rc<str>),
    Boolean(bool),
    Decimal(Decimal),
    Integer(i128, AT),
    Float(f32),
    Double(f64),
    Duration(Duration, AT),
    DateTime(DT, AT),
    QName(QName),
    Notation(QName),
    HexBinary(Rc<[u8]>),
    Base64Binary(Rc<[u8]>),
}

impl Atomic {
    pub fn str(s: &str) -> Atomic {
        Atomic::String(Rc::from(s), AT::String)
    }
    pub fn string(s: String) -> Atomic {
        Atomic::String(Rc::from(s), AT::String)
    }
    pub fn int(i: i128) -> Atomic {
        Atomic::Integer(i, AT::Integer)
    }
    pub fn type_of(&self) -> AT {
        match self {
            Atomic::Untyped(_) => AT::Untyped,
            Atomic::String(_, t) => *t,
            Atomic::AnyURI(_) => AT::AnyURI,
            Atomic::Boolean(_) => AT::Boolean,
            Atomic::Decimal(_) => AT::Decimal,
            Atomic::Integer(_, t) => *t,
            Atomic::Float(_) => AT::Float,
            Atomic::Double(_) => AT::Double,
            Atomic::Duration(_, t) => *t,
            Atomic::DateTime(_, t) => *t,
            Atomic::QName(_) => AT::QName,
            Atomic::Notation(_) => AT::Notation,
            Atomic::HexBinary(_) => AT::HexBinary,
            Atomic::Base64Binary(_) => AT::Base64Binary,
        }
    }
    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            Atomic::Decimal(_) | Atomic::Integer(..) | Atomic::Float(_) | Atomic::Double(_)
        )
    }
    pub fn is_nan(&self) -> bool {
        match self {
            Atomic::Float(f) => f.is_nan(),
            Atomic::Double(f) => f.is_nan(),
            _ => false,
        }
    }
    pub fn to_f64(&self) -> f64 {
        match self {
            Atomic::Decimal(d) => d.to_f64(),
            Atomic::Integer(i, _) => *i as f64,
            Atomic::Float(f) => *f as f64,
            Atomic::Double(f) => *f,
            _ => f64::NAN,
        }
    }
    /// canonical lexical representation
    pub fn to_str(&self) -> Rc<str> {
        match self {
            Atomic::Untyped(s) | Atomic::String(s, _) | Atomic::AnyURI(s) => s.clone(),
            _ => Rc::from(self.to_string_owned()),
        }
    }
    pub fn to_string_owned(&self) -> String {
        match self {
            Atomic::Untyped(s) | Atomic::String(s, _) | Atomic::AnyURI(s) => s.to_string(),
            Atomic::Boolean(b) => if *b { "true" } else { "false" }.to_string(),
            Atomic::Decimal(d) => d.to_string(),
            Atomic::Integer(i, _) => i.to_string(),
            Atomic::Float(f) => format_float(*f),
            Atomic::Double(d) => format_double(*d),
            Atomic::Duration(d, t) => format_duration(d, t.dur_kind().unwrap()),
            Atomic::DateTime(d, t) => format_dt(d, t.dt_kind().unwrap()),
            Atomic::QName(q) | Atomic::Notation(q) => q.lexical(),
            Atomic::HexBinary(b) => b.iter().map(|x| format!("{:02X}", x)).collect(),
            Atomic::Base64Binary(b) => base64_encode(b),
        }
    }
}

pub fn format_double(d: f64) -> String {
    if d.is_nan() {
        return "NaN".into();
    }
    if d.is_infinite() {
        return if d > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if d == 0.0 {
        return if d.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let a = d.abs();
    if (1e-6..1e6).contains(&a) {
        let s = format!("{}", d);
        return s;
    }
    sci(&format!("{:e}", d))
}

pub fn format_float(f: f32) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let a = f.abs();
    if (1e-6..1e6).contains(&a) {
        return format!("{}", f);
    }
    sci(&format!("{:e}", f))
}

fn sci(s: &str) -> String {
    let (m, e) = s.split_once('e').unwrap();
    let m = if m.contains('.') {
        m.to_string()
    } else {
        format!("{}.0", m)
    };
    format!("{}E{}", m, e)
}

pub fn base64_encode(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.len() % 4 != 0 {
        return None;
    }
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let n = bytes.len();
    for (ci, c) in bytes.chunks(4).enumerate() {
        let last = (ci + 1) * 4 == n;
        let pad = c.iter().filter(|&&x| x == b'=').count();
        if pad > 0 && !last {
            return None;
        }
        if pad > 2 {
            return None;
        }
        if pad == 1 && c[3] != b'=' {
            return None;
        }
        if pad == 2 && (c[2] != b'=' || c[3] != b'=') {
            return None;
        }
        let a = val(c[0])?;
        let b = val(c[1])?;
        let cc = if pad >= 2 { 0 } else { val(c[2])? };
        let d = if pad >= 1 { 0 } else { val(c[3])? };
        // canonical restrictions on padding bits
        if pad == 2 && b & 0xF != 0 {
            return None;
        }
        if pad == 1 && cc & 0x3 != 0 {
            return None;
        }
        let v = a << 18 | b << 12 | cc << 6 | d;
        out.push((v >> 16) as u8);
        if pad < 2 {
            out.push((v >> 8) as u8);
        }
        if pad < 1 {
            out.push(v as u8);
        }
    }
    Some(out)
}

fn collapse(s: &str) -> String {
    s.split([' ', '\t', '\n', '\r'])
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn ws_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r'])
}

pub fn parse_double(s: &str) -> Option<f64> {
    let t = ws_trim(s);
    match t {
        "INF" | "+INF" => return Some(f64::INFINITY),
        "-INF" => return Some(f64::NEG_INFINITY),
        "NaN" => return Some(f64::NAN),
        _ => {}
    }
    if !valid_float_lexical(t) {
        return None;
    }
    t.parse::<f64>().ok()
}

pub fn parse_float(s: &str) -> Option<f32> {
    let t = ws_trim(s);
    match t {
        "INF" | "+INF" => return Some(f32::INFINITY),
        "-INF" => return Some(f32::NEG_INFINITY),
        "NaN" => return Some(f32::NAN),
        _ => {}
    }
    if !valid_float_lexical(t) {
        return None;
    }
    t.parse::<f32>().ok()
}

fn valid_float_lexical(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut nd = i - ds;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let fs = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        nd += i - fs;
    }
    if nd == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let es = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == es {
            return false;
        }
    }
    i == b.len()
}

pub fn parse_integer(s: &str) -> Option<i128> {
    let t = ws_trim(s);
    let b = t.as_bytes();
    let start = if !b.is_empty() && (b[0] == b'+' || b[0] == b'-') {
        1
    } else {
        0
    };
    if b.len() == start || !b[start..].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits = t[start..].trim_start_matches('0');
    if digits.len() > 38 {
        return None;
    }
    let v: i128 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    Some(if b[0] == b'-' { -v } else { v })
}

pub fn int_in_range(v: i128, t: AT) -> bool {
    use AT::*;
    match t {
        Integer => true,
        NonPositiveInteger => v <= 0,
        NegativeInteger => v < 0,
        Long => v >= i64::MIN as i128 && v <= i64::MAX as i128,
        Int => v >= i32::MIN as i128 && v <= i32::MAX as i128,
        Short => v >= i16::MIN as i128 && v <= i16::MAX as i128,
        Byte => v >= i8::MIN as i128 && v <= i8::MAX as i128,
        NonNegativeInteger => v >= 0,
        UnsignedLong => v >= 0 && v <= u64::MAX as i128,
        UnsignedInt => v >= 0 && v <= u32::MAX as i128,
        UnsignedShort => v >= 0 && v <= u16::MAX as i128,
        UnsignedByte => v >= 0 && v <= u8::MAX as i128,
        PositiveInteger => v > 0,
        _ => true,
    }
}

fn is_language(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or("");
    if first.is_empty() || first.len() > 8 || !first.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for p in parts {
        if p.is_empty() || p.len() > 8 || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
            return false;
        }
    }
    true
}

pub fn validate_string_subtype(s: &str, t: AT) -> bool {
    use AT::*;
    match t {
        String => true,
        NormalizedString => !s.contains(['\t', '\n', '\r']),
        Token => {
            !s.contains(['\t', '\n', '\r'])
                && !s.starts_with(' ')
                && !s.ends_with(' ')
                && !s.contains("  ")
        }
        Language => is_language(s),
        NMTOKEN => !s.is_empty() && s.chars().all(is_name_char),
        Name => is_name(s),
        NCName | ID | IDREF | ENTITY => is_ncname(s),
        _ => true,
    }
}

/// Resolver for namespace prefixes when casting to QName
pub type NsResolver<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn cast_err(v: &Atomic, t: AT) -> XError {
    XError::new(
        "FORG0001",
        format!(
            "Cannot cast '{}' to xs:{}",
            v.to_string_owned(),
            t.local_name()
        ),
    )
}

/// Cast an atomic value from a string (lexical form) to the target type.
pub fn cast_from_string(s: &str, t: AT, ns: Option<NsResolver>) -> XResult<Atomic> {
    use AT::*;
    let src = Atomic::str(s);
    let bad = || -> XError {
        XError::new(
            "FORG0001",
            format!("Invalid lexical value for xs:{}: '{}'", t.local_name(), s),
        )
    };
    Ok(match t {
        Untyped => Atomic::Untyped(Rc::from(s)),
        String => Atomic::String(Rc::from(s), String),
        NormalizedString => Atomic::String(Rc::from(s.replace(['\t', '\n', '\r'], " ")), t),
        Token | Language | NMTOKEN | Name | NCName | ID | IDREF | ENTITY => {
            let c = collapse(s);
            if !validate_string_subtype(&c, t) {
                return Err(bad());
            }
            Atomic::String(Rc::from(c), t)
        }
        AnyURI => {
            let c = collapse(s);
            if !crate::uri::is_valid_uri_ref(&c) {
                return Err(bad());
            }
            Atomic::AnyURI(Rc::from(c))
        }
        Boolean => match ws_trim(s) {
            "true" | "1" => Atomic::Boolean(true),
            "false" | "0" => Atomic::Boolean(false),
            _ => return Err(bad()),
        },
        Decimal => {
            let t2 = ws_trim(s);
            if t2.contains(['e', 'E']) || t2.is_empty() {
                return Err(bad());
            }
            Atomic::Decimal(super::decimal::Decimal::parse(t2).ok_or_else(bad)?)
        }
        Float => Atomic::Float(parse_float(s).ok_or_else(bad)?),
        Double => Atomic::Double(parse_double(s).ok_or_else(bad)?),
        _ if t.is_integer() => {
            let v = parse_integer(s).ok_or_else(|| {
                let tr = ws_trim(s);
                if !tr.is_empty()
                    && tr
                        .trim_start_matches(['+', '-'])
                        .chars()
                        .all(|c| c.is_ascii_digit())
                {
                    XError::new("FOCA0003", "integer too large")
                } else {
                    bad()
                }
            })?;
            if !int_in_range(v, t) {
                return Err(bad());
            }
            Atomic::Integer(v, t)
        }
        Duration | YearMonthDuration | DayTimeDuration => {
            Atomic::Duration(parse_duration(s, t.dur_kind().unwrap()).ok_or_else(bad)?, t)
        }
        DateTime | DateTimeStamp | Date | Time | GYearMonth | GYear | GMonthDay | GDay | GMonth => {
            let dt = parse_dt(s, t.dt_kind().unwrap()).ok_or_else(bad)?;
            if t == DateTimeStamp && dt.tz.is_none() {
                return Err(bad());
            }
            Atomic::DateTime(dt, t)
        }
        HexBinary => {
            let tr = ws_trim(s);
            if tr.len() % 2 != 0 || !tr.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
            let bytes: Vec<u8> = (0..tr.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&tr[i..i + 2], 16).unwrap())
                .collect();
            Atomic::HexBinary(Rc::from(bytes))
        }
        Base64Binary => Atomic::Base64Binary(Rc::from(base64_decode(s).ok_or_else(bad)?)),
        QName | Notation => {
            let tr = ws_trim(s);
            if !crate::xml::parser::is_qname(tr) {
                return Err(bad());
            }
            let (p, l) = match tr.find(':') {
                Some(i) => (&tr[..i], &tr[i + 1..]),
                None => ("", tr),
            };
            let uri = match ns {
                Some(r) => r(p),
                None => None,
            };
            if !p.is_empty() && uri.is_none() {
                return Err(XError::new(
                    "FONS0004",
                    format!("No namespace binding for prefix '{}'", p),
                ));
            }
            let q = crate::xml::tree::QName::new(Some(p), uri.as_deref(), l);
            if t == Notation {
                Atomic::Notation(q)
            } else {
                Atomic::QName(q)
            }
        }
        _ => {
            return Err(XError::new(
                "XPST0080",
                format!("Cannot cast to abstract type xs:{}", t.local_name()),
            ))
            .map(|x: Atomic| x)
            .or_else(|e| {
                if src.to_str().is_empty() {
                    Err(e)
                } else {
                    Err(e)
                }
            })
        }
    })
}

fn dt_convert(dt: &DT, from: AT, to: AT) -> DT {
    let mut r = *dt;
    match to {
        AT::Date => {
            r.hour = 0;
            r.minute = 0;
            r.sec = Decimal::ZERO;
        }
        AT::Time => {
            r.year = 1972;
            r.month = 12;
            r.day = 31;
        }
        AT::GYearMonth => {
            r.day = 1;
            r.hour = 0;
            r.minute = 0;
            r.sec = Decimal::ZERO;
        }
        AT::GYear => {
            r.month = 1;
            r.day = 1;
            r.hour = 0;
            r.minute = 0;
            r.sec = Decimal::ZERO;
        }
        AT::GMonthDay | AT::GDay | AT::GMonth => {
            r.year = 1972;
            if to == AT::GMonth {
                r.day = 1;
            }
            if to == AT::GDay {
                r.month = 12;
            }
            r.hour = 0;
            r.minute = 0;
            r.sec = Decimal::ZERO;
        }
        _ => {}
    }
    let _ = from;
    r
}

/// Cast an atomic value to the given target type.
pub fn cast(v: &Atomic, t: AT, ns: Option<NsResolver>) -> XResult<Atomic> {
    use AT::*;
    let st = v.type_of();
    if st == t {
        return Ok(v.clone());
    }
    if t == AnyAtomic || t == Numeric || t == Notation && !matches!(v, Atomic::Notation(_)) {
        if t == Numeric {
            // xs:numeric constructor behaves as cast to xs:double
            if v.is_numeric() {
                return Ok(v.clone());
            }
            return cast(v, Double, ns);
        }
        return Err(XError::new(
            "XPST0080",
            format!("Cannot cast to xs:{}", t.local_name()),
        ));
    }
    // from string-like: parse lexical form
    match v {
        Atomic::String(s, _) | Atomic::Untyped(s) => {
            if t == QName || t == Notation {
                if matches!(v, Atomic::Untyped(_)) {
                    // XPath 3.1 allows casting untypedAtomic to QName only via string
                }
            }
            return cast_from_string(s, t, ns);
        }
        _ => {}
    }
    if t == String || t == Untyped {
        let s = v.to_str();
        return Ok(if t == String {
            Atomic::String(s, String)
        } else {
            Atomic::Untyped(s)
        });
    }
    if t.derives_from(String) {
        if matches!(
            v,
            Atomic::QName(_) | Atomic::Notation(_) | Atomic::AnyURI(_)
        ) || true
        {
            let s = v.to_string_owned();
            return cast_from_string(&s, t, ns).map_err(|e| if e.is("FORG0001") { e } else { e });
        }
    }
    let x = |e: &str| -> XError {
        XError::new(
            "XPTY0004",
            format!(
                "Cannot cast xs:{} to xs:{}{}",
                st.local_name(),
                t.local_name(),
                e
            ),
        )
    };
    let tp = t.primitive();
    match (v, tp) {
        (Atomic::AnyURI(s), AnyURI) => Ok(Atomic::AnyURI(s.clone())),
        // numeric conversions
        (_, Float) if v.is_numeric() || matches!(v, Atomic::Boolean(_)) => {
            Ok(Atomic::Float(match v {
                Atomic::Boolean(b) => *b as i32 as f32,
                Atomic::Double(d) => *d as f32,
                Atomic::Decimal(d) => d.to_string().parse::<f32>().unwrap_or(f32::NAN),
                Atomic::Integer(i, _) => *i as f32,
                Atomic::Float(f) => *f,
                _ => unreachable!(),
            }))
        }
        (_, Double) if v.is_numeric() || matches!(v, Atomic::Boolean(_)) => {
            Ok(Atomic::Double(match v {
                Atomic::Boolean(b) => *b as i32 as f64,
                Atomic::Float(f) => {
                    // exact float->double
                    *f as f64
                }
                other => other.to_f64(),
            }))
        }
        (_, Decimal) if v.is_numeric() || matches!(v, Atomic::Boolean(_)) => {
            let d = match v {
                Atomic::Boolean(b) => super::decimal::Decimal::from_i128(*b as i128),
                Atomic::Integer(i, _) => super::decimal::Decimal::from_i128(*i),
                Atomic::Decimal(d) => *d,
                Atomic::Float(f) => {
                    if !f.is_finite() {
                        return Err(XError::new(
                            "FOCA0002",
                            "Cannot convert NaN or INF to xs:decimal",
                        ));
                    }
                    super::decimal::Decimal::from_f32(*f)
                        .ok_or_else(|| XError::new("FOCA0001", "decimal overflow"))?
                }
                Atomic::Double(f) => {
                    if !f.is_finite() {
                        return Err(XError::new(
                            "FOCA0002",
                            "Cannot convert NaN or INF to xs:decimal",
                        ));
                    }
                    super::decimal::Decimal::from_f64(*f)
                        .ok_or_else(|| XError::new("FOCA0001", "decimal overflow"))?
                }
                _ => unreachable!(),
            };
            if t.is_integer() {
                let i = d.trunc().m;
                if !int_in_range(i, t) {
                    return Err(cast_err(v, t));
                }
                return Ok(Atomic::Integer(i, t));
            }
            Ok(Atomic::Decimal(d))
        }
        (_, Boolean) if v.is_numeric() => Ok(Atomic::Boolean(match v {
            Atomic::Integer(i, _) => *i != 0,
            Atomic::Decimal(d) => !d.is_zero(),
            Atomic::Float(f) => *f != 0.0 && !f.is_nan(),
            Atomic::Double(f) => *f != 0.0 && !f.is_nan(),
            _ => unreachable!(),
        })),
        (Atomic::Duration(d, _), Duration) => {
            let r = match t {
                YearMonthDuration => super::datetime::Duration {
                    months: d.months,
                    secs: super::decimal::Decimal::ZERO,
                },
                DayTimeDuration => super::datetime::Duration {
                    months: 0,
                    secs: d.secs,
                },
                _ => *d,
            };
            Ok(Atomic::Duration(r, t))
        }
        (Atomic::DateTime(dt, from), _) if t.dt_kind().is_some() => {
            let ok = match (from.primitive(), t) {
                (DateTime, _) => true,
                (Date, DateTime)
                | (Date, GYearMonth)
                | (Date, GYear)
                | (Date, GMonthDay)
                | (Date, GDay)
                | (Date, GMonth) => true,
                _ => false,
            };
            if !ok {
                return Err(x(""));
            }
            if t == DateTimeStamp && dt.tz.is_none() {
                return Err(cast_err(v, t));
            }
            Ok(Atomic::DateTime(dt_convert(dt, *from, t), t))
        }
        (Atomic::HexBinary(b), Base64Binary) => Ok(Atomic::Base64Binary(b.clone())),
        (Atomic::Base64Binary(b), HexBinary) => Ok(Atomic::HexBinary(b.clone())),
        (Atomic::QName(q), QName) => Ok(Atomic::QName(q.clone())),
        (Atomic::Notation(q), QName) => Ok(Atomic::QName(q.clone())),
        _ => Err(x("")),
    }
}

/// Is casting from type `from` to `to` possible at all (static check)?
pub fn cast_possible(from: AT, to: AT) -> bool {
    use AT::*;
    let f = from.primitive();
    let tp = to.primitive();
    if from == Untyped || f == String || to == String || to == Untyped || f == tp {
        return true;
    }
    if to.derives_from(String) {
        return true;
    }
    let num = |x: AT| matches!(x, Float | Double | Decimal);
    match (f, tp) {
        (a, b) if num(a) && (num(b) || b == Boolean) => true,
        (Boolean, b) if num(b) => true,
        (Duration, Duration) => true,
        (DateTime, Date | Time | GYearMonth | GYear | GMonthDay | GDay | GMonth | DateTime) => true,
        (Date, DateTime | GYearMonth | GYear | GMonthDay | GDay | GMonth) => true,
        (HexBinary, Base64Binary) | (Base64Binary, HexBinary) => true,
        (Notation, QName) => true,
        _ => false,
    }
}
