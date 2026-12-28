use super::{Budget, Error, Integer, Ref, magnitude, trim};
use alloc::vec::Vec;

pub(super) fn div_small(words: &mut Vec<u32>, d: u32) -> u32 {
    let mut rem = 0u64;
    for v in words.iter_mut().rev() {
        rem = (rem << 32) | u64::from(*v);
        *v = (rem / u64::from(d)) as u32;
        rem %= u64::from(d);
    }
    trim(words);
    rem as u32
}
impl Ref<'_> {
    /// Magnitude division. The quotient truncates toward zero, and the
    /// remainder has the dividend's sign. Never expose negative zero.
    pub fn div_rem(self, rhs: Self, budget: &mut Budget<'_>) -> Result<(Integer, Integer), Error> {
        self.divide::<true, true>(rhs, budget)
    }

    /// Truncate toward zero without retaining an unused remainder.
    pub fn quotient(self, rhs: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        self.divide::<true, false>(rhs, budget).map(|pair| pair.0)
    }

    /// Return the signed remainder without allocating a quotient buffer.
    pub fn remainder(self, rhs: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        self.divide::<false, true>(rhs, budget).map(|pair| pair.1)
    }

    fn divide<const QUOTIENT: bool, const REMAINDER: bool>(
        self,
        rhs: Self,
        budget: &mut Budget<'_>,
    ) -> Result<(Integer, Integer), Error> {
        let (a, b) = (self.words, rhs.words);
        if b.is_empty() {
            return Err(Error::DivisionByZero);
        }
        let sign = self.negative != rhs.negative;
        budget.spend(a.len())?;
        if magnitude(a, b).is_lt() {
            let mut remainder = Vec::new();
            if REMAINDER {
                remainder = budget.reserve(a.len())?;
                remainder.extend_from_slice(a);
            }
            return Ok((
                Integer::normalized(false, Vec::new()),
                Integer::normalized(self.negative, remainder),
            ));
        }
        if b.len() == 1 {
            let divisor = b[0];
            let mut q = Vec::new();
            let rem = if QUOTIENT {
                q = budget.reserve(a.len())?;
                q.extend_from_slice(a);
                div_small(&mut q, divisor)
            } else if divisor.is_power_of_two() {
                a[0] & (divisor - 1)
            } else if a.len() == 1 {
                a[0] % divisor
            } else {
                a.iter().rev().fold(0u64, |r, &v| {
                    ((r << 32) | u64::from(v)) % u64::from(divisor)
                }) as u32
            };
            let mut r = Vec::new();
            if REMAINDER && rem != 0 {
                r = budget.reserve(1)?;
                r.push(rem);
            }
            return Ok((
                Integer::normalized(sign, q),
                Integer::normalized(self.negative, r),
            ));
        }
        // Seed the high b.len()-1 limbs. Every subsequent bit yields
        // one quotient bit. Remainder before each shift is less than b.
        let n = a.len() - b.len() + 1;
        let bits = n.checked_mul(32).ok_or(Error::Work)?;
        budget.spend(bits.checked_mul(b.len() + 1).ok_or(Error::Work)?)?;
        let mut q = if QUOTIENT {
            budget.zeros(n)?
        } else {
            Vec::new()
        };
        let mut r = budget.reserve(b.len() + 1)?;
        r.extend_from_slice(&a[n..]);
        for bit in (0..bits).rev() {
            let mut carry = (a[bit / 32] >> (bit % 32)) & 1;
            for v in &mut r {
                let next = *v >> 31;
                *v = (*v << 1) | carry;
                carry = next;
            }
            if carry != 0 {
                r.push(carry);
            }
            if !magnitude(&r, b).is_lt() {
                let mut borrow = 0i64;
                for (i, v) in r.iter_mut().enumerate() {
                    let d =
                        i64::from(*v) - i64::from(b.get(i).copied().unwrap_or_default()) + borrow;
                    *v = d as u32;
                    borrow = d >> 32;
                }
                debug_assert_eq!(borrow, 0);
                trim(&mut r);
                if QUOTIENT {
                    q[bit / 32] |= 1 << (bit % 32);
                }
            }
        }
        Ok((
            Integer::normalized(sign, q),
            Integer::normalized(self.negative, r),
        ))
    }
}
