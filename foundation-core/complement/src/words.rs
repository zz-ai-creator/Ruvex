//! Little-endian two's complement kernels. The caller supplies nonempty
//! operands, sizes each destination and trims redundant sign words.

use crate::Word;

const BITS: usize = Word::BITS as usize;

fn extension(x: &[Word]) -> Word {
    (x[x.len() - 1] >> (BITS - 1)).wrapping_neg()
}

// Visit low words first so a carry or borrow can flow across the boundary
// between the common prefix and the sign-extended part of the shorter input.
fn combine(x: &[Word], y: &[Word], out: &mut [Word], mut op: impl FnMut(Word, Word) -> Word) {
    let n = x.len().min(y.len());
    let (common, upper) = out.split_at_mut(n);
    let (x_low, x_tail) = x.split_at(n);
    let (y_low, y_tail) = y.split_at(n);
    for ((dst, &p), &q) in common.iter_mut().zip(x_low).zip(y_low) {
        *dst = op(p, q);
    }
    if x_tail.is_empty() {
        let fill = extension(x);
        for (dst, &q) in upper.iter_mut().zip(y_tail) {
            *dst = op(fill, q);
        }
    } else {
        let fill = extension(y);
        for (dst, &p) in upper.iter_mut().zip(x_tail) {
            *dst = op(p, fill);
        }
    }
}

fn arithmetic(
    x: &[Word],
    y: &[Word],
    out: &mut [Word],
    op: impl Fn(Word, Word, bool) -> (Word, bool),
) {
    let (low, high) = out.split_at_mut(x.len().max(y.len()));
    let mut carry = false;
    combine(x, y, low, |a, b| {
        let (word, next) = op(a, b, carry);
        carry = next;
        word
    });
    // One more word suffices to capture signed overflow in either direction.
    if let [extra] = high {
        *extra = op(extension(x), extension(y), carry).0;
    }
}

pub(crate) fn add(x: &[Word], y: &[Word], out: &mut [Word]) {
    arithmetic(x, y, out, Word::carrying_add);
}

pub(crate) fn sub(x: &[Word], y: &[Word], out: &mut [Word]) {
    arithmetic(x, y, out, Word::borrowing_sub);
}

pub(crate) fn neg(x: &[Word], out: &mut [Word]) {
    // Carry stops at the lowest nonzero word. The rest is a plain
    // vectorizable complement, independent of preceding digits.
    debug_assert!(out.len() == x.len() || out.len() == x.len() + 1);
    let mut limbs = x.iter().copied().zip(out.iter_mut());
    for (word, dst) in limbs.by_ref() {
        *dst = word.wrapping_neg();
        if word != 0 {
            break;
        }
    }
    for (word, dst) in limbs {
        *dst = !word;
    }
    // Only the most negative signed input can need another word.
    // Its negation is positive and needs a zero sign guard.
    if let Some(extra) = out.get_mut(x.len()) {
        *extra = 0;
    }
}

pub(crate) fn negate_in_place(out: &mut [Word]) {
    let mut words = out.iter_mut();
    if let Some(first) = words.find(|x| **x != 0) {
        *first = first.wrapping_neg();
        for v in words {
            *v = !*v;
        }
    }
}

pub(crate) fn and(x: &[Word], y: &[Word], out: &mut [Word]) {
    combine(x, y, out, |a, b| a & b);
}

pub(crate) fn or(x: &[Word], y: &[Word], out: &mut [Word]) {
    combine(x, y, out, |a, b| a | b);
}

pub(crate) fn xor(x: &[Word], y: &[Word], out: &mut [Word]) {
    combine(x, y, out, |a, b| a ^ b);
}

pub(crate) fn not(x: &[Word], out: &mut [Word]) {
    for (dst, &word) in out.iter_mut().zip(x) {
        *dst = !word;
    }
}

// After whole words and the boundary word are accounted for, both
// directions use the same adjacent pair with an offset into the low word.
#[inline]
fn shift_pairs(input: &[Word], offset: usize, out: &mut [Word]) {
    debug_assert!((1..BITS).contains(&offset));
    for (dst, &[lo, hi]) in out.iter_mut().zip(input.array_windows::<2>()) {
        *dst = (lo >> offset) | (hi << (BITS - offset));
    }
}

pub(crate) fn shl(x: &[Word], count: usize, out: &mut [Word]) {
    let (zeros, shifted) = out.split_at_mut(count / BITS);
    zeros.fill(0);
    let bits = count % BITS;
    if bits == 0 {
        shifted.copy_from_slice(x);
        return;
    }
    shifted[0] = x[0] << bits;
    shift_pairs(x, BITS - bits, &mut shifted[1..]);
    if let Some(extra) = shifted.get_mut(x.len()) {
        *extra = (x[x.len() - 1].cast_signed() >> (BITS - bits)).cast_unsigned();
    }
}

pub(crate) fn shr(x: &[Word], count: usize, out: &mut [Word]) {
    let kept = &x[count / BITS..];
    let bits = count % BITS;
    if bits == 0 {
        out.copy_from_slice(kept);
        return;
    }
    shift_pairs(kept, bits, out);
    out[kept.len() - 1] = (kept[kept.len() - 1].cast_signed() >> bits).cast_unsigned();
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONES: Word = Word::MAX;
    const SIGN: Word = 1 << (BITS - 1);

    #[test]
    fn carries_and_borrows_reach_the_extra_word() {
        let mut out = [7; 4];
        add(&[ONES, ONES, 0], &[1], &mut out);
        assert_eq!(out, [0, 0, 1, 0]);
        sub(&[0, 0, ONES], &[1], &mut out);
        assert_eq!(out, [ONES, ONES, ONES - 1, ONES]);
        sub(&[1], &[0, 0, ONES], &mut out);
        assert_eq!(out, [1, 0, 1, 0]);
        neg(&[0, 0, SIGN], &mut out);
        assert_eq!(out, [0, 0, SIGN, 0]);
        negate_in_place(&mut out);
        assert_eq!(out, [0, 0, SIGN, ONES]);
        negate_in_place(&mut out[..3]);
        assert_eq!(out, [0, 0, SIGN, ONES]);
    }

    #[test]
    fn bitwise_operations_extend_the_shorter_operand() {
        let x = [ONES - 1];
        let y = [3, 0, 1];
        let mut out = [7; 3];
        and(&x, &y, &mut out);
        assert_eq!(out, [2, 0, 1]);
        or(&y, &x, &mut out);
        assert_eq!(out, [ONES; 3]);
        xor(&x, &y, &mut out);
        assert_eq!(out, [ONES - 2, ONES, ONES - 1]);
        not(&y, &mut out);
        assert_eq!(out, [ONES - 3, ONES, ONES - 1]);
    }

    #[test]
    fn shifts_write_padding_and_preserve_the_sign() {
        let x = [1, SIGN];
        let mut out = [7; 4];
        shl(&x, BITS, &mut out[..3]);
        assert_eq!(out[..3], [0, 1, SIGN]);
        shl(&x, BITS + 1, &mut out);
        assert_eq!(out, [0, 2, 0, ONES]);
        let mut back = [7; 3];
        shr(&out, BITS + 1, &mut back);
        assert_eq!(back, [1, SIGN, ONES]);
        shr(&x, BITS, &mut back[..1]);
        assert_eq!(back[0], SIGN);
        shr(&[1, SIGN + 1], BITS - 1, &mut back[..2]);
        assert_eq!(back[..2], [2, ONES]);
    }
}
