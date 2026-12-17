use core::fmt::{self, Write};

/// ECMAScript WhiteSpace and LineTerminator for numeric and string conversion.
pub fn trim_char(unit: u16) -> bool {
    matches!(unit,0x9..=0xd|0x20|0xa0|0x1680|0x2000..=0x200a|0x2028|0x2029|0x202f|0x205f|0x3000|0xfeff)
}

/// Convert an unsigned power-of-two integer with one final binary64 rounding.
fn prefixed(bytes: &[u8], width: u32) -> f64 {
    if bytes.is_empty() {
        return f64::NAN;
    }
    let mut head = 0u64;
    let mut bits = 0usize;
    let mut sticky = false;
    for &b in bytes {
        let Some(digit) = char::from(b).to_digit(1 << width) else {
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
    for (dest, &src) in out.iter_mut().zip(units) {
        if src > 127 {
            return Some(f64::NAN);
        }
        *dest = src as u8;
    }
    if let [b'0', letter, tail @ ..] = &*out {
        match letter.to_ascii_lowercase() {
            b'b' => return Some(prefixed(tail, 1)),
            b'o' => return Some(prefixed(tail, 3)),
            b'x' => return Some(prefixed(tail, 4)),
            _ => {}
        }
    }
    let token = core::str::from_utf8(out).ok()?;
    match token {
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        _ if out
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')) =>
        {
            Some(token.parse::<f64>().unwrap_or(f64::NAN))
        }
        _ => Some(f64::NAN),
    }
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
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).expect("formatted UTF-8")
    }
    pub fn render(n: f64) -> Self {
        let mut out = Self::default();
        out.format(n).expect("decimal digits and exponent fit");
        out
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
        let mut scientific = Self::default();
        write!(scientific, "{n:e}")?;
        let (mantissa, exponent) = scientific.as_str().split_once('e').ok_or(fmt::Error)?;
        let exponent: i32 = exponent.parse().map_err(|_| fmt::Error)?;
        let mut digits = [0u8; 18];
        let mut k = 0;
        for digit in mantissa.bytes().filter(|d| *d != b'.') {
            digits[k] = digit;
            k += 1;
        }
        // Rust may break a shortest decimal tie upward. If the lower
        // neighbor is even and also round-trips, choose that neighbor.
        if digits[k - 1] & 1 == 1 && lower_even_midpoint(n, k as i32 - 1 - exponent) {
            digits[k - 1] -= 1;
            let mut alt = Self::default();
            let adjusted = core::str::from_utf8(&digits[..k]).map_err(|_| fmt::Error)?;
            write!(alt, "{adjusted}e{}", exponent + 1 - k as i32)?;
            if alt.as_str().parse::<f64>() != Ok(n) {
                digits[k - 1] += 1;
            }
        }
        let digits = core::str::from_utf8(&digits[..k]).map_err(|_| fmt::Error)?;
        match exponent {
            -6..=-1 => {
                self.write_str("0.")?;
                for _ in 0..-exponent - 1 {
                    self.write_char('0')?;
                }
                self.write_str(digits)
            }
            0..=20 => {
                let point = exponent as usize + 1;
                if point >= k {
                    self.write_str(digits)?;
                    for _ in k..point {
                        self.write_char('0')?;
                    }
                    Ok(())
                } else {
                    self.write_str(&digits[..point])?;
                    self.write_char('.')?;
                    self.write_str(&digits[point..])
                }
            }
            _ => {
                self.write_str(&digits[..1])?;
                if k > 1 {
                    self.write_char('.')?;
                    self.write_str(&digits[1..])?;
                }
                write!(self, "e{exponent:+}")
            }
        }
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
        if odd % 5 != 0 {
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
            assert_eq!(Decimal::render(n).as_str(), s)
        }
    }
}
