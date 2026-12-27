use ruvex_kernel::bigint::{BigInt, Error, Limits};
use ruvex_kernel::primitive::{Binary, Unary};

const LIMITS: Limits = Limits {
    words: 128,
    work: 100_000,
};

fn integer(negative: bool, words: &[u32]) -> BigInt {
    BigInt::from_words(negative, words, LIMITS).unwrap()
}

// Independent fixed-width oracle. Represent negative magnitudes by
// subtracting them from zero across the full signed width.
fn encoded(x: &BigInt, width: usize) -> Vec<u32> {
    assert!(x.words().len() < width);
    assert_ne!(x.words().last(), Some(&0));
    assert!(!(x.is_negative() && x.is_zero()));
    let mut result = vec![0; width];
    let mut carry = 0i64;
    for (i, slot) in result.iter_mut().enumerate() {
        let word = i64::from(x.words().get(i).copied().unwrap_or(0));
        let next = carry + if x.is_negative() { -word } else { word };
        *slot = next as u32;
        carry = next >> 32;
    }
    result
}

fn pair(a: &BigInt, b: &BigInt) {
    use Binary::*;
    let width = a.words().len() + b.words().len() + 2;
    let x = encoded(a, width);
    let y = encoded(b, width);
    for op in [And, Or, Xor, Add, Subtract, Multiply] {
        let mut expected = vec![0; width];
        let mut carry = 0i64;
        let mut product = 0u128;
        for i in 0..width {
            expected[i] = match op {
                And => x[i] & y[i],
                Or => x[i] | y[i],
                Xor => x[i] ^ y[i],
                Add | Subtract => {
                    let sign = if op == Add { 1 } else { -1 };
                    let next = i64::from(x[i]) + sign * i64::from(y[i]) + carry;
                    carry = next >> 32;
                    next as u32
                }
                Multiply => {
                    for j in 0..=i {
                        product += u128::from(x[j]) * u128::from(y[i - j]);
                    }
                    let digit = product as u32;
                    product >>= 32;
                    digit
                }
                _ => unreachable!(),
            };
        }
        let result = a.binary(op, b, LIMITS).unwrap();
        assert_eq!(encoded(&result, width), expected, "{a:?} {op:?} {b:?}");
    }
    let inverse = a.unary(Unary::BitNot, LIMITS).unwrap();
    let expected: Vec<_> = x.into_iter().map(|word| !word).collect();
    assert_eq!(encoded(&inverse, width), expected);
}

fn shifts(x: &BigInt, distance: usize) {
    let width = x.words().len() + distance / 32 + 3;
    let input = encoded(x, width);
    for left in [false, true] {
        let mut expected = vec![0u32; width];
        for i in 0..width * 32 {
            let bit = if left {
                i.checked_sub(distance)
                    .map_or(0, |j| (input[j / 32] >> (j % 32)) & 1)
            } else {
                let j = i + distance;
                input
                    .get(j / 32)
                    .map_or(u32::from(x.is_negative()), |w| (w >> (j % 32)) & 1)
            };
            expected[i / 32] |= bit << (i % 32);
        }
        for reverse in [false, true] {
            let op = if left ^ reverse {
                Binary::Left
            } else {
                Binary::Right
            };
            let count = integer(reverse, &[distance as u32]);
            let result = x.binary(op, &count, LIMITS).unwrap();
            assert_eq!(encoded(&result, width), expected, "{x:?} {op:?} {count:?}");
        }
    }
}

#[test]
fn signed_words_and_bit_shifts_match_fixed_width_results() {
    let mut state = 0x215d_ef00_d49b_d4a5u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u32
    };
    for i in 0..256 {
        let mut a = vec![0; next() as usize % 33];
        let mut b = vec![0; next() as usize % 33];
        a.fill_with(&mut next);
        b.fill_with(&mut next);
        let low = a.len().saturating_sub(1);
        match (i / 4) % 4 {
            0 => a[..low].fill(0),
            1 => a.fill(u32::MAX),
            2 => b.fill(u32::MAX),
            _ => {}
        }
        let x = integer(i & 1 != 0, &a);
        let y = integer(i & 2 != 0, &b);
        pair(&x, &y);
        pair(&y, &x);
        shifts(&x, next() as usize % 2048);
    }
}

#[test]
fn long_prefix_borrows_and_opposite_sign_tails() {
    let mut power = [0; 32];
    power[31] = 1;
    for negative in [true, false] {
        let x = integer(negative, &power);
        let y = integer(negative, &[u32::MAX; 32]);
        for other in [true, false] {
            for digits in [&[][..], &[1], &[0, 0, 1], &[u32::MAX; 31], &power] {
                let z = integer(other, digits);
                pair(&z, &x);
                pair(&y, &z);
            }
        }
        for count in [0, 1, 31, 32, 33, 63, 64, 65, 991, 992, 1024, 1025] {
            shifts(&x, count);
            shifts(&y, count);
        }
    }
}

#[test]
fn cancellation_and_constant_bit_tails_bound_retained_storage() {
    let long = integer(false, &[u32::MAX; 100]);
    let mask = integer(false, &[1, 2, 3]);
    let short = long.binary(Binary::And, &mask, LIMITS).unwrap();
    assert_eq!(short, mask);
    assert_eq!(short.retained_bytes(), 3 * size_of::<u32>());
    let mut similar = [u32::MAX; 100];
    similar[2] -= 1;
    let y = integer(false, &similar);
    let difference = long.binary(Binary::Subtract, &y, LIMITS).unwrap();
    assert_eq!(difference.words(), &[0, 0, 1]);
    assert_eq!(difference.retained_bytes(), 3 * size_of::<u32>());
}

#[test]
fn carries_still_obey_the_original_work_and_width_charges() {
    use Binary::*;
    let x = integer(false, &[u32::MAX; 3]);
    let one = BigInt::from_i64(1);
    let count = BigInt::from_i64(33);
    let negative = integer(true, &[1, u32::MAX, u32::MAX, u32::MAX]);
    let low = integer(false, &[u32::MAX, 1]);
    let high = integer(false, &[u32::MAX, 1 << 31]);
    for (a, op, b, words, work) in [
        (&x, Add, &one, 4, 5),
        (&x, Add, &x, 4, 7),
        (&x, Multiply, &x, 6, 16),
        (&low, Multiply, &high, 4, 9),
        (&x, Left, &count, 5, 6),
        (&negative, Right, &BigInt::from_i64(32), 4, 6),
        (&x, Xor, &BigInt::from_i64(-1), 4, 5),
    ] {
        let exact = Limits { words, work };
        let result = a.binary(op, b, exact).unwrap();
        assert_eq!(result.words().len(), words);
        assert_eq!(result, a.binary(op, b, LIMITS).unwrap());
        for short in [
            Limits {
                words: words - 1,
                work,
            },
            Limits {
                work: work - 1,
                words,
            },
        ] {
            assert_eq!(a.binary(op, b, short), Err(Error::Limit));
        }
    }
    assert_eq!(x.words(), &[u32::MAX; 3]);
}

#[test]
fn all_one_products_propagate_carries_across_paired_and_odd_rows() {
    // (B^m - 1)(B^n - 1) = B^(m+n) - B^m - B^n + 1, B = 2^32.
    for m in [1, 2, 3, 4, 5, 8, 9, 16, 17, 31, 32, 33] {
        for n in [m, m + 1, m + 2, 63] {
            let a = integer(true, &vec![u32::MAX; m]);
            let b = integer(false, &vec![u32::MAX; n]);
            let mut words = vec![u32::MAX; m + n];
            words[0] = 1;
            words[1..m].fill(0);
            words[n] -= 1;
            let expected = integer(true, &words);
            for (lhs, rhs) in [(&a, &b), (&b, &a)] {
                let exact = Limits {
                    words: m + n,
                    ..LIMITS
                };
                assert_eq!(lhs.binary(Binary::Multiply, rhs, exact).unwrap(), expected);
                let short = Limits {
                    words: m + n - 1,
                    ..LIMITS
                };
                assert_eq!(lhs.binary(Binary::Multiply, rhs, short), Err(Error::Limit));
            }
        }
    }
}
