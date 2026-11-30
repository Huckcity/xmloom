//! format-integer, format-number, format-date/time pictures and numbering helpers.

use super::eval::*;
use super::func::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::datetime::*;
use crate::xdm::decimal::Decimal;
use crate::xdm::item::*;
use std::rc::Rc;

// ---------------- digit families ----------------

pub fn digit_value(c: char) -> Option<(u32, char)> {
    // returns (value, zero char of family)
    if let unicode_general_category::GeneralCategory::DecimalNumber =
        unicode_general_category::get_general_category(c)
    {
        // find zero: walk back while category Nd and value decreasing
        let cp = c as u32;
        for v in 0..10u32 {
            if let Some(z) = char::from_u32(cp - v) {
                if is_zero_digit(z) {
                    return Some((v, z));
                }
            }
        }
    }
    None
}

fn is_zero_digit(z: char) -> bool {
    let cp = z as u32;
    // zero digits: Nd char whose numeric value is 0; approximate: Nd and (cp-1) not Nd or start of a run of 10
    matches!(
        unicode_general_category::get_general_category(z),
        unicode_general_category::GeneralCategory::DecimalNumber
    ) && (cp == 0x30
        || !matches!(
            char::from_u32(cp - 1).map(unicode_general_category::get_general_category),
            Some(unicode_general_category::GeneralCategory::DecimalNumber)
        )
        || is_known_zero(cp))
}

fn is_known_zero(cp: u32) -> bool {
    // runs of consecutive Nd digit families: zeros at multiples of 10 from block start
    const ZEROS: &[u32] = &[
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
        0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
        0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
        0xFF10, 0x104A0, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
        0x116C0, 0x11730, 0x118E0, 0x16A60, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6,
        0x1E950,
    ];
    ZEROS.contains(&cp)
}

fn to_family(s: &str, zero: char) -> String {
    if zero == '0' {
        return s.to_string();
    }
    s.chars()
        .map(|c| {
            if c.is_ascii_digit() {
                char::from_u32(zero as u32 + (c as u32 - '0' as u32)).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

// ---------------- words, roman, alphabetic ----------------

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const ORD_ONES: [&str; 20] = [
    "zeroth",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];
const ORD_TENS: [&str; 10] = [
    "",
    "",
    "twentieth",
    "thirtieth",
    "fortieth",
    "fiftieth",
    "sixtieth",
    "seventieth",
    "eightieth",
    "ninetieth",
];

pub fn words(n: i128, ordinal: bool) -> String {
    if n < 0 {
        return format!("minus {}", words(-n, ordinal));
    }
    if n < 20 {
        return if ordinal {
            ORD_ONES[n as usize]
        } else {
            ONES[n as usize]
        }
        .to_string();
    }
    if n < 100 {
        let t = (n / 10) as usize;
        let o = (n % 10) as usize;
        if o == 0 {
            return if ordinal { ORD_TENS[t] } else { TENS[t] }.to_string();
        }
        return format!(
            "{}-{}",
            TENS[t],
            if ordinal { ORD_ONES[o] } else { ONES[o] }
        );
    }
    let scales: [(i128, &str); 6] = [
        (1_000_000_000_000_000_000, "quintillion"),
        (1_000_000_000_000_000, "quadrillion"),
        (1_000_000_000_000, "trillion"),
        (1_000_000_000, "billion"),
        (1_000_000, "million"),
        (1000, "thousand"),
    ];
    if n < 1000 {
        let h = n / 100;
        let r = n % 100;
        if r == 0 {
            return format!(
                "{} hundred{}",
                ONES[h as usize],
                if ordinal { "th" } else { "" }
            );
        }
        return format!("{} hundred and {}", ONES[h as usize], words(r, ordinal));
    }
    for (v, name) in scales {
        if n >= v {
            let q = n / v;
            let r = n % v;
            if r == 0 {
                return format!(
                    "{} {}{}",
                    words(q, false),
                    name,
                    if ordinal { "th" } else { "" }
                );
            }
            let sep = if r < 100 { " and " } else { " " };
            return format!("{} {}{}{}", words(q, false), name, sep, words(r, ordinal));
        }
    }
    n.to_string()
}

pub fn roman(n: i128) -> String {
    if n <= 0 || n >= 5000 {
        return n.to_string();
    }
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut n = n;
    let mut s = String::new();
    for (v, r) in table {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

pub fn alpha(n: i128, start: char, len: u32) -> String {
    if n <= 0 {
        return n.to_string();
    }
    let mut n = n;
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        let d = (n % len as i128) as u32;
        let ch = char::from_u32(start as u32 + d).unwrap_or('?');
        // skip final sigma in Greek
        s.push(ch);
        n /= len as i128;
    }
    s.reverse();
    s.into_iter().collect()
}

pub fn ordinal_suffix(n: i128) -> &'static str {
    let n = n.abs();
    if (11..=13).contains(&(n % 100)) {
        return "th";
    }
    match n % 10 {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

/// Format an integer according to a format-integer primary token (and modifiers).
pub fn format_int_token(
    n: i128,
    token: &str,
    ordinal: bool,
    lang: Option<&str>,
) -> XResult<String> {
    let neg = n < 0;
    let a = n.abs();
    let body = match token {
        "a" => alpha(a, 'a', 26),
        "A" => alpha(a, 'A', 26),
        "i" => roman(a),
        "I" => roman(a).to_uppercase(),
        "w" => words(a, ordinal),
        "W" => words(a, ordinal).to_uppercase(),
        "Ww" => title(&words(a, ordinal)),
        _ => {
            if let Some(d) = parse_digit_pattern(token)? {
                let s = format_digits(a, &d);
                if ordinal {
                    let _ = lang;
                    format!("{}{}", s, ordinal_suffix(a))
                } else {
                    s
                }
            } else {
                let mut cs = token.chars();
                let c = cs.next().unwrap_or('1');
                let single = cs.next().is_none();
                if single {
                    match c as u32 {
                        0x3B1 => alpha_greek(a, false),
                        0x391 => alpha_greek(a, true),
                        0x2460 => circled(a, 0x2460, 20),
                        0x2474 => circled(a, 0x2474, 20),
                        0x2488 => circled(a, 0x2488, 20),
                        0x2776 => circled(a, 0x2776, 10),
                        0x2780 => circled(a, 0x2780, 10),
                        0x278A => circled(a, 0x278A, 10),
                        0x24F5 => circled(a, 0x24F5, 10),
                        0x3220 => circled(a, 0x3220, 10),
                        0x3280 => circled(a, 0x3280, 10),
                        0x10107 => circled(a, 0x10107, 9),
                        0x5D0 => alpha(a, '\u{5D0}', 22),
                        0x430 => alpha(a, 'а', 32),
                        0x410 => alpha(a, 'А', 32),
                        _ => a.to_string(),
                    }
                } else {
                    a.to_string()
                }
            }
        }
    };
    let body = if ordinal
        && !token
            .chars()
            .next()
            .map(|c| c.is_ascii_digit() || digit_value(c).is_some())
            .unwrap_or(false)
        && !matches!(token, "w" | "W" | "Ww")
    {
        body
    } else {
        body
    };
    Ok(if neg { format!("-{}", body) } else { body })
}

fn alpha_greek(n: i128, upper: bool) -> String {
    let letters: Vec<char> = if upper {
        "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ".chars().collect()
    } else {
        "αβγδεζηθικλμνξοπρστυφχψω".chars().collect()
    };
    let mut n = n;
    let mut s = vec![];
    while n > 0 {
        n -= 1;
        s.push(letters[(n % 24) as usize]);
        n /= 24;
    }
    s.reverse();
    s.into_iter().collect()
}

fn circled(n: i128, start: u32, count: i128) -> String {
    if n >= 1 && n <= count {
        char::from_u32(start + n as u32 - 1)
            .map(|c| c.to_string())
            .unwrap_or(n.to_string())
    } else {
        n.to_string()
    }
}

/// Capitalise the first letter of every word (words split at spaces and hyphens).
fn title(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    let mut start = true;
    for c in w.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = c == ' ' || c == '-';
    }
    out
}

#[derive(Debug)]
pub struct DigitPattern {
    pub zero: char,
    pub min_digits: usize,
    /// grouping separators: (position from right, separator char)
    pub groups: Vec<(usize, char)>,
    pub regular: Option<(usize, char)>,
}

/// Parse a decimal-digit-pattern; Ok(None) if token is not a digit pattern.
pub fn parse_digit_pattern(tok: &str) -> XResult<Option<DigitPattern>> {
    let chars: Vec<char> = tok.chars().collect();
    if chars.is_empty() {
        return Err(XError::new("FODF1310", "Empty picture"));
    }
    let has_digit = chars.iter().any(|c| digit_value(*c).is_some());
    let has_hash = chars.contains(&'#');
    if !has_digit && !has_hash {
        return Ok(None);
    }
    if !has_digit {
        // no mandatory digit: not a decimal digit pattern (callers fall back to '1')
        return Ok(None);
    }
    let mut zero: Option<char> = None;
    let mut min_digits = 0;
    let mut seps: Vec<(usize, char)> = vec![]; // (digit count to the right, char)
    let mut digits_right = 0;
    let mut seen_mandatory = false;
    // validate from left: '#' must precede mandatory digits
    for (i, &c) in chars.iter().enumerate() {
        if c == '#' {
            if seen_mandatory {
                return Err(XError::new(
                    "FODF1310",
                    "Optional digit sign after mandatory digit",
                ));
            }
        } else if let Some((_, z)) = digit_value(c) {
            if let Some(zz) = zero {
                if zz != z {
                    return Err(XError::new("FODF1310", "Digits from different families"));
                }
            }
            zero = Some(z);
            seen_mandatory = true;
        } else if c.is_alphanumeric() {
            return Ok(None);
        } else {
            // grouping separator
            if i == 0 || i == chars.len() - 1 {
                return Err(XError::new(
                    "FODF1310",
                    "Grouping separator at start or end of picture",
                ));
            }
            let prev = chars[i - 1];
            if !(prev == '#' || digit_value(prev).is_some()) {
                return Err(XError::new("FODF1310", "Adjacent grouping separators"));
            }
        }
    }
    for &c in chars.iter().rev() {
        if c == '#' {
            digits_right += 1;
        } else if digit_value(c).is_some() {
            digits_right += 1;
            min_digits += 1;
        } else {
            seps.push((digits_right, c));
        }
    }
    // regular grouping?
    let regular = if !seps.is_empty() {
        let first = seps[0].0;
        let c = seps[0].1;
        let ok = seps
            .iter()
            .enumerate()
            .all(|(k, (p, ch))| *p == first * (k + 1) && *ch == c);
        if ok && first > 0 {
            Some((first, c))
        } else {
            None
        }
    } else {
        None
    };
    Ok(Some(DigitPattern {
        zero: zero.unwrap_or('0'),
        min_digits,
        groups: seps,
        regular,
    }))
}

pub fn format_digits(n: i128, p: &DigitPattern) -> String {
    let mut digits = n.to_string();
    while digits.len() < p.min_digits {
        digits.insert(0, '0');
    }
    let d: Vec<char> = digits.chars().collect();
    let mut out: Vec<char> = vec![];
    let len = d.len();
    for (i, &c) in d.iter().enumerate().rev() {
        let pos_from_right = len - 1 - i; // digits already emitted to the right
        if pos_from_right > 0 {
            if let Some((g, ch)) = p.regular {
                if pos_from_right.is_multiple_of(g) {
                    out.push(ch);
                }
            } else if let Some((_, ch)) = p.groups.iter().find(|(gp, _)| *gp == pos_from_right) {
                out.push(*ch);
            }
        }
        out.push(c);
    }
    out.reverse();
    to_family(&out.into_iter().collect::<String>(), p.zero)
}

/// fn:format-integer implementation
pub fn format_integer_fn(_c: &mut Ctx, a: &[Seq], lang: Option<Rc<str>>) -> XResult<Seq> {
    let n = match arg_atomic(a, 0) {
        Some(Atomic::Integer(i, _)) => *i,
        _ => return s(String::new()),
    };
    let pic = arg_str(a, 1);
    s(format_integer_picture(n, &pic, lang.as_deref())?)
}

pub fn format_integer_picture(n: i128, pic: &str, lang: Option<&str>) -> XResult<String> {
    // split off modifier: last ';' not part of the token... format: token (';' modifier)?
    let (tok, modi) = match pic.rfind(';') {
        Some(i) if i > 0 => (&pic[..i], &pic[i + 1..]),
        Some(0) if pic.len() > 1 => {
            return Err(XError::new("FODF1310", "Empty primary format token"))
        }
        _ => (pic, ""),
    };
    if tok.is_empty() {
        return Err(XError::new("FODF1310", "Empty primary format token"));
    }
    let mut ordinal = false;
    let mut mchars = modi.chars().peekable();
    match mchars.peek() {
        Some('o') => {
            ordinal = true;
            mchars.next();
            if mchars.peek() == Some(&'(') {
                for c in mchars.by_ref() {
                    if c == ')' {
                        break;
                    }
                }
            }
        }
        Some('c') => {
            mchars.next();
        }
        _ => {}
    }
    match mchars.peek() {
        Some('a') | Some('t') => {
            mchars.next();
        }
        _ => {}
    }
    if mchars.next().is_some() {
        return Err(XError::new(
            "FODF1310",
            format!("Invalid format modifier '{}'", modi),
        ));
    }
    if tok.chars().any(|c| digit_value(c).is_some()) && parse_digit_pattern(tok)?.is_none() {
        return Err(XError::new(
            "FODF1310",
            format!("Invalid decimal digit pattern '{}'", tok),
        ));
    }
    format_int_token(n, tok, ordinal, lang)
}

// ---------------- format-number ----------------

#[derive(Clone, Debug)]
pub struct DecimalFormat {
    pub decimal_separator: char,
    pub grouping_separator: char,
    pub exponent_separator: char,
    pub infinity: String,
    pub minus_sign: char,
    pub nan: String,
    pub percent: char,
    pub per_mille: char,
    pub zero_digit: char,
    pub digit: char,
    pub pattern_separator: char,
}

impl Default for DecimalFormat {
    fn default() -> Self {
        DecimalFormat {
            decimal_separator: '.',
            grouping_separator: ',',
            exponent_separator: 'e',
            infinity: "Infinity".into(),
            minus_sign: '-',
            nan: "NaN".into(),
            percent: '%',
            per_mille: '‰',
            zero_digit: '0',
            digit: '#',
            pattern_separator: ';',
        }
    }
}

pub fn format_number_fn(c: &mut Ctx, a: &[Seq], fmt: Option<Rc<str>>) -> XResult<Seq> {
    let df = match &fmt {
        None => crate::xslt::exec::decimal_format(c, None)?,
        Some(name) => crate::xslt::exec::decimal_format(c, Some(name))?,
    };
    let v = match arg_atomic(a, 0) {
        Some(v) => v.clone(),
        None => Atomic::Double(f64::NAN),
    };
    s(format_number(&v, &arg_str(a, 1), &df)?)
}

struct SubPic {
    prefix: String,
    suffix: String,
    int_groups: Vec<usize>,
    min_int: usize,
    frac_groups: Vec<usize>,
    min_frac: usize,
    max_frac: usize,
    percent: bool,
    permille: bool,
    min_exp: usize,
    has_exp: bool,
    scale: usize,
    int_digit_count: usize,
}

fn fderr<T>(m: &str) -> XResult<T> {
    Err(XError::new(
        "FODF1310",
        format!("Invalid picture string: {}", m),
    ))
}

fn parse_sub(pic: &str, df: &DecimalFormat) -> XResult<SubPic> {
    let chars: Vec<char> = pic.chars().collect();
    let zero = df.zero_digit as u32;
    let is_digit = |c: char| (c as u32) >= zero && (c as u32) <= zero + 9;
    let is_active = |c: char| {
        c == df.decimal_separator
            || c == df.grouping_separator
            || c == df.digit
            || c == df.percent
            || c == df.per_mille
            || c == df.exponent_separator
            || is_digit(c)
    };
    // prefix: chars up to first digit/decimal/digit sign (exclude percent etc? percent can be in prefix)
    let first_mant = chars.iter().position(|&c| {
        is_digit(c) || c == df.digit || c == df.decimal_separator || c == df.grouping_separator
    });
    let first_mant = match first_mant {
        Some(i) => i,
        None => return fderr("no digit or decimal separator"),
    };
    let last_mant = chars
        .iter()
        .rposition(|&c| {
            is_digit(c) || c == df.digit || c == df.decimal_separator || c == df.grouping_separator
        })
        .unwrap();
    // exponent: exponent separator followed by digits right after mantissa
    let mut mant_end = last_mant + 1;
    let mut has_exp = false;
    let mut min_exp = 0;
    // find exponent separator inside mantissa region
    let mut mant: Vec<char> = chars[first_mant..mant_end].to_vec();
    if let Some(ei) = mant.iter().position(|&c| c == df.exponent_separator) {
        let exp_part: Vec<char> = mant[ei + 1..].to_vec();
        if !exp_part.is_empty() && exp_part.iter().all(|&c| is_digit(c)) && ei > 0 {
            has_exp = true;
            min_exp = exp_part.len();
            mant.truncate(ei);
        } else {
            return fderr("bad exponent");
        }
    } else if mant_end < chars.len() && chars[mant_end] == df.exponent_separator {
        // exponent separator immediately after mantissa followed by digits
        let mut j = mant_end + 1;
        while j < chars.len() && is_digit(chars[j]) {
            j += 1;
        }
        if j > mant_end + 1 {
            has_exp = true;
            min_exp = j - mant_end - 1;
            mant_end = j;
        }
    }
    let prefix: String = chars[..first_mant].iter().collect();
    let suffix: String = chars[mant_end..].iter().collect();
    // check passive chars between actives
    for &c in &mant {
        if !is_active(c) {
            return fderr("passive character within mantissa");
        }
    }
    let all: String = pic.to_string();
    let pc = all.chars().filter(|&c| c == df.percent).count();
    let pm = all.chars().filter(|&c| c == df.per_mille).count();
    if pc > 1 || pm > 1 || (pc > 0 && pm > 0) {
        return fderr("multiple percent/per-mille signs");
    }
    if has_exp && (pc > 0 || pm > 0) {
        return fderr("exponent with percent/per-mille");
    }
    let dsc = mant.iter().filter(|&&c| c == df.decimal_separator).count();
    if dsc > 1 {
        return fderr("multiple decimal separators");
    }
    if !mant.iter().any(|&c| is_digit(c) || c == df.digit) {
        return fderr("no digit");
    }
    let (ip, fp): (Vec<char>, Vec<char>) =
        match mant.iter().position(|&c| c == df.decimal_separator) {
            Some(i) => (mant[..i].to_vec(), mant[i + 1..].to_vec()),
            None => (mant.clone(), vec![]),
        };
    // grouping adjacent to decimal separator
    if dsc == 1
        && (ip.last() == Some(&df.grouping_separator) || fp.first() == Some(&df.grouping_separator))
    {
        return fderr("grouping separator adjacent to decimal separator");
    }
    for w in mant.windows(2) {
        if w[0] == df.grouping_separator && w[1] == df.grouping_separator {
            return fderr("adjacent grouping separators");
        }
    }
    // integer part: optional digit must not follow mandatory digit
    let mut seen_m = false;
    for &c in &ip {
        if is_digit(c) {
            seen_m = true;
        } else if c == df.digit && seen_m {
            return fderr("optional digit after mandatory digit in integer part");
        }
    }
    // fraction: mandatory digit must not follow optional digit
    let mut seen_o = false;
    for &c in &fp {
        if c == df.digit {
            seen_o = true;
        } else if is_digit(c) && seen_o {
            return fderr("mandatory digit after optional digit in fractional part");
        }
    }
    if ip.last() == Some(&df.grouping_separator) && dsc == 0 {
        return fderr("grouping separator at end of integer part");
    }
    // grouping positions in integer part (count digits to the right)
    let mut int_groups = vec![];
    let mut cnt = 0;
    for &c in ip.iter().rev() {
        if c == df.grouping_separator {
            int_groups.push(cnt);
        } else {
            cnt += 1;
        }
    }
    let int_digit_count = cnt;
    let min_int = ip.iter().filter(|&&c| is_digit(c)).count();
    let mut frac_groups = vec![];
    let mut cnt = 0;
    for &c in fp.iter() {
        if c == df.grouping_separator {
            frac_groups.push(cnt);
        } else {
            cnt += 1;
        }
    }
    let min_frac = fp.iter().filter(|&&c| is_digit(c)).count();
    let max_frac = fp.iter().filter(|&&c| is_digit(c) || c == df.digit).count();
    let mut min_int = min_int;
    if min_int == 0 && max_frac == 0 && !has_exp {
        min_int = 1;
    }
    let scale = if has_exp { min_int } else { 0 };
    if has_exp && min_int == 0 && max_frac == 0 {
        min_int = 1;
    }
    Ok(SubPic {
        prefix,
        suffix,
        int_groups,
        min_int,
        frac_groups,
        min_frac,
        max_frac,
        percent: pc > 0,
        permille: pm > 0,
        min_exp,
        has_exp,
        scale,
        int_digit_count,
    })
}

pub fn format_number(v: &Atomic, picture: &str, df: &DecimalFormat) -> XResult<String> {
    let parts: Vec<&str> = picture.split(df.pattern_separator).collect();
    if parts.len() > 2 {
        return fderr("more than one pattern separator");
    }
    let pos = parse_sub(parts[0], df)?;
    let neg_pic = if parts.len() == 2 {
        Some(parse_sub(parts[1], df)?)
    } else {
        None
    };
    let f = v.to_f64();
    if v.is_nan() {
        return Ok(df.nan.clone());
    }
    let negative = match v {
        Atomic::Integer(i, _) => *i < 0,
        Atomic::Decimal(d) => d.is_neg(),
        _ => f < 0.0 || (f == 0.0 && f.is_sign_negative()),
    };
    let sp = if negative {
        neg_pic.as_ref().unwrap_or(&pos)
    } else {
        &pos
    };
    let (prefix, suffix) = if negative && neg_pic.is_none() {
        (
            format!("{}{}", df.minus_sign, pos.prefix),
            pos.suffix.clone(),
        )
    } else {
        (sp.prefix.clone(), sp.suffix.clone())
    };
    if f.is_infinite() {
        return Ok(format!("{}{}{}", prefix, df.infinity, suffix));
    }
    // work with decimals where possible
    let mut d: Decimal = match v {
        Atomic::Integer(i, _) => Decimal::from_i128(i.abs()),
        Atomic::Decimal(x) => x.abs(),
        Atomic::Float(x) => Decimal::from_f32(x.abs()).unwrap_or(Decimal::ZERO),
        _ => match Decimal::from_f64(f.abs()) {
            Some(x) => x,
            None => {
                // very large/small doubles
                return Ok(format!("{}{}{}", prefix, f.abs(), suffix));
            }
        },
    };
    if sp.percent {
        d = d.mul(Decimal::from_i128(100)).unwrap_or(d);
    }
    if sp.permille {
        d = d.mul(Decimal::from_i128(1000)).unwrap_or(d);
    }
    let mut exp: i64 = 0;
    if sp.has_exp && !d.is_zero() {
        // scale so that integer part has `scale` digits
        let int_digits = |x: &Decimal| -> i64 {
            let t = x.trunc();
            if t.is_zero() {
                0
            } else {
                t.m.abs().to_string().len() as i64
            }
        };
        let target = sp.scale as i64;
        loop {
            let id = int_digits(&d);
            if target == 0 {
                // value must be < 1 and >= 0.1
                if id > 0 {
                    d = d.div(Decimal::from_i128(10)).unwrap();
                    exp += 1;
                    continue;
                }
                if d.mul(Decimal::from_i128(10))
                    .map(|x| int_digits(&x) == 0)
                    .unwrap_or(false)
                {
                    d = d.mul(Decimal::from_i128(10)).unwrap();
                    exp -= 1;
                    continue;
                }
                break;
            }
            if id > target {
                d = Decimal::new(d.m, d.s + 1);
                exp += 1;
            } else if id < target {
                d = d.mul(Decimal::from_i128(10)).unwrap();
                exp -= 1;
            } else {
                break;
            }
        }
    }
    let r = d.round(sp.max_frac as i64, true).unwrap_or(d);
    let mut digits = r.abs().to_string();
    if digits.starts_with("0.") && sp.min_int == 0 {
        digits = digits[1..].to_string();
    }
    let (mut ip, mut fp) = match digits.find('.') {
        Some(i) => (digits[..i].to_string(), digits[i + 1..].to_string()),
        None => (digits.clone(), String::new()),
    };
    if ip == "0" && sp.min_int == 0 {
        ip.clear();
    }
    while ip.len() < sp.min_int {
        ip.insert(0, '0');
    }
    while fp.len() < sp.min_frac {
        fp.push('0');
    }
    if ip.is_empty() && fp.is_empty() {
        ip = "0".into();
    }
    // integer grouping
    let ig: Vec<char> = ip.chars().collect();
    let mut out_i: Vec<char> = vec![];
    let regular = if !sp.int_groups.is_empty() {
        let g = sp.int_groups[0];
        let ok = g > 0
            && sp
                .int_groups
                .iter()
                .enumerate()
                .all(|(k, p)| *p == g * (k + 1))
            && (sp
                .int_digit_count
                .saturating_sub(*sp.int_groups.last().unwrap())
                <= g
                || true);
        if ok && !sp.int_groups.is_empty() {
            Some(g)
        } else {
            None
        }
    } else {
        None
    };
    let n = ig.len();
    for (i, &c) in ig.iter().enumerate().rev() {
        let from_right = n - 1 - i;
        if from_right > 0 {
            let insert = match regular {
                Some(g) => from_right.is_multiple_of(g),
                None => sp.int_groups.contains(&from_right),
            };
            if insert {
                out_i.push(df.grouping_separator);
            }
        }
        out_i.push(c);
    }
    out_i.reverse();
    let mut res: String = out_i
        .into_iter()
        .map(|c| {
            if c.is_ascii_digit() {
                char::from_u32(df.zero_digit as u32 + (c as u32 - 48)).unwrap()
            } else {
                c
            }
        })
        .collect();
    if !fp.is_empty() {
        res.push(df.decimal_separator);
        for (i, c) in fp.chars().enumerate() {
            if i > 0 && sp.frac_groups.contains(&i) {
                res.push(df.grouping_separator);
            }
            res.push(char::from_u32(df.zero_digit as u32 + (c as u32 - 48)).unwrap());
        }
    }
    if sp.has_exp {
        res.push(df.exponent_separator);
        if exp < 0 {
            res.push(df.minus_sign);
        }
        let mut es = exp.abs().to_string();
        while es.len() < sp.min_exp {
            es.insert(0, '0');
        }
        for c in es.chars() {
            res.push(char::from_u32(df.zero_digit as u32 + (c as u32 - 48)).unwrap());
        }
    }
    Ok(format!("{}{}{}", prefix, res, suffix))
}

// ---------------- date formatting ----------------

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn day_of_week(dt: &DT) -> u32 {
    // 1 = Monday
    let d = days_from_civil(dt.year, dt.month, dt.day);
    ((d.rem_euclid(7) + 3) % 7 + 1) as u32
}

fn day_of_year(dt: &DT) -> i64 {
    days_from_civil(dt.year, dt.month, dt.day) - days_from_civil(dt.year, 1, 1) + 1
}

fn iso_week(dt: &DT) -> (i64, i64) {
    // returns (iso year, week number)
    let doy = day_of_year(dt);
    let dow = day_of_week(dt) as i64;
    let w = (doy - dow + 10) / 7;
    if w < 1 {
        let prev = DT {
            year: dt.year - 1,
            month: 12,
            day: 31,
            ..*dt
        };
        return iso_week(&prev);
    }
    let days_in_year = if is_leap(dt.year) { 366 } else { 365 };
    if w == 53 && (days_in_year - doy) < (4 - dow).max(0) {
        return (dt.year + 1, 1);
    }
    (dt.year, w)
}

fn week_in_month(dt: &DT) -> i64 {
    // ISO-style week of month: week containing Thursday belongs to month
    let first = DT { day: 1, ..*dt };
    let fdow = day_of_week(&first) as i64; // 1..7
    let offset = if fdow <= 4 { fdow - 1 } else { fdow - 8 };
    let w = (dt.day as i64 + offset - 1) / 7 + 1;
    if w < 1 {
        // belongs to last week of previous month
        let pm = if dt.month == 1 {
            DT {
                year: dt.year - 1,
                month: 12,
                day: 31,
                ..*dt
            }
        } else {
            DT {
                month: dt.month - 1,
                day: days_in_month(dt.year, dt.month - 1),
                ..*dt
            }
        };
        return week_in_month(&pm);
    }
    // last days might belong to next month's week 1
    let dim = days_in_month(dt.year, dt.month) as i64;
    let last = DT {
        day: dim as u8,
        ..*dt
    };
    let ldow = day_of_week(&last) as i64;
    if ldow < 4 && dt.day as i64 > dim - ldow {
        return 1;
    }
    w
}

pub struct DatePicResult;

/// Format a date/time value with a picture string.
pub fn format_datetime(
    dt: &DT,
    kind: AT,
    picture: &str,
    lang: Option<&str>,
    calendar: Option<&str>,
    place: Option<&str>,
) -> XResult<String> {
    let mut out = String::new();
    let lang_ok = lang
        .map(|l| l.is_empty() || l.to_lowercase().starts_with("en"))
        .unwrap_or(true);
    if !lang_ok {
        out.push_str("[Language: en]");
    }
    if let Some(cal) = calendar {
        let cal = cal.trim();
        if !cal.is_empty() {
            let valid = cal.starts_with("Q{") || crate::xml::parser::is_qname(cal);
            if !valid {
                return Err(XError::new(
                    "FOFD1340",
                    format!("Invalid calendar '{}'", cal),
                ));
            }
            if !cal.contains(':')
                && !cal.starts_with("Q{")
                && !matches!(
                    cal,
                    "AD" | "ISO"
                        | "AH"
                        | "AME"
                        | "AM"
                        | "AP"
                        | "AS"
                        | "BE"
                        | "CB"
                        | "CE"
                        | "CL"
                        | "CS"
                        | "EE"
                        | "FE"
                        | "JE"
                        | "KE"
                        | "KY"
                        | "ME"
                        | "MS"
                        | "NS"
                        | "OS"
                        | "RS"
                        | "SE"
                        | "SH"
                        | "SS"
                        | "TE"
                        | "VE"
                        | "VS"
                )
            {
                return Err(XError::new(
                    "FOFD1340",
                    format!("Unknown calendar '{}'", cal),
                ));
            }
            if !matches!(cal, "AD" | "ISO" | "CE") {
                out.push_str("[Calendar: AD]");
            }
        }
    }
    let _ = place;
    let chars: Vec<char> = picture.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' {
            if chars.get(i + 1) == Some(&'[') {
                out.push('[');
                i += 2;
                continue;
            }
            let end = chars[i..].iter().position(|&x| x == ']').ok_or_else(|| {
                XError::new("FOFD1340", "Unterminated variable marker in picture")
            })? + i;
            let marker: String = chars[i + 1..end]
                .iter()
                .filter(|c| !c.is_whitespace())
                .collect();
            out.push_str(&format_component(dt, kind, &marker)?);
            i = end + 1;
        } else if c == ']' {
            if chars.get(i + 1) == Some(&']') {
                out.push(']');
                i += 2;
                continue;
            }
            return Err(XError::new("FOFD1340", "Unescaped ']' in picture"));
        } else {
            out.push(c);
            i += 1;
        }
    }
    Ok(out)
}

fn format_component(dt: &DT, kind: AT, marker: &str) -> XResult<String> {
    let mut mc = marker.chars();
    let comp = mc
        .next()
        .ok_or_else(|| XError::new("FOFD1340", "Empty variable marker"))?;
    let rest: String = mc.collect();
    // split width modifier
    let (pres, width) = match rest.rfind(',') {
        Some(i) => (rest[..i].to_string(), Some(rest[i + 1..].to_string())),
        None => (rest.clone(), None),
    };
    let has_date = matches!(kind, AT::Date | AT::DateTime | AT::DateTimeStamp);
    let has_time = matches!(kind, AT::Time | AT::DateTime | AT::DateTimeStamp);
    let need = |ok: bool| -> XResult<()> {
        if ok {
            Ok(())
        } else {
            Err(XError::new(
                "FOFD1350",
                format!("Component [{}] not available for this type", comp),
            ))
        }
    };
    let (minw, maxw) = parse_width(width.as_deref())?;
    // default presentations
    let value: i128;
    match comp {
        'Y' => {
            need(has_date)?;
            value = dt.year.abs() as i128;
        }
        'M' => {
            need(has_date)?;
            value = dt.month as i128;
        }
        'D' => {
            need(has_date)?;
            value = dt.day as i128;
        }
        'd' => {
            need(has_date)?;
            value = day_of_year(dt) as i128;
        }
        'F' => {
            need(has_date)?;
            value = day_of_week(dt) as i128;
        }
        'W' => {
            need(has_date)?;
            value = iso_week(dt).1 as i128;
        }
        'w' => {
            need(has_date)?;
            value = week_in_month(dt) as i128;
        }
        'H' => {
            need(has_time)?;
            value = dt.hour as i128;
        }
        'h' => {
            need(has_time)?;
            let h = dt.hour % 12;
            value = if h == 0 { 12 } else { h as i128 };
        }
        'P' => {
            need(has_time)?;
            let s = if dt.hour < 12 { "am" } else { "pm" };
            return Ok(case_name(
                s,
                if pres.is_empty() { "n" } else { &pres },
                maxw,
            ));
        }
        'm' => {
            need(has_time)?;
            value = dt.minute as i128;
        }
        's' => {
            need(has_time)?;
            value = dt.sec.trunc().m;
        }
        'f' => {
            need(has_time)?;
            let frac = dt.sec.sub(dt.sec.trunc()).unwrap_or(Decimal::ZERO);
            return format_fraction(frac, if pres.is_empty() { "1" } else { &pres }, minw, maxw);
        }
        'Z' | 'z' => {
            return format_tz(dt.tz, comp, &pres);
        }
        'C' => return Ok("ISO".into()),
        'E' => {
            need(has_date)?;
            return Ok(if dt.year > 0 {
                "AD".into()
            } else {
                "BC".into()
            });
        }
        _ => {
            return Err(XError::new(
                "FOFD1340",
                format!("Unknown component specifier '{}'", comp),
            ))
        }
    }
    let default = match comp {
        'F' => "n",
        'H' | 'h' | 'D' | 'd' | 'M' | 'W' | 'w' if false => "1",
        'm' | 's' => "01",
        _ => "1",
    };
    let pres = if pres.is_empty() {
        default.to_string()
    } else {
        pres
    };
    // names
    let (p0, ord) = match pres.strip_suffix('o') {
        Some(p) if !p.is_empty() => (p.to_string(), true),
        _ => match pres.strip_suffix('t') {
            Some(p) if !p.is_empty() => (p.to_string(), false),
            _ => (pres.clone(), false),
        },
    };
    if matches!(p0.as_str(), "N" | "n" | "Nn") {
        let name = match comp {
            'M' => MONTHS[(value - 1) as usize].to_string(),
            'F' => DAYS[(value - 1) as usize].to_string(),
            _ => {
                // names not available: fall back to numbers
                return Ok(value.to_string());
            }
        };
        return Ok(case_name(&name, &p0, maxw));
    }
    let mut s = if p0
        .chars()
        .all(|c| c == '#' || digit_value(c).is_some() || !c.is_alphanumeric())
        && p0.chars().any(|c| digit_value(c).is_some())
    {
        // digit pattern; for year, the width controls truncation
        let dp = parse_digit_pattern(&p0)?.ok_or_else(|| XError::new("FOFD1340", "bad picture"))?;
        let mut min = dp.min_digits.max(minw.unwrap_or(0));
        if comp == 'Y'
            && dp.min_digits == 2
            && maxw.is_none()
            && p0.chars().filter(|c| digit_value(*c).is_some()).count() == 2
        {
            // two-digit year
            let v = value % 100;
            return Ok(format_digits(
                v,
                &DigitPattern {
                    zero: dp.zero,
                    min_digits: 2,
                    groups: vec![],
                    regular: None,
                },
            ));
        }
        if let Some(mn) = minw {
            min = mn;
        }
        let mut v = value;
        if comp == 'Y' {
            if let Some(mx) = maxw {
                let m = 10i128.pow(mx as u32);
                v %= m;
            }
        }
        let d2 = DigitPattern {
            zero: dp.zero,
            min_digits: min.max(if minw.is_some() { min } else { dp.min_digits }),
            groups: dp.groups.clone(),
            regular: dp.regular,
        };
        let mut r = format_digits(v, &d2);
        if ord {
            r.push_str(ordinal_suffix(v));
        }
        r
    } else {
        format_int_token(value, &p0, ord, None)?
    };
    if comp == 'Y' && dt.year < 0 {
        s.insert(0, '-');
    }
    Ok(s)
}

fn parse_width(w: Option<&str>) -> XResult<(Option<usize>, Option<usize>)> {
    let w = match w {
        None => return Ok((None, None)),
        Some(w) => w,
    };
    let (a, b) = match w.find('-') {
        Some(i) => (&w[..i], Some(&w[i + 1..])),
        None => (w, None),
    };
    let p = |s: &str| -> XResult<Option<usize>> {
        if s == "*" || s.is_empty() {
            Ok(None)
        } else {
            let v: usize = s
                .parse()
                .map_err(|_| XError::new("FOFD1340", "Invalid width modifier"))?;
            if v == 0 {
                return Err(XError::new("FOFD1340", "Invalid width modifier"));
            }
            Ok(Some(v))
        }
    };
    let mn = p(a)?;
    let mx = match b {
        Some(b) => p(b)?,
        None => None,
    };
    if let (Some(x), Some(y)) = (mn, mx) {
        if y < x {
            return Err(XError::new("FOFD1340", "Invalid width modifier"));
        }
    }
    Ok((mn, mx))
}

fn case_name(name: &str, pres: &str, maxw: Option<usize>) -> String {
    let mut n: String = match pres {
        "N" => name.to_uppercase(),
        "n" => name.to_lowercase(),
        _ => {
            let mut c = name.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        }
    };
    if let Some(m) = maxw {
        n = n.chars().take(m).collect();
    }
    n
}

fn format_fraction(
    frac: Decimal,
    pres: &str,
    minw: Option<usize>,
    maxw: Option<usize>,
) -> XResult<String> {
    let s = frac.to_string();
    let digits: String = s.split('.').nth(1).unwrap_or("").to_string();
    let pd: Vec<char> = pres.chars().collect();
    let mand = pd.iter().filter(|c| digit_value(**c).is_some()).count();
    let opt = pd.iter().filter(|c| **c == '#').count();
    let (mut min, mut max) = if pd.len() == 1 && mand == 1 {
        (1, usize::MAX)
    } else {
        (mand, mand + opt)
    };
    if let Some(m) = minw {
        min = m;
    }
    if let Some(m) = maxw {
        max = m;
    } else if minw.is_some() {
        max = usize::MAX;
    }
    if pd.len() == 1 && mand == 1 && minw.is_none() && maxw.is_none() {
        min = 1;
        max = usize::MAX;
    }
    let mut d: String = digits;
    if d.len() > max {
        // truncate (round down)
        d.truncate(max);
    }
    while d.len() < min {
        d.push('0');
    }
    while d.len() > min && d.ends_with('0') {
        d.pop();
    }
    if d.is_empty() {
        d = "0".into();
    }
    let zero = pd
        .iter()
        .find_map(|c| digit_value(*c))
        .map(|(_, z)| z)
        .unwrap_or('0');
    Ok(to_family(&d, zero))
}

fn format_tz(tz: Option<i16>, comp: char, pres: &str) -> XResult<String> {
    let tz = match tz {
        Some(t) => t,
        None => return Ok(String::new()),
    };
    if comp == 'z' {
        let base = format_tz(Some(tz), 'Z', if pres.is_empty() { "00:00" } else { pres })?;
        return Ok(format!(
            "GMT{}",
            if tz == 0 && pres.is_empty() {
                "+00:00".to_string()
            } else {
                base
            }
        ));
    }
    if pres == "Z" {
        if tz == 0 {
            return Ok("Z".into());
        }
        // military letters
        if tz % 60 == 0 {
            let h = tz / 60;
            let letters = "ABCDEFGHIKLM";
            let neg = "NOPQRSTUVWXY";
            if h > 0 && h <= 12 {
                return Ok(letters.chars().nth((h - 1) as usize).unwrap().to_string());
            }
            if (-12..0).contains(&h) {
                return Ok(neg.chars().nth((-h - 1) as usize).unwrap().to_string());
            }
        }
        return Ok(crate::xdm::datetime::fmt_tz(Some(tz)));
    }
    if pres == "N" || pres == "n" || pres == "Nn" {
        return Ok(crate::xdm::datetime::fmt_tz(Some(tz)).replace('Z', "+00:00"));
    }
    let (p, zt) = match pres.strip_suffix('t') {
        Some(p) => (p, true),
        None => (pres, false),
    };
    if zt && tz == 0 {
        return Ok("Z".into());
    }
    let sign = if tz < 0 { '-' } else { '+' };
    let a = tz.abs();
    let (h, m) = (a / 60, a % 60);
    let p = if p.is_empty() { "01:01" } else { p };
    let digits: Vec<char> = p.chars().filter(|c| c.is_ascii_digit()).collect();
    let sep = p.chars().find(|c| !c.is_ascii_digit());
    match (digits.len(), sep) {
        (_, Some(sc)) => {
            let hp = p.split(sc).next().unwrap();
            let hs = if hp.len() >= 2 {
                format!("{:02}", h)
            } else {
                h.to_string()
            };
            Ok(format!("{}{}{}{:02}", sign, hs, sc, m))
        }
        (1 | 2, None) => {
            if m == 0 {
                Ok(if digits.len() == 2 {
                    format!("{}{:02}", sign, h)
                } else {
                    format!("{}{}", sign, h)
                })
            } else {
                Ok(format!(
                    "{}{}:{:02}",
                    sign,
                    if digits.len() == 2 {
                        format!("{:02}", h)
                    } else {
                        h.to_string()
                    },
                    m
                ))
            }
        }
        (3 | 4, None) => {
            if digits.len() == 4 {
                Ok(format!("{}{:02}{:02}", sign, h, m))
            } else {
                Ok(format!("{}{}{:02}", sign, h, m))
            }
        }
        _ => Ok(format!("{}{:02}:{:02}", sign, h, m)),
    }
}

pub fn dt_of(a: &Atomic) -> Option<(DT, AT)> {
    match a {
        Atomic::DateTime(d, t) => Some((*d, *t)),
        _ => None,
    }
}

pub fn rc_str(s: &str) -> Rc<str> {
    Rc::from(s)
}

pub fn item_dt(i: &Item) -> Option<(DT, AT)> {
    match i {
        Item::Atomic(a) => dt_of(a),
        _ => None,
    }
}

pub fn unused(_: &Ctx) {}
pub fn str_items(v: &[Item]) -> XResult<Vec<Rc<str>>> {
    v.iter().map(string_value).collect()
}
