//! ISO calendar arithmetic on the Temporal plain-date interval.
use super::{Civil, days_in_month, year_start};
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlainDate(i32, #[cfg(feature = "calendars")] u8);

impl PlainDate {
    pub fn from_day(day: i64) -> Option<Self> {
        (-100_000_001..=100_000_000).contains(&day).then_some(Self(
            day as i32,
            #[cfg(feature = "calendars")]
            0,
        ))
    }
    pub fn new(c: Civil) -> Option<Self> {
        Self::from_day(c.epoch_day()?)
    }
    #[cfg(feature = "calendars")]
    pub fn calendar_key(self) -> u8 {
        self.1
    }
    #[cfg(feature = "calendars")]
    pub fn with_calendar_key(self, key: u8) -> Self {
        Self(self.0, key)
    }
    pub fn epoch_day(self) -> i32 {
        self.0
    }
    pub fn civil(self) -> Civil {
        Civil::from_day(self.0.into()).expect("bounded epoch day")
    }
    pub fn weekday(self) -> u8 {
        ((self.0 + 3).rem_euclid(7) + 1) as u8
    }
    pub fn ordinal(self) -> u16 {
        (i64::from(self.0) - year_start(self.civil().year.into()) + 1) as u16
    }
    pub fn week(self) -> (i32, u8) {
        // The Thursday in this week determines its ISO week-year.
        let thursday = i64::from(self.0) + 4 - i64::from(self.weekday());
        let y = Civil::from_day(thursday).expect("bounded Thursday").year;
        (y, ((thursday - year_start(y.into())) / 7 + 1) as u8)
    }
    pub fn shift(self, months: i64, days: i64, reject: bool) -> Option<Self> {
        let c = self.civil();
        let index = (i64::from(c.year) * 12 + i64::from(c.month) - 1).checked_add(months)?;
        let year = i32::try_from(index.div_euclid(12)).ok()?;
        let month = (index.rem_euclid(12) + 1) as u8;
        let day = c.day.min(days_in_month(year, month));
        if reject && day != c.day {
            return None;
        }
        let d = Self::from_day(Civil { year, month, day }.epoch_day()?.checked_add(days)?)?;
        #[cfg(feature = "calendars")]
        let d = d.with_calendar_key(self.calendar_key());
        Some(d)
    }
    /// Round relative to the receiver. Calendar intervals are measured
    /// between actual adjacent anchors, including short months and leap days.
    pub fn difference(
        self,
        end: Self,
        largest: usize,
        smallest: usize,
        increment: u32,
        mode: super::Rounding,
        since: bool,
    ) -> Option<[i128; 4]> {
        self.relative_difference((end, 0), largest, smallest, increment, mode, since)
    }

    // The whole days and sub-day remainder must have the same sign.
    pub(crate) fn relative_difference(
        self,
        endpoint: (Self, i64),
        largest: usize,
        smallest: usize,
        increment: u32,
        mode: super::Rounding,
        since: bool,
    ) -> Option<[i128; 4]> {
        let (end, subday) = endpoint;
        let day_ns = i128::from(super::PlainTime::DAY);
        if largest > smallest || smallest > 3 || increment == 0 {
            return None;
        }
        let delta = i64::from(end.0 - self.0);
        let direction = if delta == 0 {
            subday.signum()
        } else {
            delta.signum()
        };
        let sign = if since { -1i64 } else { 1 };
        let mut out = [0i64; 4];
        let mut residual = delta;
        if largest <= 1 {
            let (months, days) = self.months_until(end);
            out[1] = i64::from(months);
            if largest == 0 {
                out[0] = out[1] / 12;
                out[1] %= 12;
            }
            residual = i64::from(days);
        }
        if largest == 2 || smallest == 2 {
            out[2] = residual / 7;
            residual %= 7;
        }
        out[3] = residual;
        let step = i64::from(increment);
        let q = out[smallest] / step;
        out[smallest..].fill(0);
        out[smallest] = q * step;
        let months = out[0] * 12 + out[1];
        let days = out[2] * 7 + out[3];
        let lower = self.shift(months, days, false)?;
        let rest = i128::from((end.0 - lower.0).abs()) * day_ns + i128::from(subday.abs());
        if rest != 0 {
            let width = if smallest <= 1 {
                let scale = if smallest == 0 { 12 } else { 1 };
                let upper = self.shift(months + direction * step * scale, days, false)?;
                i128::from((upper.0 - lower.0).abs())
            } else {
                i128::from(step) * if smallest == 2 { 7 } else { 1 }
            };
            if mode.away(direction * sign > 0, i128::from(q), rest, width * day_ns) {
                out[smallest] += direction * step;
            }
        }
        if largest == 2 && smallest == 3 {
            out[2] += out[3] / 7;
            out[3] %= 7;
        }
        if largest == 0 && smallest == 1 {
            out[0] += out[1] / 12;
            out[1] %= 12;
        }
        Some(out.map(|v| i128::from(v * sign)))
    }

    /// Whole months in the direction of travel, followed by residual days.
    pub fn months_until(self, end: Self) -> (i32, i32) {
        let a = self.civil();
        let b = end.civil();
        let mut n = (b.year - a.year) * 12 + i32::from(b.month) - i32::from(a.month);
        let sign = (end.0 - self.0).signum();
        let candidate = self.shift(n.into(), 0, false);
        if candidate.is_none_or(|d| (d.0 - end.0) * sign > 0) {
            n -= sign;
        }
        let pivot = self
            .shift(n.into(), 0, false)
            .expect("pivot between endpoints");
        (n, end.0 - pivot.0)
    }
}

impl fmt::Display for PlainDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Civil { year, month, day } = self.civil();
        if (0..=9999).contains(&year) {
            write!(f, "{year:04}")?
        } else {
            write!(f, "{year:+07}")?
        }
        write!(f, "-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn date(year: i32, month: u8, day: u8) -> PlainDate {
        PlainDate::new(Civil { year, month, day }).unwrap()
    }
    #[test]
    fn boundaries() {
        assert_eq!(date(-271821, 4, 19).epoch_day(), -100000001);
        assert_eq!(date(275760, 9, 13).epoch_day(), 100000000);
        assert_eq!(date(2021, 1, 1).week(), (2020, 53));
        assert_eq!(date(2018, 12, 31).week(), (2019, 1));
        assert_eq!(date(2020, 12, 31).ordinal(), 366);
        assert_eq!(
            date(2024, 2, 29).shift(12, 0, false),
            Some(date(2025, 2, 28))
        );
        assert_eq!(date(2024, 2, 29).shift(12, 0, true), None);
        assert_eq!(date(0, 1, 31).shift(-1, 1, false), Some(date(0, 1, 1)));
        assert_eq!(date(2024, 1, 1).shift(i64::MAX, 0, false), None);
    }
    #[test]
    fn reversible_differences() {
        for a in [-100000001, -719528, -1, 0, 11016, 100000000] {
            let start = PlainDate::from_day(a).unwrap();
            for b in [-100000001, -719527, -30, 0, 11017, 100000000] {
                let end = PlainDate::from_day(b).unwrap();
                let (m, d) = start.months_until(end);
                assert_eq!(start.shift(m.into(), d.into(), false), Some(end));
            }
        }
    }
}
