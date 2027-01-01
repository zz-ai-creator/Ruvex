//! Gregorian civil time independent of the host clock, locale and time zone.
#![no_std]
mod clock;
mod zoned;
pub use zoned::ZonedDateTime;
pub mod duration;
mod plain;
pub use clock::{PlainDateTime, PlainTime};
pub use plain::PlainDate;

pub const DAY_MS: i64 = 86_400_000;
pub const TIME_LIMIT: i64 = 100_000_000 * DAY_MS;

/// ECMAScript Date values have integral millisecond precision.
pub fn clip(value: f64) -> f64 {
    if value.abs() <= TIME_LIMIT as f64 {
        value as i64 as f64
    } else {
        f64::NAN
    }
}

pub const fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
pub const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 => 28 + leap(year) as u8,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    }
}

/// Days from 1970-01-01 to the beginning of an astronomical year.
fn year_start(year: i64) -> i64 {
    let prior = year - 1;
    prior * 365 + prior.div_euclid(4) - prior.div_euclid(100) + prior.div_euclid(400) - 719162
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Civil {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}
impl Civil {
    pub fn epoch_day(self) -> Option<i64> {
        if self.day == 0 || self.day > days_in_month(self.year, self.month) {
            return None;
        }
        let mut day = year_start(i64::from(self.year)) + i64::from(self.day) - 1;
        for m in 1..self.month {
            day += i64::from(days_in_month(self.year, m))
        }
        Some(day)
    }
    pub fn from_day(day: i64) -> Option<Self> {
        if !(year_start(i32::MIN.into())..year_start(i64::from(i32::MAX) + 1)).contains(&day) {
            return None;
        }
        // A Gregorian 400-year cycle has exactly 146097 days.
        let mut y = (day + 719162).div_euclid(146097) * 400 + 1;
        let mut end = y + 400;
        while end - y > 1 {
            let mid = (y + end).div_euclid(2);
            if day < year_start(mid) {
                end = mid
            } else {
                y = mid
            }
        }
        let mut offset = day - year_start(y);
        let year = y as i32;
        let mut month = 1;
        while offset >= i64::from(days_in_month(year, month)) {
            offset -= i64::from(days_in_month(year, month));
            month += 1;
        }
        Some(Self {
            year,
            month,
            day: offset as u8 + 1,
        })
    }
}

/// Date components in constructor order. Month is zero based. The last
/// component is the weekday with Sunday at zero.
pub fn fields(ms: i64) -> Option<[i32; 8]> {
    let day = ms.div_euclid(DAY_MS);
    let date = Civil::from_day(day)?;
    let t = ms.rem_euclid(DAY_MS) as i32;
    Some([
        date.year,
        i32::from(date.month) - 1,
        i32::from(date.day),
        t / 3600000,
        t / 60000 % 60,
        t / 1000 % 60,
        t % 1000,
        (day + 4).rem_euclid(7) as i32,
    ])
}

fn integral(x: f64) -> f64 {
    if x.abs() < 9007199254740992.0 {
        x as i64 as f64
    } else {
        x
    }
}
/// Normalize month, day and clock overflow before applying TimeClip.
pub fn compose(input: [f64; 7], short_year: bool) -> f64 {
    if !input.iter().all(|x| x.is_finite()) {
        return f64::NAN;
    }
    let [mut year, month, date, h, m, s, ms] = input.map(integral);
    if short_year && (0.0..=99.0).contains(&year) {
        year += 1900.0
    }
    let rem = month % 12.0;
    let y = year + (month - rem) / 12.0 - if rem < 0.0 { 1.0 } else { 0.0 };
    if !(i32::MIN as f64..=i32::MAX as f64).contains(&y) {
        return f64::NAN;
    }
    let civil = Civil {
        year: y as i32,
        month: (rem as i32).rem_euclid(12) as u8 + 1,
        day: 1,
    };
    let days = civil.epoch_day().expect("normalized month") as f64 + date - 1.0;
    let time = h * 3600000.0 + m * 60000.0 + s * 1000.0 + ms;
    clip(days * DAY_MS as f64 + time)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso_zone_preserves_spelling_while_identifiers_resolve_utc() {
        let utc = b"1970-01-01T00:00z".map(u16::from);
        assert_eq!(iso_zone(&utc), Some(&utc[16..]));
        assert_eq!(iso_zone_identifier(&utc), Some(&b"UTC".map(u16::from)[..]));
        let named = b"1970-01-01T00:00Z[!z]".map(u16::from);
        assert_eq!(iso_zone(&named), Some(&named[19..20]));
        assert_eq!(iso_zone_identifier(&named), iso_zone(&named));
    }

    #[test]
    fn cycles() {
        for day in -146097..146097 {
            let d = Civil::from_day(day).unwrap();
            assert_eq!(d.epoch_day(), Some(day))
        }
        for y in [
            i32::MIN,
            -271821,
            -1,
            0,
            1,
            99,
            100,
            1582,
            1900,
            2000,
            275760,
            i32::MAX,
        ] {
            for m in 1..=12 {
                let d = Civil {
                    year: y,
                    month: m,
                    day: days_in_month(y, m),
                };
                assert_eq!(Civil::from_day(d.epoch_day().unwrap()), Some(d))
            }
        }
    }
    #[test]
    fn boundaries() {
        assert_eq!(fields(-1), Some([1969, 11, 31, 23, 59, 59, 999, 3]));
        assert_eq!(fields(-TIME_LIMIT).unwrap()[..3], [-271821, 3, 20]);
        assert_eq!(fields(TIME_LIMIT).unwrap()[..3], [275760, 8, 13]);
        assert_eq!(clip(-0.5).to_bits(), 0);
        assert!(clip(TIME_LIMIT as f64 + 1.0).is_nan());
        assert_eq!(compose([69., 12., 1., 0., 0., 0., 0.], true), 0.);
        assert_eq!(compose([1970., -1., 32., 0., 0., 0., 0.], false), 0.);
        assert!(leap(0) && leap(2000) && !leap(1900));
    }
}

mod instant;
pub use instant::{Instant, Rounding};
mod parse;
pub use parse::valid_annotations;
pub use parse::{
    ExplicitOffset, ZonedInput, iso_zone, iso_zone_identifier, parse_iso, valid_zone_identifier,
};
