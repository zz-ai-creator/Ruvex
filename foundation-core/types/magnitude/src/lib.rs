//! Owned signed integers. Magnitudes use least-significant-first u32 words
//! with a unique zero. Inputs remain untouched on all allocation or budget
//! failures. Integer arithmetic never uses floating point internally.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use crate::primitive::{Binary, Unary};
use alloc::vec::Vec;
use ruvex_number::primitive;
mod blocks;
pub use blocks::{Block, BlockCache, BlockStorage, Blocks};
use blocks::{Cached, Plain, Policy};
mod power;
mod results;
#[cfg(test)]
mod stages;
use core::cmp::Ordering;
pub use results::Destination;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arithmetic {
    Add,
    Subtract,
    Multiply,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Logic {
    And,
    Or,
    Xor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Limit,
    Allocation,
    DivisionByZero,
    NegativeExponent,
    UnaryPlus,
    UnsignedRightShift,
    NonInteger,
}

/// Per-call limits. Each input and result has at most `words` limbs. Division
/// builds both results, each independently bounded. Work units are one plus
/// both input lengths, plus one per multiplication pair or 96 per division
/// pair. Division keeps this conservative charge regardless of the number
/// of quotient digits or corrections. Left shifts add the count of inserted
/// whole words. Powers charge the two inputs once, then every square and
/// product as a multiplication. For a power-of-two magnitude, direct bit
/// placement instead charges one per inserted zero word. Trivial powers
/// (exponent zero or one, base zero or ±1) pay only the input charge.
/// This is a size bound, not a timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub words: usize,
    pub work: u64,
}

impl Limits {
    fn check(mut self, a: usize, b: usize, scale: u64) -> Result<(), Error> {
        self.spend(a, b, scale)
    }

    fn spend(&mut self, a: usize, b: usize, scale: u64) -> Result<(), Error> {
        if a.max(b) > self.words {
            return Err(Error::Limit);
        }
        let total = scale
            .checked_mul(a as u64)
            .and_then(|n| n.checked_mul(b as u64))
            .and_then(|n| n.checked_add(a as u64))
            .and_then(|n| n.checked_add(b as u64))
            .and_then(|n| n.checked_add(1))
            .ok_or(Error::Limit)?;
        self.work = self.work.checked_sub(total).ok_or(Error::Limit)?;
        Ok(())
    }
}

/// Bounded LIFO of released magnitudes. Active results remain independently owned.
pub struct Buffers<const N: usize> {
    free: [Vec<u32>; N],
    len: usize,
    words: usize,
    budget: usize,
}
impl<const N: usize> Buffers<N> {
    /// Limit spare storage to N buffers and a total capacity of budget
    /// 32-bit words. This excludes owned results and the fixed array of headers.
    pub fn new(budget: usize) -> Self {
        Self {
            free: core::array::from_fn(|_| Vec::new()),
            len: 0,
            words: 0,
            budget,
        }
    }
    /// Release all spare allocations. Live results remain valid.
    pub fn clear(&mut self) {
        while self.len != 0 {
            drop(self.take());
        }
    }
    /// Current capacity of idle allocations in 32-bit words.
    pub fn retained_words(&self) -> usize {
        self.words
    }
    #[inline]
    /// Consume an owned result. If it cannot fit, release its storage.
    pub fn recycle(&mut self, value: BigInt) {
        if let Digits::Large(v) = value.digits {
            self.put_buffer(v);
        }
    }
    #[inline]
    fn put_buffer(&mut self, v: Vec<u32>) {
        if self.len < N && v.capacity() <= self.budget - self.words {
            self.words += v.capacity();
            self.free[self.len] = v;
            self.len += 1;
        }
    }
    /// Move the smallest fitting spare to the top for the next allocation.
    /// A miss leaves the stack unchanged. This optional hint is useful
    /// when different result widths share a tight budget. It scans at most
    /// N buffers, allocates nothing, and does not reserve the selected slot.
    pub fn prefer_capacity(&mut self, words: usize) -> bool {
        if self.len == 0 || words <= 2 {
            return false;
        }
        let last = self.len - 1;
        if self.free[last].capacity() == words {
            return true;
        }
        let mut best = None;
        let mut limit = usize::MAX;
        for (i, v) in self.free[..self.len].iter().enumerate().rev() {
            let cap = v.capacity();
            if cap >= words && cap < limit {
                best = Some(i);
                if cap == words {
                    break;
                }
                limit = cap;
            }
        }
        if let Some(index) = best {
            self.free.swap(last, index);
            true
        } else {
            false
        }
    }
    #[inline]
    fn take(&mut self) -> Vec<u32> {
        let mut buf = self.take_initialized();
        buf.clear();
        buf
    }
    #[inline]
    // Retain the previous length only for callers that overwrite the entire slice.
    fn take_initialized(&mut self) -> Vec<u32> {
        if self.len == 0 {
            return Vec::new();
        }
        self.len -= 1;
        let buf = core::mem::take(&mut self.free[self.len]);
        self.words -= buf.capacity();
        buf
    }
}
#[derive(Debug)]
enum Digits {
    Small([u32; 2]),
    Large(Vec<u32>),
    // A normalized constant of at least three words. Only owned buffers
    // may be used as mutable scratch or put into the recycling pool.
    Shared(&'static [u32]),
    // Independently owned result. A host can reclaim its block on drop.
    Block(blocks::Lease),
}

impl Eq for Digits {}
impl PartialEq for Digits {
    fn eq(&self, rhs: &Self) -> bool {
        self.words() == rhs.words()
    }
}

impl Digits {
    // Build a fully written result in order. The iterator covers the
    // computed limbs, with optional low padding and an unchanged high tail.
    #[inline]
    fn assemble<const N: usize, A: Policy>(
        pool: &mut Buffers<N>,
        zeros: usize,
        words: impl ExactSizeIterator<Item = u32>,
        tail: &[u32],
        limits: Limits,
    ) -> Result<Self, Error> {
        let end = zeros.checked_add(words.len()).ok_or(Error::Limit)?;
        let len = end.checked_add(tail.len()).ok_or(Error::Limit)?;
        if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
            return Err(Error::Limit);
        }
        if len <= 2 {
            let mut small = [0; 2];
            for (slot, value) in small[zeros..end].iter_mut().zip(words) {
                *slot = value;
            }
            small[end..len].copy_from_slice(tail);
            return Ok(Self::Small(small));
        }
        if blocks::fits::<A>(len) {
            let mut block = blocks::Lease::acquire::<A>(len)?;
            let dst = block.buffer();
            dst[..zeros].fill(0);
            for (out, word) in dst[zeros..end].iter_mut().zip(words) {
                *out = word;
            }
            dst[end..].copy_from_slice(tail);
            return Ok(Self::Block(block));
        }
        let mut result = pool.take();
        result
            .try_reserve_exact(len)
            .map_err(|_| Error::Allocation)?;
        result.resize(zeros, 0);
        result.extend(words);
        result.extend_from_slice(tail);
        Ok(Self::Large(result))
    }

    fn zeroed(len: usize, limits: Limits) -> Result<Self, Error> {
        Self::blank::<0, Plain>(&mut Buffers::<0>::new(0), len, limits)
    }
    fn blank<const N: usize, A: Policy>(
        pool: &mut Buffers<N>,
        len: usize,
        limits: Limits,
    ) -> Result<Self, Error> {
        if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
            return Err(Error::Limit);
        }
        if len <= 2 {
            return Ok(Self::Small([0; 2]));
        }
        if blocks::fits::<A>(len) {
            let mut block = blocks::Lease::acquire::<A>(len)?;
            block.buffer().fill(0);
            return Ok(Self::Block(block));
        }
        let mut words = pool.take();
        words
            .try_reserve_exact(len)
            .map_err(|_| Error::Allocation)?;
        words.resize(len, 0);
        Ok(Self::Large(words))
    }

    fn buffer(&mut self) -> &mut [u32] {
        match self {
            Self::Small(a) => a,
            Self::Large(a) => a,
            Self::Block(b) => b.buffer(),
            Self::Shared(_) => unreachable!("scratch must be writable"),
        }
    }

    #[inline(always)]
    fn words(&self) -> &[u32] {
        match self {
            Self::Block(b) => b.words(),
            Self::Shared(words) => words,
            Self::Small([0, 0]) => &[],
            Self::Small(a) if a[1] == 0 => &a[..1],
            Self::Small(a) => a,
            Self::Large(a) => a,
        }
    }

    // The producer overwrites every limb. Avoid rebuilding the digits
    // after the write when the leading word already proves normalization.
    #[inline(always)]
    fn write_block<const N: usize, A: Policy>(
        pool: &mut Buffers<N>,
        len: usize,
        negative: bool,
        limits: Limits,
        write: impl FnOnce(&mut [u32]) -> u32,
    ) -> Result<BigInt, Error> {
        let (lease, (carry, full)) = blocks::Lease::initialize::<A, _>(len, |dst| {
            let carry = write(dst);
            (len, (carry, carry == 0 && dst[len - 1] != 0))
        })?;
        if full {
            return Ok(BigInt {
                negative,
                digits: Self::Block(lease),
            });
        }
        Self::Block(lease).finish::<N, A>(pool, len, carry, negative, limits)
    }

    // Keep the last carry out of the allocation until its value is known.
    // An exact-fit result remains possible at the word limit.
    #[inline(always)]
    fn finish<const N: usize, A: Policy>(
        mut self,
        pool: &mut Buffers<N>,
        n: usize,
        carry: u32,
        negative: bool,
        limits: Limits,
    ) -> Result<BigInt, Error> {
        if A::ENABLED
            && let Self::Block(block) = &mut self
        {
            let (len, data) = block.parts();
            debug_assert_eq!(*len as usize, n);
            if carry != 0 {
                if n >= limits.words {
                    return Err(Error::Limit);
                }
                if let Some(last) = data.get_mut(n) {
                    *last = carry;
                    *len += 1;
                } else {
                    // Crossing a size class requires a new owner. Keep the
                    // existing block live until the entire copy succeeds.
                    self = Self::assemble::<N, A>(
                        pool,
                        0,
                        data[..n].iter().copied(),
                        &[carry],
                        limits,
                    )?;
                }
            } else if data[n - 1] == 0 {
                let used = data[..n].iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
                if used <= 2 {
                    self = Self::Small([data[0], data[1]]);
                    return Ok(BigInt {
                        negative: negative && used != 0,
                        digits: self,
                    });
                }
                *len = used as u32;
            }
            return Ok(BigInt {
                negative,
                digits: self,
            });
        }
        if carry != 0 {
            if n >= limits.words {
                return Err(Error::Limit);
            }
            match &mut self {
                Self::Shared(_) | Self::Block(_) => unreachable!("scratch must be writable"),
                Self::Small(a) if n < 2 => a[n] = carry,
                Self::Small(a) => {
                    let mut next = Self::blank::<N, A>(pool, 3, limits)?;
                    next.buffer().copy_from_slice(&[a[0], a[1], carry]);
                    self = next;
                }
                Self::Large(a) => {
                    a.try_reserve_exact(1).map_err(|_| Error::Allocation)?;
                    a.push(carry);
                }
            }
        }
        if let Self::Large(a) = &mut self {
            while a.last() == Some(&0) {
                a.pop();
            }
            if a.len() <= 2 {
                let mut small = [0; 2];
                small[..a.len()].copy_from_slice(a);
                // The normalized value owns no heap words. Return its scratch
                // allocation only after copying both surviving limbs.
                pool.put_buffer(core::mem::take(a));
                self = Self::Small(small);
            }
        }
        Ok(BigInt {
            negative: negative && !self.words().is_empty(),
            digits: self,
        })
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct BigInt {
    negative: bool,
    digits: Digits,
}

#[inline]
fn inline_magnitude(w: &[u32; 2]) -> u64 {
    u64::from(w[0]) | (u64::from(w[1]) << 32)
}

fn magnitude(a: &[u32], b: &[u32]) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

impl Ord for BigInt {
    fn cmp(&self, rhs: &Self) -> Ordering {
        match (self.negative, rhs.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (true, true) => magnitude(rhs.words(), self.words()),
            (false, false) => magnitude(self.words(), rhs.words()),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}

// The first row writes new words without reading previous contents.
#[inline]
fn first_row<'a>(x: u32, long: &'a [u32], carry: &'a mut u64) -> impl Iterator<Item = u32> + 'a {
    long.iter().map(move |&y| {
        let v = u64::from(x) * u64::from(y) + *carry;
        *carry = v >> 32;
        v as u32
    })
}

#[inline]
fn multiply_words(short: &[u32], long: &[u32], dst: &mut [u32]) -> u32 {
    debug_assert_eq!(dst.len(), short.len() + long.len() - 1);
    if let [x] = short {
        let mut carry = 0;
        for (slot, word) in dst.iter_mut().zip(first_row(*x, long, &mut carry)) {
            *slot = word;
        }
        return carry as u32;
    }
    multiply_rows(short, long, dst)
}

// Multiply normalized, nonzero slices. Each row initializes its high
// words for the next row. Keep the last carry outside the output so a
// product that fits exactly never needs a temporary extra word.
fn multiply_rows(short: &[u32], long: &[u32], dst: &mut [u32]) -> u32 {
    let width = long.len();
    let mut offset = 0;
    if cfg!(target_pointer_width = "64") {
        dst[..width].fill(0);
        let (factors, odd) = long.as_chunks::<2>();
        for pair in short.as_chunks::<2>().0 {
            let row = &mut dst[offset..];
            let x = u128::from(inline_magnitude(pair));
            let mut carry = 0;
            for (out, y) in row[..width].as_chunks_mut::<2>().0.iter_mut().zip(factors) {
                let v =
                    x * u128::from(inline_magnitude(y)) + u128::from(inline_magnitude(out)) + carry;
                *out = [v as u32, (v >> 32) as u32];
                carry = v >> 64;
            }
            if let [y] = odd {
                let v = x * u128::from(*y) + u128::from(row[width - 1]) + carry;
                row[width - 1] = v as u32;
                carry = v >> 32;
            }
            row[width] = carry as u32;
            offset += 2;
            if offset == short.len() {
                return (carry >> 32) as u32;
            }
            row[width + 1] = (carry >> 32) as u32;
        }
    }
    if offset == 0 {
        let (row, tail) = dst.split_at_mut(width);
        let mut carry = 0;
        for (slot, word) in row.iter_mut().zip(first_row(short[0], long, &mut carry)) {
            *slot = word;
        }
        tail[0] = carry as u32;
        offset = 1;
    }
    multiply_tail(short, long, dst, offset)
}

#[inline]
fn multiply_tail(short: &[u32], long: &[u32], dst: &mut [u32], mut offset: usize) -> u32 {
    for &x in &short[offset..] {
        let row = &mut dst[offset..];
        let mut carry = 0u64;
        for (slot, &y) in row.iter_mut().zip(long) {
            let v = u64::from(x) * u64::from(y) + u64::from(*slot) + carry;
            *slot = v as u32;
            carry = v >> 32;
        }
        offset += 1;
        if offset == short.len() {
            return carry as u32;
        }
        row[long.len()] = carry as u32;
    }
    unreachable!("nonempty operands")
}

fn word(a: &[u32], i: usize) -> u32 {
    a.get(i).copied().unwrap_or(0)
}

// A full block of ones propagates a carry through every word.
#[inline(never)]
fn carry_run(words: &mut [u32]) -> bool {
    let (chunks, tail) = words.as_chunks_mut::<8>();
    for block in chunks {
        if *block != [u32::MAX; 8] {
            return propagate(block, true);
        }
        *block = [0; 8];
    }
    propagate(tail, true)
}

// Propagate one unit through the low run of all ones or all zeros.
// A true result means the carry or borrow escaped the slice.
fn propagate(words: &mut [u32], increment: bool) -> bool {
    for slot in words {
        let (value, more) = if increment {
            slot.overflowing_add(1)
        } else {
            slot.overflowing_sub(1)
        };
        *slot = value;
        if !more {
            return false;
        }
    }
    true
}

// Normalize only the two leading words. Subtraction uses the original
// digits, so neither operand needs a shifted copy or an extra word.
fn normalized_head(upper: &[u32], digit: u32, shift: u32) -> u64 {
    let [rest @ .., mid, hi] = upper else {
        unreachable!("multiword divisor required")
    };
    let lo = rest.last().copied().unwrap_or(digit);
    let head = (u64::from(*hi) << 32) | u64::from(*mid);
    (head << shift) | (u64::from(lo) >> (32 - shift))
}

// Divide one radix-2^32 window at a time. On entry r contains the high
// prefix of the dividend, strictly smaller than d. Each step preserves
// that invariant while appending the next word from the low prefix.
fn divide_words<const STORE: bool>(low: &[u32], d: &[u32], q: &mut [u32], r: &mut [u32]) {
    const BASE: u64 = 1 << 32;
    let shift = d[d.len() - 1].leading_zeros();
    let head = normalized_head(d, 0, shift);
    // Round both the reciprocal and the dividend prefix up. The
    // estimate cannot fall below the true quotient digit. The truncated
    // normalized divisor head is at least BASE^2/2; dropping its
    // fraction and rounding up the numerator add at most 4/BASE
    // to the quotient. With 30 guard bits the reciprocal adds at
    // most another 4/BASE. Thus one add-back always suffices.
    let reciprocal = (((1u128 << 126) - 1) / u128::from(head)) as u64 + 1;
    for (i, &digit) in low.iter().enumerate().rev() {
        let top = normalized_head(r, digit, shift);
        let estimate = ((u128::from(top) + 1) * u128::from(reciprocal)) >> 94;
        let mut trial = (estimate as u64).min(BASE - 1);

        // Fuse the one-word shift with subtraction. A product plus the
        // incoming borrow is at most (BASE - 1) * BASE, which fits u64.
        let mut input = digit;
        let mut borrow = 0;
        for (slot, &factor) in r.iter_mut().zip(d) {
            let product = trial * u64::from(factor) + borrow;
            let (value, underflow) = input.overflowing_sub(product as u32);
            input = core::mem::replace(slot, value);
            borrow = (product >> 32) + u64::from(underflow);
        }
        if borrow > u64::from(input) {
            trial -= 1;
            let mut carry = 0;
            for (slot, &factor) in r.iter_mut().zip(d) {
                let sum = u64::from(*slot) + u64::from(factor) + carry;
                *slot = sum as u32;
                carry = sum >> 32;
            }
            debug_assert_eq!(borrow, u64::from(input) + carry);
        } else {
            debug_assert_eq!(borrow, u64::from(input));
        }
        if STORE {
            q[i] = trial as u32;
        }
    }
}

impl BigInt {
    pub fn from_i64(value: i64) -> Self {
        let n = value.unsigned_abs();
        Self {
            negative: value < 0,
            digits: Digits::Small([n as u32, (n >> 32) as u32]),
        }
    }

    /// Charge the full input including leading zeros, but only allocate
    /// storage for the normalized magnitude.
    pub fn from_words(negative: bool, words: &[u32], limits: Limits) -> Result<Self, Error> {
        limits.check(words.len(), 0, 0)?;
        let len = words
            .iter()
            .rposition(|&word| word != 0)
            .map_or(0, |i| i + 1);
        let words = &words[..len];
        // The input has already been trimmed and charged. Copy it once.
        let digits = match words {
            [] => Digits::Small([0, 0]),
            &[lo] => Digits::Small([lo, 0]),
            &[lo, hi] => Digits::Small([lo, hi]),
            _ => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
                copy.extend_from_slice(words);
                Digits::Large(copy)
            }
        };
        Ok(Self {
            negative: negative && len != 0,
            digits,
        })
    }

    /// Convert an exact, finite integer. Both signs of zero map to 0n.
    /// No float arithmetic or decimal intermediates are needed.
    pub fn from_f64(value: f64, limits: Limits) -> Result<Self, Error> {
        let bits = value.to_bits();
        if bits << 1 == 0 {
            limits.check(0, 0, 0)?;
            return Ok(Self::from_i64(0));
        }
        let exponent = ((bits >> 52) & 2047) as usize;
        if !(1023..2047).contains(&exponent) {
            return Err(Error::NonInteger);
        }
        let exponent = exponent - 1023;
        let sig = (bits & ((1 << 52) - 1)) | (1 << 52);
        let lost = 52usize.saturating_sub(exponent);
        if sig & ((1u64 << lost) - 1) != 0 {
            return Err(Error::NonInteger);
        }
        let len = (exponent >> 5) + 1;
        limits.check(len, 0, 0)?;
        let mut digits = Digits::zeroed(len, limits)?;
        let shift = exponent.saturating_sub(52);
        let mut aligned = u128::from(sig >> lost) << (shift & 31);
        for slot in &mut digits.buffer()[shift >> 5..len] {
            *slot = aligned as u32;
            aligned >>= 32;
        }
        Ok(Self {
            digits,
            negative: bits >> 63 != 0,
        })
    }

    /// Round to binary64 in a single step, including carry to infinity.
    /// The leading three limbs always hold at least 65 significant bits.
    /// Only an exact tie in these limbs requires inspecting the lower words.
    pub fn to_f64(&self) -> f64 {
        let w = self.words();
        let rounded = match w {
            [] => 0.0,
            [a] => f64::from(*a),
            [a, b] => ((u64::from(*b) << 32) | u64::from(*a)) as f64,
            _ if w.len() > 32 => f64::INFINITY,
            [lower @ .., lo, mid, hi] => {
                let width = 32 - hi.leading_zeros();
                let exponent = ((w.len() - 1) << 5) as u64 + u64::from(width) - 1;
                let top = (u128::from(*hi) << 64) | (u128::from(*mid) << 32) | u128::from(*lo);
                let shift = width + 11;
                let significand = (top >> shift) as u64;
                let rest = top as u64 & ((1u64 << shift) - 1);
                let half = 1u64 << (shift - 1);
                let up = rest > half
                    || rest == half && (significand & 1 != 0 || lower.iter().any(|&x| x != 0));
                f64::from_bits(((exponent + 1022) << 52) + significand + u64::from(up))
            }
        };
        if self.negative { -rounded } else { rounded }
    }
    #[inline]
    pub fn words(&self) -> &[u32] {
        self.digits.words()
    }

    pub fn is_zero(&self) -> bool {
        self.words().is_empty()
    }

    #[inline]
    pub fn is_negative(&self) -> bool {
        self.negative
    }

    pub fn retained_bytes(&self) -> usize {
        match &self.digits {
            Digits::Small(_) | Digits::Shared(_) => 0,
            Digits::Block(x) => x.bytes(),
            Digits::Large(v) => v.capacity() * size_of::<u32>(),
        }
    }

    /// Compute an independently owned result. The host can reuse released
    /// blocks without borrowing a live value or changing arithmetic budgets.
    #[inline]
    pub fn unary_with<H: BlockStorage>(&self, op: Unary, limits: Limits) -> Result<Self, Error> {
        self.compute_unary::<0, Cached<H>>(op, limits, &mut Buffers::new(0))
    }

    pub fn unary(&self, op: Unary, limits: Limits) -> Result<Self, Error> {
        self.unary_in(op, limits, &mut Buffers::<0>::new(0))
    }

    /// Evaluate with reusable result storage. A failure can release a spare
    /// allocation but never changes an operand or another live result.
    #[inline(always)]
    pub fn unary_in<const N: usize>(
        &self,
        op: Unary,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<Self, Error> {
        self.compute_unary::<N, Plain>(op, limits, pool)
    }

    #[inline(always)]
    fn compute_unary<const N: usize, A: Policy>(
        &self,
        op: Unary,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<Self, Error> {
        match op {
            Unary::Plus => Err(Error::UnaryPlus),
            Unary::Negate => {
                let words = self.words();
                limits.check(words.len(), 0, 0)?;
                // Negation preserves the normalized magnitude, including zero.
                let digits = match &self.digits {
                    Digits::Small(a) => Digits::Small(*a),
                    Digits::Shared(a) => Digits::Shared(a),
                    Digits::Large(_) | Digits::Block(_) => {
                        let a = words;
                        if blocks::fits::<A>(a.len()) {
                            return blocks::finish::<A>(a.len(), !self.negative, |dst| {
                                dst.copy_from_slice(a);
                                a.len()
                            });
                        }
                        let mut copy = pool.take();
                        copy.try_reserve_exact(a.len())
                            .map_err(|_| Error::Allocation)?;
                        copy.extend_from_slice(a);
                        Digits::Large(copy)
                    }
                };
                Ok(Self {
                    digits,
                    negative: !self.negative && !words.is_empty(),
                })
            }
            Unary::Increment => {
                self.compute_binary::<N, A>(Binary::Add, &Self::from_i64(1), limits, pool)
            }
            Unary::Decrement => {
                self.compute_binary::<N, A>(Binary::Subtract, &Self::from_i64(1), limits, pool)
            }
            Unary::BitNot => {
                let words = self.words();
                // Preserve the budget of XOR with a one-word operand.
                limits.check(words.len(), 1, 0)?;
                if let Digits::Small([lo, hi]) = self.digits {
                    let magnitude = u64::from(lo) | (u64::from(hi) << 32);
                    // The only non-inline complement is -(2^64).
                    if self.negative || magnitude != u64::MAX {
                        let next = if self.negative {
                            magnitude - 1
                        } else {
                            magnitude + 1
                        };
                        if limits.words < 2 && next > u64::from(u32::MAX) {
                            return Err(Error::Limit);
                        }
                        return Ok(Self {
                            negative: !self.negative,
                            digits: Digits::Small([next as u32, (next >> 32) as u32]),
                        });
                    }
                }
                // A run of low zeros borrows from the first nonzero word.
                // For positive values the dual run consists of all-one words.
                let stop = if self.negative { 0 } else { u32::MAX };
                if words[0] != stop {
                    let first = if self.negative {
                        words[0] - 1
                    } else {
                        words[0] + 1
                    };
                    if blocks::fits::<A>(words.len()) {
                        return blocks::finish::<A>(words.len(), !self.negative, |dst| {
                            dst[0] = first;
                            dst[1..].copy_from_slice(&words[1..]);
                            dst.len()
                        });
                    }
                    let mut result = pool.take();
                    result
                        .try_reserve_exact(words.len())
                        .map_err(|_| Error::Allocation)?;
                    result.extend_from_slice(words);
                    result[0] = first;
                    return Ok(Self {
                        negative: !self.negative,
                        digits: Digits::Large(result),
                    });
                }
                let run = words.iter().take_while(|&&x| x == stop).count();
                let mut n = words.len();
                if run == n {
                    n = n.checked_add(1).ok_or(Error::Limit)?;
                    if n > limits.words {
                        return Err(Error::Limit);
                    }
                } else if self.negative && run + 1 == n && words[run] == 1 {
                    n -= 1;
                    if n == 2 {
                        return Ok(Self {
                            negative: false,
                            digits: Digits::Small([u32::MAX; 2]),
                        });
                    }
                }
                // The run may be the entire result when a borrow shortens it.
                let first = (run < n).then(|| {
                    let x = word(words, run);
                    if self.negative { x - 1 } else { x + 1 }
                });
                let tail = if run + 1 < n { &words[run + 1..] } else { &[] };
                let mut digits =
                    Digits::assemble::<N, A>(pool, run, first.into_iter(), tail, limits)?;
                if stop == 0 {
                    digits.buffer()[..run].fill(u32::MAX);
                }
                Ok(Self {
                    negative: !self.negative,
                    digits,
                })
            }
        }
    }

    /// Compute an independently owned result. The host can reuse released
    /// blocks without borrowing a live value or changing arithmetic budgets.
    #[inline]
    pub fn binary_with<H: BlockStorage>(
        &self,
        op: Binary,
        rhs: &Self,
        limits: Limits,
    ) -> Result<Self, Error> {
        self.compute_binary::<0, Cached<H>>(op, rhs, limits, &mut Buffers::new(0))
    }

    pub fn binary(&self, op: Binary, rhs: &Self, limits: Limits) -> Result<Self, Error> {
        self.binary_in(op, rhs, limits, &mut Buffers::<0>::new(0))
    }
    /// Evaluate with caller-owned scratch capacity. Recycle the returned
    /// integer only after its last use, or drop it as an ordinary value.
    #[inline(always)]
    pub fn binary_in<const N: usize>(
        &self,
        op: Binary,
        rhs: &Self,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<Self, Error> {
        self.compute_binary::<N, Plain>(op, rhs, limits, pool)
    }

    #[inline(always)]
    fn compute_binary<const N: usize, A: Policy>(
        &self,
        op: Binary,
        rhs: &Self,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<Self, Error> {
        use Binary::*;
        if !matches!(op, And | Or | Xor | Left | Right | Pow) {
            limits.check(
                self.words().len(),
                rhs.words().len(),
                u64::from(op == Multiply),
            )?;
        }
        match op {
            Add | Subtract => self.sum::<N, A>(pool, rhs, op == Subtract, limits),
            Multiply => self.product::<N, A>(pool, rhs, limits),
            Pow => self.compute_power::<N, A>(rhs, limits, pool, None),
            Remainder if N == 0 && !A::ENABLED => {
                let mut value = Self::from_i64(0);
                self.divide_into::<false>(rhs, &mut Self::from_i64(0), &mut value, limits)?;
                Ok(value)
            }
            Divide => Ok(self.divide_owned::<N, A, true, false>(rhs, limits, pool)?.0),
            Remainder => Ok(self.divide_owned::<N, A, false, true>(rhs, limits, pool)?.1),
            And | Or | Xor => {
                if let (Digits::Small(x), Digits::Small(y)) = (&self.digits, &rhs.digits) {
                    limits.check(self.words().len(), rhs.words().len(), 0)?;
                    // Keep the unbounded sign separately from the low 64 bits.
                    let signed = |w: &[u32; 2], negative: bool| {
                        let v = inline_magnitude(w);
                        let mask = 0u64.wrapping_sub(u64::from(negative));
                        (v ^ mask).wrapping_sub(mask)
                    };
                    let a = signed(x, self.negative);
                    let b = signed(y, rhs.negative);
                    let (z, negative) = match op {
                        And => (a & b, self.negative & rhs.negative),
                        Or => (a | b, self.negative | rhs.negative),
                        _ => (a ^ b, self.negative ^ rhs.negative),
                    };
                    // A negative result with zero low bits has magnitude 2^64.
                    if !negative || z != 0 {
                        let mask = 0u64.wrapping_sub(u64::from(negative));
                        let mag = (z ^ mask).wrapping_sub(mask);
                        if limits.words < 2 && mag > u64::from(u32::MAX) {
                            return Err(Error::Limit);
                        }
                        return Ok(Self {
                            negative,
                            digits: Digits::Small([mag as u32, (mag >> 32) as u32]),
                        });
                    }
                }
                match op {
                    And => self.bits::<N, A>(pool, rhs, limits, |x, y| x & y),
                    Or => self.bits::<N, A>(pool, rhs, limits, |x, y| x | y),
                    _ => self.bits::<N, A>(pool, rhs, limits, |x, y| x ^ y),
                }
            }
            Left | Right => self.shift::<N, A>(pool, rhs, (op == Left) ^ rhs.negative, limits),
            LogicalRight => Err(Error::UnsignedRightShift),
        }
    }

    /// Overwrite a destination after checking both the work and storage budgets.
    #[inline]
    pub fn arithmetic_into<const N: usize>(
        &self,
        kind: Arithmetic,
        rhs: &Self,
        dst: &mut Self,
        spare: &mut Buffers<N>,
        limits: Limits,
    ) -> Result<(), Error> {
        let (mut a, mut b) = (self.words(), rhs.words());
        let multiply = kind == Arithmetic::Multiply;
        limits.check(a.len(), b.len(), u64::from(multiply))?;
        let subtract = kind == Arithmetic::Subtract;
        if let (Digits::Small(x), Digits::Small(y)) = (&self.digits, &rhs.digits) {
            let x = inline_magnitude(x);
            let y = inline_magnitude(y);
            let (negative, mag) = if multiply {
                (self.negative ^ rhs.negative, u128::from(x) * u128::from(y))
            } else {
                let x = if self.negative {
                    -i128::from(x)
                } else {
                    i128::from(x)
                };
                let y = if rhs.negative ^ subtract {
                    -i128::from(y)
                } else {
                    i128::from(y)
                };
                let z = x + y;
                (z < 0, z.unsigned_abs())
            };
            if mag <= u128::from(u64::MAX) {
                if limits.words < 2 && mag > u128::from(u32::MAX) {
                    return Err(Error::Limit);
                }
                let next = Self {
                    negative: negative && mag != 0,
                    digits: Digits::Small([mag as u32, (mag >> 32) as u32]),
                };
                spare.recycle(core::mem::replace(dst, next));
                return Ok(());
            }
        }
        let adding = self.negative == (rhs.negative ^ subtract);
        let cap = if multiply {
            a.len() + b.len()
        } else {
            a.len().max(b.len()) + usize::from(adding)
        };
        if cap > limits.words
            || cap <= 2
            || a.is_empty()
            || b.is_empty()
            || cap > isize::MAX as usize / size_of::<u32>()
        {
            let next = if multiply {
                self.product::<N, Plain>(spare, rhs, limits)?
            } else {
                self.sum::<N, Plain>(spare, rhs, subtract, limits)?
            };
            spare.recycle(core::mem::replace(dst, next));
            return Ok(());
        }
        let v = match &mut dst.digits {
            Digits::Large(v) => {
                if v.capacity() < cap {
                    v.try_reserve_exact(cap - v.len())
                        .map_err(|_| Error::Allocation)?;
                }
                v
            }
            Digits::Small(_) | Digits::Shared(_) | Digits::Block(_) => {
                let mut buf = spare.take();
                buf.try_reserve_exact(cap).map_err(|_| Error::Allocation)?;
                dst.digits = Digits::Large(buf);
                let Digits::Large(v) = &mut dst.digits else {
                    unreachable!()
                };
                v
            }
        };
        let mut negative = self.negative;
        if multiply {
            negative ^= rhs.negative;
            if a.len() > b.len() {
                core::mem::swap(&mut a, &mut b);
            }
            v.resize(cap, 0);
            v[cap - 1] = multiply_words(a, b, &mut v[..cap - 1]);
        } else {
            if a.len() < b.len()
                || (!adding && a.len() == b.len() && a.iter().rev().cmp(b.iter().rev()).is_lt())
            {
                core::mem::swap(&mut a, &mut b);
                negative = rhs.negative ^ subtract;
            }
            v.resize(a.len(), 0);
            let mask = if adding { 0 } else { u32::MAX };
            let mut carry = u64::from(!adding);
            for ((slot, &x), &y) in v.iter_mut().zip(a).zip(b) {
                let z = u64::from(x) + u64::from(y ^ mask) + carry;
                *slot = z as u32;
                carry = z >> 32;
            }
            let tail = &mut v[b.len()..];
            tail.copy_from_slice(&a[b.len()..]);
            if carry != u64::from(!adding) && propagate(tail, adding) {
                v.push(1);
            }
        }
        while v.last() == Some(&0) {
            v.pop();
        }
        dst.negative = negative && !v.is_empty();
        if v.len() <= 2 {
            let small = Digits::Small([word(v, 0), word(v, 1)]);
            spare.recycle(Self {
                digits: core::mem::replace(&mut dst.digits, small),
                negative: false,
            });
        }
        Ok(())
    }

    fn sum<const N: usize, A: Policy>(
        &self,
        pool: &mut Buffers<N>,
        rhs: &Self,
        subtract: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        let (mut a, mut b) = (self.words(), rhs.words());
        let rhs_negative = rhs.negative ^ subtract;
        let adding = self.negative == rhs_negative;
        let mut negative = self.negative;
        if let (Digits::Small(x), Digits::Small(y)) = (&self.digits, &rhs.digits) {
            let x = inline_magnitude(x);
            let y = inline_magnitude(y);
            let result = if adding {
                x.checked_add(y)
            } else {
                Some(x.abs_diff(y))
            };
            if let Some(mag) = result {
                if limits.words < 2 && mag > u64::from(u32::MAX) {
                    return Err(Error::Limit);
                }
                return Ok(Self {
                    negative: mag != 0 && if x < y { rhs_negative } else { negative },
                    digits: Digits::Small([mag as u32, (mag >> 32) as u32]),
                });
            }
        }
        // Cancel common high limbs before allocating; the first distinct
        // pair also determines which magnitude supplies the sign.
        let swap = if !adding && a.len() == b.len() {
            let Some(top) = a.iter().zip(b).rposition(|(x, y)| x != y) else {
                return Ok(Self::from_i64(0));
            };
            a = &a[..=top];
            b = &b[..=top];
            a[top] < b[top]
        } else {
            a.len() < b.len()
        };
        if swap {
            core::mem::swap(&mut a, &mut b);
            negative = rhs_negative;
        }
        // a - b = a + !b + 1 over the overlap. Only a pending carry or
        // borrow can change the high tail of the longer magnitude.
        let mask = if adding { 0 } else { u32::MAX };
        let add = |carry: &mut u64, x: u32, y: u32| {
            let value = u64::from(x) + u64::from(y ^ mask) + *carry;
            *carry = value >> 32;
            value as u32
        };
        let fill = |dst: &mut [u32], high: bool| {
            let (head, tail) = dst.split_at_mut(b.len());
            let mut carry = u64::from(!adding);
            if cfg!(target_pointer_width = "64") {
                // A carry is at most one. The high half contains the next
                // carry for both addition and complemented subtraction.
                let wide_mask = if adding { 0 } else { u64::MAX };
                let (out, odd) = head.as_chunks_mut::<2>();
                let (y, last) = b.as_chunks::<2>();
                for ((d, x), y) in out.iter_mut().zip(a.as_chunks::<2>().0).zip(y) {
                    let v = u128::from(inline_magnitude(x))
                        + u128::from(inline_magnitude(y) ^ wide_mask)
                        + u128::from(carry);
                    *d = [v as u32, (v >> 32) as u32];
                    carry = (v >> 64) as u64;
                }
                if let ([d], [y]) = (odd, last) {
                    *d = add(&mut carry, a[b.len() - 1], *y);
                }
            } else {
                for ((out, &x), &y) in head.iter_mut().zip(a).zip(b) {
                    *out = add(&mut carry, x, y);
                }
            }
            if high {
                tail[0] = 1;
                return false;
            }
            if !tail.is_empty() {
                tail.copy_from_slice(&a[b.len()..]);
            }
            let extra = carry != u64::from(!adding) && propagate(tail, adding);
            debug_assert!(adding || !extra);
            extra
        };
        // Reuse an initialized result of the required width. Write every
        // limb before transferring ownership, including on a long borrow.
        if N > 0 && a.len() > 2 && pool.len > 0 && pool.free[pool.len - 1].len() == a.len() {
            let dst = &mut pool.free[pool.len - 1];
            let extra = fill(dst, false);
            if extra && a.len() == limits.words {
                return Err(Error::Limit);
            }
            let full = !extra && dst[a.len() - 1] != 0;
            let digits = Digits::Large(pool.take_initialized());
            if full {
                return Ok(Self { negative, digits });
            }
            return digits.finish::<N, A>(pool, a.len(), u32::from(extra), negative, limits);
        }
        let top = a.last().zip(b.last());
        let high = adding && a.len() == b.len() && top.is_some_and(|(&x, &y)| x > !y);
        let len = a.len() + usize::from(high);
        if blocks::fits::<A>(len) {
            if len > limits.words {
                return Err(Error::Limit);
            }
            return Digits::write_block::<N, A>(pool, len, negative, limits, |dst| {
                u32::from(fill(dst, high))
            });
        }
        let mut carry = u64::from(!adding);
        let overlap = a.iter().zip(b).map(|(&x, &y)| add(&mut carry, x, y));
        let tail: &[u32] = if high { &[1] } else { &a[b.len()..] };
        let mut out = Digits::assemble::<N, A>(pool, 0, overlap, tail, limits)?;
        let mut extra = false;
        if !high && carry != u64::from(!adding) {
            extra = propagate(&mut out.buffer()[b.len()..a.len()], adding);
            debug_assert!(adding || !extra);
        }
        out.finish::<N, A>(pool, len, u32::from(extra), negative, limits)
    }

    fn product<const N: usize, A: Policy>(
        &self,
        pool: &mut Buffers<N>,
        rhs: &Self,
        limits: Limits,
    ) -> Result<Self, Error> {
        if let (Digits::Small(x), Digits::Small(y)) = (&self.digits, &rhs.digits) {
            let mag = u128::from(inline_magnitude(x)) * u128::from(inline_magnitude(y));
            let words = [
                mag as u32,
                (mag >> 32) as u32,
                (mag >> 64) as u32,
                (mag >> 96) as u32,
            ];
            let digits = if mag <= u128::from(u64::MAX) {
                if limits.words < 2 && words[1] != 0 {
                    return Err(Error::Limit);
                }
                Digits::Small([words[0], words[1]])
            } else {
                let len = 3 + usize::from(words[3] != 0);
                Digits::assemble::<N, A>(pool, 0, core::iter::empty(), &words[..len], limits)?
            };
            return Ok(Self {
                negative: mag != 0 && (self.negative ^ rhs.negative),
                digits,
            });
        }
        let (mut a, mut b) = (self.words(), rhs.words());
        if a.is_empty() || b.is_empty() {
            return Ok(Self::from_i64(0));
        }
        if a.len() > b.len() {
            core::mem::swap(&mut a, &mut b);
        }
        let n = a.len().checked_add(b.len() - 1).ok_or(Error::Limit)?;
        // A nonzero high half of the leading product guarantees the
        // extra limb. Keep exact-fit products possible at the limit.
        let leading = u64::from(a[a.len() - 1]) * u64::from(b[b.len() - 1]);
        let len = n + usize::from(leading > u64::from(u32::MAX));
        if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
            return Err(Error::Limit);
        }
        if blocks::fits::<A>(len) {
            let (lease, carry) = blocks::Lease::initialize::<A, _>(len, |dst| {
                let high = multiply_words(a, b, &mut dst[..n]);
                if len > n {
                    dst[n] = high;
                    (len, 0)
                } else {
                    (n, high)
                }
            })?;
            if carry != 0 {
                return Digits::Block(lease).finish::<N, A>(
                    pool,
                    n,
                    carry,
                    self.negative ^ rhs.negative,
                    limits,
                );
            }
            return Ok(Self {
                digits: Digits::Block(lease),
                negative: self.negative ^ rhs.negative,
            });
        }
        let mut v = pool.take();
        v.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
        let carry = if a.len() == 1 || b.len() < 4 {
            let mut carry = 0;
            v.extend(first_row(a[0], b, &mut carry));
            if a.len() == 1 {
                carry as u32
            } else {
                v.push(carry as u32);
                v.resize(n, 0);
                multiply_tail(a, b, &mut v, 1)
            }
        } else {
            v.resize(n, 0);
            multiply_words(a, b, &mut v)
        };
        if carry != 0 {
            if n >= limits.words {
                return Err(Error::Limit);
            }
            v.try_reserve_exact(1).map_err(|_| Error::Allocation)?;
            v.push(carry);
        }
        Ok(Self {
            digits: Digits::Large(v),
            negative: self.negative ^ rhs.negative,
        })
    }

    /// Compute both results in reusable destinations. Reserve before replacing
    /// either value. An allocation failure may increase retained capacity.
    pub fn div_rem_into(
        &self,
        rhs: &Self,
        quotient: &mut Self,
        remainder: &mut Self,
        limits: Limits,
    ) -> Result<(), Error> {
        self.divide_into::<true>(rhs, quotient, remainder, limits)
    }
    fn divide_into<const STORE: bool>(
        &self,
        rhs: &Self,
        quotient: &mut Self,
        remainder: &mut Self,
        limits: Limits,
    ) -> Result<(), Error> {
        let (a, b) = (self.words(), rhs.words());
        if b.is_empty() {
            return Err(Error::DivisionByZero);
        }
        limits.check(a.len(), b.len(), 96)?;
        let start = a.len().saturating_sub(b.len());
        let len = start + usize::from(!magnitude(&a[start..], b).is_lt());
        let width = a.len().min(b.len());
        fn reserve(value: &mut BigInt, n: usize) -> Result<Option<Vec<u32>>, Error> {
            if n <= 2 {
                return Ok(None);
            }
            if let Digits::Large(v) = &mut value.digits {
                v.try_reserve_exact(n.saturating_sub(v.len()))
                    .map_err(|_| Error::Allocation)?;
                Ok(None)
            } else {
                let mut v = Vec::new();
                v.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
                Ok(Some(v))
            }
        }
        fn output(value: &mut BigInt, n: usize, space: Option<Vec<u32>>) -> &mut [u32] {
            if let Some(v) = space {
                value.digits = Digits::Large(v);
            }
            if n <= 2 {
                value.digits = Digits::Small([0; 2]);
            }
            if let Digits::Large(v) = &mut value.digits {
                v.resize(n, 0);
            }
            &mut value.digits.buffer()[..n]
        }
        let size = if STORE { len } else { 0 };
        let qs = reserve(quotient, size)?;
        let rs = reserve(remainder, width)?;
        let q = output(quotient, size, qs);
        let r = output(remainder, width, rs);
        let (low, prefix) = a.split_at(len);
        r[..prefix.len()].copy_from_slice(prefix);
        if len != 0 {
            if prefix.len() < width {
                r[width - 1] = 0;
            }
            if let [divisor] = b {
                let divisor = u64::from(*divisor);
                let mut carry = u64::from(r[0]);
                for (i, &digit) in low.iter().enumerate().rev() {
                    let window = (carry << 32) | u64::from(digit);
                    if STORE {
                        q[i] = (window / divisor) as u32;
                    }
                    carry = window % divisor;
                }
                r[0] = carry as u32;
            } else {
                divide_words::<STORE>(low, b, q, r);
            }
        }
        quotient.negative = size != 0 && self.negative != rhs.negative;
        if let Digits::Large(v) = &mut remainder.digits {
            while v.last() == Some(&0) {
                v.pop();
            }
            if v.len() <= 2 {
                remainder.digits = Digits::Small([word(v, 0), word(v, 1)]);
            }
        }
        remainder.negative = self.negative && !remainder.is_zero();
        Ok(())
    }

    /// Quotient truncates toward zero. A nonzero remainder takes the
    /// dividend's sign. The running remainder always fits the divisor width.
    pub fn div_rem(&self, rhs: &Self, limits: Limits) -> Result<(Self, Self), Error> {
        self.div_rem_in(rhs, limits, &mut Buffers::<0>::new(0))
    }
    /// Produce a quotient and remainder that can be dropped independently.
    pub fn div_rem_with<H: BlockStorage>(
        &self,
        rhs: &Self,
        limits: Limits,
    ) -> Result<(Self, Self), Error> {
        self.divide_owned::<0, Cached<H>, true, true>(rhs, limits, &mut Buffers::new(0))
    }

    /// Compute independently owned results with a shared spare capacity budget.
    #[inline(always)]
    pub fn div_rem_in<const N: usize>(
        &self,
        rhs: &Self,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<(Self, Self), Error> {
        self.divide_owned::<N, Plain, true, true>(rhs, limits, pool)
    }
    #[inline(always)]
    fn divide_owned<const N: usize, A: Policy, const STORE: bool, const KEEP_REMAINDER: bool>(
        &self,
        rhs: &Self,
        limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<(Self, Self), Error> {
        let (a, b) = (self.words(), rhs.words());
        if b.is_empty() {
            return Err(Error::DivisionByZero);
        }
        limits.check(a.len(), b.len(), 96)?;
        // Skip a leading zero quotient word only if the entire high
        // prefix fits as the first remainder.
        let start = a.len().saturating_sub(b.len());
        let len = start + usize::from(!magnitude(&a[start..], b).is_lt());
        if len == 0 {
            if !KEEP_REMAINDER {
                return Ok((Self::from_i64(0), Self::from_i64(0)));
            }
            let remainder = Digits::assemble::<N, A>(pool, 0, core::iter::empty(), a, limits)?
                .finish::<N, A>(pool, a.len(), 0, self.negative, limits)?;
            return Ok((Self::from_i64(0), remainder));
        }
        let (low, prefix) = a.split_at(len);
        if !STORE && let [divisor] = b {
            let mut carry = u64::from(prefix.first().copied().unwrap_or(0));
            for &digit in low.iter().rev() {
                carry = ((carry << 32) | u64::from(digit)) % u64::from(*divisor);
            }
            return Ok((
                Self::from_i64(0),
                Self {
                    negative: self.negative && carry != 0,
                    digits: Digits::Small([carry as u32, 0]),
                },
            ));
        }
        let mut quotient = if STORE {
            Digits::blank::<N, A>(pool, len, limits)?
        } else {
            Digits::Small([0; 2])
        };
        // A quotient-only operation can keep a short remainder on the stack.
        // Larger scratch buffers follow the same checked allocation path.
        let mut local = [0u32; 32];
        let mut remainder;

        let q = if STORE {
            &mut quotient.buffer()[..len]
        } else {
            &mut []
        };
        let r = if !KEEP_REMAINDER && b.len() <= local.len() {
            remainder = Digits::Small([0; 2]);
            &mut local[..b.len()]
        } else {
            remainder = Digits::blank::<N, A>(pool, b.len(), limits)?;
            &mut remainder.buffer()[..b.len()]
        };
        r[..prefix.len()].copy_from_slice(prefix);
        if let [divisor] = b {
            let divisor = u64::from(*divisor);
            let mut carry = u64::from(r[0]);
            for (&digit, out) in low.iter().zip(q).rev() {
                let window = (carry << 32) | u64::from(digit);
                *out = (window / divisor) as u32;
                carry = window % divisor;
            }
            r[0] = carry as u32;
        } else {
            divide_words::<STORE>(low, b, q, r);
        }
        // The prefix comparison guarantees a nonzero high quotient word
        // whenever a quotient was requested and len was nonzero.
        let quotient = Self {
            negative: STORE && (self.negative ^ rhs.negative),
            digits: quotient,
        };
        let remainder = if KEEP_REMAINDER {
            remainder.finish::<N, A>(pool, b.len(), 0, self.negative, limits)?
        } else {
            if let Digits::Large(v) = remainder {
                pool.put_buffer(v);
            }
            Self::from_i64(0)
        };
        Ok((quotient, remainder))
    }

    // For negative x, the bit pattern is !(|x| - 1). Use sign masks over
    // the common width, correcting only words affected by that decrement.
    #[inline(never)]
    fn bits<const N: usize, A: Policy>(
        &self,
        pool: &mut Buffers<N>,
        rhs: &Self,
        limits: Limits,
        op: impl Fn(u32, u32) -> u32 + Copy,
    ) -> Result<Self, Error> {
        // Equal spans overwrite an initialized block or a matching spare.
        // Only publish it after correcting the signed low prefix.
        let aa = self.words();
        let bb = rhs.words();
        limits.check(aa.len(), bb.len(), 0)?;
        if aa.len() == bb.len()
            && aa.len() > 2
            && (blocks::fits::<A>(aa.len())
                || (N > 0 && pool.len != 0 && pool.free[pool.len - 1].len() == aa.len()))
        {
            let mx = 0u32.wrapping_sub(self.negative as u32);
            let my = 0u32.wrapping_sub(rhs.negative as u32);
            let sign = op(mx, my);
            let write = |v: &mut [u32]| {
                if v.len() < 8 {
                    let (blocks, tail) = v.as_chunks_mut::<4>();
                    let (xs, xt) = aa.as_chunks::<4>();
                    let (ys, yt) = bb.as_chunks::<4>();
                    for ((out, x), y) in blocks.iter_mut().zip(xs).zip(ys) {
                        *out = core::array::from_fn(|i| op(x[i] ^ mx, y[i] ^ my) ^ sign);
                    }
                    for ((dst, &x), &y) in tail.iter_mut().zip(xt).zip(yt) {
                        *dst = op(x ^ mx, y ^ my) ^ sign;
                    }
                } else {
                    for ((dst, &x), &y) in v.iter_mut().zip(aa).zip(bb) {
                        *dst = op(x ^ mx, y ^ my) ^ sign;
                    }
                }
                let (x, bx) = aa[0].overflowing_sub(self.negative as u32);
                let (y, by) = bb[0].overflowing_sub(rhs.negative as u32);
                v[0] = op(x ^ mx, y ^ my) ^ sign;
                if bx || by {
                    Self::borrow_run(v, (aa, mx, bx), (bb, my, by), sign, op);
                }
                v[0] = v[0].wrapping_sub(sign);
                u32::from(sign != 0 && v[0] == 0 && carry_run(&mut v[1..]))
            };
            if blocks::fits::<A>(aa.len()) {
                let n = aa.len();
                if mx == 0 && my == 0 && op(aa[n - 1], bb[n - 1]) == 0 {
                    return Self::trim_logic::<N, A>(pool, Vec::new(), aa, bb, op);
                }
                return Digits::write_block::<N, A>(pool, n, sign != 0, limits, write);
            }
            let carry = write(&mut pool.free[pool.len - 1]);
            let v = pool.take_initialized();
            if carry == 0 && v.last().is_some_and(|&x| x != 0) {
                return Ok(Self {
                    negative: sign != 0,
                    digits: Digits::Large(v),
                });
            }
            return Digits::Large(v).finish::<N, A>(pool, aa.len(), carry, sign != 0, limits);
        }
        let (a, b) = if aa.len() <= bb.len() {
            ((aa, self.negative), (bb, rhs.negative))
        } else {
            ((bb, rhs.negative), (aa, self.negative))
        };
        let (a, left) = a;
        let (b, right) = b;
        let mx = 0u32.wrapping_sub(u32::from(left));
        let my = 0u32.wrapping_sub(u32::from(right));
        let sign = op(mx, my);
        let overlap = a.iter().zip(b).map(|(&x, &y)| op(x ^ mx, y ^ my) ^ sign);
        // With the short operand sign-extended, the rest is either the
        // result sign or a copy of the longer operand after unmasking.
        let n = if op(mx, 0) == op(mx, u32::MAX) {
            a.len()
        } else {
            b.len()
        };

        // Both inputs were budget-checked. The unsigned output width is
        // bounded by the longer input until the final carry is known.
        if n <= 2 {
            // Higher limbs are all sign extension. Encode the low 64 bits
            // in two's complement, then restore the magnitude. A negative
            // result with zero low bits carries into a third limb.
            let low = |words: &[u32], negative: bool| {
                let v = u64::from(word(words, 0)) | (u64::from(word(words, 1)) << 32);
                if negative { v.wrapping_neg() } else { v }
            };
            let x = low(a, left);
            let y = low(b, right);
            let z = u64::from(op(x as u32, y as u32))
                | (u64::from(op((x >> 32) as u32, (y >> 32) as u32)) << 32);
            let negative = sign != 0;
            if negative && z == 0 {
                return Digits::Small([0; 2]).finish::<N, A>(pool, 2, 1, true, limits);
            }
            let mag = if negative { z.wrapping_neg() } else { z };
            if limits.words < 2 && mag > u64::from(u32::MAX) {
                return Err(Error::Limit);
            }
            return Ok(Self {
                digits: Digits::Small([mag as u32, (mag >> 32) as u32]),
                negative,
            });
        }
        let mut heap = Vec::new();
        let mut cached = None;
        let dst = if blocks::fits::<A>(n) {
            if n == a.len() && !(left || right) && op(a[n - 1], b[n - 1]) == 0 {
                return Self::trim_logic::<N, A>(pool, heap, a, &b[..n], op);
            }
            let block = cached.insert(blocks::Lease::acquire::<A>(n)?);
            let out = block.buffer();
            let (prefix, tail) = out.split_at_mut(a.len());
            for (slot, w) in prefix.iter_mut().zip(overlap) {
                *slot = w;
            }
            tail.copy_from_slice(&b[a.len()..n]);
            out
        } else {
            heap = pool.take_initialized();
            if heap.len() == n {
                let (prefix, tail) = heap.split_at_mut(a.len());
                for (out, w) in prefix.iter_mut().zip(overlap) {
                    *out = w;
                }
                tail.copy_from_slice(&b[a.len()..n]);
            } else {
                heap.clear();
                if heap.capacity() < n {
                    if n == a.len() && !(left || right) && op(a[n - 1], b[n - 1]) == 0 {
                        return Self::trim_logic::<N, A>(pool, heap, a, &b[..n], op);
                    }
                    heap.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
                }
                heap.extend(overlap);
                heap.extend_from_slice(&b[a.len()..n]);
            }
            heap.as_mut_slice()
        };
        if let Some(low) = dst.first_mut() {
            let (x, bx) = word(a, 0).overflowing_sub(u32::from(left));
            let (y, by) = b[0].overflowing_sub(u32::from(right));
            *low = op(x ^ mx, y ^ my) ^ sign;
            if bx || by {
                Self::borrow_run(dst, (a, mx, bx), (b, my, by), sign, op);
            }
        }
        let negative = sign != 0;
        let carry = negative
            && if let Some((low, rest)) = dst.split_first_mut() {
                *low = low.wrapping_add(1);
                *low == 0 && carry_run(rest)
            } else {
                true
            };
        let full = !carry && dst[n - 1] != 0;
        if let Some(lease) = cached {
            if full {
                return Ok(Self {
                    negative,
                    digits: Digits::Block(lease),
                });
            }
            return Digits::Block(lease).finish::<N, A>(
                pool,
                n,
                u32::from(carry),
                negative,
                limits,
            );
        }
        if full {
            return Ok(Self {
                negative,
                digits: Digits::Large(heap),
            });
        }
        Digits::Large(heap).finish::<N, A>(pool, n, u32::from(carry), negative, limits)
    }

    #[inline(never)]
    fn borrow_run(
        dst: &mut [u32],
        x: (&[u32], u32, bool),
        y: (&[u32], u32, bool),
        sign: u32,
        op: impl Fn(u32, u32) -> u32,
    ) {
        // A negative operand contributes zero until its first nonzero word.
        let stop = |(a, _, borrow): (&[u32], u32, bool)| {
            if borrow {
                let words = &a[..a.len().min(dst.len())];
                // Skip complete zero blocks, then locate the first nonzero limb.
                let mut offset = 0;
                for block in words.chunks_exact(8) {
                    if block != [0; 8] {
                        break;
                    }
                    offset += 8;
                }
                words[offset..]
                    .iter()
                    .position(|&v| v != 0)
                    .map_or(dst.len(), |i| offset + i)
            } else {
                0
            }
        };
        let (p, q) = (stop(x), stop(y));
        let ((a, _, _), (b, mask, _), start, end) =
            if p >= q { (x, y, q, p) } else { (y, x, p, q) };
        let n = dst.len();
        if start > 0 {
            dst[1..start.min(n)].fill(sign);
            if start >= n {
                return;
            }
            if start == end {
                dst[start] = op(a[start].wrapping_neg(), b[start].wrapping_neg()) ^ sign;
                return;
            }
            dst[start] = op(0, b[start].wrapping_neg()) ^ sign;
        }
        let from = start + 1;
        let to = end.min(n);
        for (d, &v) in dst[from..to].iter_mut().zip(b.iter().skip(from)) {
            *d = op(0, v ^ mask) ^ sign;
        }
        if b.len() < to {
            dst[b.len().max(from)..to].fill(op(0, mask) ^ sign);
        }
        if end < n {
            dst[end] = op(a[end].wrapping_neg(), word(b, end) ^ mask) ^ sign;
        }
    }

    // High zeros cannot be affected by a borrow on unsigned inputs.
    #[inline(never)]
    fn trim_logic<const N: usize, A: Policy>(
        pool: &mut Buffers<N>,
        mut v: Vec<u32>,
        a: &[u32],
        b: &[u32],
        op: impl Fn(u32, u32) -> u32,
    ) -> Result<Self, Error> {
        // The top word was already checked. The low two always fit inline.
        let mut end = a.len() - 1;
        // Skip only complete zero blocks above the two inline words.
        if end >= 18 {
            let (x, y) = (&a[2..end], &b[2..end]);
            for (xs, ys) in x.rchunks_exact(16).zip(y.rchunks_exact(16)) {
                let occupied = (0..16).fold(0, |acc, i| acc | op(xs[i], ys[i]));
                if occupied != 0 {
                    break;
                }
                end -= 16;
            }
        }
        let len = a[2..end]
            .iter()
            .zip(&b[2..end])
            .rposition(|(&x, &y)| op(x, y) != 0)
            .map_or(2, |i| i + 3);
        let digits = if len <= 2 {
            if v.capacity() != 0 {
                pool.put_buffer(v);
            }
            Digits::Small([op(a[0], b[0]), op(a[1], b[1])])
        } else if blocks::fits::<A>(len) {
            return blocks::finish::<A>(len, false, |out| {
                for ((dst, &x), &y) in out.iter_mut().zip(a).zip(b) {
                    *dst = op(x, y);
                }
                len
            });
        } else {
            v.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
            v.extend(a[..len].iter().zip(&b[..len]).map(|(&x, &y)| op(x, y)));
            Digits::Large(v)
        };
        Ok(Self {
            negative: false,
            digits,
        })
    }

    /// Store a bitwise result, reusing the destination allocation when possible.
    #[inline]
    pub fn logic_into<const N: usize>(
        &self,
        kind: Logic,
        rhs: &Self,
        result: &mut Self,
        spare: &mut Buffers<N>,
        limits: Limits,
    ) -> Result<(), Error> {
        if let (Digits::Small(x), Digits::Small(y)) = (&self.digits, &rhs.digits) {
            limits.check(self.words().len(), rhs.words().len(), 0)?;
            let signed = |w: &[u32; 2], neg: bool| {
                let x = i128::from(w[0]) | (i128::from(w[1]) << 32);
                if neg { -x } else { x }
            };
            let x = signed(x, self.negative);
            let y = signed(y, rhs.negative);
            let z = match kind {
                Logic::And => x & y,
                Logic::Or => x | y,
                Logic::Xor => x ^ y,
            };
            let m = z.unsigned_abs();
            if m <= u128::from(u64::MAX) {
                if limits.words < 2 && m > u128::from(u32::MAX) {
                    return Err(Error::Limit);
                }
                let next = Self {
                    negative: z < 0,
                    digits: Digits::Small([m as u32, (m >> 32) as u32]),
                };
                spare.recycle(core::mem::replace(result, next));
                return Ok(());
            }
        }
        match kind {
            Logic::And => self.write_logic(Binary::And, rhs, result, spare, limits, |x, y| x & y),
            Logic::Or => self.write_logic(Binary::Or, rhs, result, spare, limits, |x, y| x | y),
            Logic::Xor => self.write_logic(Binary::Xor, rhs, result, spare, limits, |x, y| x ^ y),
        }
    }

    #[inline]
    fn write_logic<const N: usize>(
        &self,
        kind: Binary,
        rhs: &Self,
        result: &mut Self,
        spare: &mut Buffers<N>,
        limits: Limits,
        op: impl Fn(u32, u32) -> u32,
    ) -> Result<(), Error> {
        let (a, b) = if self.words().len() <= rhs.words().len() {
            (self, rhs)
        } else {
            (rhs, self)
        };
        let (mut left, mut right) = (a.negative, b.negative);
        let (a, b) = (a.words(), b.words());
        let mx = 0u32.wrapping_sub(u32::from(left));
        let my = 0u32.wrapping_sub(u32::from(right));
        let sign = op(mx, my);
        // With the short operand sign-extended, the rest is either the
        // result sign or a copy of the longer operand after unmasking.
        let n = if op(mx, 0) == op(mx, u32::MAX) {
            a.len()
        } else {
            b.len()
        };
        limits.check(a.len(), b.len(), 0)?;
        if n <= 2 {
            let low = |x: &[u32], neg: bool| {
                let value = u64::from(word(x, 0)) | (u64::from(word(x, 1)) << 32);
                if neg { value.wrapping_neg() } else { value }
            };
            let x = low(a, left);
            let y = low(b, right);
            let bits = u64::from(op(x as u32, y as u32))
                | (u64::from(op((x >> 32) as u32, (y >> 32) as u32)) << 32);
            if sign == 0 || bits != 0 {
                let mag = if sign == 0 { bits } else { bits.wrapping_neg() };
                if limits.words < 2 && mag > u64::from(u32::MAX) {
                    return Err(Error::Limit);
                }
                let next = Self {
                    digits: Digits::Small([mag as u32, (mag >> 32) as u32]),
                    negative: sign != 0,
                };
                spare.recycle(core::mem::replace(result, next));
                return Ok(());
            }
        }
        let capacity = n + usize::from(sign != 0);
        if n <= 2 || capacity > limits.words || capacity > isize::MAX as usize / size_of::<u32>() {
            let next = self.binary_in(kind, rhs, limits, spare)?;
            spare.recycle(core::mem::replace(result, next));
            return Ok(());
        }
        let v = match &mut result.digits {
            Digits::Large(v) => {
                if v.capacity() < capacity {
                    v.try_reserve_exact(capacity - v.len())
                        .map_err(|_| Error::Allocation)?;
                }
                v
            }
            Digits::Small(_) | Digits::Shared(_) | Digits::Block(_) => {
                let mut buf = spare.take();
                buf.try_reserve_exact(capacity)
                    .map_err(|_| Error::Allocation)?;
                result.digits = Digits::Large(buf);
                let Digits::Large(v) = &mut result.digits else {
                    unreachable!()
                };
                v
            }
        };
        if v.len() != n {
            v.resize(n, 0);
        }
        // Keep the main loop contiguous. A four-word block in the tail
        // leaves at most three scalar words before sign correction.
        let bulk = a.len() & !7;
        let (out, rest) = v[..a.len()].split_at_mut(bulk);
        let (xs, xr) = a.split_at(bulk);
        let (ys, yr) = b[..a.len()].split_at(bulk);
        for ((slot, &x), &y) in out.iter_mut().zip(xs).zip(ys) {
            *slot = op(x ^ mx, y ^ my) ^ sign;
        }
        let (out, rem) = rest.as_chunks_mut::<4>();
        let (xs, xr) = xr.as_chunks::<4>();
        let (ys, yr) = yr.as_chunks::<4>();
        for ((slot, x), y) in out.iter_mut().zip(xs).zip(ys) {
            *slot = core::array::from_fn(|i| op(x[i] ^ mx, y[i] ^ my) ^ sign);
        }
        for ((slot, &x), &y) in rem.iter_mut().zip(xr).zip(yr) {
            *slot = op(x ^ mx, y ^ my) ^ sign;
        }
        if n > a.len() {
            v[a.len()..].copy_from_slice(&b[a.len()..n]);
        }
        let dst = v.as_mut_slice();
        let negative = sign != 0;
        let mut carry = negative;
        if left || right {
            // Only the low word needs sign correction unless a borrow or
            // carry reaches higher words. The short magnitude may be zero.
            let (x, bx) = word(a, 0).overflowing_sub(u32::from(left));
            let (y, by) = b[0].overflowing_sub(u32::from(right));
            let value = op(x ^ mx, y ^ my) ^ sign;
            (dst[0], carry) = value.overflowing_add(u32::from(carry));
            (left, right) = (bx, by);
            if left || right || carry {
                for (i, slot) in dst.iter_mut().enumerate().skip(1) {
                    let (x, bx) = word(a, i).overflowing_sub(u32::from(left));
                    let (y, by) = b[i].overflowing_sub(u32::from(right));
                    let value = op(x ^ mx, y ^ my) ^ sign;
                    (*slot, carry) = value.overflowing_add(u32::from(carry));
                    (left, right) = (bx, by);
                    if !left && !right && !carry {
                        break;
                    }
                }
            }
        }
        if carry {
            v.push(1);
        }
        while v.last() == Some(&0) {
            v.pop();
        }
        result.negative = negative && !v.is_empty();
        if v.len() <= 2 {
            let small = Digits::Small([word(v, 0), word(v, 1)]);
            spare.recycle(Self {
                digits: core::mem::replace(&mut result.digits, small),
                negative: false,
            });
        }
        Ok(())
    }

    /// Write the bitwise complement into a reusable, independently owned result.
    /// Budget and allocation errors leave the previous result unchanged.
    pub fn complement_into(&self, dst: &mut Self, limits: Limits) -> Result<(), Error> {
        let a = self.words();
        limits.check(a.len(), 1, 0)?;
        let n = a.len();
        if n == 0 {
            *dst = Self::from_i64(-1);
            return Ok(());
        }
        // Check for a new high word before changing the destination.
        let extra =
            !self.negative && a[n - 1] == u32::MAX && a[..n - 1].iter().all(|&x| x == u32::MAX);
        let len = n + usize::from(extra);
        if len > limits.words {
            return Err(Error::Limit);
        }
        if len <= 2 {
            let v = u64::from(a[0]) | (u64::from(word(a, 1)) << 32);
            let r = if self.negative { v - 1 } else { v + 1 };
            *dst = Self {
                negative: !self.negative,
                digits: Digits::Small([r as u32, (r >> 32) as u32]),
            };
            return Ok(());
        }
        if let Digits::Large(v) = &mut dst.digits {
            let carry = if v.len() == n && !extra {
                let (low, more) = if self.negative {
                    a[0].overflowing_sub(1)
                } else {
                    a[0].overflowing_add(1)
                };
                v[0] = low;
                v[1..].copy_from_slice(&a[1..]);
                more && propagate(&mut v[1..], !self.negative)
            } else {
                v.try_reserve_exact(len.saturating_sub(v.len()))
                    .map_err(|_| Error::Allocation)?;
                v.clear();
                v.extend_from_slice(a);
                propagate(v, !self.negative)
            };
            if carry {
                v.push(1);
            }
            if v.last() == Some(&0) {
                v.pop();
            }
            if v.len() == 2 {
                dst.digits = Digits::Small([v[0], v[1]]);
            }
            dst.negative = !self.negative;
        } else {
            *dst = self.unary(Unary::BitNot, limits)?;
        }
        Ok(())
    }

    // The destination spans the normalized left shift, including any carry.
    #[inline(always)]
    fn write_left(dst: &mut [u32], src: &[u32], skip: usize, bits: u32, high: u32) {
        let (zeros, output) = dst.split_at_mut(skip);
        zeros.fill(0);
        debug_assert_ne!(bits, 0);
        output[0] = src[0] << bits;
        for (slot, w) in output[1..].iter_mut().zip(src.windows(2)) {
            *slot = (w[0] >> (32 - bits)) | (w[1] << bits);
        }
        if high != 0 {
            output[src.len()] = high;
        }
    }

    // Rounding may carry beyond the output only for whole-word shifts.
    #[inline(always)]
    fn write_right(dst: &mut [u32], a: &[u32], skip: usize, bits: u32, negative: bool) -> bool {
        let src = &a[skip..];
        if bits == 0 {
            dst.copy_from_slice(src);
        } else {
            for (slot, w) in dst.iter_mut().zip(src.windows(2)) {
                *slot = (w[0] >> bits) | (w[1] << (32 - bits));
            }
            dst[src.len() - 1] = src[src.len() - 1] >> bits;
        }
        negative
            && (src[0] & ((1 << bits) - 1) != 0 || a[..skip].iter().any(|&x| x != 0))
            && propagate(dst, true)
    }

    /// Shift into an owned destination. A negative count reverses direction.
    /// All fallible checks precede mutation of the previous result.
    pub fn shift_into(
        &self,
        count: &Self,
        left: bool,
        dst: &mut Self,
        limits: Limits,
    ) -> Result<(), Error> {
        let a = self.words();
        let c = count.words();
        let left = left ^ count.negative;
        let whole = (u64::from(word(c, 1)) << 27) | u64::from(word(c, 0) >> 5);
        if let Some(value) = self.shift_inline(count, left, limits)? {
            *dst = value;
            return Ok(());
        }
        let fallback = || {
            limits.check(a.len(), c.len(), 0)?;
            self.shift::<0, Plain>(&mut Buffers::<0>::new(0), count, left, limits)
        };
        if a.len() <= 2
            || c.len() > 2
            || whole > usize::MAX as u64
            || (!left && whole >= (a.len() - 2) as u64)
        {
            *dst = fallback()?;
            return Ok(());
        }
        let Digits::Large(v) = &mut dst.digits else {
            *dst = fallback()?;
            return Ok(());
        };
        let skip = whole as usize;
        let bits = word(c, 0) & 31;
        let src = if left { a } else { &a[skip..] };
        let n = if left {
            a.len().checked_add(skip).ok_or(Error::Limit)?
        } else {
            a.len()
        };
        limits.check(n, c.len(), 0)?;
        if bits == 0 && left {
            if n > isize::MAX as usize / size_of::<u32>() {
                return Err(Error::Limit);
            }
            v.try_reserve_exact(n.saturating_sub(v.len()))
                .map_err(|_| Error::Allocation)?;
            v.clear();
            v.resize(skip, 0);
            v.extend_from_slice(a);
            dst.negative = self.negative;
            return Ok(());
        }
        let top = src[src.len() - 1];
        if !left && bits != 0 {
            // A partial right shift leaves at least one spare high bit.
            // Rounding up cannot extend the source width.
            let len = src.len();
            if v.len() != len {
                v.try_reserve_exact(len.saturating_sub(v.len()))
                    .map_err(|_| Error::Allocation)?;
                v.resize(len, 0);
            }
            let carry = Self::write_right(v, a, skip, bits, self.negative);
            debug_assert!(!carry);
            if v[len - 1] == 0 {
                v.pop();
                if v.len() == 2 {
                    dst.digits = Digits::Small([v[0], v[1]]);
                }
            }
            dst.negative = self.negative;
            return Ok(());
        }
        if left {
            let high = top >> (32 - bits);
            let len = n.checked_add(usize::from(high != 0)).ok_or(Error::Limit)?;
            if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
                return Err(Error::Limit);
            }
            if v.len() != len {
                v.try_reserve_exact(len.saturating_sub(v.len()))
                    .map_err(|_| Error::Allocation)?;
                v.resize(len, 0);
            }
            Self::write_left(v, src, skip, bits, high);
        } else {
            // Whole-word right shifts can carry only when at least one word
            // was removed. The input bound therefore covers the extra word.
            let round = self.negative && a[..skip].iter().any(|&x| x != 0);
            let carry = round && src.iter().all(|&x| x == u32::MAX);
            let len = src.len() + usize::from(carry);
            v.try_reserve_exact(len.saturating_sub(v.len()))
                .map_err(|_| Error::Allocation)?;
            v.clear();
            v.extend_from_slice(src);
            if round && propagate(v, true) {
                v.push(1);
            }
        }
        dst.negative = self.negative;
        Ok(())
    }

    #[inline(always)]
    fn shift_inline(
        &self,
        count: &Self,
        left: bool,
        limits: Limits,
    ) -> Result<Option<Self>, Error> {
        if let (Digits::Small(x), Digits::Small([bits, 0])) = (&self.digits, &count.digits)
            && *bits < 64
        {
            let mag = inline_magnitude(x);
            let shift = *bits;
            let len = usize::from(x[1] != 0) + usize::from(mag != 0);
            let count_len = usize::from(shift != 0);
            if mag == 0 {
                limits.check(0, count_len, 0)?;
                return Ok(Some(Self::from_i64(0)));
            }
            if !left || shift <= mag.leading_zeros() {
                let y = if left {
                    limits.check(len + (shift >> 5) as usize, count_len, 0)?;
                    mag << shift
                } else {
                    limits.check(len, count_len, 0)?;
                    // Round up the magnitude without overflowing at u64::MAX.
                    let adjust = u64::from(self.negative);
                    ((mag - adjust) >> shift) + adjust
                };
                if limits.words < 2 && y > u64::from(u32::MAX) {
                    return Err(Error::Limit);
                }
                return Ok(Some(Self {
                    negative: self.negative && y != 0,
                    digits: Digits::Small([y as u32, (y >> 32) as u32]),
                }));
            }
        }
        Ok(None)
    }

    // Resolve inline results without touching a spare or a host block.
    #[inline(always)]
    fn shift<const N: usize, A: Policy>(
        &self,
        pool: &mut Buffers<N>,
        count: &Self,
        left: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        if let Some(value) = self.shift_inline(count, left, limits)? {
            return Ok(value);
        }
        if N == 0 {
            self.shift_owned::<A>(count, left, limits)
        } else {
            self.shift_words::<N, A>(pool, count, left, limits)
        }
    }

    #[inline(never)]
    fn shift_owned<A: Policy>(
        &self,
        count: &Self,
        left: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        self.shift_words::<0, A>(&mut Buffers::<0>::new(0), count, left, limits)
    }

    #[inline(always)]
    fn shift_words<const N: usize, A: Policy>(
        &self,
        pool: &mut Buffers<N>,
        count: &Self,
        left: bool,
        limits: Limits,
    ) -> Result<Self, Error> {
        let a = self.words();
        let c = count.words();
        if a.is_empty() {
            limits.check(0, c.len(), 0)?;
            return Ok(Self::from_i64(0));
        }
        let bits = word(c, 0) & 31;
        let whole = (u64::from(word(c, 1)) << 27) | u64::from(word(c, 0) >> 5);
        if c.len() > 2 || whole > usize::MAX as u64 || (!left && whole >= a.len() as u64) {
            limits.check(a.len(), c.len(), 0)?;
            return if left {
                Err(Error::Limit)
            } else {
                Ok(Self::from_i64(if self.negative { -1 } else { 0 }))
            };
        }
        let skip = whole as usize;
        if !left {
            limits.check(a.len(), c.len(), 0)?;
        }
        if left {
            let n = a.len().checked_add(skip).ok_or(Error::Limit)?;
            limits.check(n, c.len(), 0)?;
            let high = if bits == 0 {
                0
            } else {
                a[a.len() - 1] >> (32 - bits)
            };
            let len = n.checked_add(usize::from(high != 0)).ok_or(Error::Limit)?;
            if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
                return Err(Error::Limit);
            }
            // All left shifts that fit inline returned from shift_inline.
            debug_assert!(len > 2);
            if blocks::fits::<A>(len) {
                return blocks::finish::<A>(len, self.negative, |out| {
                    if bits == 0 {
                        out[..skip].fill(0);
                        out[skip..].copy_from_slice(a);
                    } else {
                        Self::write_left(out, a, skip, bits, high);
                    }
                    len
                });
            }
            if N > 0 && pool.len > 0 && pool.free[pool.len - 1].len() == len {
                let v = &mut pool.free[pool.len - 1];
                if bits == 0 {
                    // Clear one fixed-size prefix when it covers the padding.
                    // The suffix copy overwrites any overlap with live limbs.
                    if skip <= 4
                        && let Some(prefix) = v.first_chunk_mut::<4>()
                    {
                        *prefix = [0; 4];
                    } else {
                        v[..skip].fill(0);
                    }
                    let dst = &mut v[skip..];
                    if (2..=4).contains(&a.len()) {
                        dst[..2].copy_from_slice(&a[..2]);
                        dst[a.len() - 2..].copy_from_slice(&a[a.len() - 2..]);
                    } else {
                        dst.copy_from_slice(a);
                    }
                } else {
                    Self::write_left(v, a, skip, bits, high);
                }
                return Ok(Self {
                    negative: self.negative,
                    digits: Digits::Large(pool.take_initialized()),
                });
            }
            let mut out = pool.take();
            out.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
            if bits == 0 {
                out.resize(skip, 0);
                out.extend_from_slice(a);
            } else {
                out.resize(len, 0);
                Self::write_left(&mut out, a, skip, bits, high);
            }
            return Ok(Self {
                digits: Digits::Large(out),
                negative: self.negative,
            });
        }
        let upper = &a[skip..];
        let n = upper.len();
        // A large input can shrink to the inline representation. Round the
        // unsigned magnitude up for negative values with discarded bits.
        if n <= 2 {
            let retained = u64::from(upper[0]) | (u64::from(word(upper, 1)) << 32);
            let round = self.negative
                && (upper[0] & ((1 << bits) - 1) != 0 || a[..skip].iter().any(|&x| x != 0));
            let (magnitude, carry) = (retained >> bits).overflowing_add(u64::from(round));
            if carry {
                // All 64 retained bits were set. Rounding now requires a third word.
                return Digits::Small([0; 2]).finish::<N, A>(pool, 2, 1, true, limits);
            }
            return Ok(Self {
                digits: Digits::Small([magnitude as u32, (magnitude >> 32) as u32]),
                negative: self.negative && magnitude != 0,
            });
        }
        if blocks::fits::<A>(n) {
            return Digits::write_block::<N, A>(pool, n, self.negative, limits, |out| {
                u32::from(Self::write_right(out, a, skip, bits, self.negative))
            });
        }
        if N > 0 && pool.len > 0 && pool.free[pool.len - 1].len() == n {
            let v = &mut pool.free[pool.len - 1];
            let carry = Self::write_right(v, a, skip, bits, self.negative);
            let normalized = !carry && v[n - 1] != 0;
            let digits = Digits::Large(pool.take_initialized());
            if normalized {
                return Ok(Self {
                    negative: self.negative,
                    digits,
                });
            }
            return digits.finish::<N, A>(pool, n, u32::from(carry), self.negative, limits);
        }
        let mut out = if bits == 0 {
            Digits::assemble::<N, A>(pool, 0, core::iter::empty(), upper, limits)?
        } else {
            let middle = upper
                .windows(2)
                .map(|w| (w[0] >> bits) | (w[1] << (32 - bits)));
            Digits::assemble::<N, A>(pool, 0, middle, &[upper[n - 1] >> bits], limits)?
        };
        // Arithmetic right shift rounds a negative value toward minus infinity.
        let round = self.negative
            && (upper[0] & ((1 << bits) - 1) != 0 || a[..skip].iter().any(|&x| x != 0));
        if !round && upper[n - 1] >> bits != 0 {
            return Ok(Self {
                digits: out,
                negative: self.negative,
            });
        }
        let carry = round && propagate(&mut out.buffer()[..n], true);
        out.finish::<N, A>(pool, n, u32::from(carry), self.negative, limits)
    }
}
