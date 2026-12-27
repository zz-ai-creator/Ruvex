use super::blocks::{self, Cached, Plain, Policy};
use super::{BigInt, Buffers, Digits, Error, Limits, inline_magnitude, multiply_words};
use alloc::vec::Vec;

// One read-only row per position within a word. All powers with the
// same high word share suffixes. 16 KiB cover bit indices 64..=4095
// without allocating a result vector or charging the recycling pool.
const ROW: usize = 128;
static SINGLE_BITS: [[u32; ROW]; 32] = {
    let mut table = [[0; ROW]; 32];
    let mut i = 0;
    while i < 32 {
        table[i][ROW - 1] = 1 << i;
        i += 1;
    }
    table
};

#[inline]
fn shared_bit(bit: u64) -> &'static [u32] {
    &SINGLE_BITS[(bit & 31) as usize][ROW - 1 - (bit >> 5) as usize..]
}

#[inline]
fn check_bit(bit: u64, limits: Limits) -> Result<(), Error> {
    let zeros = bit >> 5;
    if zeros >= limits.words as u64 || zeros > limits.work {
        return Err(Error::Limit);
    }
    Ok(())
}

#[inline(always)]
fn single_bit<const N: usize>(
    bit: u64,
    limits: Limits,
    pool: &mut Buffers<N>,
) -> Result<Digits, Error> {
    check_bit(bit, limits)?;
    if bit < 64 {
        let value = 1u64 << bit;
        Ok(Digits::Small([value as u32, (value >> 32) as u32]))
    } else if bit < (ROW as u64) << 5 {
        Ok(Digits::Shared(shared_bit(bit)))
    } else {
        let len = (bit >> 5) as usize + 1;
        let mut words = power_buffer(len, pool)?;
        words.resize(len - 1, 0);
        words.push(1 << (bit & 31));
        Ok(Digits::Large(words))
    }
}

impl BigInt {
    // Keep the active allocation in place for direct results of the same
    // storage class. Other cases produce a new value before replacing it.
    #[inline(always)]
    pub(super) fn power_into<const N: usize>(
        &self,
        exponent: &Self,
        limits: Limits,
        dst: &mut Self,
        pool: &mut Buffers<N>,
    ) -> Result<(), Error> {
        if !exponent.negative
            && let [n] = exponent.words()
        {
            if *n == 1 {
                limits.check(self.words().len(), 1, 0)?;
                match (&self.digits, &mut dst.digits) {
                    (Digits::Small(src), Digits::Small(out)) => {
                        *out = *src;
                        dst.negative = self.negative;
                        return Ok(());
                    }
                    (Digits::Large(src), Digits::Large(out)) if src.len() <= out.capacity() => {
                        out.clear();
                        out.extend_from_slice(src);
                        dst.negative = self.negative;
                        return Ok(());
                    }
                    _ => (),
                }
            } else if let Digits::Small(pair) = &self.digits
                && inline_magnitude(pair).is_power_of_two()
            {
                let bit = u64::from(inline_magnitude(pair).trailing_zeros()) * u64::from(*n);
                let mut remaining = limits;
                remaining.spend(self.words().len(), 1, 0)?;
                check_bit(bit, remaining)?;
                let len = (bit >> 5) as usize + 1;
                match &mut dst.digits {
                    Digits::Large(out) if len > 2 && len <= out.capacity() => {
                        out.clear();
                        out.resize(len, 0);
                        out[len - 1] = 1 << (bit & 31);
                    }
                    Digits::Shared(out) if (3..=ROW).contains(&len) => {
                        *out = shared_bit(bit);
                    }
                    _ => {
                        let digits = single_bit(bit, remaining, pool)?;
                        dst.replace_power_digits(digits, pool);
                    }
                }
                dst.negative = self.negative && n & 1 != 0;
                return Ok(());
            }
        }
        let next = self.compute_power::<N, Plain>(exponent, limits, pool, Some(dst))?;
        dst.replace_power_digits(next.digits, pool);
        dst.negative = next.negative;
        Ok(())
    }

    // A small overwrite replaces both limbs, even for zero. Recycle only
    // owned storage displaced after a successful computation.
    #[inline(always)]
    fn replace_power_digits<const N: usize>(&mut self, digits: Digits, pool: &mut Buffers<N>) {
        match (&mut self.digits, digits) {
            (Digits::Small(out), Digits::Small(pair)) => *out = pair,
            (slot, digits) => {
                if let Digits::Large(words) = core::mem::replace(slot, digits) {
                    pool.put_buffer(words);
                }
            }
        }
    }

    /// Produce an independent result using a host pool for short magnitudes.
    /// Results remain ordinary integers and can outlive the creating thread.
    /// This uses the same signed arithmetic and budgets as `Binary::Pow`.
    /// Only final short allocations use the policy. Inline and shared storage,
    /// scratch buffers and larger outputs keep their usual ownership.
    #[inline(always)]
    pub fn power_with<A: super::BlockStorage>(
        &self,
        exponent: &Self,
        limits: Limits,
    ) -> Result<Self, Error> {
        self.compute_power::<0, Cached<A>>(exponent, limits, &mut Buffers::<0>::new(0), None)
    }

    #[inline(always)]
    pub(super) fn compute_power<const N: usize, A: Policy>(
        &self,
        exponent: &Self,
        mut limits: Limits,
        pool: &mut Buffers<N>,
        dst: Option<&mut Self>,
    ) -> Result<Self, Error> {
        let (base, exp) = (self.words(), exponent.words());
        limits.spend(base.len(), exp.len(), 0)?;
        if exponent.negative {
            return Err(Error::NegativeExponent);
        }
        if exp.is_empty() {
            // Even 0 ** 0 needs a word for the result.
            return if limits.words == 0 {
                Err(Error::Limit)
            } else {
                Ok(Self::from_i64(1))
            };
        }
        if exp == [1] {
            // The input budget covers the normalized magnitude.
            let digits = match &self.digits {
                Digits::Small(pair) => Digits::Small(*pair),
                Digits::Shared(words) => Digits::Shared(words),
                Digits::Large(_) | Digits::Block(_) => {
                    let src = base;
                    if blocks::fits::<A>(src.len()) {
                        return blocks::finish::<A>(src.len(), self.negative, |out| {
                            out.copy_from_slice(src);
                            src.len()
                        });
                    }
                    let mut words = power_buffer(src.len(), pool)?;
                    words.extend_from_slice(src);
                    Digits::Large(words)
                }
            };
            return Ok(Self {
                negative: self.negative,
                digits,
            });
        }
        let Some((&high, lower)) = base.split_last() else {
            return Ok(Self::from_i64(0));
        };
        let negative = self.negative && exp[0] & 1 != 0;
        if let (Digits::Small(pair), [n]) = (&self.digits, exp) {
            let x = inline_magnitude(pair);
            let high_bit = u64::from(x.ilog2());
            if x.is_power_of_two() {
                // At most 63 * u32::MAX bits. Check before narrowing.
                let bit = high_bit * u64::from(*n);
                let digits = single_bit(bit, limits, pool)?;
                return Ok(Self { negative, digits });
            }
            // If even the upper bit bound fits a limb, every intermediate
            // product costs exactly four work units. Charge them together.
            let upper_bits = (high_bit + 1) * u64::from(*n);
            if upper_bits <= 32 {
                let products = n.ilog2() + n.count_ones() - 1;
                if 4 * u64::from(products) > limits.work {
                    return Err(Error::Limit);
                }
                return Ok(Self {
                    negative,
                    digits: Digits::Small([high.pow(*n), 0]),
                });
            }
            // Up to four words, one machine calculation replaces independent
            // intermediate results. Each product costs at most 1 + 4 + 4 + 16.
            // A tight budget still takes the exact per-product path below.
            if upper_bits <= 128 && limits.words >= 4 {
                let products = n.ilog2() + n.count_ones() - 1;
                if 25 * u64::from(products) <= limits.work {
                    let mag = u128::from(x).pow(*n);
                    let pair = [mag as u32, (mag >> 32) as u32];
                    let digits = if mag <= u128::from(u64::MAX) {
                        Digits::Small(pair)
                    } else {
                        let len = 3 + usize::from(mag >> 96 != 0);
                        let limbs = [pair[0], pair[1], (mag >> 64) as u32, (mag >> 96) as u32];
                        return finish_words::<N, A>(
                            len,
                            negative,
                            pool,
                            dst,
                            &mut Vec::new(),
                            |out| {
                                out.copy_from_slice(&limbs[..len]);
                                len
                            },
                        );
                    };
                    return Ok(Self { negative, digits });
                }
            }
            if (high_bit * u64::from(*n)) >> 5 >= limits.words as u64 {
                return Err(Error::Limit);
            }
            return self.pow_products::<N, A>(u128::from(*n), limits, pool, dst);
        }
        if base == [1] {
            return Ok(Self::from_i64(if negative { -1 } else { 1 }));
        }

        // |base| >= 2. Its highest set bit gives a lower bound on the
        // result's highest bit. Reject impossible sizes before allocating.
        // Each accepted prefix fits in usize::BITS + 5 bits.
        let max_bits = (limits.words as u128) << 5;
        let mut n = 0u128;
        for &limb in exp.iter().rev() {
            n = (n << 32) | u128::from(limb);
            if n >= max_bits {
                return Err(Error::Limit);
            }
        }
        let high_bit = ((lower.len() as u128) << 5) + u128::from(high.ilog2());
        let bit = high_bit.checked_mul(n).ok_or(Error::Limit)?;
        if bit >= max_bits {
            return Err(Error::Limit);
        }
        if high.is_power_of_two() && lower.iter().all(|&v| v == 0) {
            let bit = u64::try_from(bit).map_err(|_| Error::Limit)?;
            let digits = single_bit(bit, limits, pool)?;
            return Ok(Self { negative, digits });
        }

        self.pow_products::<N, A>(n, limits, pool, dst)
    }

    fn pow_products<const N: usize, A: Policy>(
        &self,
        n: u128,
        mut limits: Limits,
        pool: &mut Buffers<N>,
        dst: Option<&mut Self>,
    ) -> Result<Self, Error> {
        // The accumulator is the magnitude of the exponent prefix. Every
        // bit adds a square and every set bit adds a multiply by the base.
        // Only the last operation can publish a signed value.
        let base = self.words();
        if n == 2 {
            limits.spend(base.len(), base.len(), 1)?;
            return last_square::<N, A>(base, limits, pool, dst, &mut Vec::new());
        }
        let mut banks = [Scratch::default(), Scratch::default()];
        let result = (|| {
            let [mut active, mut idle] = banks.each_mut();
            let mut input = base;
            let max = limits.words.min(MAX_WORDS);
            // An even exponent ends in a square, an odd exponent in a
            // multiply. Leave just that operation for the result buffer.
            let odd = n & 1 != 0;
            for bit in (u32::from(!odd)..n.ilog2()).rev() {
                limits.spend(input.len(), input.len(), 1)?;
                let size = square_len(input, limits)?;
                square_words(input, idle.space(size, pool)?);
                (active, idle) = (idle, active);
                input = active.words(size);
                if bit != 0 && n >> bit & 1 != 0 {
                    limits.spend(input.len(), base.len(), 1)?;
                    let size = idle.product(base, input, max, pool)?;
                    (active, idle) = (idle, active);
                    input = active.words(size);
                }
            }
            // Finish the final operation in the destination once its size
            // and the remaining work budget permit an infallible write.
            if odd {
                limits.spend(input.len(), base.len(), 1)?;
                last_product::<N, A>(base, input, self.negative, max, pool, dst, idle)
            } else {
                limits.spend(input.len(), input.len(), 1)?;
                last_square::<N, A>(input, limits, pool, dst, &mut idle.heap)
            }
        })();
        for bank in &mut banks {
            bank.recycle(pool);
        }
        result
    }
}

// Cap inline scratch at 128 bytes per bank. Grow only after
// charging the actual intermediate product, never from an exponent estimate.
const LOCAL: usize = 32;
#[derive(Default)]
struct Scratch {
    local: [u32; LOCAL],
    heap: Vec<u32>,
}
impl Scratch {
    fn recycle<const N: usize>(&mut self, pool: &mut Buffers<N>) {
        if self.heap.capacity() != 0 {
            pool.put_buffer(core::mem::take(&mut self.heap));
        }
    }

    fn space<const N: usize>(
        &mut self,
        len: usize,
        pool: &mut Buffers<N>,
    ) -> Result<&mut [u32], Error> {
        if len <= LOCAL {
            return Ok(&mut self.local[..len]);
        }
        if self.heap.capacity() == 0 {
            self.heap = pool.take_initialized();
        }
        grow(&mut self.heap, len)?;
        Ok(&mut self.heap)
    }
    #[inline(always)]
    fn product<const N: usize>(
        &mut self,
        base: &[u32],
        input: &[u32],
        max: usize,
        pool: &mut Buffers<N>,
    ) -> Result<usize, Error> {
        let width = input.len() + base.len() - 1;
        if width > max {
            return Err(Error::Limit);
        }
        if width < LOCAL {
            let carry = multiply_words(base, input, &mut self.local[..width]);
            if width == max && carry != 0 {
                return Err(Error::Limit);
            }
            self.local[width] = carry;
            return Ok(width + usize::from(carry != 0));
        }
        self.wide_product(base, input, width, max, pool)
    }

    #[inline(never)]
    fn wide_product<const N: usize>(
        &mut self,
        base: &[u32],
        input: &[u32],
        width: usize,
        max: usize,
        pool: &mut Buffers<N>,
    ) -> Result<usize, Error> {
        // Avoid spilling the last inline word for a hypothetical carry.
        let reserved = if width == LOCAL {
            width
        } else {
            (width + 1).min(max)
        };
        let out = self.space(reserved, pool)?;
        let carry = multiply_words(base, input, &mut out[..width]);
        if carry == 0 {
            return Ok(width);
        }
        if width == max {
            return Err(Error::Limit);
        }
        if width == LOCAL {
            self.space(width + 1, pool)?;
            self.heap[..width].copy_from_slice(&self.local);
        }
        self.heap[width] = carry;
        Ok(width + 1)
    }

    fn words(&self, len: usize) -> &[u32] {
        if len <= LOCAL {
            &self.local[..len]
        } else {
            &self.heap[..len]
        }
    }
}

const MAX_WORDS: usize = isize::MAX as usize / size_of::<u32>();

#[inline(always)]
fn last_square<const N: usize, A: Policy>(
    input: &[u32],
    limits: Limits,
    pool: &mut Buffers<N>,
    dst: Option<&mut BigInt>,
    spare: &mut Vec<u32>,
) -> Result<BigInt, Error> {
    let size = square_len(input, limits)?;
    finish_words::<N, A>(size, false, pool, dst, spare, |out| {
        square_words(input, out);
        size
    })
}

fn last_product<const N: usize, A: Policy>(
    base: &[u32],
    input: &[u32],
    negative: bool,
    max: usize,
    pool: &mut Buffers<N>,
    dst: Option<&mut BigInt>,
    idle: &mut Scratch,
) -> Result<BigInt, Error> {
    let low = input.len() + base.len() - 1;
    if low > max {
        return Err(Error::Limit);
    }
    // Bound lower limbs by a fractional contribution smaller than one.
    let upper = |a: &[u32]| u128::from(a[a.len() - 1]) + u128::from(a.len() > 1);
    let extra = upper(base) * upper(input) >= (1u128 << 32);
    let size = low + usize::from(extra);
    if size > max || (low == 2 && extra) {
        // Resolve an uncertain carry before crossing the inline storage
        // boundary or the word limit. The destination remains unchanged.
        let out = idle.space(low, pool)?;
        let carry = multiply_words(base, input, out);
        if carry != 0 {
            if size > max {
                return Err(Error::Limit);
            }
            return finish_words::<N, A>(size, negative, pool, dst, &mut Vec::new(), |v| {
                v[..low].copy_from_slice(out);
                v[low] = carry;
                size
            });
        }
        if low > LOCAL {
            let mut words = core::mem::take(&mut idle.heap);
            words.truncate(low);
            return Ok(BigInt {
                negative,
                digits: Digits::Large(words),
            });
        }
        return finish_words::<N, A>(low, negative, pool, dst, &mut Vec::new(), |v| {
            v.copy_from_slice(out);
            low
        });
    }
    finish_words::<N, A>(size, negative, pool, dst, &mut idle.heap, |v| {
        let carry = multiply_words(base, input, &mut v[..low]);
        if carry != 0 {
            v[low] = carry;
        }
        low + usize::from(carry != 0)
    })
}

// Reuse the destination or transfer the inactive allocation directly.
// A failed reservation leaves the current value intact. No operation
// after the transfer can fail. The writer returns the normalized length.
#[inline]
fn finish_words<const N: usize, A: Policy>(
    size: usize,
    negative: bool,
    pool: &mut Buffers<N>,
    dst: Option<&mut BigInt>,
    spare: &mut Vec<u32>,
    write: impl FnOnce(&mut [u32]) -> usize,
) -> Result<BigInt, Error> {
    if size <= 2 {
        let mut pair = [0; 2];
        write(&mut pair[..size]);
        return Ok(BigInt {
            negative,
            digits: Digits::Small(pair),
        });
    }
    if blocks::fits::<A>(size) {
        return blocks::finish::<A>(size, negative, write);
    }
    let mut words = if let Some(value) = dst
        && let Digits::Large(v) = &mut value.digits
    {
        grow(v, size)?;
        let words = core::mem::take(v);
        *value = BigInt::from_i64(0);
        words
    } else {
        let mut words = if spare.capacity() != 0 {
            core::mem::take(spare)
        } else {
            pool.take_initialized()
        };
        grow(&mut words, size)?;
        words
    };
    let used = write(&mut words);
    debug_assert!(used >= 3);
    words.truncate(used);
    Ok(BigInt {
        negative,
        digits: Digits::Large(words),
    })
}

#[inline]
fn grow(words: &mut Vec<u32>, size: usize) -> Result<(), Error> {
    if size > words.capacity() {
        words
            .try_reserve_exact(size - words.len())
            .map_err(|_| Error::Allocation)?;
    }
    words.resize(size, 0);
    Ok(())
}

#[inline(always)]
fn power_buffer<const N: usize>(len: usize, pool: &mut Buffers<N>) -> Result<Vec<u32>, Error> {
    if len > isize::MAX as usize / size_of::<u32>() {
        return Err(Error::Limit);
    }
    let mut words = pool.take();
    words
        .try_reserve_exact(len)
        .map_err(|_| Error::Allocation)?;
    Ok(words)
}

// If the leading limb is below 2^16, the full magnitude is strictly
// below 2^(32*(n-1) + 16). Otherwise the square needs all 2*n words.
#[inline]
fn square_len(a: &[u32], limits: Limits) -> Result<usize, Error> {
    let n = a.len();
    let len = 2 * n - usize::from(a[n - 1] < 1 << 16);
    if len > limits.words || len > isize::MAX as usize / size_of::<u32>() {
        return Err(Error::Limit);
    }
    Ok(len)
}

#[inline]
fn square_words(a: &[u32], dst: &mut [u32]) {
    if let [x] = a {
        let p = u64::from(*x) * u64::from(*x);
        dst[0] = p as u32;
        if dst.len() > 1 {
            dst[1] = (p >> 32) as u32;
        }
        return;
    }
    if let [x, y] = a {
        let m = u128::from(*x) | (u128::from(*y) << 32);
        let p = m * m;
        dst[..3].copy_from_slice(&[p as u32, (p >> 32) as u32, (p >> 64) as u32]);
        if dst.len() == 4 {
            dst[3] = (p >> 96) as u32;
        }
        return;
    }
    // For two radix-2^64 digits all three independent products fit in
    // registers. The top half cannot overflow because a^2 < 2^256.
    if let [lo, hi, mid, tail @ ..] = a
        && tail.len() <= 1
    {
        let x = u128::from(inline_magnitude(&[*lo, *hi]));
        let y = u128::from(*mid) | (u128::from(tail.first().copied().unwrap_or(0)) << 32);
        let low = x * x;
        let cross = x * y;
        let middle = (low >> 64) + (u128::from(cross as u64) << 1);
        let high = y * y + ((cross >> 64) << 1) + (middle >> 64);
        let (base, rest) = dst.split_at_mut(4);
        base.copy_from_slice(&[
            low as u32,
            (low >> 32) as u32,
            middle as u32,
            (middle >> 32) as u32,
        ]);
        let words = [
            high as u32,
            (high >> 32) as u32,
            (high >> 64) as u32,
            (high >> 96) as u32,
        ];
        rest.copy_from_slice(&words[..rest.len()]);
        return;
    }
    square_large(a, dst)
}

// Group adjacent u32 words into a radix-2^64 digit without changing
// storage or relying on native endianness. First sum a_i*a_j for i<j.
// One product, one digit and a carry fit exactly in u128.
fn square_large(a: &[u32], dst: &mut [u32]) {
    let (factors, odd) = a.as_chunks::<2>();
    // The first row reads only the low half. Each subsequent row
    // includes the preceding carry and initializes its own high end.
    // The diagonal still needs the untouched top word(s) cleared.
    dst[..a.len()].fill(0);
    dst[2 * a.len() - 2..].fill(0);
    for (i, pair) in factors.iter().enumerate() {
        let start = 4 * i + 2;
        let end = 2 * (i + factors.len());
        if start == end && odd.is_empty() {
            break;
        }
        let x = u128::from(inline_magnitude(pair));
        let mut carry = 0;
        for (slot, y) in dst[start..end]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&factors[i + 1..])
        {
            let v =
                x * u128::from(inline_magnitude(y)) + u128::from(inline_magnitude(slot)) + carry;
            *slot = [v as u32, (v >> 32) as u32];
            carry = v >> 64;
        }
        // The high u32, when present, overlaps the preceding carry
        // by one word instead of a full pair.
        if let [y] = odd {
            carry += x * u128::from(*y) + u128::from(dst[end]);
            dst[end + 2] = (carry >> 64) as u32;
        }
        dst[end] = carry as u32;
        dst[end + 1] = (carry >> 32) as u32;
    }
    // Double the cross terms and add the diagonal. The 65th bit of
    // either half needs a wider carry. A short last group is exact
    // because square_len already bounded the full result.
    let (groups, tail) = dst.as_chunks_mut::<4>();
    let mut carry = 0;
    for (g, pair) in groups.iter_mut().zip(factors) {
        let x = u128::from(inline_magnitude(pair));
        let diag = x * x;
        let [lo, hi] = g.as_chunks_mut::<2>().0 else {
            unreachable!()
        };
        let low = (u128::from(inline_magnitude(lo)) << 1) + u128::from(diag as u64) + carry;
        let high = (u128::from(inline_magnitude(hi)) << 1) + (diag >> 64) + (low >> 64);
        *lo = [low as u32, (low >> 32) as u32];
        *hi = [high as u32, (high >> 32) as u32];
        carry = high >> 64;
    }
    if !tail.is_empty() {
        let x = if let [word] = odd {
            u128::from(*word)
        } else {
            u128::from(inline_magnitude(&factors[groups.len()]))
        };
        let mut diag = x * x;
        for d in tail {
            let v = (u128::from(*d) << 1) + u128::from(diag as u32) + carry;
            *d = v as u32;
            carry = v >> 32;
            diag >>= 32;
        }
    }
}
