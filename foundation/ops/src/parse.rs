//! String-to-Number conversion over UTF-16 code units. Invalid literals
//! produce NaN. Resource failures remain visible to the caller.
use ruvex_identity::Error;
use ruvex_sequence::{Contiguous, InlineVec, StdVec};

// ECMAScript WhiteSpace and LineTerminator include the byte order mark.
// Unicode's broader whitespace predicate would also consume U+0085.
pub(crate) fn whitespace(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000d
            | 0x0020
            | 0x00a0
            | 0x1680
            | 0x2000..=0x200a
            | 0x2028
            | 0x2029
            | 0x202f
            | 0x205f
            | 0x3000
            | 0xfeff
    )
}

/// Retain the first 53 significant bits, the guard bit and a sticky flag.
/// Leading zeroes consume the input budget without changing the exponent.
struct Integer {
    digit_bits: u32,
    has_digits: bool,
    width: u32,
    prefix: u64,
    sticky: bool,
}

impl Integer {
    fn after_zero(letter: u8) -> Option<Self> {
        let digit_bits = match letter {
            b'b' | b'B' => 1,
            b'o' | b'O' => 3,
            b'x' | b'X' => 4,
            _ => return None,
        };
        Some(Self {
            digit_bits,
            has_digits: false,
            width: 0,
            prefix: 0,
            sticky: false,
        })
    }

    fn push(&mut self, byte: u8) -> bool {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return false,
        };
        if digit >= 1 << self.digit_bits {
            return false;
        }
        self.has_digits = true;
        // Append one radix digit, splitting only the digit crossing the guard bit.
        let width = if self.width == 0 {
            u8::BITS - digit.leading_zeros()
        } else {
            self.digit_bits
        };
        let keep = width.min(54u32.saturating_sub(self.width));
        let lost = width - keep;
        self.prefix = (self.prefix << keep) | u64::from(digit >> lost);
        self.sticky |= digit & ((1 << lost) - 1) != 0;
        self.width = (self.width + width).min(1025);
        true
    }

    fn finish(self) -> f64 {
        if !self.has_digits {
            return f64::NAN;
        }
        if self.width <= 53 {
            return self.prefix as f64;
        }
        if self.width > 1024 {
            return f64::INFINITY;
        }
        let significand = self.prefix >> 1;
        let up = self.prefix & 1 != 0 && (self.sticky || significand & 1 != 0);
        // Include the implicit high bit in the sum so a rounding carry
        // advances the exponent, including the boundary at infinity.
        let exponent = self.width - 1 + 1023;
        f64::from_bits((u64::from(exponent - 1) << 52) + significand + u64::from(up))
    }
}

fn unsigned(bytes: &[u8]) -> &[u8] {
    match bytes {
        [b'+' | b'-', rest @ ..] => rest,
        _ => bytes,
    }
}

fn decimal(bytes: &[u8]) -> f64 {
    let mut rest = unsigned(bytes);
    if rest == b"Infinity" {
        return if bytes[0] == b'-' {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let integer = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    rest = &rest[integer..];
    let mut fraction = 0;
    if let Some(after_point) = rest.strip_prefix(b".") {
        fraction = after_point
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        rest = &after_point[fraction..];
    }
    if integer == 0 && fraction == 0 {
        return f64::NAN;
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        let digits = unsigned(exponent);
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return f64::NAN;
        }
    } else if !rest.is_empty() {
        return f64::NAN;
    }
    // The grammar above excludes host-specific spellings such as "inf".
    // Core's decimal conversion handles rounding, underflow and signed zero.
    core::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

/// Parse a contiguous view. Latin-1 already has the byte representation
/// needed by the decimal parser. Only the two ends may contain whitespace.
pub fn number_view(view: ruvex_text::View<'_>, max_units: usize) -> Result<f64, Error> {
    if view.len() > max_units {
        return Err(Error::Limit);
    }
    let ruvex_text::View::Latin1(mut bytes) = view else {
        return number(view.units(), max_units);
    };
    while let [first, rest @ ..] = bytes {
        if !whitespace(u16::from(*first)) {
            break;
        }
        bytes = rest;
    }
    while let [rest @ .., last] = bytes {
        if !whitespace(u16::from(*last)) {
            break;
        }
        bytes = rest;
    }
    if let [b'0', prefix, digits @ ..] = bytes
        && let Some(mut integer) = Integer::after_zero(*prefix)
    {
        return Ok(if digits.iter().all(|&byte| integer.push(byte)) {
            integer.finish()
        } else {
            f64::NAN
        });
    }
    Ok(if bytes.is_empty() {
        0.0
    } else {
        decimal(bytes)
    })
}

/// Parse the entire input. The bound includes whitespace and any invalid
/// suffix. Read the iterator once, even if a clone shares the same cursor.
/// Decimal scratch is bounded by the input limit. Radix integers need only
/// the initial zero in scratch and a fixed-size accumulator.
pub fn number(units: impl Iterator<Item = u16> + Clone, max_units: usize) -> Result<f64, Error> {
    // Keep short inputs local. An inaccurate hint cannot change the budget.
    const LOCAL: usize = 32;
    if units.size_hint().0 > LOCAL {
        // The input counter admits at most one output byte per unit.
        // Keep that budget in the parser, even for an inaccurate size hint.
        return number_with(units, max_units, &mut StdVec::new());
    }
    number_with(
        units,
        max_units,
        &mut InlineVec::<u8, LOCAL>::new(max_units),
    )
}

/// Parse with caller-supplied contiguous scratch. Previous contents are
/// cleared on entry. Use ReusableVec::with_scratch for bounded idle storage.
/// The input budget still counts every code unit, including invalid suffixes.
pub fn number_with(
    units: impl Iterator<Item = u16>,
    max_units: usize,
    bytes: &mut (impl Contiguous<u8> + ruvex_sequence::Reservable<u8>),
) -> Result<f64, Error> {
    bytes.clear();
    // Cap speculative growth even if an iterator overstates its lower bound.
    let hint = units
        .size_hint()
        .0
        .min(max_units)
        .min(bytes.limit())
        .min(4096);
    let mut integer: Option<Integer> = None;
    let mut trailing = false;
    let mut invalid = false;
    let mut remaining = max_units;
    for unit in units {
        remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
        if invalid {
            continue;
        }
        if whitespace(unit) {
            trailing = !bytes.is_empty();
            continue;
        }
        if trailing || unit > 0x7f {
            invalid = true;
            continue;
        }
        let byte = unit as u8;
        if let Some(acc) = &mut integer {
            invalid = !acc.push(byte);
            continue;
        }
        if let [first] = bytes.as_slice() {
            if *first == b'0'
                && let Some(acc) = Integer::after_zero(byte)
            {
                integer = Some(acc);
                continue;
            }
            // Wait until a radix prefix has been ruled out.
            if hint > bytes.capacity() {
                ruvex_sequence::Reservable::try_reserve(bytes, hint - 1)?;
            }
        }
        bytes.try_push(byte)?;
    }
    Ok(if invalid {
        f64::NAN
    } else if let Some(acc) = integer {
        acc.finish()
    } else if bytes.is_empty() {
        0.0
    } else {
        decimal(bytes.as_slice())
    })
}
