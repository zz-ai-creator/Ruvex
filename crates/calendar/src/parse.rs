//! Parse the date-time interchange form with a UTC local zone.
use super::{compose, days_in_month};
struct Input<'a>(&'a [u16]);
impl Input<'_> {
    fn take(&mut self, ch: u8) -> bool {
        if self.0.first() == Some(&u16::from(ch)) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn digits(&mut self, n: usize) -> Option<i32> {
        let mut v = 0;
        for &u in self.0.get(..n)? {
            let d = u.checked_sub(48)?;
            if d > 9 {
                return None;
            }
            v = v * 10 + i32::from(d);
        }
        self.0 = &self.0[n..];
        Some(v)
    }
    fn clock_ns(&mut self, allow_leap: bool) -> Option<i64> {
        let h = self.digits(2)?;
        if h >= 24 {
            return None;
        }
        let extended = self.take(b':');
        let mut ns = i64::from(h) * 3_600_000_000_000;
        let Some(m) = self.digits(2) else {
            return (!extended).then_some(ns);
        };
        if m >= 60 {
            return None;
        }
        ns += i64::from(m) * 60_000_000_000;
        if extended && !self.take(b':') {
            return Some(ns);
        }
        let Some(s) = self.digits(2) else {
            return (!extended).then_some(ns);
        };
        if s > 59 + i32::from(allow_leap) {
            return None;
        }
        ns += i64::from(s.min(59)) * 1_000_000_000;
        if self.take(b'.') || self.take(b',') {
            ns += i64::from(self.digits(1)?) * 100_000_000;
            let mut scale = 10_000_000;
            while scale > 0 {
                let Some(d) = self.digits(1) else { break };
                ns += i64::from(d) * scale;
                scale /= 10;
            }
        }
        Some(ns)
    }
    fn date_pair(&mut self, flexible: bool) -> Option<i32> {
        self.digits(2)
            .or_else(|| if flexible { self.digits(1) } else { None })
    }
    fn parse(&mut self) -> Option<f64> {
        let year = if self.take(b'-') {
            let y = self.digits(6)?;
            if y == 0 {
                return None;
            }
            -y
        } else if self.take(b'+') {
            self.digits(6)?
        } else {
            self.digits(4)?
        };
        // Only the space-separated legacy form accepts unpadded date fields.
        // A full month-day suffix occupies four to six code units.
        let legacy = (4..=6).any(|i| self.0.get(i) == Some(&32));
        let (mut month, mut day) = (1, 1);
        if self.take(b'-') {
            month = self.date_pair(legacy)?;
            if self.take(b'-') {
                day = self.date_pair(legacy)?;
            }
        }
        if day == 0 || day > 31 || days_in_month(year, month as u8) == 0 {
            return None;
        }
        let (mut h, mut m, mut s, mut ms, mut offset) = (0, 0, 0, 0, 0);
        let space = self.take(b' ');
        if legacy && !space {
            return None;
        }
        if space || self.take(b'T') || self.take(b't') {
            h = self.date_pair(space)?;
            if !self.take(b':') {
                return None;
            }
            m = self.date_pair(space)?;
            if self.take(b':') {
                s = self.date_pair(space)?;
                if self.take(b'.') {
                    ms = self.digits(1)? * 100;
                    if let Some(d) = self.digits(1) {
                        ms += d * 10;
                        if let Some(d) = self.digits(1) {
                            ms += d;
                            while self.digits(1).is_some() {}
                        }
                    }
                }
            }
            if h > 24 || m >= 60 || s >= 60 || (h == 24 && m + s + ms != 0) {
                return None;
            }
            let neg = self.take(b'-');
            if neg || self.take(b'+') {
                let oh = self.digits(2)?;
                let om = if space && self.0.is_empty() {
                    0
                } else {
                    self.take(b':');
                    self.digits(2)?
                };
                if oh > 23 || om > 59 {
                    return None;
                }
                offset = (oh * 60 + om) * if neg { -1 } else { 1 };
                if !self.0.is_empty() {
                    return None;
                }
            }
        }
        if !self.take(b'Z') {
            self.take(b'z');
        }
        if !self.0.is_empty() {
            return None;
        }
        Some(compose(
            [year, month - 1, day, h, m - offset, s, ms].map(f64::from),
            false,
        ))
    }
}
pub fn parse_iso(units: &[u16]) -> f64 {
    Input(units)
        .parse()
        .or_else(|| display_date(units))
        .unwrap_or(f64::NAN)
}

// Accept the UTC forms produced by Date.prototype.toString and toUTCString.
fn display_date(units: &[u16]) -> Option<f64> {
    let mut tokens = units.split(|u| *u == 32);
    let weekday = tokens.next()?;
    let utc = weekday.last() == Some(&44);
    let day_name = weekday.get(..3)?;
    if weekday.len() != 3 + usize::from(utc)
        || ![
            *b"Sun", *b"Mon", *b"Tue", *b"Wed", *b"Thu", *b"Fri", *b"Sat",
        ]
        .iter()
        .any(|s| s.map(u16::from) == day_name)
    {
        return None;
    }
    let a = tokens.next()?;
    let b = tokens.next()?;
    let (d, mo) = if utc { (a, b) } else { (b, a) };
    let month = [
        *b"Jan", *b"Feb", *b"Mar", *b"Apr", *b"May", *b"Jun", *b"Jul", *b"Aug", *b"Sep", *b"Oct",
        *b"Nov", *b"Dec",
    ]
    .iter()
    .position(|s| s.map(u16::from) == mo)?;
    let day = Input(d).digits(2)?;
    if d.len() != 2 || !(1..=31).contains(&day) {
        return None;
    }
    let mut y = Input(tokens.next()?);
    let neg = y.take(b'-');
    if !(4..=6).contains(&y.0.len()) {
        return None;
    }
    let year = y.digits(y.0.len())? * if neg { -1 } else { 1 };
    let mut time = Input(tokens.next()?);
    let h = time.digits(2)?;
    if !time.take(b':') {
        return None;
    }
    let m = time.digits(2)?;
    if !time.take(b':') {
        return None;
    }
    let s = time.digits(2)?;
    if !time.0.is_empty() || h >= 24 || m >= 60 || s >= 60 {
        return None;
    }
    if utc {
        if tokens.next()? != b"GMT".map(u16::from) {
            return None;
        }
    } else if tokens.next()? != b"GMT+0000".map(u16::from)
        || tokens.next()? != b"(UTC)".map(u16::from)
    {
        return None;
    }
    if tokens.next().is_some() {
        return None;
    }
    Some(compose(
        [year, month as i32, day, h, m, s, 0].map(f64::from),
        false,
    ))
}

impl super::Instant {
    /// Parse an ISO instant with a required UTC designator or numeric offset.
    /// Zone and calendar annotations do not override the explicit offset.
    pub fn parse_iso(units: &[u16]) -> Option<Self> {
        let (date, mut i) = iso_date(units)?;
        if !(i.take(b'T') || i.take(b't') || i.take(b' ')) {
            return None;
        }
        let clock = i.clock_ns(true)?;
        let offset = if i.take(b'Z') || i.take(b'z') {
            0
        } else {
            let neg = i.take(b'-');
            if !neg && !i.take(b'+') {
                return None;
            }
            i.clock_ns(false)? * if neg { -1 } else { 1 }
        };
        annotations(i)?;
        Self::from_civil_time(date, clock, offset)
    }
}

fn iso_date(units: &[u16]) -> Option<(super::Civil, Input<'_>)> {
    let mut i = Input(units);
    let negative = i.take(b'-');
    let year = if negative || i.take(b'+') {
        let v = i.digits(6)?;
        if negative {
            if v == 0 {
                return None;
            }
            -v
        } else {
            v
        }
    } else {
        i.digits(4)?
    };
    let extended = i.take(b'-');
    let month = i.digits(2)? as u8;
    if extended && !i.take(b'-') {
        return None;
    }
    let day = i.digits(2)? as u8;
    let date = super::Civil { year, month, day };
    date.epoch_day()?;
    Some((date, i))
}

/// Extract the zone from an ISO date or date-time, preferring its zone
/// annotation. An offset with seconds cannot itself be a zone identifier.
pub fn iso_zone(units: &[u16]) -> Option<&[u16]> {
    zone_parts(units).map(|(text, _)| text)
}

/// Resolve a UTC designator to UTC, leaving bracketed names for lookup.
/// In particular, a literal [Z] is a name, not a UTC designator.
pub fn iso_zone_identifier(units: &[u16]) -> Option<&[u16]> {
    match zone_parts(units)? {
        (_, true) => Some(&[85, 84, 67]), // UTC
        (text, false) => Some(text),
    }
}

fn zone_parts(units: &[u16]) -> Option<(&[u16], bool)> {
    let (_, mut i) = iso_date(units)?;
    let mut fallback = None;
    if i.take(b'T') || i.take(b't') || i.take(b' ') {
        i.clock_ns(true)?;
        let rest = i.0;
        if i.take(b'Z') || i.take(b'z') {
            fallback = Some((&rest[..1], true));
        } else if i.take(b'+') || i.take(b'-') {
            i.clock_ns(false)?;
            let used = rest.len() - i.0.len();
            if used <= 6 {
                fallback = Some((&rest[..used], false));
            }
        }
    }
    let suffix = i.0;
    annotations(i)?;
    if let Some(start) = suffix.strip_prefix(&[91]) {
        let part = &start[..start.iter().position(|&v| v == 93)?];
        if !part.contains(&61) {
            return Some((part.strip_prefix(&[33]).unwrap_or(part), false));
        }
    }
    fallback
}
fn alpha(c: u16) -> bool {
    matches!(c,65..=90|97..=122)
}
fn digit(c: u16) -> bool {
    matches!(c, 48..=57)
}
/// Check time zone syntax without consulting regional transition data.
pub fn valid_zone_identifier(raw: &[u16]) -> bool {
    zone(raw).is_some()
}

fn zone(raw: &[u16]) -> Option<()> {
    let mut i = Input(raw);
    if i.take(b'+') || i.take(b'-') {
        if i.digits(2)? > 23 {
            return None;
        }
        if !i.0.is_empty() {
            i.take(b':');
            if i.digits(2)? > 59 || !i.0.is_empty() {
                return None;
            }
        }
    } else {
        for part in raw.split(|&c| c == 47) {
            let (&head, tail) = part.split_first()?;
            if !(alpha(head) || matches!(head, 46 | 95))
                || part == [46]
                || part == [46, 46]
                || !tail
                    .iter()
                    .all(|&v| alpha(v) || digit(v) || matches!(v, 46 | 95 | 43 | 45))
            {
                return None;
            }
        }
    }
    Some(())
}
/// Check bracketed annotations independently of the date or time parser.
pub fn valid_annotations(text: &[u16]) -> bool {
    text.iter()
        .position(|&unit| unit == u16::from(b'['))
        .is_none_or(|start| annotations(Input(&text[start..])).is_some())
}

fn annotations(mut input: Input<'_>) -> Option<()> {
    let mut first = true;
    let mut calendar = None;
    while input.take(b'[') {
        let critical = input.take(b'!');
        let end = input.0.iter().position(|&v| v == 93)?;
        let raw = &input.0[..end];
        input.0 = &input.0[end + 1..];
        if let Some(eq) = raw.iter().position(|&v| v == 61) {
            let key = &raw[..eq];
            if !matches!(*key.first()?, 97..=122 | 95)
                || !key.iter().all(|&v| matches!(v,97..=122|95|45|48..=57))
            {
                return None;
            }
            for component in raw[eq + 1..].split(|&v| v == 45) {
                if component.is_empty() || !component.iter().all(|&v| alpha(v) || digit(v)) {
                    return None;
                }
            }
            if key == b"u-ca".map(u16::from) {
                if calendar.is_some_and(|old| old || critical) {
                    return None;
                }
                calendar = Some(critical);
            } else if critical {
                return None;
            }
        } else if first {
            zone(raw)?
        } else {
            return None;
        }
        first = false;
    }
    input.0.is_empty().then_some(())
}

impl super::PlainDate {
    pub fn parse_iso(text: &[u16]) -> Option<Self> {
        let (date, _) = civil_time(text)?;
        Self::new(date)
    }
}

impl super::PlainDate {
    pub fn iso_id(name: &[u16]) -> bool {
        name.iter()
            .map(|&v| if (65..=90).contains(&v) { v + 32 } else { v })
            .eq(b"iso8601".map(u16::from))
    }

    /// A calendar-like string can name a calendar directly or carry it
    /// in a date, year-month, month-day or time representation.
    pub fn iso_calendar(text: &[u16]) -> bool {
        if Self::iso_id(text) || Self::parse_iso(text).is_some() {
            return true;
        }
        let split = text.iter().position(|&x| x == 91).unwrap_or(text.len());
        let (main, suffix) = text.split_at(split);
        if annotations(Input(suffix)).is_none() {
            return false;
        }
        for a in suffix.split(|&x| x == 91).skip(1) {
            let a = a.strip_prefix(&[33]).unwrap_or(a);
            if let Some(name) = a.strip_prefix(&b"u-ca=".map(u16::from)) {
                if !Self::iso_id(&name[..name.len() - 1]) {
                    return false;
                }
                break;
            }
        }
        let mut md = Input(main.strip_prefix(&[45, 45]).unwrap_or(main));
        if let Some(m) = md.digits(2) {
            md.take(b'-');
            if let Some(day) = md.digits(2)
                && md.0.is_empty()
                && day > 0
                && day <= i32::from(days_in_month(1972, m as u8))
            {
                return true;
            }
        }
        let mut ym = Input(main);
        let neg = ym.take(b'-');
        let signed = neg || ym.take(b'+');
        if let Some(y) = ym.digits(if signed { 6 } else { 4 })
            && !(neg && y == 0)
        {
            ym.take(b'-');
            if matches!(ym.digits(2), Some(1..=12)) && ym.0.is_empty() {
                return true;
            }
        }
        let mut time = Input(main);
        if !time.take(b'T') {
            time.take(b't');
        }
        if time.clock_ns(true).is_none() {
            return false;
        }
        if (time.take(b'+') || time.take(b'-')) && time.clock_ns(false).is_none() {
            return false;
        }
        time.0.is_empty()
    }
}

impl super::PlainTime {
    pub fn parse_iso(text: &[u16]) -> Option<Self> {
        let mut i = Input(text);
        if !i.take(b'T') && !i.take(b't') {
            if let Some((_, mut dt)) = iso_date(text)
                && (dt.take(b'T') || dt.take(b't') || dt.take(b' '))
            {
                i = dt;
            } else {
                // Ambiguous month-day and year-month forms require a time designator.
                let mut md = Input(text);
                if let Some(m) = md.digits(2) {
                    md.take(b'-');
                    if let Some(d) = md.digits(2)
                        && matches!(md.0.first(), None | Some(91))
                        && d > 0
                        && d <= i32::from(days_in_month(1972, m as u8))
                    {
                        return None;
                    }
                }
                let mut ym = Input(text);
                if ym.digits(4).is_some() {
                    ym.take(b'-');
                    if matches!(ym.digits(2), Some(1..=12))
                        && matches!(ym.0.first(), None | Some(91))
                    {
                        return None;
                    }
                }
            }
        }
        let ns = i.clock_ns(true)?;
        if i.take(b'+') || i.take(b'-') {
            i.clock_ns(false)?;
        }
        annotations(i)?;
        Some(Self::wrapping(ns.into()))
    }
}

fn civil_time(text: &[u16]) -> Option<(super::Civil, super::PlainTime)> {
    let (date, mut i) = iso_date(text)?;
    let mut ns = 0;
    if i.take(b'T') || i.take(b't') || i.take(b' ') {
        ns = i.clock_ns(true)?;
        if i.take(b'+') || i.take(b'-') {
            i.clock_ns(false)?;
        }
    }
    let suffix = i.0;
    annotations(i)?;
    for annotation in suffix.split(|&x| x == 91).skip(1) {
        let a = annotation.strip_prefix(&[33]).unwrap_or(annotation);
        if let Some(name) = a.strip_prefix(&b"u-ca=".map(u16::from)) {
            if !super::PlainDate::iso_id(name.strip_suffix(&[93])?) {
                return None;
            }
            break;
        }
    }

    Some((date, super::PlainTime::wrapping(ns.into())))
}
impl super::PlainDateTime {
    pub fn parse_iso(text: &[u16]) -> Option<Self> {
        let (date, time) = civil_time(text)?;
        Self::new(super::PlainDate::new(date)?, time)
    }
}

/// A UTC designator names an exact instant even when the zone differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplicitOffset {
    Wall,
    Utc,
    Numeric(i64),
}
pub struct ZonedInput<'a> {
    pub local: super::PlainDateTime,
    pub offset: ExplicitOffset,
    /// Only string offsets that omit seconds permit rounded matching.
    pub minute_precision: bool,
    pub date_only: bool,
    pub identifier: &'a [u16],
}
impl<'a> ZonedInput<'a> {
    pub fn parse(text: &'a [u16]) -> Option<Self> {
        let (date, mut i) = iso_date(text)?;
        let mut clock = 0;
        let mut offset = ExplicitOffset::Wall;
        let date_only = i.0.first() == Some(&91);
        let mut minute_precision = false;
        if i.take(b'T') || i.take(b't') || i.take(b' ') {
            clock = i.clock_ns(true)?;
            if i.take(b'Z') || i.take(b'z') {
                offset = ExplicitOffset::Utc
            } else {
                let negative = i.take(b'-');
                if negative || i.take(b'+') {
                    let start = i.0.len();
                    let ns = i.clock_ns(false)?;
                    minute_precision = start - i.0.len() <= 5;
                    offset = ExplicitOffset::Numeric(ns * if negative { -1 } else { 1 })
                }
            }
        }
        let start = i.0.strip_prefix(&[91])?;
        let part = &start[..start.iter().position(|&u| u == 93)?];
        if part.contains(&61) {
            return None;
        }
        let identifier = part.strip_prefix(&[33]).unwrap_or(part);
        annotations(i)?;
        let local = super::PlainDateTime::new(
            super::PlainDate::new(date)?,
            super::PlainTime::wrapping(clock.into()),
        )?;
        Some(Self {
            local,
            offset,
            minute_precision,
            date_only,
            identifier,
        })
    }
}

impl ExplicitOffset {
    pub fn numeric(text: &[u16]) -> Option<i64> {
        let mut i = Input(text);
        let neg = i.take(b'-');
        if !neg && !i.take(b'+') {
            return None;
        }
        let n = i.clock_ns(false)?;
        i.0.is_empty().then_some(if neg { -n } else { n })
    }
}

impl super::Civil {
    pub fn partial_iso(text: &[u16], ym: bool) -> Option<Self> {
        if let Some((date, _)) = civil_time(text) {
            return Some(date);
        }
        let mut i = Input(text);
        let year = if ym {
            let neg = i.take(b'-');
            let y = if neg || i.take(b'+') {
                i.digits(6)?
            } else {
                i.digits(4)?
            };
            if neg && y == 0 {
                return None;
            }
            i.take(b'-');
            if neg { -y } else { y }
        } else {
            if i.take(b'-') && !i.take(b'-') {
                return None;
            }
            1972
        };
        let month = i.digits(2)? as u8;
        let day = if ym {
            1
        } else {
            i.take(b'-');
            i.digits(2)? as u8
        };
        let suffix = i.0;
        annotations(i)?;
        for a in suffix.split(|&v| v == 91).skip(1) {
            let part = a.strip_prefix(&[33]).unwrap_or(a);
            if let Some(id) = part.strip_prefix(&b"u-ca=".map(u16::from)) {
                if !super::PlainDate::iso_id(id.strip_suffix(&[93])?) {
                    return None;
                }
                break;
            }
        }
        let date = Self { year, month, day };
        date.epoch_day()?;
        Some(date)
    }
}
