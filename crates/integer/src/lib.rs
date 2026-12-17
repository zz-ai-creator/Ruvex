//! Signed integer arithmetic on little-endian base-2^32 magnitudes.
//! An empty slice represents zero. All operations are fallible and bounded.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use core::cmp::Ordering;
mod bits;
pub use bits::BitOp;
mod convert;
mod divide;
#[cfg(test)]
mod tests;
mod width;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Allocation,
    Limit,
    Work,
    DivisionByZero,
    NegativeExponent,
    Syntax,
}

pub const DEFAULT_WORK: u64 = 64_000_000;

/// The task supplies a shared work counter. Bytes cover all temporary
/// allocations and output buffers reserved during a single operation.
pub struct Budget<'a> {
    work: &'a mut u64,
    bytes: usize,
}
impl<'a> Budget<'a> {
    pub fn new(work: &'a mut u64, bytes: usize) -> Self {
        Self { work, bytes }
    }
    fn spend(&mut self, amount: usize) -> Result<(), Error> {
        *self.work = self.work.checked_sub(amount as u64).ok_or(Error::Work)?;
        Ok(())
    }
    fn reserve<T>(&mut self, count: usize) -> Result<Vec<T>, Error> {
        let size = count.checked_mul(size_of::<T>()).ok_or(Error::Limit)?;
        self.bytes = self.bytes.checked_sub(size).ok_or(Error::Limit)?;
        let mut v = Vec::new();
        v.try_reserve_exact(count).map_err(|_| Error::Allocation)?;
        Ok(v)
    }
    fn zeros(&mut self, n: usize) -> Result<Vec<u32>, Error> {
        let mut out = self.reserve(n)?;
        out.resize(n, 0);
        Ok(out)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Integer {
    pub negative: bool,
    pub words: Vec<u32>,
}
impl Integer {
    fn normalized(negative: bool, mut words: Vec<u32>) -> Self {
        trim(&mut words);
        Self {
            negative: negative && !words.is_empty(),
            words,
        }
    }
    pub fn borrow(&self) -> Ref<'_> {
        Ref::new(self.negative, &self.words)
    }
}
fn trim(words: &mut Vec<u32>) {
    while words.last() == Some(&0) {
        words.pop();
    }
}
fn magnitude(a: &[u32], b: &[u32]) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

#[derive(Debug, Clone, Copy)]
pub struct Ref<'a> {
    negative: bool,
    words: &'a [u32],
}

impl<'a> Ref<'a> {
    pub fn new(negative: bool, mut words: &'a [u32]) -> Self {
        while words.last() == Some(&0) {
            words = &words[..words.len() - 1]
        }
        Self {
            negative: negative && !words.is_empty(),
            words,
        }
    }
    pub fn compare(self, rhs: Self) -> Ordering {
        rhs.negative.cmp(&self.negative).then_with(|| {
            let c = magnitude(self.words, rhs.words);
            if self.negative { c.reverse() } else { c }
        })
    }
    pub fn add(self, rhs: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        let (a, b) = if magnitude(self.words, rhs.words).is_lt() {
            (rhs, self)
        } else {
            (self, rhs)
        };
        budget.spend(a.words.len())?;
        let plus = a.negative == b.negative;
        let mut words = budget.reserve::<u32>(a.words.len() + usize::from(plus))?;
        let mut carry = 0i64;
        for (i, &word) in a.words.iter().enumerate() {
            let v = i64::from(b.words.get(i).copied().unwrap_or_default());
            carry += i64::from(word) + if plus { v } else { -v };
            words.push(carry as u32);
            carry >>= 32;
        }
        if carry != 0 {
            debug_assert_eq!(carry, 1);
            words.push(1);
        }
        Ok(Integer::normalized(a.negative, words))
    }
    pub fn subtract(self, rhs: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        self.add(Self::new(!rhs.negative, rhs.words), budget)
    }
    /// Left-to-right binary powering, charging each intermediate product.
    pub fn power(self, exponent: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        if exponent.negative {
            return Err(Error::NegativeExponent);
        }
        if exponent.words.is_empty() || self.words == [1] {
            let negative = self.negative && exponent.words.first().is_some_and(|w| w & 1 != 0);
            let mut one = budget.zeros(1)?;
            one[0] = 1;
            return Ok(Integer::normalized(negative, one));
        }
        if self.words.is_empty() {
            return Ok(Integer::normalized(false, Vec::new()));
        }
        // For |base| >= 2 the result needs at least exponent + 1 bits.
        let &[e] = exponent.words else {
            return Err(Error::Limit);
        };
        if (e as usize) / 32 >= budget.bytes / 4 {
            return Err(Error::Limit);
        }
        budget.spend(self.words.len())?;
        let mut words = budget.reserve(self.words.len())?;
        words.extend_from_slice(self.words);
        let mut acc = Integer::normalized(self.negative, words);
        for bit in (0..e.ilog2()).rev() {
            acc = acc.borrow().multiply(acc.borrow(), budget)?;
            if e & (1 << bit) != 0 {
                acc = acc.borrow().multiply(self, budget)?;
            }
        }
        Ok(acc)
    }
    pub fn multiply(self, rhs: Self, budget: &mut Budget<'_>) -> Result<Integer, Error> {
        let (a, b) = (self.words, rhs.words);
        if a.is_empty() || b.is_empty() {
            return Ok(Integer::normalized(false, Vec::new()));
        }
        budget.spend(a.len().checked_mul(b.len()).ok_or(Error::Work)?)?;
        let mut words = budget.zeros(a.len() + b.len())?;
        for (i, &x) in a.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &y) in b.iter().enumerate() {
                let product = u64::from(x) * u64::from(y) + u64::from(words[i + j]) + carry;
                words[i + j] = product as u32;
                carry = product >> 32;
            }
            words[i + b.len()] = carry as u32;
        }
        Ok(Integer::normalized(self.negative != rhs.negative, words))
    }

    /// Compare exactly to a binary64 without rounding either side to the other.
    pub fn compare_float(self, number: f64) -> Option<Ordering> {
        if number.is_nan() {
            return None;
        }
        if number == 0.0 {
            return Some(self.compare(Self::new(false, &[])));
        }
        let neg = number.is_sign_negative();
        if self.negative != neg {
            return Some(neg.cmp(&self.negative));
        }
        let bits = number.to_bits();
        let exp = ((bits >> 52) & 2047) as i32 - 1023;
        let order = if !number.is_finite() {
            Ordering::Less
        } else if exp < 0 {
            if self.words.is_empty() {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        } else {
            let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
            let right = (52 - exp).max(0) as usize;
            let whole = mant >> right;
            let shift = (exp - 52).max(0) as usize;
            let base = shift / 32;
            let wide = u128::from(whole) << (shift % 32);
            let mut digits = [0u32; 32];
            let length = (exp as usize / 32) + 1;
            for (i, d) in digits[base..length].iter_mut().enumerate() {
                *d = (wide >> (i * 32)) as u32;
            }
            magnitude(self.words, &digits[..length]).then_with(|| {
                if mant == whole << right {
                    Ordering::Equal
                } else {
                    Ordering::Less
                }
            })
        };
        Some(if neg { order.reverse() } else { order })
    }
}
