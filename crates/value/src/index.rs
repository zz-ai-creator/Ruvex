//! CanonicalNumericIndexString for integer-indexed exotic objects.
//! The ordinary array-index fast path can be checked before this fallback.
use crate::{Decimal, parse_number};

pub fn canonical_numeric_index(key: &[u16]) -> Option<f64> {
    if key == [b'-' as u16, b'0' as u16] {
        return Some(-0.0);
    }
    let first = u8::try_from(*key.first()?).ok()?;
    if !matches!(first, b'0'..=b'9' | b'-' | b'I' | b'N') || key.len() > 32 {
        // Every finite and nonfinite result fits in Decimal's fixed buffer.
        return None;
    }
    let n = parse_number(key, &mut [0; 32])?;
    Decimal::render(n)
        .as_bytes()
        .iter()
        .copied()
        .map(u16::from)
        .eq(key.iter().copied())
        .then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn index(key: &str) -> Option<f64> {
        canonical_numeric_index(&key.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn preserve_signed_zero_and_nonfinite_spellings() {
        assert_eq!(index("-0").unwrap().to_bits(), (-0f64).to_bits());
        assert_eq!(index("0").unwrap().to_bits(), 0);
        assert_eq!(index("Infinity"), Some(f64::INFINITY));
        assert_eq!(index("-Infinity"), Some(f64::NEG_INFINITY));
        assert!(index("NaN").unwrap().is_nan());
    }

    #[test]
    fn exact_round_trip_only() {
        for key in [
            "-1",
            "-0.5",
            "1.5",
            "0.000001",
            "1e-7",
            "1e+21",
            "4294967295",
            "10000000000",
            "9007199254740992",
            "100000000000000000000",
            "5e-324",
        ] {
            assert_eq!(index(key), Some(key.parse::<f64>().unwrap()), "{key}")
        }
        for key in [
            "",
            "00",
            "01",
            "0.0",
            "-0.0",
            "-01",
            "0x1",
            "1.0",
            "-1.0",
            "+1",
            " 1",
            "1 ",
            "1e1",
            "0.0000001",
            "1e21",
            "9007199254740993",
            "+Infinity",
            "nan",
            "-NaN",
            "NAN",
            "1\0",
        ] {
            assert_eq!(index(key), None, "{key}")
        }
        assert_eq!(canonical_numeric_index(&[0xd800]), None);
        assert_eq!(canonical_numeric_index(&[49; 33]), None);
    }
}
