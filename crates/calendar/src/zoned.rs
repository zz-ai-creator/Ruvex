//! Fixed offsets and UTC. UTC is distinct from the numeric +00:00 zone.
use super::{Instant, PlainDate, PlainDateTime, PlainTime};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZonedDateTime {
    instant: Instant,
    zone: i16,
}
impl ZonedDateTime {
    pub fn new(instant: Instant, minutes: Option<i16>) -> Option<Self> {
        if minutes.is_some_and(|m| !(-1439..=1439).contains(&m)) {
            return None;
        }
        Some(Self {
            instant,
            zone: minutes.unwrap_or(i16::MIN),
        })
    }
    pub fn instant(self) -> Instant {
        self.instant
    }
    pub fn zone(self) -> Option<i16> {
        (self.zone != i16::MIN).then_some(self.zone)
    }
    pub fn offset_ns(self) -> i64 {
        i64::from(self.zone().unwrap_or(0)) * 60_000_000_000
    }
    pub fn local(self) -> PlainDateTime {
        let n = self.instant.nanoseconds() + i128::from(self.offset_ns());
        let day = n.div_euclid(PlainTime::DAY.into());
        let date = PlainDate::from_day(day as i64).expect("bounded offset day");
        PlainDateTime::new(date, PlainTime::wrapping(n)).expect("bounded wall time")
    }
    pub fn from_local(local: PlainDateTime, minutes: Option<i16>) -> Option<Self> {
        let n = i128::from(local.date().epoch_day()) * i128::from(PlainTime::DAY)
            + i128::from(local.time().nanos())
            - i128::from(minutes.unwrap_or(0)) * 60_000_000_000;
        Self::new(Instant::from_nanoseconds(n)?, minutes)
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
