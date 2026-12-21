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
        let (mut month, mut day) = (1, 1);
        if self.take(b'-') {
            month = self.digits(2)?;
            if self.take(b'-') {
                day = self.digits(2)?;
            }
        }
        if day == 0 || day > 31 || days_in_month(year, month as u8) == 0 {
            return None;
        }
        let (mut h, mut m, mut s, mut ms, mut offset) = (0, 0, 0, 0, 0);
        if self.take(b'T') || self.take(b't') || self.take(b' ') {
            h = self.digits(2)?;
            if !self.take(b':') {
                return None;
            }
            m = self.digits(2)?;
            if self.take(b':') {
                s = self.digits(2)?;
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
                self.take(b':');
                let om = self.digits(2)?;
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
        Self::from_civil_time(super::Civil { year, month, day }, clock, offset)
    }
}

fn alpha(c: u16) -> bool {
    matches!(c,65..=90|97..=122)
}
fn digit(c: u16) -> bool {
    matches!(c, 48..=57)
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
