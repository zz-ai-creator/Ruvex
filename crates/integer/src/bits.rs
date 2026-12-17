//! Infinite sign extension for bitwise operators. Shifts use signed counts.
use super::{Budget, Error, Integer, Ref};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug)]
pub enum BitOp {
    And,
    Or,
    Xor,
}

fn complement(v: u32, carry: &mut bool) -> u32 {
    let (word, next) = (!v).overflowing_add(u32::from(*carry));
    *carry = next;
    word
}

impl Ref<'_> {
    pub fn bitwise(self, rhs: Self, op: BitOp, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        let n = self.words.len().max(rhs.words.len()) + 1;
        budget.spend(n)?;
        let mut words = budget.reserve(n)?;
        let (mut a, mut b, mut invert) = (true, true, true);
        let negative = match op {
            BitOp::And => self.negative && rhs.negative,
            BitOp::Or => self.negative || rhs.negative,
            BitOp::Xor => self.negative != rhs.negative,
        };
        for i in 0..n {
            let mut x = self.words.get(i).copied().unwrap_or(0);
            let mut y = rhs.words.get(i).copied().unwrap_or(0);
            if self.negative {
                x = complement(x, &mut a);
            }
            if rhs.negative {
                y = complement(y, &mut b);
            }
            let z = match op {
                BitOp::And => x & y,
                BitOp::Or => x | y,
                BitOp::Xor => x ^ y,
            };
            words.push(if negative {
                complement(z, &mut invert)
            } else {
                z
            });
        }
        Ok(Integer::normalized(negative, words))
    }

    pub fn shift(self, count: Self, left: bool, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        if self.words.is_empty() {
            return Ok(Integer::normalized(false, Vec::new()));
        }
        let left = left != count.negative;
        let shift = match count.words {
            [] => 0,
            [v] => *v as usize,
            _ if left => return Err(Error::Limit),
            _ => usize::MAX,
        };
        let skip = shift / 32;
        let bits = shift % 32;
        if left {
            let n = skip
                .checked_add(self.words.len() + usize::from(bits > 0))
                .ok_or(Error::Limit)?;
            budget.spend(n)?;
            let mut words = budget.zeros(n)?;
            let mut carry = 0u64;
            for (i, &x) in self.words.iter().enumerate() {
                let v = (u64::from(x) << bits) | carry;
                words[i + skip] = v as u32;
                carry = v >> 32;
            }
            if bits > 0 {
                words[n - 1] = carry as u32;
            }
            return Ok(Integer::normalized(self.negative, words));
        }
        if skip >= self.words.len() {
            let mut words = budget.reserve(usize::from(self.negative))?;
            if self.negative {
                words.push(1);
            }
            return Ok(Integer::normalized(self.negative, words));
        }
        budget.spend(self.words.len())?;
        // Right shifting a negative value rounds toward minus infinity.
        let mut carry = self.negative
            && (self.words[..skip].iter().any(|&v| v != 0)
                || self.words[skip] & ((1u32 << bits) - 1) != 0);
        let mut words = budget.reserve(self.words.len() - skip + 1)?;
        for i in skip..self.words.len() {
            let v = u64::from(self.words[i])
                | (u64::from(self.words.get(i + 1).copied().unwrap_or(0)) << 32);
            let (d, c) = ((v >> bits) as u32).overflowing_add(u32::from(carry));
            words.push(d);
            carry = c;
        }
        if carry {
            words.push(1);
        }
        Ok(Integer::normalized(self.negative, words))
    }
}
