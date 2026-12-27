//! Exact mixed comparisons, always ordered with the BigInt on the left.
//! An unordered result is distinct from running out of storage or work.
use crate::parse::whitespace;
use alloc::vec::Vec;
use core::cmp::Ordering;
use ruvex_kernel::{
    bigint::{BigInt, Limits},
    identity::Error,
};

// The right magnitude is the integer part plus a remainder in [0, 1).
// A nonzero remainder affects the comparison only at an integer tie.
fn parts(integer: &BigInt, negative: bool, whole: &[u32], remainder: bool) -> Ordering {
    if integer.is_negative() != negative {
        return if negative {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    let words = integer.words();
    let order = words
        .len()
        .cmp(&whole.len())
        .then_with(|| words.iter().rev().cmp(whole.iter().rev()))
        .then_with(|| false.cmp(&remainder));
    if negative { order.reverse() } else { order }
}

/// Compare with a binary64 value, including the exact 0 or 1 obtained from
/// a Boolean. NaN is unordered. No BigInt is rounded to a Number.
pub fn number(integer: &BigInt, x: f64) -> Option<Ordering> {
    if x.is_nan() {
        return None;
    }
    let negative = x < 0.0;
    if x.is_infinite() {
        return Some(if negative {
            Ordering::Greater
        } else {
            Ordering::Less
        });
    }
    let bits = x.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as usize;
    if biased < 1023 {
        // Includes signed zero, subnormal values and magnitudes below one.
        return Some(parts(integer, negative, &[], x != 0.0));
    }
    let exponent = biased - 1023;
    let significand = (1u64 << 52) | (bits & ((1u64 << 52) - 1));
    let drop = 52usize.saturating_sub(exponent);
    let remainder = significand & ((1u64 << drop) - 1) != 0;
    let shift = exponent.saturating_sub(52);
    // Binary64 has at most 1024 integer bits. After aligning to a 32-bit
    // word boundary, the 53-bit significand occupies at most three words.
    let mut whole = [0u32; 32];
    let len = exponent / 32 + 1;
    let mut aligned = u128::from(significand >> drop) << (shift % 32);
    for word in &mut whole[shift / 32..len] {
        *word = aligned as u32;
        aligned >>= 32;
    }
    Some(parts(integer, negative, &whole[..len], remainder))
}

struct Magnitude {
    words: Vec<u32>,
    limit: usize,
    remaining: u64,
}

impl Magnitude {
    fn new(integer: &BigInt, limits: Limits) -> Result<Self, Error> {
        let input = integer.words().len();
        if input > limits.words {
            return Err(Error::Limit);
        }
        let remaining = limits
            .work
            .checked_sub(input as u64 + 1)
            .ok_or(Error::Limit)?;
        Ok(Self {
            words: Vec::new(),
            limit: limits.words.min(isize::MAX as usize / size_of::<u32>()),
            remaining,
        })
    }

    fn append(&mut self, radix: u32, digit: u32) -> Result<(), Error> {
        self.remaining = self
            .remaining
            .checked_sub(self.words.len() as u64 + 1)
            .ok_or(Error::Limit)?;
        let mut carry = u64::from(digit);
        for word in &mut self.words {
            let value = u64::from(*word) * u64::from(radix) + carry;
            *word = value as u32;
            carry = value >> 32;
        }
        if carry != 0 {
            let n = self.words.len();
            if n >= self.limit {
                return Err(Error::Limit);
            }
            if n == self.words.capacity() {
                let target = n.saturating_mul(2).max(1).min(self.limit);
                self.words
                    .try_reserve_exact(target - n)
                    .map_err(|_| Error::Allocation)?;
                if self.words.capacity() > self.limit {
                    return Err(Error::Limit);
                }
            }
            self.words.push(carry as u32);
        }
        Ok(())
    }
}

/// Compare with StringToBigInt. Empty or whitespace-only input denotes zero.
/// Decimal accepts either sign. Binary, octal and hexadecimal require an
/// unsigned prefix. Invalid syntax yields `Ok(None)`.
///
/// The input bound includes whitespace and invalid suffixes. Work charges
/// one plus the left word count, then one plus the current right word count
/// per digit. Both magnitudes must fit the supplied word limit.
pub fn text(
    integer: &BigInt,
    units: impl Iterator<Item = u16> + Clone,
    limits: Limits,
    max_units: usize,
) -> Result<Option<Ordering>, Error> {
    let mut magnitude = Magnitude::new(integer, limits)?;
    let mut remaining = max_units;
    let mut negative = false;
    let mut started = false;
    let mut trailing = false;
    let mut prefix_allowed = false;
    let mut digits = false;
    let mut invalid = false;
    let mut radix = 10;
    for unit in units {
        remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
        if invalid {
            continue;
        }
        if whitespace(unit) {
            trailing = started;
            continue;
        }
        if trailing || unit > 0x7f {
            invalid = true;
            continue;
        }
        let byte = unit as u8;
        if !started {
            started = true;
            if matches!(byte, b'+' | b'-') {
                negative = byte == b'-';
                continue;
            }
            prefix_allowed = byte == b'0';
        } else if prefix_allowed {
            prefix_allowed = false;
            radix = match byte {
                b'x' | b'X' => 16,
                b'b' | b'B' => 2,
                b'o' | b'O' => 8,
                _ => 10,
            };
            if radix != 10 {
                digits = false;
                continue;
            }
        }
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'A'..=b'F' => byte - b'A' + 10,
            b'a'..=b'f' => byte - b'a' + 10,
            _ => {
                invalid = true;
                continue;
            }
        };
        if u32::from(digit) >= radix {
            invalid = true;
            continue;
        }
        magnitude.append(radix, u32::from(digit))?;
        digits = true;
    }
    if invalid || started && !digits {
        return Ok(None);
    }
    let sign = negative && !magnitude.words.is_empty();
    Ok(Some(parts(integer, sign, &magnitude.words, false)))
}
