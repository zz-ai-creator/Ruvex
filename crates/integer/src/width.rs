//! Exact integral conversion and finite-width views of unbounded integers.
use super::{Budget, Error, Integer, Ref, divide::div_small};
use alloc::vec::Vec;

impl Integer {
    /// None is a non-integral or non-finite input. Decode the binary64
    /// significand directly so values above u64::MAX are never saturated.
    pub fn from_number(n: f64, budget: &mut Budget<'_>) -> Result<Option<Self>, Error> {
        if n == 0.0 {
            return Ok(Some(Self::normalized(false, Vec::new())));
        }
        let bits = n.abs().to_bits();
        let exponent = (bits >> 52) as usize;
        if !(1023..2047).contains(&exponent) {
            return Ok(None);
        }
        let top = exponent - 1023;
        let fractional = 52usize.saturating_sub(top);
        if bits & ((1u64 << fractional) - 1) != 0 {
            return Ok(None);
        }
        let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
        let count = top / 32 + 1;
        budget.spend(count)?;
        if count == 1 {
            let mut words = budget.reserve(1)?;
            words.push((mantissa >> fractional) as u32);
            return Ok(Some(Self {
                negative: n.is_sign_negative(),
                words,
            }));
        }
        let mut words = budget.zeros(count)?;
        let offset = top.saturating_sub(52);
        let aligned = u128::from(mantissa >> fractional) << (offset % 32);
        for (i, limb) in words[offset / 32..].iter_mut().enumerate() {
            *limb = (aligned >> (32 * i)) as u32;
        }
        Ok(Some(Self::normalized(n.is_sign_negative(), words)))
    }
}

fn negate(words: &mut [u32]) {
    let mut carry = true;
    for word in words {
        (*word, carry) = (!*word).overflowing_add(u32::from(carry));
    }
}

impl Ref<'_> {
    /// None reuses the source payload. A huge declared width must not
    /// allocate padding unless the requested result actually needs it.
    pub fn narrow(
        self,
        bits: u64,
        signed: bool,
        budget: &mut Budget<'_>,
    ) -> Result<Option<Integer>, Error> {
        let Some(&top) = self.words.last() else {
            return Ok(None);
        };
        if bits == 0 {
            return Ok(Some(Integer::normalized(false, Vec::new())));
        }
        let significant = self.words.len() as u64 * 32 - u64::from(top.leading_zeros());
        if (signed && bits > significant) || (!signed && !self.negative && bits >= significant) {
            return Ok(None);
        }
        let len = usize::try_from(bits.div_ceil(32)).map_err(|_| Error::Limit)?;
        if len > budget.bytes / size_of::<u32>() {
            return Err(Error::Limit);
        }
        budget.spend(len)?;
        let mut out = budget.zeros(len)?;
        let n = len.min(self.words.len());
        out[..n].copy_from_slice(&self.words[..n]);
        if self.negative {
            negate(&mut out);
        }
        let high = ((bits - 1) & 31) as u32;
        let negative = signed && out[len - 1] & (1 << high) != 0;
        if negative {
            negate(&mut out);
        }
        out[len - 1] &= u32::MAX >> (31 - high);
        Ok(Some(Integer::normalized(negative, out)))
    }

    /// Format into UTF-16 directly. Power-of-two bases need no scratch
    /// copy. Other bases divide once per maximal single-limb digit group.
    pub fn radix_units(self, base: u32, budget: &mut Budget<'_>) -> Result<Vec<u16>, Error> {
        const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if !(2..=36).contains(&base) {
            return Err(Error::Syntax);
        }
        let bits = self.words.len().checked_mul(32).ok_or(Error::Limit)?
            - self.words.last().map_or(0, |x| x.leading_zeros() as usize);
        let shift = base.ilog2() as usize;
        let count = bits.div_ceil(shift).max(1);
        budget.spend(count)?;
        let mut result = budget.reserve(count + usize::from(self.negative))?;
        if self.negative {
            result.push(u16::from(b'-'));
        }
        if bits == 0 {
            result.push(u16::from(b'0'));
        } else if base.is_power_of_two() {
            for i in (0..count).rev() {
                let pos = i * shift;
                let index = pos / 32;
                let pair = u64::from(self.words[index])
                    | (u64::from(self.words.get(index + 1).copied().unwrap_or(0)) << 32);
                let digit = (pair >> (pos % 32)) as u32 & (base - 1);
                result.push(u16::from(DIGITS[digit as usize]));
            }
        } else {
            let mut block = base;
            let mut width = 1;
            while let Some(product) = block.checked_mul(base) {
                block = product;
                width += 1;
            }
            let mut words = budget.reserve(self.words.len())?;
            words.extend_from_slice(self.words);
            let start = result.len();
            while !words.is_empty() {
                budget.spend(words.len())?;
                let mut value = div_small(&mut words, block);
                for _ in 0..width {
                    result.push(u16::from(DIGITS[(value % base) as usize]));
                    value /= base;
                    if value == 0 && words.is_empty() {
                        break;
                    }
                }
            }
            result[start..].reverse();
        }
        Ok(result)
    }
}
