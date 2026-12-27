use super::{BigInt, Buffers, Digits, Error, Limits, inline_magnitude};
use alloc::vec::Vec;

// One read-only row per position within a word. All powers with the
// same high word share suffixes. 8 KiB cover bit indices 64..=2047
// without allocating a result vector or charging the recycling pool.
const ROW: usize = 64;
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
        words.resize(len, 0);
        words[len - 1] = 1 << (bit & 31);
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
                        let old = core::mem::replace(&mut dst.digits, digits);
                        if let Digits::Large(words) = old {
                            pool.put_buffer(words);
                        }
                    }
                }
                dst.negative = self.negative && n & 1 != 0;
                return Ok(());
            }
        }
        let next = self.power_in(exponent, limits, pool)?;
        pool.recycle(core::mem::replace(dst, next));
        Ok(())
    }

    #[inline(always)]
    pub(super) fn power_in<const N: usize>(
        &self,
        exponent: &Self,
        mut limits: Limits,
        pool: &mut Buffers<N>,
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
                Digits::Large(src) => {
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
                        let mut words = power_buffer(len, pool)?;
                        let limbs = [pair[0], pair[1], (mag >> 64) as u32, (mag >> 96) as u32];
                        words.extend_from_slice(&limbs[..len]);
                        Digits::Large(words)
                    };
                    return Ok(Self { negative, digits });
                }
            }
            if (high_bit * u64::from(*n)) >> 5 >= limits.words as u64 {
                return Err(Error::Limit);
            }
            return self.pow_products(u128::from(*n), limits, pool);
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

        self.pow_products(n, limits, pool)
    }

    fn pow_products<const N: usize>(
        &self,
        n: u128,
        mut limits: Limits,
        pool: &mut Buffers<N>,
    ) -> Result<Self, Error> {
        let base = self.words();
        // n >= 2. Square the borrowed base for the first bit after the
        // leading one, then multiply for each set bit and square between bits.
        limits.spend(base.len(), base.len(), 1)?;
        let mut acc = self.product(pool, self, limits)?;
        let mut i = n.ilog2() - 1;
        loop {
            if (n >> i) & 1 != 0 {
                limits.spend(acc.words().len(), base.len(), 1)?;
                let product = acc.product(pool, self, limits)?;
                pool.recycle(acc);
                acc = product;
            }
            if i == 0 {
                return Ok(acc);
            }
            i -= 1;
            let len = acc.words().len();
            limits.spend(len, len, 1)?;
            let square = acc.product(pool, &acc, limits)?;
            pool.recycle(acc);
            acc = square;
        }
    }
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
