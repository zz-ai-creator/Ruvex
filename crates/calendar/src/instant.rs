//! Exact epoch arithmetic for Temporal. No clock or locale is consulted.
use super::{Civil, DAY_MS, TIME_LIMIT};
use core::fmt;

const NS_PER_MS: i128 = 1_000_000;
const LIMIT: i128 = TIME_LIMIT as i128 * NS_PER_MS;

/// A biased big-endian integer keeps chronological ordering and fits in
/// ten bytes without imposing i128 alignment on the object header.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Instant([u8; 10]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rounding {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

impl Instant {
    /// Round on the absolute time line, using Euclidean division for times
    /// preceding the Unix epoch.
    pub fn round(self, step_ns: u64, mode: Rounding) -> Option<Self> {
        if step_ns == 0 {
            return None;
        }
        let step = i128::from(step_ns);
        let n = self.nanoseconds();
        let lower = n.div_euclid(step);
        let rest = n.rem_euclid(step);
        if rest == 0 {
            return Some(self);
        }
        use Rounding::*;
        let up = match mode {
            Ceil => true,
            Floor => false,
            Expand => true,
            Trunc => false,
            _ if rest * 2 != step => rest * 2 > step,
            HalfCeil => true,
            HalfFloor => false,
            HalfExpand => true,
            HalfTrunc => false,
            HalfEven => lower % 2 != 0,
        };
        Self::from_nanoseconds((lower + i128::from(up)) * step)
    }

    pub fn from_nanoseconds(ns: i128) -> Option<Self> {
        if !(-LIMIT..=LIMIT).contains(&ns) {
            return None;
        }
        let mut bytes = [0; 10];
        bytes.copy_from_slice(&(ns + LIMIT).to_be_bytes()[6..]);
        Some(Self(bytes))
    }
    pub fn from_milliseconds(ms: i64) -> Option<Self> {
        Self::from_nanoseconds(i128::from(ms) * NS_PER_MS)
    }
    pub fn nanoseconds(self) -> i128 {
        let mut bytes = [0; 16];
        bytes[6..].copy_from_slice(&self.0);
        i128::from_be_bytes(bytes) - LIMIT
    }
    /// Fractional negative milliseconds round toward the previous millisecond.
    pub fn milliseconds(self) -> i64 {
        self.nanoseconds().div_euclid(NS_PER_MS) as i64
    }
    pub fn checked_add(self, delta: i128) -> Option<Self> {
        Self::from_nanoseconds(self.nanoseconds().checked_add(delta)?)
    }
    pub fn from_civil_time(date: Civil, clock_ns: i64, offset_ns: i64) -> Option<Self> {
        let day_ns = DAY_MS * 1_000_000;
        if !(0..day_ns).contains(&clock_ns) || !(-day_ns + 1..day_ns).contains(&offset_ns) {
            return None;
        }
        let ns =
            i128::from(date.epoch_day()?) * i128::from(day_ns) + i128::from(clock_ns - offset_ns);
        Self::from_nanoseconds(ns)
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_iso(f, None, None)
    }
}
impl Instant {
    /// Write an already rounded instant. Precision -1 requests minute output,
    /// 0..=9 selects fixed fractional digits. None trims trailing zeros.
    pub fn write_iso(
        &self,
        f: &mut impl fmt::Write,
        precision: Option<i8>,
        offset: Option<i16>,
    ) -> fmt::Result {
        self.write_iso_seconds(f, precision, offset.map(|v| i32::from(v) * 60))
    }

    /// Apply historical offsets at second precision, rounding only the displayed suffix.
    pub fn write_iso_seconds(
        &self,
        f: &mut impl fmt::Write,
        precision: Option<i8>,
        offset: Option<i32>,
    ) -> fmt::Result {
        if precision.is_some_and(|p| !(-1..=9).contains(&p))
            || offset.is_some_and(|v| v.unsigned_abs() >= 86400)
        {
            return Err(fmt::Error);
        }
        let local = self.milliseconds() + i64::from(offset.unwrap_or(0)) * 1000;
        let [y, m, d, h, min, s, _, _] = super::fields(local).ok_or(fmt::Error)?;
        if (0..=9999).contains(&y) {
            write!(f, "{y:04}")?
        } else {
            write!(f, "{y:+07}")?
        }
        write!(f, "-{:02}-{d:02}T{h:02}:{min:02}", m + 1)?;
        if precision != Some(-1) {
            write!(f, ":{s:02}")?;
        }
        let mut fraction = self.nanoseconds().rem_euclid(1_000_000_000);
        if let Some(p) = precision {
            if p > 0 {
                let width = p as usize;
                fraction /= 10i128.pow(9 - p as u32);
                write!(f, ".{fraction:0width$}")?;
            }
        } else if fraction != 0 {
            let mut width = 9;
            while fraction % 10 == 0 {
                width -= 1;
                fraction /= 10;
            }
            write!(f, ".{fraction:0width$}")?;
        }
        if let Some(seconds) = offset {
            let v = (seconds + seconds.signum() * 30) / 60;
            let sign = if v < 0 { '-' } else { '+' };
            write!(f, "{sign}{:02}:{:02}", v.abs() / 60, v.abs() % 60)
        } else {
            f.write_str("Z")
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::ToString;
    #[test]
    fn boundaries() {
        assert_eq!(core::mem::size_of::<Instant>(), 10);
        let mut previous = None;
        for (ns, ms, text) in [
            (-LIMIT, -TIME_LIMIT, "-271821-04-20T00:00:00Z"),
            (-1_000_001, -2, "1969-12-31T23:59:59.998999999Z"),
            (-1, -1, "1969-12-31T23:59:59.999999999Z"),
            (0, 0, "1970-01-01T00:00:00Z"),
            (1, 0, "1970-01-01T00:00:00.000000001Z"),
            (120_000_000, 120, "1970-01-01T00:00:00.12Z"),
            (LIMIT, TIME_LIMIT, "+275760-09-13T00:00:00Z"),
        ] {
            let instant = Instant::from_nanoseconds(ns).unwrap();
            assert!(previous < Some(instant));
            previous = Some(instant);
            assert_eq!(instant.nanoseconds(), ns);
            assert_eq!(instant.milliseconds(), ms);
            assert_eq!(instant.to_string(), text);
            assert_eq!(parse(text), Some(instant));
            assert_eq!(
                Instant::from_milliseconds(ms).unwrap().nanoseconds(),
                i128::from(ms) * NS_PER_MS
            );
        }
        for n in [i128::MIN, -LIMIT - 1, LIMIT + 1, i128::MAX] {
            assert!(Instant::from_nanoseconds(n).is_none());
        }
        assert!(previous.unwrap().checked_add(i128::MAX).is_none());
    }
    #[test]
    fn annotations() {
        let base = "1970-01-01T01+01";
        for suffix in [
            "[UTC]",
            "[!Asia/Tokyo][u-ca=gregory]",
            "[+03:30][a-b=xyz]",
            "[u-ca=a][u-ca=b]",
        ] {
            assert_eq!(
                parse(&std::format!("{base}{suffix}")),
                Instant::from_nanoseconds(0)
            );
        }
        for suffix in [
            "[!unknown=a]",
            "[UTC][UTC]",
            "[u-ca=a][!u-ca=b]",
            "[+24:00]",
            "[UTC",
            "[a=]",
            "[a=b][Z]",
            "[a//b]",
        ] {
            assert_eq!(parse(&std::format!("{base}{suffix}")), None);
        }
    }
    #[test]
    fn grammar() {
        for (s, n) in [
            ("19700101T00Z", 0),
            ("1970-01-01 05:30+0530", 0),
            ("1970-01-01t00:00:00,01+00:00:00.010000001", -1),
            ("19691231T235960.999999999z", -1),
            ("1969-12-31T20-04", 0),
        ] {
            assert_eq!(parse(s).unwrap().nanoseconds(), n);
        }
        for s in [
            "1970-01-01T00",
            "1970-01-01T24Z",
            "1970-01-01T00:Z",
            "1970-02-29T00Z",
            "1970-01-01T000000.1234567890Z",
            "1970-01-01T00+00:00:60",
            "1970-01-01T00+24",
            "-000000-01-01T00Z",
            "1970-01-01T00Z!",
        ] {
            assert!(parse(s).is_none(), "{s}");
        }
    }
    fn parse(s: &str) -> Option<Instant> {
        Instant::parse_iso(&s.encode_utf16().collect::<std::vec::Vec<_>>())
    }
    #[test]
    fn offset_before_range_check() {
        let d = Civil {
            year: 275760,
            month: 9,
            day: 13,
        };
        assert_eq!(
            Instant::from_civil_time(d, 1, 1),
            Instant::from_nanoseconds(LIMIT)
        );
        assert!(Instant::from_civil_time(d, 1, 0).is_none());
        assert!(Instant::from_civil_time(d, 0, i64::MIN).is_none());
        assert!(Instant::from_civil_time(d, i64::MAX, 1).is_none());
    }
}
