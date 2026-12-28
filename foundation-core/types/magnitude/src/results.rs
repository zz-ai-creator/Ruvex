//! Reusable owned destination for chains of independent integer operations.
use super::{Arithmetic, BigInt, Buffers, Error, Limits, Logic};
use crate::primitive::{Binary, Unary};

/// The returned borrow prevents reuse until the caller has consumed the value.
/// Use independent slots for overlapping lifetimes.
pub struct Destination<const N: usize> {
    value: BigInt,
    spare: Buffers<N>,
}
impl<const N: usize> Destination<N> {
    /// The word budget caps idle buffers only, excluding the active value.
    pub fn new(words: usize) -> Self {
        Self {
            value: BigInt::from_i64(0),
            spare: Buffers::new(words),
        }
    }
    /// Heap capacity of the current value and all idle buffers.
    pub fn retained_bytes(&self) -> usize {
        self.value.retained_bytes() + self.spare.retained_words() * size_of::<u32>()
    }
    /// Release both the active and idle allocations.
    pub fn clear(&mut self) {
        self.spare.clear();
        self.value = BigInt::from_i64(0);
    }
    /// Borrow the last result, initially zero.
    pub fn current(&self) -> &BigInt {
        &self.value
    }
    /// Detach the current value without copying.
    pub fn take(&mut self) -> BigInt {
        core::mem::replace(&mut self.value, BigInt::from_i64(0))
    }
    #[inline]
    pub fn unary(&mut self, op: Unary, x: &BigInt, limits: Limits) -> Result<&BigInt, Error> {
        if op == Unary::BitNot {
            x.complement_into(&mut self.value, limits)?;
        } else {
            let next = x.unary_in(op, limits, &mut self.spare)?;
            self.spare
                .recycle(core::mem::replace(&mut self.value, next));
        }
        Ok(&self.value)
    }
    #[inline(always)]
    pub fn binary(
        &mut self,
        op: Binary,
        x: &BigInt,
        y: &BigInt,
        limits: Limits,
    ) -> Result<&BigInt, Error> {
        use Binary::*;
        match op {
            And | Or | Xor => x.logic_into(
                match op {
                    And => Logic::And,
                    Or => Logic::Or,
                    _ => Logic::Xor,
                },
                y,
                &mut self.value,
                &mut self.spare,
                limits,
            )?,
            Left | Right => x.shift_into(y, op == Left, &mut self.value, limits)?,
            Pow => x.power_into(y, limits, &mut self.value, &mut self.spare)?,
            Add | Subtract | Multiply => x.arithmetic_into(
                match op {
                    Add => Arithmetic::Add,
                    Subtract => Arithmetic::Subtract,
                    _ => Arithmetic::Multiply,
                },
                y,
                &mut self.value,
                &mut self.spare,
                limits,
            )?,
            LogicalRight | Divide | Remainder => return self.other_binary(op, x, y, limits),
        }
        Ok(&self.value)
    }
    #[inline(never)]
    fn other_binary(
        &mut self,
        op: Binary,
        x: &BigInt,
        y: &BigInt,
        limits: Limits,
    ) -> Result<&BigInt, Error> {
        // Match binary_in error precedence even for unsupported or zero divisors.
        if op == Binary::LogicalRight || y.is_zero() {
            limits.check(x.words().len(), y.words().len(), 0)?;
        }
        if op == Binary::LogicalRight {
            return Err(Error::UnsignedRightShift);
        }
        if op == Binary::Remainder {
            x.divide_into::<false>(y, &mut BigInt::from_i64(0), &mut self.value, limits)?;
        } else {
            let mut scratch = BigInt::from_i64(0);
            if self.spare.retained_words() != 0 && x.words().len().min(y.words().len()) > 2 {
                let mut words = self.spare.0.take();
                // Keep the temporary normalized even if validation fails.
                if words.capacity() >= 3 {
                    words.extend_from_slice(&[0, 0, 1]);
                    scratch.digits = super::Digits::Large(words);
                }
            }
            let result = x.div_rem_into(y, &mut self.value, &mut scratch, limits);
            self.spare.recycle(scratch);
            result?;
        }
        Ok(&self.value)
    }
}
