//! Wall time with nanosecond precision, independent of any time zone.
use core::fmt;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlainTime(i64);
impl PlainTime {
    pub const DAY: i64 = 86_400_000_000_000;
    pub const SCALE: [i64; 6] = [3600000000000, 60000000000, 1000000000, 1000000, 1000, 1];
    pub const LIMIT: [i64; 6] = [24, 60, 60, 1000, 1000, 1000];
    pub fn new(fields: [i64; 6]) -> Option<Self> {
        let mut ns = 0;
        for (i, n) in fields.into_iter().enumerate() {
            if !(0..Self::LIMIT[i]).contains(&n) {
                return None;
            }
            ns += n * Self::SCALE[i];
        }
        Some(Self(ns))
    }
    pub fn wrapping(ns: i128) -> Self {
        Self(ns.rem_euclid(Self::DAY.into()) as i64)
    }
    pub fn nanos(self) -> i64 {
        self.0
    }
    pub fn fields(self) -> [i64; 6] {
        core::array::from_fn(|i| self.0 / Self::SCALE[i] % Self::LIMIT[i])
    }
}
impl fmt::Display for PlainTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [h, m, s, ..] = self.fields();
        write!(f, "{h:02}:{m:02}:{s:02}")?;
        let mut frac = self.0 % 1000000000;
        if frac != 0 {
            let mut width = 9;
            while frac % 10 == 0 {
                frac /= 10;
                width -= 1
            }
            write!(f, ".{frac:0width$}")?;
        }
        Ok(())
    }
}

/// Biased epoch day followed by six bytes of nanoseconds within the day.
/// Byte order preserves comparison without widening every heap object.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct PlainDateTime([u8; 10], #[cfg(feature = "calendars")] u8);
impl PlainDateTime {
    pub fn new(date: super::PlainDate, time: PlainTime) -> Option<Self> {
        let day = date.epoch_day() + 100_000_001;
        if day == 0 && time.0 == 0 {
            return None;
        }
        let mut bytes = [0; 10];
        bytes[..4].copy_from_slice(&day.to_be_bytes());
        bytes[4..].copy_from_slice(&time.0.to_be_bytes()[2..]);
        Some(Self(
            bytes,
            #[cfg(feature = "calendars")]
            date.calendar_key(),
        ))
    }
    pub fn date(self) -> super::PlainDate {
        let mut b = [0; 4];
        b.copy_from_slice(&self.0[..4]);
        let date = super::PlainDate::from_day(i64::from(i32::from_be_bytes(b)) - 100_000_001)
            .expect("validated day");
        #[cfg(feature = "calendars")]
        let date = date.with_calendar_key(self.1);
        date
    }
    pub fn time(self) -> PlainTime {
        let mut b = [0; 8];
        b[2..].copy_from_slice(&self.0[4..]);
        PlainTime(i64::from_be_bytes(b))
    }
}
impl fmt::Display for PlainDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}T{}", self.date(), self.time())
    }
}

impl PlainDateTime {
    /// Carry wall time across midnight before applying the calendar displacement.
    pub fn shift(
        self,
        span: super::duration::Duration,
        subtract: bool,
        reject: bool,
    ) -> Option<Self> {
        let mut fields = *span.fields();
        let [y, m, w, d, ..] = fields;
        fields[..4].fill(0);
        let sign = if subtract { -1 } else { 1 };
        let ns = i128::from(self.time().nanos())
            + sign * super::duration::Duration::new(fields)?.time_ns()?;
        let days = sign * (w * 7 + d) + ns.div_euclid(i128::from(PlainTime::DAY));
        let months = sign * (y * 12 + m);
        let date = self
            .date()
            .shift(months.try_into().ok()?, days.try_into().ok()?, reject)?;
        Self::new(date, PlainTime::wrapping(ns))
    }
    pub fn round(self, step: i64, mode: super::Rounding) -> Option<Self> {
        if step <= 0 || PlainTime::DAY % step != 0 {
            return None;
        }
        let ns = self.time().nanos();
        let q = ns / step;
        let away = mode.away(true, q.into(), (ns % step).into(), step.into());
        let rounded = (q + i64::from(away)) * step;
        Self::new(
            self.date().shift(0, rounded / PlainTime::DAY, false)?,
            PlainTime::wrapping(rounded.into()),
        )
    }
}

impl PlainDateTime {
    pub fn difference(
        self,
        end: Self,
        largest: usize,
        smallest: usize,
        increment: u32,
        mode: super::Rounding,
        since: bool,
    ) -> Option<super::duration::Duration> {
        use super::duration::Duration;
        if largest > smallest || smallest > 9 || increment == 0 {
            return None;
        }
        let day = i128::from(PlainTime::DAY);
        let sign = if since { -1 } else { 1 };
        let delta = i128::from(end.date().epoch_day() - self.date().epoch_day()) * day
            + i128::from(end.time().nanos() - self.time().nanos());
        let mut fields = [0; 10];
        if smallest <= 3 {
            let whole = self.date().shift(0, (delta / day) as i64, false)?;
            fields[..4].copy_from_slice(&self.date().relative_difference(
                (whole, (delta % day) as i64),
                largest,
                smallest,
                increment,
                mode,
                since,
            )?);
        } else {
            let index = smallest - 4;
            let limit = PlainTime::LIMIT[index] as u32;
            if increment >= limit || !limit.is_multiple_of(increment) {
                return None;
            }
            let step = i128::from(increment) * i128::from(PlainTime::SCALE[index]);
            if largest >= 4 {
                return Duration::elapsed(delta * sign, largest, step, mode);
            }
            // The step divides a day. Borrow a day for an opposing clock
            // displacement, then propagate rounding carry before balancing dates.
            let tail = Duration::elapsed((delta % day) * sign, 4, step, mode)?.time_ns()?;
            let days = delta / day + tail / day * sign;
            // A rounded duration can extend past either representable date.
            // Only months and years need a calendar anchor.
            if largest >= 2 {
                fields[3] = days * sign;
                if largest == 2 {
                    fields[2] = fields[3] / 7;
                    fields[3] %= 7;
                }
            } else {
                let whole = self.date().shift(0, days as i64, false)?;
                fields[..4].copy_from_slice(&self.date().difference(
                    whole,
                    largest,
                    3,
                    1,
                    super::Rounding::Trunc,
                    since,
                )?);
            }
            let time = Duration::elapsed(tail % day, 4, 1, super::Rounding::Trunc)?;
            fields[4..].copy_from_slice(&time.fields()[4..]);
        }
        Duration::new(fields)
    }
}
