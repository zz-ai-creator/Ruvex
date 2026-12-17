use super::{Budget, Error, Integer, Ref, divide::div_small};
use alloc::{string::String, vec::Vec};
use core::fmt::Write;

fn digit(b: u8, radix: u32) -> Result<u32, Error> {
    char::from(b).to_digit(radix).ok_or(Error::Syntax)
}
impl Integer {
    /// The scanner has already checked the literal grammar. Check digits
    /// independently so this API can also parse runtime integer strings.
    pub fn parse(
        digits: &[u8],
        radix: u32,
        negative: bool,
        budget: &mut Budget<'_>,
    ) -> Result<Self, Error> {
        let (chunk, width) = match radix {
            2 => (31, 1),
            8 => (10, 3),
            10 => (9, 4),
            16 => (7, 4),
            _ => return Err(Error::Syntax),
        };
        if digits.is_empty() {
            return Err(Error::Syntax);
        }
        budget.spend(digits.len())?;
        let limit = digits
            .len()
            .checked_mul(width)
            .ok_or(Error::Limit)?
            .div_ceil(32);
        let mut words: Vec<u32> = budget.reserve(limit)?;
        for block in digits.chunks(chunk) {
            let mut product = 1u32;
            let mut value = 0u32;
            for &d in block {
                value = value * radix + digit(d, radix)?;
                product *= radix;
            }
            budget.spend(words.len())?;
            let mut carry = u64::from(value);
            for word in &mut words {
                carry += u64::from(*word) * u64::from(product);
                *word = carry as u32;
                carry >>= 32;
            }
            if carry != 0 {
                words.push(carry as u32);
            }
        }
        Ok(Self::normalized(negative, words))
    }
    pub fn from_text(mut units: &[u16], budget: &mut Budget<'_>) -> Result<Self, Error> {
        let space = |v: &u16| matches!(v,0x9..=0xd|0x20|0xa0|0x1680|0x2000..=0x200a|0x2028|0x2029|0x202f|0x205f|0x3000|0xfeff);
        budget.spend(units.len())?;
        while units.first().is_some_and(space) {
            units = &units[1..];
        }
        while units.last().is_some_and(space) {
            units = &units[..units.len() - 1];
        }
        if units.is_empty() {
            return Ok(Self::normalized(false, Vec::new()));
        }
        let (negative, start, radix) = match units {
            [45, ..] => (true, 1, 10),
            [43, ..] => (false, 1, 10),
            [48, 120 | 88, ..] => (false, 2, 16),
            [48, 98 | 66, ..] => (false, 2, 2),
            [48, 111 | 79, ..] => (false, 2, 8),
            _ => (false, 0, 10),
        };
        let mut digits = budget.reserve(units.len() - start)?;
        for &u in &units[start..] {
            digits.push(u8::try_from(u).map_err(|_| Error::Syntax)?);
        }
        Self::parse(&digits, radix, negative, budget)
    }
}

impl Ref<'_> {
    pub fn decimal(self, budget: &mut Budget<'_>) -> Result<String, Error> {
        let mut copy = budget.reserve(self.words.len())?;
        copy.extend_from_slice(self.words);
        let digits = self.words.len().checked_mul(10).ok_or(Error::Limit)?;
        let mut blocks = budget.reserve(digits.div_ceil(9))?;
        while !copy.is_empty() {
            budget.spend(copy.len())?;
            blocks.push(div_small(&mut copy, 1_000_000_000));
        }
        let mut out = String::from_utf8(budget.reserve(digits + 1)?).expect("empty ASCII buffer");
        if self.negative {
            out.push('-');
        }
        write!(out, "{}", blocks.pop().unwrap_or(0)).expect("preallocated decimal");
        for chunk in blocks.iter().rev() {
            write!(out, "{chunk:09}").expect("preallocated decimal");
        }
        Ok(out)
    }
}

impl Ref<'_> {
    /// Rounded once at the binary64 precision boundary. Source integer
    /// literals of other radices have Number semantics without an n suffix.
    pub fn as_number(self) -> f64 {
        let Some(&high) = self.words.last() else {
            return 0.0;
        };
        if self.words.len() > 32 {
            return if self.negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        let bits = 32 * self.words.len() - high.leading_zeros() as usize;
        let mut head = 0u64;
        let bit = |i: usize| (self.words[i / 32] >> (i % 32)) & 1;
        let shift = bits.saturating_sub(53);
        for i in (shift..bits).rev() {
            head = (head << 1) | u64::from(bit(i));
        }
        if shift > 0
            && bit(shift - 1) != 0
            && (head & 1 != 0 || (0..shift - 1).any(|i| bit(i) != 0))
        {
            head += 1;
        }
        let n = head as f64 * f64::from_bits(((shift as u64) + 1023) << 52);
        if self.negative { -n } else { n }
    }
}
