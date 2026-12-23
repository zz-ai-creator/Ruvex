//! UTC, fixed offsets, and provider-local named zone keys.
use super::{Instant, PlainDate, PlainDateTime, PlainTime};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZonedDateTime {
    instant: Instant,
    #[cfg(feature = "calendars")]
    calendar: u8,
    zone: i16,
    // Offsets are strictly less than one day. Signed 24-bit storage
    // keeps the calendar key inside the existing heap payload.
    seconds: [u8; 3],
}
impl ZonedDateTime {
    fn pack(seconds: i32) -> [u8; 3] {
        let [a, b, c, _] = seconds.to_le_bytes();
        [a, b, c]
    }
    pub fn new(instant: Instant, minutes: Option<i16>) -> Option<Self> {
        if minutes.is_some_and(|m| !(-1439..=1439).contains(&m)) {
            return None;
        }
        Some(Self {
            instant,
            #[cfg(feature = "calendars")]
            calendar: 0,
            zone: minutes.unwrap_or(i16::MIN),
            seconds: Self::pack(i32::from(minutes.unwrap_or(0)) * 60),
        })
    }
    /// A key indexes the immutable zone table of the current execution provider.
    pub fn named(instant: Instant, key: u16, seconds: i32) -> Option<Self> {
        if seconds.unsigned_abs() >= 86400 {
            return None;
        }
        Some(Self {
            instant,
            #[cfg(feature = "calendars")]
            calendar: 0,
            zone: i16::try_from(key).ok()?.checked_add(1440)?,
            seconds: Self::pack(seconds),
        })
    }
    pub fn name_key(self) -> Option<u16> {
        (self.zone >= 1440).then(|| (self.zone - 1440) as u16)
    }
    pub fn instant(self) -> Instant {
        self.instant
    }
    pub fn zone(self) -> Option<i16> {
        (-1439..=1439).contains(&self.zone).then_some(self.zone)
    }
    pub fn offset_ns(self) -> i64 {
        let [a, b, c] = self.seconds;
        let seconds = i32::from_le_bytes([0, a, b, c]) >> 8;
        i64::from(seconds) * 1_000_000_000
    }
    #[cfg(feature = "calendars")]
    pub fn with_calendar_key(self, calendar: u8) -> Self {
        Self { calendar, ..self }
    }
    pub fn inherit_calendar(self, _date: PlainDate) -> Self {
        #[cfg(feature = "calendars")]
        let result = self.with_calendar_key(_date.calendar_key());
        #[cfg(not(feature = "calendars"))]
        let result = self;
        result
    }
    pub fn local(self) -> PlainDateTime {
        let n = self.instant.nanoseconds() + i128::from(self.offset_ns());
        let day = n.div_euclid(PlainTime::DAY.into());
        let date = PlainDate::from_day(day as i64).expect("bounded offset day");
        #[cfg(feature = "calendars")]
        let date = date.with_calendar_key(self.calendar);
        PlainDateTime::new(date, PlainTime::wrapping(n)).expect("bounded wall time")
    }
    pub fn from_local(local: PlainDateTime, minutes: Option<i16>) -> Option<Self> {
        let n = i128::from(local.date().epoch_day()) * i128::from(PlainTime::DAY)
            + i128::from(local.time().nanos())
            - i128::from(minutes.unwrap_or(0)) * 60_000_000_000;
        Self::new(Instant::from_nanoseconds(n)?, minutes).map(|z| z.inherit_calendar(local.date()))
    }
}

impl ZonedDateTime {
    pub fn day_bounds(self) -> Option<(Instant, Instant)> {
        let date = self.local().date();
        let midnight = |d| {
            Self::from_local(PlainDateTime::new(d, PlainTime::wrapping(0))?, self.zone())
                .map(Self::instant)
        };
        Some((midnight(date)?, midnight(date.shift(0, 1, false)?)?))
    }

    /// Calendar-relative rounding needs both bracketing instants, even when
    /// the selected rounding mode would choose the nearer endpoint.
    pub fn rounding_bounds(
        self,
        end: Self,
        largest: usize,
        smallest: usize,
        increment: u32,
    ) -> Option<()> {
        if self.instant == end.instant {
            return Some(());
        }
        let start = self.local();
        let unit = smallest.min(3);
        let step = if smallest > 3 { 1 } else { increment };
        let mut fields = *start
            .difference(
                end.local(),
                largest,
                unit,
                step,
                super::Rounding::Trunc,
                false,
            )?
            .fields();
        let direction = (end.instant.nanoseconds() - self.instant.nanoseconds()).signum();
        let bound = |values| {
            Self::from_local(
                start.shift(super::duration::Duration::new(values)?, false, false)?,
                self.zone(),
            )
        };
        bound(fields)?;
        fields[unit] += direction * i128::from(step);
        bound(fields)?;
        Some(())
    }
}

#[cfg(test)]
mod offset_tests {
    use super::*;

    #[test]
    fn signed_offsets_round_trip_at_one_second_resolution() {
        let epoch = Instant::from_milliseconds(0).unwrap();
        for seconds in -86399..=86399 {
            let z = ZonedDateTime::named(epoch, 0, seconds).unwrap();
            assert_eq!(z.offset_ns(), i64::from(seconds) * 1_000_000_000);
        }
        for invalid in [-86400, 86400] {
            assert!(ZonedDateTime::named(epoch, 0, invalid).is_none());
        }
    }
}
