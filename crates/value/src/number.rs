use core::fmt::{self, Write};

/// ECMAScript WhiteSpace and LineTerminator for numeric and string conversion.
pub fn trim_char(unit: u16) -> bool {
    matches!(unit,0x9..=0xd|0x20|0xa0|0x1680|0x2000..=0x200a|0x2028|0x2029|0x202f|0x205f|0x3000|0xfeff)
}

/// Convert an unsigned power-of-two integer with one final binary64 rounding.
fn prefixed(bytes: &[u16], width: u32) -> f64 {
    if bytes.is_empty() {
        return f64::NAN;
    }
    let mut head = 0u64;
    let mut bits = 0usize;
    let mut sticky = false;
    for &b in bytes {
        let Some(digit) = u8::try_from(b)
            .ok()
            .and_then(|v| char::from(v).to_digit(1 << width))
        else {
            return f64::NAN;
        };
        for k in (0..width).rev() {
            let bit = (digit >> k) & 1;
            if bits == 0 && bit == 0 {
                continue;
            }
            bits = bits.saturating_add(1);
            if bits <= 54 {
                head = head * 2 + u64::from(bit)
            } else {
                sticky |= bit != 0
            }
        }
    }
    if bits <= 53 {
        return head as f64;
    }
    if bits > 1024 {
        return f64::INFINITY;
    }
    let round = head & 1 == 1 && (sticky || head & 2 != 0);
    let significand = (head >> 1) + u64::from(round);
    f64::from_bits((((bits as u64 - 1) + 1023) << 52) + (significand - (1 << 52)))
}

/// ECMAScript StringNumericValue for an arbitrary sequence of UTF-16 units.
/// None denotes insufficient caller storage. Invalid numbers return NaN.
pub fn parse_number(mut units: &[u16], scratch: &mut [u8]) -> Option<f64> {
    while units.first().is_some_and(|u| trim_char(*u)) {
        units = &units[1..];
    }
    while units.last().is_some_and(|u| trim_char(*u)) {
        units = &units[..units.len() - 1];
    }
    if units.is_empty() {
        return Some(0.0);
    }
    let out = scratch.get_mut(..units.len())?;
    if let [48, letter, tail @ ..] = units {
        match letter {
            66 | 98 => return Some(prefixed(tail, 1)),
            79 | 111 => return Some(prefixed(tail, 3)),
            88 | 120 => return Some(prefixed(tail, 4)),
            _ => {}
        }
    }
    // Nineteen decimal digits always fit u64. Convert once to binary64,
    // then apply the sign to preserve negative zero.
    let (digits, negative) = match units {
        [45, rest @ ..] => (rest, true),
        [43, rest @ ..] => (rest, false),
        _ => (units, false),
    };
    if !cfg!(feature = "disable-decimal-parse")
        && let Some(value) = short_decimal(digits)
    {
        return Some(if negative { -value } else { value });
    }
    if digits.len() == 8
        && digits
            .iter()
            .copied()
            .eq(b"Infinity".iter().copied().map(u16::from))
    {
        return Some(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    for (dest, &src) in out.iter_mut().zip(units) {
        let byte = src as u8;
        if src > 127 || !matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E') {
            return Some(f64::NAN);
        }
        *dest = byte;
    }
    let token = core::str::from_utf8(out).ok()?;
    Some(token.parse::<f64>().unwrap_or(f64::NAN))
}

#[inline]
fn short_decimal(mut digits: &[u16]) -> Option<f64> {
    if digits.is_empty() || digits.len() > 19 {
        return None;
    }
    let mut n = 0u64;
    let start = digits.len();
    while let [unit, tail @ ..] = digits {
        let digit = unit.wrapping_sub(u16::from(b'0'));
        if digit > 9 {
            break;
        }
        n = n * 10 + u64::from(digit);
        digits = tail;
    }
    if digits.is_empty() {
        return Some(n as f64);
    }
    let whole = start - digits.len();
    let mut fraction = 0;
    if let [46, tail @ ..] = digits {
        digits = tail;
        while let [unit, tail @ ..] = digits {
            let digit = unit.wrapping_sub(u16::from(b'0'));
            if digit > 9 {
                break;
            }
            n = n * 10 + u64::from(digit);
            fraction += 1;
            digits = tail;
        }
    }
    if (whole == 0 && fraction == 0) || n > 1 << 53 {
        return None;
    }
    let mut exponent = 0i32;
    if !digits.is_empty() {
        let [69 | 101, rest @ ..] = digits else {
            return None;
        };
        let (power, negative) = match rest {
            [45, tail @ ..] => (tail, true),
            [43, tail @ ..] => (tail, false),
            _ => (rest, false),
        };
        if power.is_empty() {
            return None;
        }
        for unit in power {
            let digit = unit.wrapping_sub(u16::from(b'0'));
            if digit > 9 || exponent > 40 {
                return None;
            }
            exponent = exponent * 10 + i32::from(digit);
        }
        if negative {
            exponent = -exponent;
        }
    }
    // Both operands are exact binary64 values. A single operation rounds
    // once. Multiplying by a rounded reciprocal could round twice.
    const POWERS: [f64; 23] = [
        1., 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
        1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
    ];
    let scale = exponent - fraction;
    let factor = POWERS.get(scale.unsigned_abs() as usize)?;
    Some(if scale < 0 {
        n as f64 / factor
    } else {
        n as f64 * factor
    })
}

/// Fixed-size output for ECMAScript decimal Number rendering.
#[derive(Default)]
pub struct Decimal {
    buf: [u8; 32],
    len: usize,
}

impl Write for Decimal {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        self.buf
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl Decimal {
    /// Decimal::render produces ASCII, so UTF-16 consumers can widen
    /// these bytes directly without first validating a UTF-8 string.
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).expect("formatted UTF-8")
    }
    pub fn render(n: f64) -> Self {
        let mut out = Self::default();
        if let Some(len) = Self::write_integer(n, &mut out.buf) {
            out.len = len;
        } else {
            out.format(n).expect("decimal digits and exponent fit");
        }
        out
    }

    /// Write the same decimal spelling directly into a UTF-16 scratch buffer.
    #[inline]
    pub fn write_utf16(n: f64, dst: &mut [u16; 32]) -> usize {
        if let Some(len) = Self::write_integer(n, dst) {
            return len;
        }
        let mut out = Self::default();
        out.format(n).expect("decimal digits and exponent fit");
        for (unit, byte) in dst.iter_mut().zip(out.as_bytes()) {
            *unit = u16::from(*byte);
        }
        out.len
    }

    #[inline]
    fn write_integer<T: From<u8>>(n: f64, dst: &mut [T; 32]) -> Option<usize> {
        if cfg!(feature = "disable-integer-decimal") {
            return None;
        }
        // Safe integers have one exact fixed-point spelling. Larger values
        // can require a shorter decimal than the integer represented by f64.
        let integer = n as i64;
        let magnitude = integer.unsigned_abs();
        if magnitude < (1 << 53) && integer as f64 == n {
            let len;
            let sign = usize::from(integer < 0);
            if sign != 0 {
                dst[0] = T::from(b'-');
            }
            if magnitude <= u64::from(u32::MAX) {
                let mut value = magnitude as u32;
                len = sign + value.checked_ilog10().unwrap_or(0) as usize + 1;
                for digit in dst[sign..len].iter_mut().rev() {
                    // ceil(2^35 / 10) gives the exact quotient for u32.
                    let q = ((u64::from(value) * 0xcccc_cccd) >> 35) as u32;
                    *digit = T::from(b'0' + (value - q * 10) as u8);
                    value = q;
                }
            } else {
                let mut value = magnitude;
                len = sign + value.ilog10() as usize + 1;
                for digit in dst[sign..len].iter_mut().rev() {
                    let q = ((u128::from(value) * 0xcccc_cccc_cccc_cccd) >> 67) as u64;
                    *digit = T::from(b'0' + (value - q * 10) as u8);
                    value = q;
                }
            }
            Some(len)
        } else {
            None
        }
    }

    fn format(&mut self, n: f64) -> fmt::Result {
        if n.is_nan() {
            return self.write_str("NaN");
        }
        if n == 0.0 {
            return self.write_str("0");
        }
        if n < 0.0 {
            self.write_char('-')?
        }
        if n.is_infinite() {
            return self.write_str("Infinity");
        }
        let n = n.abs();
        // Format once into the destination, including any preceding sign.
        // LowerExp emits a single leading digit and an unpadded exponent.
        let start = self.len;
        write!(self, "{n:e}")?;
        let mark = self.buf[start..self.len]
            .iter()
            .position(|&b| b == b'e')
            .ok_or(fmt::Error)?
            + start;
        // LowerExp supplies ASCII and at most three exponent digits for f64.
        let exponent = &self.buf[mark + 1..self.len];
        let (sign, magnitude) = match exponent {
            [b'-', digits @ ..] => (-1, digits),
            _ => (1, exponent),
        };
        let exponent = sign
            * magnitude
                .iter()
                .fold(0i32, |v, &d| v * 10 + i32::from(d - b'0'));
        let dotted = mark > start + 1;
        let digits = mark - start - usize::from(dotted);
        // Test the lower neighbour using the original scientific notation.
        // The last odd digit can be decremented without a borrow.
        if self.buf[mark - 1] & 1 == 1 && lower_even_midpoint(n, digits as i32 - 1 - exponent) {
            self.buf[mark - 1] -= 1;
            if self.as_str()[start..].parse::<f64>() != Ok(n) {
                self.buf[mark - 1] += 1;
            }
        }

        // The longest fixed form is 17 significant digits preceded by
        // "0." and five zeros. All layouts fit the 32-byte buffer.
        match exponent {
            -6..=-1 => {
                let first = start + 1 + (-exponent) as usize;
                if dotted {
                    self.buf[start + 1] = self.buf[start];
                }
                self.buf.copy_within(mark - digits..mark, first);
                self.buf[start..first].fill(b'0');
                self.buf[start + 1] = b'.';
                self.len = first + digits;
            }
            0..=20 => {
                let point = start + exponent as usize + 1;
                if dotted {
                    self.buf
                        .copy_within(start + 2..mark.min(point + 1), start + 1);
                }
                if point < start + digits {
                    self.buf[point] = b'.';
                    self.len = mark;
                } else {
                    self.buf[start + digits..point].fill(b'0');
                    self.len = point;
                }
            }
            21.. => {
                self.buf.copy_within(mark + 1..self.len, mark + 2);
                self.buf[mark + 1] = b'+';
                self.len += 1;
            }
            _ => {}
        }
        Ok(())
    }
}

// After removing powers of two, the binary significand is odd. A scaled
// exact half has exponent -1. Multiplying by 5 preserves the residue mod 4.
fn lower_even_midpoint(n: f64, places: i32) -> bool {
    let bits = n.to_bits();
    let biased = (bits >> 52) as i32;
    let mantissa = (bits & ((1 << 52) - 1)) | if biased > 0 { 1 << 52 } else { 0 };
    let zeros = mantissa.trailing_zeros();
    if biased.max(1) - 1023 - 52 + zeros as i32 + places != -1 {
        return false;
    }
    let mut odd = mantissa >> zeros;
    for _ in places..0 {
        if !odd.is_multiple_of(5) {
            return false;
        }
        odd /= 5;
    }
    odd % 4 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    #[test]
    fn coercion_and_rounding() {
        for (s, n) in [
            ("", 0.0),
            ("\u{feff}\t -0\n", -0.0),
            ("+.25e+2", 25.0),
            ("0b11", 3.0),
            ("0o41", 33.0),
            ("0x20000000000001", 9007199254740992.),
            ("0x20000000000003", 9007199254740996.),
            ("0x40000000000003", 18014398509481988.),
            ("+Infinity", f64::INFINITY),
        ] {
            assert_eq!(
                parse_number(&s.encode_utf16().collect::<Vec<_>>(), &mut [0; 64])
                    .unwrap()
                    .to_bits(),
                n.to_bits(),
                "{s}"
            );
        }
        for s in [
            "-0x1",
            "0o8",
            "inf",
            "+infinity",
            "2_0",
            "0b",
            "1e",
            "1\\0",
            "\u{85}9",
        ] {
            assert!(
                parse_number(&s.encode_utf16().collect::<Vec<_>>(), &mut [0; 64])
                    .unwrap()
                    .is_nan(),
                "{s}"
            );
        }
        assert!(parse_number(&[0xd800], &mut [0]).unwrap().is_nan());
        assert_eq!(parse_number(&[49], &mut []), None);
    }
    #[test]
    fn decimal_scaling_matches_correctly_rounded_conversion() {
        for base in [
            "0",
            "-0.",
            ".1",
            "-.5",
            "123.456",
            "9007199254740991",
            "9007199254740992",
            "9007199254740993",
            "1.7976931348623157",
            "2.2250738585072014",
        ] {
            for scale in (-30..=30).chain([-325, -324, -308, 308, 309]) {
                let text = alloc::format!("{base}E{scale:+}");
                let units = text.encode_utf16().collect::<Vec<_>>();
                let got = parse_number(&units, &mut [0; 64]).unwrap();
                assert_eq!(
                    got.to_bits(),
                    text.parse::<f64>().unwrap().to_bits(),
                    "{text}"
                );
            }
        }
        for text in ["12345.25", "-.5E+2", "1.e-22", "1e22", "-0e+00"] {
            let mut scratch = [0xab; 24];
            let units = text.encode_utf16().collect::<Vec<_>>();
            assert_eq!(
                parse_number(&units, &mut scratch).unwrap().to_bits(),
                text.parse::<f64>().unwrap().to_bits()
            );
            if cfg!(feature = "disable-decimal-parse") {
                assert_eq!(&scratch[..units.len()], text.as_bytes());
                assert!(scratch[units.len()..].iter().all(|&b| b == 0xab));
            } else {
                assert_eq!(scratch, [0xab; 24]);
            }
        }
        for text in [".", ".e1", "1e+", "1.2.3", "1e1e2", "e1", "-.E-2", "1e+٠"] {
            assert!(
                parse_number(&text.encode_utf16().collect::<Vec<_>>(), &mut [0; 24])
                    .unwrap()
                    .is_nan()
            );
        }
    }

    #[test]
    fn integer_strings_round_once_and_respect_scratch_bounds() {
        for s in [
            "-000",
            "+00042",
            "9007199254740993",
            "-9007199254740995",
            "9999999999999999999",
            "-9999999999999999999",
        ] {
            let units = s.encode_utf16().collect::<Vec<_>>();
            let mut scratch = [0xab; 24];
            assert_eq!(
                parse_number(&units, &mut scratch).unwrap().to_bits(),
                s.parse::<f64>().unwrap().to_bits()
            );
            if cfg!(feature = "disable-decimal-parse") {
                assert_eq!(&scratch[..units.len()], s.as_bytes());
                assert!(scratch[units.len()..].iter().all(|&b| b == 0xab));
            } else {
                assert_eq!(scratch, [0xab; 24]);
            }
        }
        for s in ["0x\u{0131}", "0\u{0178}1", "-", "+", "0B2"] {
            assert!(
                parse_number(&s.encode_utf16().collect::<Vec<_>>(), &mut [0; 16])
                    .unwrap()
                    .is_nan()
            );
        }
    }

    #[test]
    fn safe_integers_match_general_format_at_width_and_precision_boundaries() {
        let mut state = 1u64;
        let samples = (0..20_000).map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            state >> 11
        });
        let widths = (0..=15)
            .map(|n| 10u64.pow(n))
            .chain([u64::from(u32::MAX), (1u64 << 53) - 1])
            .flat_map(|n| [n - 1, n, n + 1]);
        for i in (0..10_001).chain(widths).chain(samples) {
            for n in [i as f64, -(i as f64)] {
                let mut general = Decimal::default();
                general.format(n).unwrap();
                assert_eq!(Decimal::render(n).as_str(), general.as_str(), "{n}");
                let mut units = [0; 32];
                let len = Decimal::write_utf16(n, &mut units);
                assert!(
                    units[..len]
                        .iter()
                        .copied()
                        .eq(general.as_str().encode_utf16()),
                    "{n}"
                );
            }
        }
    }

    #[test]
    fn general_format_round_trips_at_decimal_boundaries() {
        for exponent in -323..=308 {
            let center = alloc::format!("1e{exponent}").parse::<f64>().unwrap();
            for bits in center.to_bits() - 1..=center.to_bits() + 1 {
                for value in [f64::from_bits(bits), -f64::from_bits(bits)] {
                    let mut out = Decimal::default();
                    out.format(value).unwrap();
                    let text = out.as_str();
                    assert_eq!(text.parse::<f64>().unwrap().to_bits(), value.to_bits());
                    assert_eq!(text.contains('e'), !(1e-6..1e21).contains(&value.abs()));
                    assert_eq!(text.contains("e+"), value.abs() >= 1e21);
                }
            }
        }
    }

    #[test]
    fn shortest_decimal() {
        for (n, s) in [
            (-0.0, "0"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (f64::from_bits(1), "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (1000000000000000128.0, "1000000000000000100"),
            (-f64::INFINITY, "-Infinity"),
            (0.30000000000000004, "0.30000000000000004"),
        ] {
            assert_eq!(Decimal::render(n).as_str(), s);
            let mut units = [0; 32];
            let len = Decimal::write_utf16(n, &mut units);
            assert!(units[..len].iter().copied().eq(s.encode_utf16()));
        }
    }
}
