//! Validated ISO duration fields, independent of any anchor date or time zone.
pub const UNITS: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];
const SCALES: [i128; 7] = [
    86400000000000,
    3600000000000,
    60000000000,
    1000000000,
    1000000,
    1000,
    1,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duration([i128; 10]);

impl Duration {
    pub fn new(values: [i128; 10]) -> Option<Self> {
        let sign = values.iter().find(|&&x| x != 0).map_or(0, |x| x.signum());
        if values.iter().any(|&x| x != 0 && x.signum() != sign)
            || values[..3].iter().any(|x| x.unsigned_abs() >= 1 << 32)
        {
            return None;
        }
        let mut total = 0i128;
        for (&n, scale) in values[3..].iter().zip(SCALES) {
            total = total.checked_add(n.checked_mul(scale)?)?;
        }
        (total.unsigned_abs() < (1u128 << 53) * 1_000_000_000).then_some(Self(values))
    }
    /// Balance an elapsed time into signed fields, without a calendar.
    /// Unlike Instant rounding, truncation here moves toward zero.
    pub fn elapsed(ns: i128, largest: usize, step_ns: i128, mode: super::Rounding) -> Option<Self> {
        if !(4..=9).contains(&largest) || step_ns <= 0 {
            return None;
        }
        let step = step_ns;
        let magnitude = ns.checked_abs()?;
        let q = magnitude / step;
        let rest = magnitude % step;
        let away = mode.away(ns > 0, q, rest, step);
        let mut remaining = (q + i128::from(away)).checked_mul(step)? * ns.signum();
        let mut fields = [0; 10];
        for k in largest..10 {
            fields[k] = remaining / SCALES[k - 3];
            remaining %= SCALES[k - 3];
        }
        Self::new(fields)
    }

    pub fn fields(&self) -> &[i128; 10] {
        &self.0
    }
    pub fn time_ns(&self) -> Option<i128> {
        if self.0[..4].iter().any(|&x| x != 0) {
            return None;
        }
        Some(
            self.0[4..]
                .iter()
                .zip(&SCALES[1..])
                .map(|(x, s)| x * s)
                .sum(),
        )
    }

    pub fn parse(text: &[u16]) -> Option<Self> {
        let mut input = Input(text);
        let sign = if input.take(b'-') {
            -1
        } else {
            input.take(b'+');
            1
        };
        if !input.take(b'P') {
            return None;
        }
        let mut fields = [0i128; 10];
        let mut next = 0;
        let mut time = false;
        while !input.0.is_empty() {
            if !time && input.take(b'T') {
                time = true;
                next = 4;
            }
            let mut n = input.digit()?;
            while let Some(d) = input.digit() {
                n = n.checked_mul(10)?.checked_add(d)?;
            }
            let mut frac = 0;
            let decimal = input.take(b'.') || input.take(b',');
            if decimal {
                if !time {
                    return None;
                }
                frac = input.digit()? * 100_000_000;
                let mut place = 10_000_000;
                while place > 0 {
                    let Some(d) = input.digit() else { break };
                    frac += d * place;
                    place /= 10;
                }
            }
            let end = if time { 7 } else { 4 };
            let index = (next..end).find(|&k| input.take(b"YMWDHMS"[k]))?;
            fields[index] = n * sign;
            next = index + 1;
            if decimal {
                if !input.0.is_empty() {
                    return None;
                }
                let mut rest = frac * (SCALES[index - 3] / 1_000_000_000);
                for k in next..10 {
                    fields[k] = sign * (rest / SCALES[k - 3]);
                    rest %= SCALES[k - 3];
                }
            }
        }
        if next == 0 {
            return None;
        }
        Self::new(fields)
    }
}
struct Input<'a>(&'a [u16]);
impl Input<'_> {
    fn take(&mut self, ch: u8) -> bool {
        if self
            .0
            .first()
            .is_some_and(|&c| c == ch as u16 || c == ch.to_ascii_lowercase() as u16)
        {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn digit(&mut self) -> Option<i128> {
        let n = self.0.first()?.checked_sub(48)?;
        if n > 9 {
            return None;
        }
        self.0 = &self.0[1..];
        Some(i128::from(n))
    }
}

impl core::fmt::Display for Duration {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0.iter().any(|&n| n < 0) {
            f.write_str("-")?
        }
        f.write_str("P")?;
        let v = self.0.map(i128::abs);
        for (n, ch) in v[..4].iter().zip(['Y', 'M', 'W', 'D']) {
            if *n != 0 {
                write!(f, "{n}{ch}")?
            }
        }
        if f.precision().is_none()
            && v[4..].iter().all(|&n| n == 0)
            && v[..4].iter().any(|&n| n != 0)
        {
            return Ok(());
        }
        f.write_str("T")?;
        if v[4] != 0 {
            write!(f, "{}H", v[4])?
        }
        if v[5] != 0 {
            write!(f, "{}M", v[5])?
        }
        let ns = ((v[6] * 1000 + v[7]) * 1000 + v[8]) * 1000 + v[9];
        if f.precision().is_some() || ns != 0 || v[4] + v[5] == 0 {
            write!(f, "{}", ns / 1000000000)?;
            let mut part = ns % 1000000000;
            if let Some(width) = f.precision() {
                if width > 9 {
                    return Err(core::fmt::Error);
                }
                if width != 0 {
                    part /= 10i128.pow(9 - width as u32);
                    write!(f, ".{part:0width$}")?;
                }
            } else if part != 0 {
                let mut width = 9;
                while part % 10 == 0 {
                    part /= 10;
                    width -= 1;
                }
                write!(f, ".{part:0width$}")?;
            }
            f.write_str("S")?;
        }
        Ok(())
    }
}

impl super::Rounding {
    /// Whether a nonnegative remainder rounds away from zero.
    /// The caller supplies the sign and magnitude of the truncated quotient.
    pub fn away(self, positive: bool, q: i128, rest: i128, step: i128) -> bool {
        use super::Rounding::*;
        let mode = self;
        rest != 0
            && match mode {
                Ceil => positive,
                Floor => !positive,
                Trunc => false,
                Expand => true,
                _ if rest != step - rest => rest > step - rest,
                HalfCeil => positive,
                HalfFloor => !positive,
                HalfTrunc => false,
                HalfExpand => true,
                HalfEven => q % 2 != 0,
            }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    fn parse(s: &str) -> Option<Duration> {
        Duration::parse(&s.encode_utf16().collect::<std::vec::Vec<_>>())
    }
    #[test]
    fn elapsed_rounding() {
        use super::super::Rounding::*;
        for (mode, expected) in [
            (HalfEven, -2000),
            (HalfExpand, -3000),
            (Trunc, -2000),
            (Ceil, -2000),
            (Floor, -3000),
        ] {
            let d = Duration::elapsed(-2500, 8, 1000, mode).unwrap();
            assert_eq!(d.time_ns(), Some(expected));
        }
        let ns = 2 * super::super::TIME_LIMIT as i128 * 1_000_000;
        for unit in 4..=9 {
            let d = Duration::elapsed(-ns, unit, 1, Trunc).unwrap();
            assert_eq!(d.time_ns(), Some(-ns));
            assert!(d.fields()[..unit].iter().all(|&v| v == 0));
        }
        assert!(Duration::elapsed(i128::MIN, 4, 1, Ceil).is_none());
        assert!(Duration::elapsed(i128::MAX, 4, 2, Ceil).is_none());
    }
    #[test]
    fn exact_fields() {
        assert_eq!(
            parse("-pt1h2m3,000000042s").unwrap().time_ns(),
            Some(-3723000000042)
        );
        assert_eq!(parse("PT0.000000001H").unwrap().time_ns(), Some(3600));
        assert_eq!(parse("P1M").unwrap().time_ns(), None);
        assert_eq!(
            parse("PT9007199254740991.999999999S").unwrap().time_ns(),
            Some((1i128 << 53) * 1000000000 - 1)
        );
        for s in [
            "P",
            "PT",
            "P1DT",
            "P1.0D",
            "PT.4S",
            "P1H",
            "PT2M1H",
            "PT1.0M0S",
            "PT1.0000000000S",
            "P4294967296Y",
            "PT9007199254740992S",
            "PT999999999999999999999999999999999999999999H",
        ] {
            assert!(parse(s).is_none(), "{s}");
        }
        assert!(Duration::new([i128::MIN; 10]).is_none());
    }
}
