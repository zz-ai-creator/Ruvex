//! Unsigned arithmetic on little-endian magnitudes. The caller handles
//! signs, limits, storage and removal of redundant high words.

use crate::{Double, Word};

const BITS: u32 = Word::BITS;

// A row consumes exactly the words written by its predecessor, then
// initializes its own high word. The first row ignores the old contents.
#[inline]
fn row<const FIRST: bool>(x: Word, y: &[Word], dst: &mut [Word]) {
    let mut carry: Double = 0;
    for (slot, &factor) in dst.iter_mut().zip(y) {
        let prior = if FIRST { 0 } else { Double::from(*slot) };
        let sum = Double::from(x) * Double::from(factor) + prior + carry;
        *slot = sum as Word;
        carry = sum >> BITS;
    }
    dst[y.len()] = carry as Word;
}

// Pack adjacent u32s in registers without alignment or byte order assumptions.
#[cfg(all(not(feature = "limb64"), target_pointer_width = "64"))]
#[inline]
fn paired_row<const FIRST: bool>(x: &[u32; 2], y: &[u32], dst: &mut [u32]) {
    fn pack(pair: &[u32; 2]) -> u128 {
        u128::from(pair[0]) | (u128::from(pair[1]) << 32)
    }

    let x = pack(x);
    let (digits, high) = dst.split_at_mut(y.len());
    let (pairs, odd) = digits.as_chunks_mut::<2>();
    let (factors, tail) = y.as_chunks::<2>();
    let mut carry = 0u128;
    for (slot, factor) in pairs.iter_mut().zip(factors) {
        let prior = if FIRST { 0 } else { pack(slot) };
        let sum = x * pack(factor) + prior + carry;
        *slot = [sum as u32, (sum >> 32) as u32];
        carry = sum >> 64;
    }
    if let ([slot], [factor]) = (odd, tail) {
        let prior = if FIRST { 0 } else { u128::from(*slot) };
        let sum = x * u128::from(*factor) + prior + carry;
        *slot = sum as u32;
        carry = sum >> 32;
    }
    high[0] = carry as u32;
    high[1] = (carry >> 32) as u32;
}

pub(crate) fn product(x: &[Word], y: &[Word], dst: &mut [Word]) {
    debug_assert_eq!(dst.len(), x.len() + y.len());
    let (short, long) = if x.len() <= y.len() { (x, y) } else { (y, x) };
    let Some((&first, rest)) = short.split_first() else {
        dst.fill(0);
        return;
    };
    #[cfg(all(not(feature = "limb64"), target_pointer_width = "64"))]
    {
        let (pairs, odd) = short.as_chunks::<2>();
        if let Some((pair, others)) = pairs.split_first() {
            paired_row::<true>(pair, long, dst);
            for (i, pair) in others.iter().enumerate() {
                paired_row::<false>(pair, long, &mut dst[2 * (i + 1)..]);
            }
            if let [last] = odd {
                row::<false>(*last, long, &mut dst[short.len() - 1..]);
            }
            return;
        }
    }
    row::<true>(first, long, dst);
    for (i, &digit) in rest.iter().enumerate() {
        row::<false>(digit, long, &mut dst[i + 1..]);
    }
}

// Normalize the two leading words only. The next dividend word can
// supply the low bits even when the divisor is only two words wide.
#[inline]
fn head(upper: &[Word], next: Word, shift: u32) -> Double {
    let [rest @ .., mid, hi] = upper else {
        unreachable!("at least two words required")
    };
    let lo = rest.last().copied().unwrap_or(next);
    let pair = (Double::from(*hi) << BITS) | Double::from(*mid);
    (pair << shift) | (Double::from(lo) >> (BITS - shift))
}

// For radix B, scale the divisor and the incoming window divided by B
// equally. Let D and N be their truncated heads. Rounding N and the
// reciprocal up gives an upper bound on the next digit. Since the window
// is less than B times the divisor, the two truncations together cost
// at most 2B/D. With reciprocal scale S, rounding it costs at most
// B(N+1)/S. The sum is below one, so at most one add-back is needed.
#[cfg(not(feature = "limb64"))]
fn reciprocal(divisor: u64) -> u64 {
    // D >= 2^63, N < 2^64, S = 2^126.
    (1u128 << 126).div_ceil(u128::from(divisor)) as u64
}

#[cfg(not(feature = "limb64"))]
#[inline]
fn estimate(top: u64, inverse: u64) -> u64 {
    let scaled = (u128::from(top) + 1) * u128::from(inverse);
    ((scaled >> 94) as u64).min(u64::from(Word::MAX))
}

#[cfg(feature = "limb64")]
fn reciprocal(divisor: u128) -> u128 {
    // Keep 67 bits. D >= 2^66, N < 2^67, S = 2^134. The two error
    // bounds are 1/2 and 1/8. Split S so each division fits in u128.
    let d = divisor >> 61;
    let scale = 1u128 << 127;
    ((scale / d) << 7) + ((scale % d) << 7).div_ceil(d)
}

#[cfg(feature = "limb64")]
#[inline]
fn estimate(top: u128, inverse: u128) -> u128 {
    // The product can exceed 128 bits. Discard the low 64 bits first,
    // retaining the carry from the low halves and both cross products.
    let n = (top >> 61) + 1;
    let lo = u128::from(n as u64);
    let factor = u128::from(inverse as u64);
    let high = ((lo * factor) >> 64) + (n >> 64) * factor + n * (inverse >> 64);
    (high >> 6).min(u128::from(Word::MAX))
}

pub(crate) fn divide(x: &[Word], y: &[Word], quotient: &mut [Word], remainder: &mut [Word]) {
    debug_assert!(remainder.len() >= y.len());
    debug_assert!(!y.is_empty() && x.len() >= y.len());
    debug_assert!(quotient.is_empty() || quotient.len() == x.len() - y.len() + 1);
    let (r, unused) = remainder.split_at_mut(y.len());
    unused.fill(0);
    if let [divisor] = y {
        let d = Double::from(*divisor);
        let mut carry: Double = 0;
        for (i, &word) in x.iter().enumerate().rev() {
            let window = (carry << BITS) | Double::from(word);
            if !quotient.is_empty() {
                quotient[i] = (window / d) as Word;
            }
            carry = window % d;
        }
        r[0] = carry as Word;
        return;
    }

    // Start with the longest leading prefix strictly smaller than y.
    let mut count = x.len() - y.len() + 1;
    if count > 1 && x[count - 1..].iter().rev().cmp(y.iter().rev()).is_lt() {
        count -= 1;
        if let Some(top) = quotient.last_mut() {
            *top = 0;
        }
    } else {
        r[y.len() - 1] = 0;
    }
    let (digits, prefix) = x.split_at(count);
    r[..prefix.len()].copy_from_slice(prefix);

    let shift = y[y.len() - 1].leading_zeros();
    // For equal lengths the two leading words provide a direct upper
    // estimate. Truncating the divisor changes that quotient by less
    // than one since its head is at least one radix. Longer divisions
    // amortize one reciprocal over their whole sequence of digits.
    let inverse = if x.len() == y.len() {
        0
    } else {
        reciprocal(head(y, 0, shift))
    };
    for (i, &digit) in digits.iter().enumerate().rev() {
        let mut trial = if inverse == 0 {
            head(x, 0, 0) / head(y, 0, 0)
        } else {
            estimate(head(r, digit, shift), inverse)
        };
        // Fuse appending the next digit with subtracting trial * y.
        // The old top word leaves the window in input.
        let mut input = digit;
        let mut borrow = 0;
        for (slot, &factor) in r.iter_mut().zip(y) {
            let term = trial * Double::from(factor) + borrow;
            let (word, underflow) = input.overflowing_sub(term as Word);
            input = core::mem::replace(slot, word);
            borrow = (term >> BITS) + Double::from(underflow);
        }
        if borrow > Double::from(input) {
            trial -= 1;
            let mut carry = false;
            for (slot, &factor) in r.iter_mut().zip(y) {
                (*slot, carry) = slot.carrying_add(factor, carry);
            }
            debug_assert_eq!(borrow, Double::from(input) + Double::from(carry));
        } else {
            debug_assert_eq!(borrow, Double::from(input));
        }
        if !quotient.is_empty() {
            quotient[i] = trial as Word;
        }
    }
}

// A signed word vector is its unsigned interpretation minus one radix
// power when negative. The cross terms touch only the upper product.
pub(crate) fn signed_product(x: &[Word], y: &[Word], out: &mut [Word]) {
    product(x, y, out);
    fn subtract(dst: &mut [Word], src: &[Word]) {
        let mut borrow = false;
        for (d, &s) in dst.iter_mut().zip(src) {
            (*d, borrow) = d.borrowing_sub(s, borrow);
        }
    }
    if crate::negative(x) {
        subtract(&mut out[x.len()..], y);
    }
    if crate::negative(y) {
        subtract(&mut out[y.len()..], x);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximal_factors_overwrite_every_word() {
        // (B^a - 1)(B^b - 1) = B^(a+b) - B^a - B^b + 1.
        const MAX: Word = Word::MAX;
        let ones = [MAX; 9];
        for b in 1..=ones.len() {
            for a in 1..=b {
                let mut storage = [17; 18];
                let result = &mut storage[..a + b];
                product(&ones[..b], &ones[..a], result);
                assert_eq!(result[0], 1);
                assert!(result[1..a].iter().all(|&x| x == 0));
                assert!(result[a..b].iter().all(|&x| x == MAX));
                assert_eq!(result[b], MAX - 1);
                assert!(result[b + 1..].iter().all(|&x| x == MAX));

                let mut q = [17; 10];
                let mut r = [17; 18];
                divide(result, &ones[..a], &mut q[..=b], &mut r[..a + b]);
                assert_eq!(q[..b], ones[..b]);
                assert_eq!(q[b], 0);
                assert!(r[..a + b].iter().all(|&x| x == 0));
            }
        }
    }

    #[test]
    fn correct_rounded_trial_at_every_normalization_shift() {
        for bit in 0..BITS {
            // x = (B+1)y - 1. The low digit estimate must be corrected
            // because the normalized heads cannot see the difference.
            let h = 1 << bit;
            let y = [1, 0, h];
            let x = [0, 1, h, h];
            let mut q = [17; 2];
            let mut r = [17; 4];
            divide(&x, &y, &mut q, &mut r);
            assert_eq!(q, [0, 1]);
            assert_eq!(r, [0, 0, h, 0]);
            r.fill(17);
            divide(&x, &y, &mut [], &mut r);
            assert_eq!(r, [0, 0, h, 0]);
        }
    }
}
