//! Independent, bounded signed integer experiment. Every value is a minimal
//! little-endian two's complement sequence. Public limits and import/export
//! always count 32-bit magnitude words, independent of the native word size.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use ruvex_memory::Reserve;
use ruvex_memory::StdVec;

mod magnitude;
#[cfg(not(feature = "limb64"))]
use ruvex_memory::words32 as storage;
#[cfg(feature = "limb64")]
use ruvex_memory::words64 as storage;
impl From<ruvex_memory::Error> for Error {
    fn from(e: ruvex_memory::Error) -> Self {
        match e {
            ruvex_memory::Error::Allocation => Self::Allocation,
            _ => Self::Limit,
        }
    }
}
mod words;
#[cfg(feature = "adaptive-cache")]
pub type AdaptiveBlocks = ruvex_memory::AdaptivePool<Word>;
pub use storage::{Block, BlockCache, BlockStorage, Blocks, Window};
use storage::{Storage, Uncached, temporary};

#[cfg(not(feature = "limb64"))]
type Word = u32;
#[cfg(not(feature = "limb64"))]
type Double = u64;
#[cfg(feature = "limb64")]
type Word = u64;
#[cfg(feature = "limb64")]
type Double = u128;
const BITS: usize = Word::BITS as usize;
const UNITS: usize = BITS / 32;
const SIGN: Word = 1 << (BITS - 1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Limit,
    Allocation,
    DivisionByZero,
}
#[derive(Debug, Clone, Copy)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    And,
    Or,
    Xor,
    Left,
    Right,
}
#[derive(Debug, Clone, Copy)]
pub enum Unary {
    Negate,
    BitNot,
}
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub words: usize,
    pub work: u64,
}

impl Limits {
    #[inline]
    fn check(self, a: usize, b: usize, scale: u64) -> Result<(), Error> {
        if a.max(b) > self.words {
            return Err(Error::Limit);
        }
        let cost = scale
            .checked_mul(a as u64)
            .and_then(|v| v.checked_mul(b as u64))
            .and_then(|v| v.checked_add(a as u64))
            .and_then(|v| v.checked_add(b as u64));
        if cost.is_some_and(|v| v < self.work) {
            Ok(())
        } else {
            Err(Error::Limit)
        }
    }
}

pub struct BigInt {
    data: Storage,
    len: u32,
    width: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<BigInt>() == 32);

#[inline]
fn low32(word: Word) -> u32 {
    #[cfg(feature = "limb64")]
    {
        word as u32
    }
    #[cfg(not(feature = "limb64"))]
    {
        word
    }
}

#[inline]
fn negative(x: &[Word]) -> bool {
    x[x.len() - 1] >= SIGN
}

// Read the high word once. Only an all-sign word can be redundant.
// A negative input's complement is |x|-1. It needs one more 32-bit
// magnitude unit only when every less significant bit is zero.
#[inline]
fn dimensions(mut x: &[Word]) -> (usize, usize) {
    loop {
        let (&high, rest) = x.split_last().unwrap();
        let neg = high >= SIGN;
        let top = if neg { !high } else { high };
        let low = rest.len() * UNITS;
        if top == 0 {
            if rest.last().is_some_and(|&next| (next >= SIGN) == neg) {
                x = rest;
                continue;
            }
            return (
                x.len(),
                low + usize::from(neg && rest.iter().all(|&v| v == 0)),
            );
        }
        #[cfg(feature = "limb64")]
        if top <= u32::MAX as u64 {
            let carry = neg && top == u32::MAX as u64 && rest.iter().all(|&v| v == 0);
            return (x.len(), low + 1 + usize::from(carry));
        }
        return (x.len(), low + UNITS);
    }
}

impl BigInt {
    /// No caller can see unfilled capacity, even when recycling dirty blocks.
    #[inline]
    fn write<H: BlockStorage>(
        n: usize,
        limits: Limits,
        fill: impl FnOnce(&mut [Word]),
    ) -> Result<Self, Error> {
        if n > u32::MAX as usize || n > isize::MAX as usize / size_of::<Word>() {
            return Err(Error::Limit);
        }
        let mut data = Storage::acquire::<H>(n)?;
        let dst = data.write(n);
        fill(dst);
        let (len, width) = dimensions(dst);
        if width > limits.words || width > u32::MAX as usize {
            return Err(Error::Limit);
        }
        data.compact(n, len);
        Ok(Self {
            data,
            len: len as u32,
            width: width as u32,
        })
    }

    #[inline]
    fn signed(&self) -> &[Word] {
        &self.data.read()[..self.len as usize]
    }
    pub fn is_negative(&self) -> bool {
        negative(self.signed())
    }
    pub fn retained_bytes(&self) -> usize {
        self.data.retained_bytes()
    }

    pub fn from_words(neg: bool, mag: &[u32], limits: Limits) -> Result<Self, Error> {
        limits.check(mag.len(), 0, 0)?;
        let used = mag.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
        let mag = &mag[..used];
        // Only an occupied sign bit needs an extra zero before negation.
        // Count in input units so a partial native word absorbs the guard.
        let guard = usize::from(mag.last().is_some_and(|&hi| hi >> 31 != 0));
        let n = (used + guard).div_ceil(UNITS).max(1);
        Self::write::<Uncached>(n, limits, |out| {
            for (d, chunk) in out.iter_mut().zip(mag.chunks(UNITS)) {
                #[cfg(not(feature = "limb64"))]
                {
                    *d = chunk[0];
                }
                #[cfg(feature = "limb64")]
                {
                    *d = chunk[0] as u64 | (chunk.get(1).copied().unwrap_or(0) as u64) << 32;
                }
            }
            if let Some(extra) = out.get_mut(used.div_ceil(UNITS)) {
                *extra = 0;
            }
            if neg {
                words::negate_in_place(out);
            }
        })
    }

    #[inline]
    pub fn low_magnitude(&self) -> u32 {
        let x = self.signed();
        let low = low32(x[0]);
        if negative(x) { low.wrapping_neg() } else { low }
    }

    pub fn magnitude_words(&self) -> Result<StdVec<u32>, Error> {
        let mut result = StdVec::new();
        result.reserve_additional(self.width as usize)?;
        let neg = self.is_negative();
        let mut carry = neg;
        for &word in self.signed() {
            let v = if neg {
                let (v, overflow) = (!word).overflowing_add(Word::from(carry));
                carry = overflow;
                v
            } else {
                word
            };
            for i in 0..UNITS {
                if result.len() < self.width as usize {
                    result.push_reserved(low32(v >> (32 * i)));
                }
            }
        }
        Ok(result)
    }

    pub fn unary_with<H: BlockStorage>(&self, op: Unary, limits: Limits) -> Result<Self, Error> {
        limits.check(
            self.width as usize,
            usize::from(matches!(op, Unary::BitNot)),
            0,
        )?;
        let x = self.signed();
        match op {
            Unary::Negate => {
                let extend = x[x.len() - 1] == SIGN && x[..x.len() - 1].iter().all(|&v| v == 0);
                Self::write::<H>(x.len() + usize::from(extend), limits, |out| {
                    words::neg(x, out)
                })
            }
            Unary::BitNot => Self::write::<H>(x.len(), limits, |out| words::not(x, out)),
        }
    }

    pub fn binary_with<H: BlockStorage>(
        &self,
        op: Binary,
        rhs: &Self,
        limits: Limits,
    ) -> Result<Self, Error> {
        use Binary::*;
        let a = self.width as usize;
        let b = rhs.width as usize;
        let (x, y) = (self.signed(), rhs.signed());
        let n = x.len().max(y.len());
        match op {
            Left | Right => return self.shift::<H>(rhs, matches!(op, Left), limits),
            Divide | Remainder => {
                if b == 0 {
                    limits.check(a, b, 0)?;
                    return Err(Error::DivisionByZero);
                }
                limits.check(a, b, 96)?;
                return self.division::<H>(rhs, matches!(op, Remainder), limits);
            }
            Multiply => {
                limits.check(a, b, 1)?;
                if a == 0 || b == 0 {
                    return Self::write::<H>(1, limits, |o| o[0] = 0);
                }
                if a > limits.words - (b - 1) {
                    return Err(Error::Limit);
                }
                return Self::write::<H>(x.len() + y.len(), limits, |out| {
                    magnitude::signed_product(x, y, out)
                });
            }
            _ => limits.check(a, b, 0)?,
        }
        let len = match op {
            And | Or => {
                let short = if x.len() <= y.len() { x } else { y };
                if negative(short) == matches!(op, Or) {
                    short.len()
                } else {
                    n
                }
            }
            Xor => n,
            // Opposite signs cannot overflow a signed sum. For a
            // difference the same applies when the signs are equal.
            _ => n + usize::from((negative(x) == negative(y)) == matches!(op, Add)),
        };
        Self::write::<H>(len, limits, |out| match op {
            Add => words::add(x, y, out),
            Subtract => words::sub(x, y, out),
            And => words::and(x, y, out),
            Or => words::or(x, y, out),
            Xor => words::xor(x, y, out),
            _ => unreachable!(),
        })
    }

    fn shift<H: BlockStorage>(
        &self,
        rhs: &Self,
        left: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        let x = self.signed();
        let a = self.width as usize;
        let b = rhs.width as usize;
        if a == 0 {
            limits.check(0, b, 0)?;
            return Self::write::<H>(1, limits, |o| o[0] = 0);
        }
        let (reverse, count) = rhs.shift_count();
        let left = left != reverse;
        if left {
            let count = count.ok_or(Error::Limit)?;
            let units = a.checked_add(count / 32).ok_or(Error::Limit)?;
            limits.check(units, b, 0)?;
            let high = x[x.len() - 1];
            let sign_bits = if high >= SIGN {
                high.leading_ones()
            } else {
                high.leading_zeros()
            };
            let len = x.len() + count / BITS + usize::from(count % BITS >= sign_bits as usize);
            Self::write::<H>(len, limits, |out| words::shl(x, count, out))
        } else {
            limits.check(a, b, 0)?;
            if let Some(c) = count
                && c / BITS < x.len()
            {
                Self::write::<H>(x.len() - c / BITS, limits, |out| words::shr(x, c, out))
            } else {
                Self::write::<H>(1, limits, |o| o[0] = Word::from(negative(x)).wrapping_neg())
            }
        }
    }

    // A signed count reverses the direction. Its magnitude is at most
    // two input units when it can fit in a 64-bit address space.
    fn shift_count(&self) -> (bool, Option<usize>) {
        let w = self.signed();
        let reverse = negative(w);
        if self.width > 2 {
            return (reverse, None);
        }
        #[cfg(feature = "limb64")]
        let low = w[0];
        #[cfg(not(feature = "limb64"))]
        let low = u64::from(w[0])
            | (u64::from(
                w.get(1)
                    .copied()
                    .unwrap_or_else(|| Word::from(reverse).wrapping_neg()),
            ) << 32);
        let magnitude = if reverse { low.wrapping_neg() } else { low };
        (reverse, usize::try_from(magnitude).ok())
    }

    // Positive inputs borrow their words. Negative inputs need a magnitude
    // only while dividing, never as a second persistent representation.
    fn with_abs<T>(&self, f: impl FnOnce(&[Word]) -> Result<T, Error>) -> Result<T, Error> {
        let n = (self.width as usize).div_ceil(UNITS);
        let src = &self.signed()[..n];
        if !self.is_negative() {
            return f(src);
        }
        temporary(n, |buf| {
            words::neg(src, buf);
            f(buf)
        })
    }

    fn division<H: BlockStorage>(
        &self,
        rhs: &Self,
        rem: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        if self.width < rhs.width {
            let src = if rem { self.signed() } else { &[0] };
            return Self::write::<H>(src.len(), limits, |out| out.copy_from_slice(src));
        }
        let sign = self.is_negative() ^ (!rem && rhs.is_negative());
        self.with_abs(|x| {
            rhs.with_abs(|y| {
                // A smaller numerator also avoids quotient scratch space.
                if x.len() == y.len() && x.iter().rev().cmp(y.iter().rev()).is_lt() {
                    let src = if rem { self.signed() } else { &[0] };
                    return Self::write::<H>(src.len(), limits, |out| out.copy_from_slice(src));
                }
                // |remainder| is smaller than |rhs|. Its sign may differ
                // from rhs, but it still fits the same signed width.
                if rem {
                    Self::write::<H>(rhs.len as usize, limits, |out| {
                        magnitude::divide(x, y, &mut [], out);
                        if sign {
                            words::negate_in_place(out);
                        }
                    })
                } else {
                    temporary(y.len(), |r| {
                        let n = x.len() - y.len() + 1;
                        Self::write::<H>(n + 1, limits, |out| {
                            magnitude::divide(x, y, &mut out[..n], r);
                            out[n] = 0;
                            if sign {
                                words::negate_in_place(out);
                            }
                        })
                    })
                }
            })
        })
    }
}
