//! Fixed-point decimal with an i128 mantissa (up to ~38 significant digits).

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Copy, Debug)]
pub struct Decimal {
    pub m: i128,
    pub s: u32,
}

const P10: [i128; 39] = {
    let mut a = [1i128; 39];
    let mut i = 1;
    while i < 39 {
        a[i] = a[i - 1] * 10;
        i += 1;
    }
    a
};

pub fn pow10(n: u32) -> Option<i128> {
    P10.get(n as usize).copied()
}

pub const DIV_SCALE: u32 = 18;

impl Decimal {
    pub const ZERO: Decimal = Decimal { m: 0, s: 0 };
    pub const ONE: Decimal = Decimal { m: 1, s: 0 };
    pub fn from_i128(v: i128) -> Decimal {
        Decimal { m: v, s: 0 }
    }
    pub fn new(m: i128, s: u32) -> Decimal {
        Decimal { m, s }.norm()
    }
    pub fn norm(mut self) -> Decimal {
        if self.m == 0 {
            return Decimal::ZERO;
        }
        while self.s > 0 && self.m % 10 == 0 {
            self.m /= 10;
            self.s -= 1;
        }
        self
    }
    pub fn is_zero(&self) -> bool {
        self.m == 0
    }
    pub fn is_neg(&self) -> bool {
        self.m < 0
    }
    pub fn is_integer(&self) -> bool {
        self.norm().s == 0
    }
    /// rescale to s digits (s >= self.s), None on overflow
    fn up(&self, s: u32) -> Option<i128> {
        if s < self.s {
            return None;
        }
        self.m.checked_mul(pow10(s - self.s)?)
    }
    fn align(a: Decimal, b: Decimal) -> Option<(i128, i128, u32)> {
        let s = a.s.max(b.s);
        Some((a.up(s)?, b.up(s)?, s))
    }
    pub fn add(self, o: Decimal) -> Option<Decimal> {
        match Self::align(self, o) {
            Some((a, b, s)) => Some(Decimal::new(a.checked_add(b)?, s)),
            None => {
                // reduce precision
                let (a, b) = (self.round_to_scale(30), o.round_to_scale(30));
                let (x, y, s) = Self::align(a, b)?;
                Some(Decimal::new(x.checked_add(y)?, s))
            }
        }
    }
    pub fn neg(self) -> Decimal {
        Decimal {
            m: -self.m,
            s: self.s,
        }
    }
    pub fn sub(self, o: Decimal) -> Option<Decimal> {
        self.add(o.neg())
    }
    pub fn mul(self, o: Decimal) -> Option<Decimal> {
        let s = self.s + o.s;
        match self.m.checked_mul(o.m) {
            Some(m) => {
                let mut d = Decimal { m, s };
                // keep scale reasonable
                if d.s > 36 {
                    d = d.round_to_scale(36);
                }
                Some(d.norm())
            }
            None => {
                // try with reduced precision of operands
                let mut a = self;
                let mut b = o;
                for _ in 0..40 {
                    if a.s == 0 && b.s == 0 {
                        return None;
                    }
                    if a.s >= b.s && a.s > 0 {
                        a = a.round_to_scale(a.s - 1);
                    } else if b.s > 0 {
                        b = b.round_to_scale(b.s - 1);
                    }
                    if let Some(m) = a.m.checked_mul(b.m) {
                        return Some(Decimal { m, s: a.s + b.s }.norm());
                    }
                }
                None
            }
        }
    }
    /// Division with DIV_SCALE fractional digits (or more if operands need it), rounding half up.
    pub fn div(self, o: Decimal) -> Option<Decimal> {
        if o.m == 0 {
            return None;
        }
        let target = DIV_SCALE.max(self.s).max(o.s);
        // result = (a.m / 10^a.s) / (b.m / 10^b.s) = a.m * 10^(b.s - a.s) / b.m
        // compute a.m * 10^(target + b.s - a.s) / b.m
        let mut shift = target as i64 + o.s as i64 - self.s as i64;
        let mut t = target;
        loop {
            if shift < 0 {
                // divide denominator scale instead
                let den = o.m.checked_mul(pow10((-shift) as u32)?)?;
                let q = round_div(self.m, den);
                return Some(Decimal::new(q, t));
            }
            if let Some(p) = pow10(shift as u32) {
                if let Some(num) = self.m.checked_mul(p) {
                    let q = round_div(num, o.m);
                    return Some(Decimal::new(q, t));
                }
            }
            if t == 0 {
                // big integer division
                let q = self.m / o.m;
                return Some(Decimal::new(q, 0));
            }
            t -= 1;
            shift -= 1;
        }
    }
    /// integer division truncating toward zero
    pub fn idiv(self, o: Decimal) -> Option<i128> {
        if o.m == 0 {
            return None;
        }
        let (a, b, _) = match Self::align(self, o) {
            Some(x) => x,
            None => {
                let q = self.to_f64() / o.to_f64();
                return Some(q.trunc() as i128);
            }
        };
        Some(a / b)
    }
    pub fn rem(self, o: Decimal) -> Option<Decimal> {
        if o.m == 0 {
            return None;
        }
        let (a, b, s) = Self::align(self, o)?;
        Some(Decimal::new(a % b, s))
    }
    pub fn round_to_scale(self, s: u32) -> Decimal {
        if self.s <= s {
            return self;
        }
        let d = pow10(self.s - s).unwrap_or(i128::MAX);
        Decimal {
            m: round_div(self.m, d),
            s,
        }
    }
    pub fn trunc(self) -> Decimal {
        if self.s == 0 {
            return self;
        }
        let d = pow10(self.s).unwrap_or(i128::MAX);
        Decimal {
            m: self.m / d,
            s: 0,
        }
    }
    pub fn floor(self) -> Decimal {
        let t = self.trunc();
        if self.m < 0 && t.cmp(&self) != Ordering::Equal {
            Decimal { m: t.m - 1, s: 0 }
        } else {
            t
        }
    }
    pub fn ceil(self) -> Decimal {
        let t = self.trunc();
        if self.m > 0 && t.cmp(&self) != Ordering::Equal {
            Decimal { m: t.m + 1, s: 0 }
        } else {
            t
        }
    }
    /// fn:round semantics (half toward +inf) at precision p (may be negative)
    pub fn round(self, p: i64, half_even: bool) -> Option<Decimal> {
        if p >= self.s as i64 {
            return Some(self);
        }
        // scale factor
        let drop = (self.s as i64 - p) as u32; // digits to drop
        let d = match pow10(drop) {
            Some(d) => d,
            None => return Some(Decimal::ZERO),
        };
        let q = self.m.div_euclid(d);
        let r = self.m.rem_euclid(d);
        let twice = r.checked_mul(2)?;
        let mut q2 = q;
        match twice.cmp(&d) {
            Ordering::Greater => q2 += 1,
            Ordering::Equal => {
                if half_even {
                    if q % 2 != 0 {
                        q2 += 1;
                    }
                } else {
                    q2 += 1;
                }
            }
            Ordering::Less => {}
        }
        if p >= 0 {
            Some(Decimal::new(q2, p as u32))
        } else {
            let mul = pow10((-p) as u32)?;
            Some(Decimal::new(q2.checked_mul(mul)?, 0))
        }
    }
    pub fn to_f64(self) -> f64 {
        // via string for exactness of rounding
        self.to_string().parse::<f64>().unwrap_or(f64::NAN)
    }
    pub fn from_f64(v: f64) -> Option<Decimal> {
        if !v.is_finite() {
            return None;
        }
        if v == 0.0 {
            return Some(Decimal::ZERO);
        }
        let s = format!("{:e}", v);
        Decimal::parse_sci(&s)
    }
    pub fn from_f32(v: f32) -> Option<Decimal> {
        if !v.is_finite() {
            return None;
        }
        let s = format!("{:e}", v);
        Decimal::parse_sci(&s)
    }
    /// parse "1.234e-5" style
    pub fn parse_sci(s: &str) -> Option<Decimal> {
        let (mant, exp) = match s.find(['e', 'E']) {
            Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?),
            None => (s, 0),
        };
        let d = Decimal::parse(mant)?;
        if exp >= 0 {
            let mut d = d;
            let mut e = exp;
            while e > 0 {
                if d.s > 0 {
                    d.s -= 1;
                } else {
                    d.m = d.m.checked_mul(10)?;
                }
                e -= 1;
            }
            Some(d.norm())
        } else {
            let s2 = d.s as i64 - exp;
            if s2 > 38 {
                // too small: round
                let extra = (s2 - 38) as u32;
                let m = if extra > 38 {
                    0
                } else {
                    round_div(d.m, pow10(extra)?)
                };
                return Some(Decimal::new(m, 38));
            }
            Some(Decimal::new(d.m, s2 as u32))
        }
    }
    /// Parse xs:decimal lexical form
    pub fn parse(s: &str) -> Option<Decimal> {
        let s = s.trim();
        let (neg, body) = if let Some(r) = s.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = s.strip_prefix('+') {
            (false, r)
        } else {
            (false, s)
        };
        if body.is_empty() || body == "." {
            return None;
        }
        let (ip, fp) = match body.find('.') {
            Some(i) => (&body[..i], &body[i + 1..]),
            None => (body, ""),
        };
        if !ip.bytes().all(|b| b.is_ascii_digit()) || !fp.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let ip = ip.trim_start_matches('0');
        let fp = fp.trim_end_matches('0');
        let mut digits = String::with_capacity(ip.len() + fp.len());
        digits.push_str(ip);
        digits.push_str(fp);
        let mut scale = fp.len() as u32;
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() {
            return Some(Decimal::ZERO);
        }
        let mut digits = digits.to_string();
        // truncate if too many digits
        while digits.len() > 38 && scale > 0 {
            digits.pop();
            scale -= 1;
        }
        if digits.len() > 38 {
            return None;
        }
        let m: i128 = digits.parse().ok()?;
        Some(Decimal::new(if neg { -m } else { m }, scale))
    }
    pub fn to_i128(self) -> i128 {
        self.trunc().m
    }
    pub fn abs(self) -> Decimal {
        Decimal {
            m: self.m.abs(),
            s: self.s,
        }
    }
}

pub fn round_div(n: i128, d: i128) -> i128 {
    // round half away from zero
    let q = n / d;
    let r = n % d;
    if r == 0 {
        return q;
    }
    let twice = r.unsigned_abs().saturating_mul(2);
    if twice >= d.unsigned_abs() {
        if (n < 0) != (d < 0) {
            q - 1
        } else {
            q + 1
        }
    } else {
        q
    }
}

impl PartialEq for Decimal {
    fn eq(&self, o: &Decimal) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Decimal {}
impl PartialOrd for Decimal {
    fn partial_cmp(&self, o: &Decimal) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Decimal {
    fn cmp(&self, o: &Decimal) -> Ordering {
        match Decimal::align(*self, *o) {
            Some((a, b, _)) => a.cmp(&b),
            None => {
                // compare signs then magnitudes through integer parts
                let (ai, bi) = (self.trunc().m, o.trunc().m);
                if ai != bi {
                    return ai.cmp(&bi);
                }
                self.to_f64()
                    .partial_cmp(&o.to_f64())
                    .unwrap_or(Ordering::Equal)
            }
        }
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let d = self.norm();
        if d.s == 0 {
            return write!(f, "{}", d.m);
        }
        let neg = d.m < 0;
        let digits = d.m.unsigned_abs().to_string();
        let s = d.s as usize;
        let (ip, fp) = if digits.len() > s {
            (
                digits[..digits.len() - s].to_string(),
                digits[digits.len() - s..].to_string(),
            )
        } else {
            (
                "0".to_string(),
                format!("{}{}", "0".repeat(s - digits.len()), digits),
            )
        };
        write!(f, "{}{}.{}", if neg { "-" } else { "" }, ip, fp)
    }
}
