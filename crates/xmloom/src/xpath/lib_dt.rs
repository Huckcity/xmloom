//! Date, time and duration functions.

use super::eval::*;
use super::func::*;
use crate::error::*;
use crate::xdm::atomic::*;
use crate::xdm::datetime::*;
use crate::xdm::decimal::Decimal;
use crate::xdm::item::*;
use std::rc::Rc;

fn dt_arg(a: &[Seq], i: usize) -> Option<(DT, AT)> {
    match arg_atomic(a, i) {
        Some(Atomic::DateTime(d, t)) => Some((*d, *t)),
        _ => None,
    }
}

fn dur_arg(a: &[Seq], i: usize) -> Option<(Duration, AT)> {
    match arg_atomic(a, i) {
        Some(Atomic::Duration(d, t)) => Some((*d, *t)),
        _ => None,
    }
}

fn int(v: i128) -> XResult<Seq> {
    Ok(vec![Item::int(v)])
}

fn comp_dt(a: &[Seq], f: impl Fn(&DT) -> Item) -> XResult<Seq> {
    match dt_arg(a, 0) {
        Some((d, _)) => Ok(vec![f(&d)]),
        None => none(),
    }
}

fn tz_dur(tz: Option<i16>) -> Vec<Item> {
    tz.map(|t| {
        Item::Atomic(Atomic::Duration(
            Duration {
                months: 0,
                secs: Decimal::from_i128(t as i128 * 60),
            },
            AT::DayTimeDuration,
        ))
    })
    .into_iter()
    .collect()
}

fn sec_item(d: &DT) -> Item {
    Item::Atomic(Atomic::Decimal(d.sec))
}

pub fn register(r: &mut Reg) {
    r.f("fn:current-dateTime() as xs:dateTimeStamp", |c, _| {
        Ok(vec![Item::Atomic(Atomic::DateTime(
            c.env.now,
            AT::DateTimeStamp,
        ))])
    });
    r.f("fn:current-date() as xs:date", |c, _| {
        let mut d = c.env.now;
        d.hour = 0;
        d.minute = 0;
        d.sec = Decimal::ZERO;
        Ok(vec![Item::Atomic(Atomic::DateTime(d, AT::Date))])
    });
    r.f("fn:current-time() as xs:time", |c, _| {
        let mut d = c.env.now;
        d.year = 1972;
        d.month = 12;
        d.day = 31;
        Ok(vec![Item::Atomic(Atomic::DateTime(d, AT::Time))])
    });
    r.f("fn:implicit-timezone() as xs:dayTimeDuration", |c, _| {
        Ok(tz_dur(Some(c.env.implicit_tz)))
    });
    r.f(
        "fn:dateTime($d as xs:date?, $t as xs:time?) as xs:dateTime?",
        |_, a| {
            let (d, t) = match (dt_arg(a, 0), dt_arg(a, 1)) {
                (Some((d, _)), Some((t, _))) => (d, t),
                _ => return none(),
            };
            let tz = match (d.tz, t.tz) {
                (Some(x), Some(y)) if x != y => {
                    return Err(XError::new(
                        "FORG0008",
                        "Date and time have different timezones",
                    ))
                }
                (Some(x), _) => Some(x),
                (_, y) => y,
            };
            Ok(vec![Item::Atomic(Atomic::DateTime(
                DT {
                    year: d.year,
                    month: d.month,
                    day: d.day,
                    hour: t.hour,
                    minute: t.minute,
                    sec: t.sec,
                    tz,
                },
                AT::DateTime,
            ))])
        },
    );
    for (fname, ty) in [
        ("dateTime", "xs:dateTime"),
        ("date", "xs:date"),
        ("time", "xs:time"),
    ] {
        let _ = (fname, ty);
    }
    r.f(
        "fn:year-from-dateTime($a as xs:dateTime?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.year as i128)),
    );
    r.f(
        "fn:month-from-dateTime($a as xs:dateTime?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.month as i128)),
    );
    r.f(
        "fn:day-from-dateTime($a as xs:dateTime?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.day as i128)),
    );
    r.f(
        "fn:hours-from-dateTime($a as xs:dateTime?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.hour as i128)),
    );
    r.f(
        "fn:minutes-from-dateTime($a as xs:dateTime?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.minute as i128)),
    );
    r.f(
        "fn:seconds-from-dateTime($a as xs:dateTime?) as xs:decimal?",
        |_, a| comp_dt(a, sec_item),
    );
    r.f(
        "fn:timezone-from-dateTime($a as xs:dateTime?) as xs:dayTimeDuration?",
        |_, a| Ok(dt_arg(a, 0).map(|(d, _)| tz_dur(d.tz)).unwrap_or_default()),
    );
    r.f(
        "fn:year-from-date($a as xs:date?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.year as i128)),
    );
    r.f(
        "fn:month-from-date($a as xs:date?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.month as i128)),
    );
    r.f("fn:day-from-date($a as xs:date?) as xs:integer?", |_, a| {
        comp_dt(a, |d| Item::int(d.day as i128))
    });
    r.f(
        "fn:timezone-from-date($a as xs:date?) as xs:dayTimeDuration?",
        |_, a| Ok(dt_arg(a, 0).map(|(d, _)| tz_dur(d.tz)).unwrap_or_default()),
    );
    r.f(
        "fn:hours-from-time($a as xs:time?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.hour as i128)),
    );
    r.f(
        "fn:minutes-from-time($a as xs:time?) as xs:integer?",
        |_, a| comp_dt(a, |d| Item::int(d.minute as i128)),
    );
    r.f(
        "fn:seconds-from-time($a as xs:time?) as xs:decimal?",
        |_, a| comp_dt(a, sec_item),
    );
    r.f(
        "fn:timezone-from-time($a as xs:time?) as xs:dayTimeDuration?",
        |_, a| Ok(dt_arg(a, 0).map(|(d, _)| tz_dur(d.tz)).unwrap_or_default()),
    );

    r.f(
        "fn:years-from-duration($a as xs:duration?) as xs:integer?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => int((d.months / 12) as i128),
            None => none(),
        },
    );
    r.f(
        "fn:months-from-duration($a as xs:duration?) as xs:integer?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => int((d.months % 12) as i128),
            None => none(),
        },
    );
    r.f(
        "fn:days-from-duration($a as xs:duration?) as xs:integer?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => int(d.secs.trunc().m / 86400),
            None => none(),
        },
    );
    r.f(
        "fn:hours-from-duration($a as xs:duration?) as xs:integer?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => int((d.secs.trunc().m % 86400) / 3600),
            None => none(),
        },
    );
    r.f(
        "fn:minutes-from-duration($a as xs:duration?) as xs:integer?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => int((d.secs.trunc().m % 3600) / 60),
            None => none(),
        },
    );
    r.f(
        "fn:seconds-from-duration($a as xs:duration?) as xs:decimal?",
        |_, a| match dur_arg(a, 0) {
            Some((d, _)) => {
                let whole = d.secs.trunc().m % 60;
                let frac = d.secs.sub(d.secs.trunc()).unwrap();
                Ok(vec![Item::Atomic(Atomic::Decimal(
                    Decimal::from_i128(whole).add(frac).unwrap(),
                ))])
            }
            None => none(),
        },
    );

    r.f(
        "fn:adjust-dateTime-to-timezone($a as xs:dateTime?) as xs:dateTime?",
        |c, a| adjust(c, a, true),
    );
    r.f("fn:adjust-dateTime-to-timezone($a as xs:dateTime?, $tz as xs:dayTimeDuration?) as xs:dateTime?", |c, a| adjust(c, a, false));
    r.f(
        "fn:adjust-date-to-timezone($a as xs:date?) as xs:date?",
        |c, a| adjust(c, a, true),
    );
    r.f(
        "fn:adjust-date-to-timezone($a as xs:date?, $tz as xs:dayTimeDuration?) as xs:date?",
        |c, a| adjust(c, a, false),
    );
    r.f(
        "fn:adjust-time-to-timezone($a as xs:time?) as xs:time?",
        |c, a| adjust(c, a, true),
    );
    r.f(
        "fn:adjust-time-to-timezone($a as xs:time?, $tz as xs:dayTimeDuration?) as xs:time?",
        |c, a| adjust(c, a, false),
    );

    r.f(
        "fn:format-dateTime($v as xs:dateTime?, $pic as xs:string) as xs:string?",
        |_, a| fmt_dt(a, false),
    );
    r.f("fn:format-dateTime($v as xs:dateTime?, $pic as xs:string, $lang as xs:string?, $cal as xs:string?, $place as xs:string?) as xs:string?", |_, a| fmt_dt(a, true));
    r.f(
        "fn:format-date($v as xs:date?, $pic as xs:string) as xs:string?",
        |_, a| fmt_dt(a, false),
    );
    r.f("fn:format-date($v as xs:date?, $pic as xs:string, $lang as xs:string?, $cal as xs:string?, $place as xs:string?) as xs:string?", |_, a| fmt_dt(a, true));
    r.f(
        "fn:format-time($v as xs:time?, $pic as xs:string) as xs:string?",
        |_, a| fmt_dt(a, false),
    );
    r.f("fn:format-time($v as xs:time?, $pic as xs:string, $lang as xs:string?, $cal as xs:string?, $place as xs:string?) as xs:string?", |_, a| fmt_dt(a, true));
    r.f(
        "fn:parse-ietf-date($v as xs:string?) as xs:dateTime?",
        |_, a| match arg_opt_str(a, 0) {
            Some(s) => Ok(vec![Item::Atomic(Atomic::DateTime(
                parse_ietf(&s)?,
                AT::DateTime,
            ))]),
            None => none(),
        },
    );
}

fn adjust(c: &mut Ctx, a: &[Seq], implicit: bool) -> XResult<Seq> {
    let (d, t) = match dt_arg(a, 0) {
        Some(x) => x,
        None => return none(),
    };
    let tz: Option<i16> = if implicit {
        Some(c.env.implicit_tz)
    } else {
        match dur_arg(a, 1) {
            Some((dur, _)) => {
                let secs = dur.secs;
                if !secs
                    .rem(Decimal::from_i128(60))
                    .map(|r| r.is_zero())
                    .unwrap_or(false)
                {
                    return Err(XError::new(
                        "FODT0003",
                        "Timezone must be a whole number of minutes",
                    ));
                }
                let mins = secs.trunc().m / 60;
                if mins.abs() > 14 * 60 {
                    return Err(XError::new("FODT0003", "Timezone out of range"));
                }
                Some(mins as i16)
            }
            None => None,
        }
    };
    let r = match (d.tz, tz) {
        (_, None) => DT { tz: None, ..d },
        (None, Some(z)) => DT { tz: Some(z), ..d },
        (Some(_), Some(z)) => {
            let tl = if t == AT::Time {
                let mut x = d;
                x.year = 1972;
                x.month = 12;
                x.day = 31;
                x.timeline(0)
            } else {
                d.timeline(0)
            };
            let mut n = DT::from_timeline(tl, Some(z));
            if t == AT::Time {
                n.year = 1972;
                n.month = 12;
                n.day = 31;
            }
            if t == AT::Date {
                n.hour = 0;
                n.minute = 0;
                n.sec = Decimal::ZERO;
            }
            n
        }
    };
    Ok(vec![Item::Atomic(Atomic::DateTime(r, t))])
}

fn fmt_dt(a: &[Seq], full: bool) -> XResult<Seq> {
    let (d, t) = match dt_arg(a, 0) {
        Some(x) => x,
        None => return none(),
    };
    let pic = arg_str(a, 1);
    let (lang, cal, place) = if full {
        (arg_opt_str(a, 2), arg_opt_str(a, 3), arg_opt_str(a, 4))
    } else {
        (None, None, None)
    };
    let s = super::format::format_datetime(
        &d,
        t,
        &pic,
        lang.as_deref(),
        cal.as_deref(),
        place.as_deref(),
    )?;
    Ok(vec![Item::Atomic(Atomic::String(Rc::from(s), AT::String))])
}

fn parse_ietf(s: &str) -> XResult<DT> {
    let bad = || XError::new("FORG0010", format!("Invalid IETF date '{}'", s));
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let days = [
        "mon",
        "tue",
        "wed",
        "thu",
        "fri",
        "sat",
        "sun",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let mut toks: Vec<String> = vec![];
    // tokenize: words, numbers, punctuation
    let cs: Vec<char> = s.trim().chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            let st = i;
            while i < cs.len() && cs[i].is_ascii_alphabetic() {
                i += 1;
            }
            toks.push(cs[st..i].iter().collect());
        } else if c.is_ascii_digit() {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit()) {
                i += 1;
            }
            toks.push(cs[st..i].iter().collect());
        } else {
            toks.push(c.to_string());
            i += 1;
        }
    }
    let mut p = 0;
    // optional dayname
    if p < toks.len() && days.contains(&toks[p].to_lowercase().as_str()) {
        p += 1;
        if p < toks.len() && toks[p] == "," {
            p += 1;
        }
    }
    let mut day = 0u32;
    let month;
    let year: i64;
    let mut hour = 0u32;
    let mut min = 0u32;
    let mut sec = Decimal::ZERO;
    let mut tz: Option<i16> = Some(0);
    let is_num = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    let get = |p: usize| toks.get(p).cloned().ok_or_else(bad);
    // datespec: D-M-Y or M D [time] Y (asctime)
    let t0 = get(p)?;
    if is_num(&t0) {
        day = t0.parse().map_err(|_| bad())?;
        p += 1;
        if get(p)? == "-" {
            p += 1;
        }
        let m = get(p)?.to_lowercase();
        month = months.iter().position(|x| *x == m).ok_or_else(bad)? as u32 + 1;
        p += 1;
        if get(p)? == "-" {
            p += 1;
        }
        let y = get(p)?;
        if !is_num(&y) || !(y.len() == 2 || y.len() == 4) {
            return Err(bad());
        }
        year = if y.len() == 2 {
            1900 + y.parse::<i64>().unwrap()
        } else {
            y.parse().unwrap()
        };
        p += 1;
        if p < toks.len() {
            p = parse_time(&toks, p, &mut hour, &mut min, &mut sec, &mut tz).ok_or_else(bad)?;
        }
    } else {
        let m = t0.to_lowercase();
        month = months.iter().position(|x| *x == m).ok_or_else(bad)? as u32 + 1;
        p += 1;
        if get(p)? == "-" {
            p += 1;
        }
        let d = get(p)?;
        if !is_num(&d) {
            return Err(bad());
        }
        day = d.parse().map_err(|_| bad())?;
        p += 1;
        p = parse_time(&toks, p, &mut hour, &mut min, &mut sec, &mut tz).ok_or_else(bad)?;
        let y = get(p)?;
        if !is_num(&y) || !(y.len() == 2 || y.len() == 4) {
            return Err(bad());
        }
        year = if y.len() == 2 {
            1900 + y.parse::<i64>().unwrap()
        } else {
            y.parse().unwrap()
        };
        p += 1;
    }
    if p != toks.len() {
        return Err(bad());
    }
    if day < 1 || day > days_in_month(year, month as u8) as u32 {
        return Err(XError::new("FORG0010", "Invalid day"));
    }
    if hour > 24
        || min > 59
        || sec >= Decimal::from_i128(60)
        || (hour == 24 && (min > 0 || !sec.is_zero()))
    {
        return Err(XError::new("FORG0010", "Invalid time"));
    }
    let mut dt = DT {
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: min as u8,
        sec,
        tz,
    };
    if hour == 24 {
        dt.hour = 0;
        let (y, m, d) = civil_from_days(days_from_civil(year, month as u8, day as u8) + 1);
        dt.year = y;
        dt.month = m;
        dt.day = d;
    }
    Ok(dt)
}

fn parse_time(
    toks: &[String],
    mut p: usize,
    h: &mut u32,
    m: &mut u32,
    s: &mut Decimal,
    tz: &mut Option<i16>,
) -> Option<usize> {
    let num = |t: &str| -> Option<u32> {
        if t.chars().all(|c| c.is_ascii_digit()) && !t.is_empty() && t.len() <= 2 {
            t.parse().ok()
        } else {
            None
        }
    };
    *h = num(toks.get(p)?)?;
    p += 1;
    if toks.get(p)? != ":" {
        return None;
    }
    p += 1;
    *m = num(toks.get(p)?)?;
    if toks.get(p)?.len() != 2 {
        return None;
    }
    p += 1;
    if toks.get(p).map(|t| t == ":").unwrap_or(false) {
        p += 1;
        let sv = toks.get(p)?;
        if sv.len() != 2 {
            return None;
        }
        let mut st = sv.clone();
        p += 1;
        if toks.get(p).map(|t| t == ".").unwrap_or(false) {
            p += 1;
            let f = toks.get(p)?;
            st = format!("{}.{}", st, f);
            p += 1;
        }
        *s = Decimal::parse(&st)?;
    }
    // timezone
    let names = [
        ("ut", 0),
        ("utc", 0),
        ("gmt", 0),
        ("est", -5),
        ("edt", -4),
        ("cst", -6),
        ("cdt", -5),
        ("mst", -7),
        ("mdt", -6),
        ("pst", -8),
        ("pdt", -7),
    ];
    if let Some(t) = toks.get(p) {
        let tl = t.to_lowercase();
        if let Some((_, off)) = names.iter().find(|(n, _)| *n == tl) {
            *tz = Some(off * 60);
            p += 1;
        } else if t == "+" || t == "-" {
            let sign = if t == "-" { -1 } else { 1 };
            p += 1;
            let hv = toks.get(p)?;
            let (hh, mm);
            if hv.len() <= 2 {
                hh = hv.parse::<i16>().ok()?;
                p += 1;
                if toks.get(p).map(|t| t == ":").unwrap_or(false) {
                    p += 1;
                    mm = toks.get(p)?.parse::<i16>().ok()?;
                    if toks.get(p)?.len() != 2 {
                        return None;
                    }
                    p += 1;
                } else {
                    mm = 0;
                }
            } else if hv.len() <= 4 {
                let v = hv.parse::<i16>().ok()?;
                hh = v / 100;
                mm = v % 100;
                p += 1;
            } else {
                return None;
            }
            if mm > 59 || hh > 14 {
                return None;
            }
            *tz = Some(sign * (hh * 60 + mm));
            // optional (tzname)
            if toks.get(p).map(|t| t == "(").unwrap_or(false) {
                p += 1;
                let n = toks.get(p)?.to_lowercase();
                if !names.iter().any(|(x, _)| *x == n) {
                    return None;
                }
                p += 1;
                if toks.get(p)? != ")" {
                    return None;
                }
                p += 1;
            }
        }
    }
    Some(p)
}
