//! xs:dateTime family and xs:duration family values.

use super::decimal::Decimal;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DtKind {
    DateTime,
    Date,
    Time,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
}

#[derive(Clone, Copy, Debug)]
pub struct DT {
    pub year: i64,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub sec: Decimal,
    /// timezone offset in minutes
    pub tz: Option<i16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Duration {
    pub months: i64,
    pub secs: Decimal,
}

pub fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i64, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// days since 0000-03-01 style epoch (proleptic Gregorian), relative to 1970-01-01
pub fn days_from_civil(y: i64, m: u8, d: u8) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, u8, u8) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

impl DT {
    pub fn zero() -> DT {
        DT {
            year: 1972,
            month: 12,
            day: 31,
            hour: 0,
            minute: 0,
            sec: Decimal::ZERO,
            tz: None,
        }
    }
    /// seconds on the timeline (UTC), using the given implicit timezone if none
    pub fn timeline(&self, implicit_tz: i16) -> Decimal {
        let days = days_from_civil(self.year, self.month, self.day);
        let tz = self.tz.unwrap_or(implicit_tz) as i128;
        let secs =
            (days as i128) * 86400 + self.hour as i128 * 3600 + self.minute as i128 * 60 - tz * 60;
        Decimal::from_i128(secs)
            .add(self.sec)
            .unwrap_or(Decimal::ZERO)
    }
    pub fn from_timeline(secs: Decimal, tz: Option<i16>) -> DT {
        let off = tz.unwrap_or(0) as i128 * 60;
        let local = secs.add(Decimal::from_i128(off)).unwrap_or(Decimal::ZERO);
        let whole = local.floor();
        let frac = local.sub(whole).unwrap_or(Decimal::ZERO);
        let w = whole.m;
        let days = w.div_euclid(86400);
        let rem = w.rem_euclid(86400);
        let (y, m, d) = civil_from_days(days as i64);
        let hour = (rem / 3600) as u8;
        let minute = ((rem % 3600) / 60) as u8;
        let s = (rem % 60) as i128;
        DT {
            year: y,
            month: m,
            day: d,
            hour,
            minute,
            sec: Decimal::from_i128(s).add(frac).unwrap_or(Decimal::ZERO),
            tz,
        }
    }
    pub fn compare(&self, o: &DT, implicit_tz: i16) -> Ordering {
        self.timeline(implicit_tz).cmp(&o.timeline(implicit_tz))
    }
}

fn parse_digits(s: &str, n: usize) -> Option<(u32, &str)> {
    if s.len() < n || !s.as_bytes()[..n].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((s[..n].parse().ok()?, &s[n..]))
}

fn parse_year(s: &str) -> Option<(i64, &str)> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let n = body.bytes().take_while(|b| b.is_ascii_digit()).count();
    if n < 4 {
        return None;
    }
    if n > 4 && body.starts_with('0') {
        return None;
    }
    if n > 18 {
        return None;
    }
    let y: i64 = body[..n].parse().ok()?;
    Some((if neg { -y } else { y }, &body[n..]))
}

fn parse_tz(s: &str) -> Option<Option<i16>> {
    if s.is_empty() {
        return Some(None);
    }
    if s == "Z" {
        return Some(Some(0));
    }
    let sign = match s.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let r = &s[1..];
    let (h, r) = parse_digits(r, 2)?;
    let r = r.strip_prefix(':')?;
    let (m, r) = parse_digits(r, 2)?;
    if !r.is_empty() || m > 59 || h > 14 || (h == 14 && m != 0) {
        return None;
    }
    Some(Some(sign * (h as i16 * 60 + m as i16)))
}

fn parse_time_part(s: &str) -> Option<(u8, u8, Decimal, &str)> {
    let (h, r) = parse_digits(s, 2)?;
    let r = r.strip_prefix(':')?;
    let (mi, r) = parse_digits(r, 2)?;
    let r = r.strip_prefix(':')?;
    let (sec, mut r) = parse_digits(r, 2)?;
    let mut secd = Decimal::from_i128(sec as i128);
    if let Some(rr) = r.strip_prefix('.') {
        let n = rr.bytes().take_while(|b| b.is_ascii_digit()).count();
        if n == 0 {
            return None;
        }
        let frac = Decimal::parse(&format!("0.{}", &rr[..n.min(30)]))?;
        secd = secd.add(frac)?;
        r = &rr[n..];
    }
    if h > 24 || mi > 59 || sec > 59 {
        return None;
    }
    if h == 24 && (mi != 0 || !secd.is_zero()) {
        return None;
    }
    Some((h as u8, mi as u8, secd, r))
}

pub fn parse_dt(s: &str, kind: DtKind) -> Option<DT> {
    let s = s.trim();
    let mut dt = DT::zero();
    let rest;
    match kind {
        DtKind::DateTime | DtKind::Date | DtKind::GYearMonth | DtKind::GYear => {
            let (y, r) = parse_year(s)?;
            dt.year = y;
            if kind == DtKind::GYear {
                dt.month = 1;
                dt.day = 1;
                rest = r;
            } else {
                let r = r.strip_prefix('-')?;
                let (m, r) = parse_digits(r, 2)?;
                if !(1..=12).contains(&m) {
                    return None;
                }
                dt.month = m as u8;
                if kind == DtKind::GYearMonth {
                    dt.day = 1;
                    rest = r;
                } else {
                    let r = r.strip_prefix('-')?;
                    let (d, r) = parse_digits(r, 2)?;
                    if d < 1 || d > days_in_month(y, m as u8) as u32 {
                        return None;
                    }
                    dt.day = d as u8;
                    if kind == DtKind::DateTime {
                        let r = r.strip_prefix('T')?;
                        let (h, mi, sec, r) = parse_time_part(r)?;
                        dt.hour = h;
                        dt.minute = mi;
                        dt.sec = sec;
                        rest = r;
                    } else {
                        rest = r;
                    }
                }
            }
        }
        DtKind::Time => {
            let (h, mi, sec, r) = parse_time_part(s)?;
            dt.hour = h;
            dt.minute = mi;
            dt.sec = sec;
            rest = r;
        }
        DtKind::GMonthDay => {
            let r = s.strip_prefix("--")?;
            let (m, r) = parse_digits(r, 2)?;
            let r = r.strip_prefix('-')?;
            let (d, r) = parse_digits(r, 2)?;
            if !(1..=12).contains(&m) || d < 1 || d > days_in_month(2000, m as u8) as u32 {
                return None;
            }
            dt.month = m as u8;
            dt.day = d as u8;
            rest = r;
        }
        DtKind::GDay => {
            let r = s.strip_prefix("---")?;
            let (d, r) = parse_digits(r, 2)?;
            if !(1..=31).contains(&d) {
                return None;
            }
            dt.day = d as u8;
            dt.month = 12;
            rest = r;
        }
        DtKind::GMonth => {
            let r = s.strip_prefix("--")?;
            let (m, r) = parse_digits(r, 2)?;
            if !(1..=12).contains(&m) {
                return None;
            }
            dt.month = m as u8;
            dt.day = 1;
            rest = r;
        }
    }
    dt.tz = parse_tz(rest)?;
    if dt.hour == 24 {
        dt.hour = 0;
        if kind == DtKind::DateTime {
            let days = days_from_civil(dt.year, dt.month, dt.day) + 1;
            let (y, m, d) = civil_from_days(days);
            dt.year = y;
            dt.month = m;
            dt.day = d;
        }
    }
    Some(dt)
}

fn fmt_year(y: i64) -> String {
    if y < 0 {
        format!("-{:04}", -y)
    } else {
        format!("{:04}", y)
    }
}

fn fmt_sec(s: Decimal) -> String {
    let whole = s.trunc().m;
    let frac = s.sub(s.trunc()).unwrap_or(Decimal::ZERO);
    if frac.is_zero() {
        format!("{:02}", whole)
    } else {
        let f = frac.to_string();
        format!("{:02}{}", whole, &f[1..])
    }
}

pub fn fmt_tz(tz: Option<i16>) -> String {
    match tz {
        None => String::new(),
        Some(0) => "Z".into(),
        Some(t) => {
            let sign = if t < 0 { '-' } else { '+' };
            let a = t.abs();
            format!("{}{:02}:{:02}", sign, a / 60, a % 60)
        }
    }
}

pub fn format_dt(dt: &DT, kind: DtKind) -> String {
    let tz = fmt_tz(dt.tz);
    match kind {
        DtKind::DateTime => format!(
            "{}-{:02}-{:02}T{:02}:{:02}:{}{}",
            fmt_year(dt.year),
            dt.month,
            dt.day,
            dt.hour,
            dt.minute,
            fmt_sec(dt.sec),
            tz
        ),
        DtKind::Date => format!("{}-{:02}-{:02}{}", fmt_year(dt.year), dt.month, dt.day, tz),
        DtKind::Time => format!("{:02}:{:02}:{}{}", dt.hour, dt.minute, fmt_sec(dt.sec), tz),
        DtKind::GYearMonth => format!("{}-{:02}{}", fmt_year(dt.year), dt.month, tz),
        DtKind::GYear => format!("{}{}", fmt_year(dt.year), tz),
        DtKind::GMonthDay => format!("--{:02}-{:02}{}", dt.month, dt.day, tz),
        DtKind::GDay => format!("---{:02}{}", dt.day, tz),
        DtKind::GMonth => format!("--{:02}{}", dt.month, tz),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DurKind {
    Duration,
    YearMonth,
    DayTime,
}

pub fn parse_duration(s: &str, kind: DurKind) -> Option<Duration> {
    let s = s.trim();
    let (neg, r) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let r = r.strip_prefix('P')?;
    if r.is_empty() {
        return None;
    }
    let (date, time) = match r.find('T') {
        Some(i) => (&r[..i], Some(&r[i + 1..])),
        None => (r, None),
    };
    let mut months: i64 = 0;
    let mut secs = Decimal::ZERO;
    let mut any = false;
    // date part: nY nM nD in order
    let mut rest = date;
    let mut order = 0;
    while !rest.is_empty() {
        let n = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if n == 0 || n == rest.len() {
            return None;
        }
        let v: i64 = rest[..n].parse().ok()?;
        let unit = rest.as_bytes()[n];
        let ord = match unit {
            b'Y' => 1,
            b'M' => 2,
            b'D' => 3,
            _ => return None,
        };
        if ord <= order {
            return None;
        }
        order = ord;
        match unit {
            b'Y' => months = months.checked_add(v.checked_mul(12)?)?,
            b'M' => months = months.checked_add(v)?,
            b'D' => secs = secs.add(Decimal::from_i128(v as i128 * 86400))?,
            _ => {}
        }
        any = true;
        rest = &rest[n + 1..];
    }
    if let Some(t) = time {
        if t.is_empty() {
            return None;
        }
        let mut rest = t;
        let mut order = 0;
        while !rest.is_empty() {
            let n = rest
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            if n == 0 || n == rest.len() {
                return None;
            }
            let num = &rest[..n];
            let unit = rest.as_bytes()[n];
            let ord = match unit {
                b'H' => 1,
                b'M' => 2,
                b'S' => 3,
                _ => return None,
            };
            if ord <= order {
                return None;
            }
            order = ord;
            if unit != b'S' && num.contains('.') {
                return None;
            }
            if num.starts_with('.') || num.ends_with('.') || num.matches('.').count() > 1 {
                return None;
            }
            let v = Decimal::parse(num)?;
            let mult = match unit {
                b'H' => 3600,
                b'M' => 60,
                _ => 1,
            };
            secs = secs.add(v.mul(Decimal::from_i128(mult))?)?;
            any = true;
            rest = &rest[n + 1..];
        }
    }
    if !any {
        return None;
    }
    match kind {
        DurKind::YearMonth => {
            if time.is_some() || date.contains('D') {
                return None;
            }
        }
        DurKind::DayTime => {
            if date.contains('Y') || date.contains('M') {
                return None;
            }
        }
        _ => {}
    }
    if neg {
        months = -months;
        secs = secs.neg();
    }
    Some(Duration { months, secs })
}

pub fn format_duration(d: &Duration, kind: DurKind) -> String {
    let neg = d.months < 0 || d.secs.is_neg();
    let months = d.months.unsigned_abs();
    let secs = d.secs.abs();
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push('P');
    let y = months / 12;
    let m = months % 12;
    if kind == DurKind::YearMonth {
        if y > 0 {
            s.push_str(&format!("{}Y", y));
        }
        if m > 0 || y == 0 {
            s.push_str(&format!("{}M", m));
        }
        return s;
    }
    if y > 0 {
        s.push_str(&format!("{}Y", y));
    }
    if m > 0 {
        s.push_str(&format!("{}M", m));
    }
    let whole = secs.trunc().m;
    let frac = secs.sub(secs.trunc()).unwrap_or(Decimal::ZERO);
    let days = whole / 86400;
    let h = (whole % 86400) / 3600;
    let mi = (whole % 3600) / 60;
    let sec = whole % 60;
    if days > 0 {
        s.push_str(&format!("{}D", days));
    }
    if h > 0 || mi > 0 || sec > 0 || !frac.is_zero() {
        s.push('T');
        if h > 0 {
            s.push_str(&format!("{}H", h));
        }
        if mi > 0 {
            s.push_str(&format!("{}M", mi));
        }
        if sec > 0 || !frac.is_zero() {
            let v = Decimal::from_i128(sec).add(frac).unwrap();
            s.push_str(&format!("{}S", v));
        }
    }
    if s.ends_with('P') {
        if kind == DurKind::Duration && months == 0 && secs.is_zero() {
            s = "PT0S".into();
        } else if kind == DurKind::DayTime {
            s = "PT0S".into();
        }
    }
    s
}

/// add a duration to a date/time value (XSD Appendix E algorithm)
pub fn add_duration(dt: &DT, d: &Duration) -> Option<DT> {
    // months
    let total_m = dt.year.checked_mul(12)? + (dt.month as i64 - 1) + d.months;
    let year = total_m.div_euclid(12);
    let month = (total_m.rem_euclid(12) + 1) as u8;
    let day = dt.day.min(days_in_month(year, month));
    let base = DT {
        year,
        month,
        day,
        ..*dt
    };
    if d.secs.is_zero() {
        return Some(base);
    }
    let tl = base.timeline(0).add(d.secs)?;
    // timeline was computed in UTC with offset tz: recompute keeping tz
    let off = base.tz.unwrap_or(0);
    let mut r = DT::from_timeline(tl, Some(off));
    r.tz = base.tz;
    Some(r)
}
