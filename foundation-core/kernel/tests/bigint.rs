use ruvex_kernel::bigint::{BigInt, Error, Limits};
use ruvex_kernel::primitive::{Binary, Unary};

const LIMITS: Limits = Limits {
    words: 128,
    work: 2_000_000,
};

fn int(x: i64) -> BigInt {
    BigInt::from_i64(x)
}

fn from_native(x: i128) -> BigInt {
    let mut words = [0; 4];
    for (i, digit) in words.iter_mut().enumerate() {
        *digit = (x.unsigned_abs() >> (32 * i)) as u32;
    }
    BigInt::from_words(x < 0, &words, LIMITS).unwrap()
}

fn check(actual: &BigInt, expected: i128) {
    assert_eq!(actual.is_negative(), expected < 0);
    assert_eq!(actual.is_zero(), expected == 0);
    assert_ne!(actual.words().last(), Some(&0));
    assert!(actual.words().len() <= 4);
    let magnitude = actual
        .words()
        .iter()
        .rev()
        .fold(0u128, |n, &w| (n << 32) | u128::from(w));
    assert_eq!(magnitude, expected.unsigned_abs());
    if actual.words().len() <= 2 {
        assert_eq!(actual.retained_bytes(), 0);
    }
}

#[test]
fn canonical_zero_and_small_magnitudes() {
    for negative in [true, false] {
        for words in [&[][..], &[0], &[0, 0, 0, 0]] {
            let zero = BigInt::from_words(negative, words, LIMITS).unwrap();
            assert_eq!(zero, int(0));
            check(&zero, 0);
            assert_eq!(zero.unary(Unary::Negate, LIMITS).unwrap(), zero);
        }
    }
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        let n = int(value);
        check(&n, i128::from(value));
        assert_eq!(n, from_native(i128::from(value)));
    }
    let bits = BigInt::from_words(false, &[u32::MAX, u32::MAX, 0, 0], LIMITS).unwrap();
    check(&bits, i128::from(u64::MAX));
    let more = bits.unary(Unary::Increment, LIMITS).unwrap();
    assert_eq!(more.words(), &[0, 0, 1]);
    assert!(more.retained_bytes() >= 12);
    assert_eq!(more.unary(Unary::Decrement, LIMITS).unwrap(), bits);
}

fn pair(x: i64, y: i64) {
    let a = int(x);
    let b = int(y);
    let (x, y) = (i128::from(x), i128::from(y));
    assert_eq!(a.cmp(&b), x.cmp(&y));
    for (op, expected) in [
        (Binary::Add, x + y),
        (Binary::Subtract, x - y),
        (Binary::Multiply, x * y),
        (Binary::And, x & y),
        (Binary::Or, x | y),
        (Binary::Xor, x ^ y),
    ] {
        check(&a.binary(op, &b, LIMITS).unwrap(), expected);
    }
    if y != 0 {
        let (q, r) = a.div_rem(&b, LIMITS).unwrap();
        check(&q, x / y);
        check(&r, x % y);
    }
}

#[test]
fn signed_arithmetic_matches_native_wider_results() {
    for x in -64..=64 {
        for y in -64..=64 {
            pair(x, y);
        }
    }
    let extremes = [
        i64::MIN,
        -(1 << 32),
        -1,
        0,
        1,
        (1 << 32) - 1,
        1 << 32,
        i64::MAX,
    ];
    for x in extremes {
        for y in extremes {
            pair(x, y);
        }
        let a = int(x);
        let n = i128::from(x);
        for (op, expected) in [
            (Unary::Increment, n + 1),
            (Unary::Decrement, n - 1),
            (Unary::Negate, -n),
            (Unary::BitNot, !n),
        ] {
            check(&a.unary(op, LIMITS).unwrap(), expected);
        }
    }
    let mut state = 0xe0d4_6489_23f8_272bu64;
    for _ in 0..512 {
        let x = state as i64;
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        pair(x, state as i64);
    }
}

#[test]
fn division_normalizes_quotient_and_keeps_dividend_remainder_sign() {
    let numerator = (1i128 << 126) + (1i128 << 99) + 13;
    let divisor = (1i128 << 95) + (1i128 << 58) + 7;
    for x in [numerator, -numerator, 0, divisor, -divisor, divisor - 1] {
        for y in [divisor, -divisor, 1, -1] {
            let a = from_native(x);
            let b = from_native(y);
            check(&a.binary(Binary::Divide, &b, LIMITS).unwrap(), x / y);
            check(&a.binary(Binary::Remainder, &b, LIMITS).unwrap(), x % y);
        }
    }
    for op in [Binary::Divide, Binary::Remainder] {
        assert_eq!(
            int(1).binary(op, &int(0), LIMITS),
            Err(Error::DivisionByZero)
        );
    }
    assert_eq!(int(0).div_rem(&int(0), LIMITS), Err(Error::DivisionByZero));
}

#[test]
fn shifts_reverse_for_negative_counts_and_round_down() {
    for x in [i64::MIN, -(1 << 32) - 1, -33, -1, 0, 3, i64::MAX] {
        let a = int(x);
        let n = i128::from(x);
        for distance in -64i64..=64 {
            let bits = distance.unsigned_abs();
            let left = if distance < 0 { n >> bits } else { n << bits };
            let right = if distance < 0 { n << bits } else { n >> bits };
            let amount = int(distance);
            check(&a.binary(Binary::Left, &amount, LIMITS).unwrap(), left);
            check(&a.binary(Binary::Right, &amount, LIMITS).unwrap(), right);
        }
    }
    let huge = BigInt::from_words(false, &[3, 7, 1], LIMITS).unwrap();
    let negative = huge.unary(Unary::Negate, LIMITS).unwrap();
    check(&int(0).binary(Binary::Left, &huge, LIMITS).unwrap(), 0);
    check(&int(-5).binary(Binary::Right, &huge, LIMITS).unwrap(), -1);
    check(&int(5).binary(Binary::Left, &negative, LIMITS).unwrap(), 0);
    assert_eq!(
        int(5).binary(Binary::Left, &huge, LIMITS),
        Err(Error::Limit)
    );
    assert_eq!(
        int(5).binary(Binary::Right, &negative, LIMITS),
        Err(Error::Limit)
    );
    let low = from_native(-i128::from(u64::MAX));
    check(
        &low.binary(Binary::Right, &int(32), LIMITS).unwrap(),
        -(1i128 << 32),
    );
}

#[test]
fn long_carries_borrows_and_sign_extension() {
    // (B^32 - 1)^2 = B^64 - 2 B^32 + 1, with B = 2^32.
    let x = BigInt::from_words(false, &[u32::MAX; 32], LIMITS).unwrap();
    let mut expected = [0u32; 64];
    expected[0] = 1;
    expected[32] = u32::MAX - 1;
    expected[33..].fill(u32::MAX);
    let square = x.binary(Binary::Multiply, &x, LIMITS).unwrap();
    assert_eq!(square.words(), expected);
    let (q, r) = square.div_rem(&x, LIMITS).unwrap();
    assert_eq!(q, x);
    assert!(r.is_zero());
    let power = int(1).binary(Binary::Left, &int(1024), LIMITS).unwrap();
    assert_eq!(power.unary(Unary::Decrement, LIMITS).unwrap(), x);
    let inverted = x.unary(Unary::BitNot, LIMITS).unwrap();
    assert_eq!(inverted, power.unary(Unary::Negate, LIMITS).unwrap());
    assert_eq!(inverted.unary(Unary::BitNot, LIMITS).unwrap(), x);
    assert_eq!(x.binary(Binary::And, &inverted, LIMITS).unwrap(), int(0));
    assert_eq!(x.binary(Binary::Or, &inverted, LIMITS).unwrap(), int(-1));
}

#[test]
fn exact_limits_and_errors_leave_inputs_available() {
    let one = Limits {
        words: 1,
        work: 100,
    };
    let x = BigInt::from_words(false, &[u32::MAX], one).unwrap();
    assert_eq!(x.binary(Binary::Multiply, &int(1), one).unwrap(), x);
    assert_eq!(x.binary(Binary::Add, &int(0), one).unwrap(), x);
    assert_eq!(x.binary(Binary::Multiply, &int(2), one), Err(Error::Limit));
    assert_eq!(x.unary(Unary::Increment, one), Err(Error::Limit));
    assert_eq!(x.unary(Unary::BitNot, one), Err(Error::Limit));
    assert_eq!(x.unary(Unary::Plus, one), Err(Error::UnaryPlus));
    assert_eq!(x.binary(Binary::Left, &int(1), one), Err(Error::Limit));
    assert_eq!(
        x.binary(Binary::LogicalRight, &int(1), one),
        Err(Error::UnsignedRightShift)
    );
    assert_eq!(BigInt::from_words(false, &[0, 0], one), Err(Error::Limit));
    let work = |work| Limits { words: 4, work };
    assert_eq!(x.div_rem(&int(1), work(98)), Err(Error::Limit));
    assert_eq!(x.div_rem(&int(1), work(99)).unwrap().0, x);
    assert_eq!(
        x.binary(Binary::Multiply, &int(1), work(3)),
        Err(Error::Limit)
    );
    assert_eq!(x.binary(Binary::Multiply, &int(1), work(4)).unwrap(), x);
    assert_eq!(x.binary(Binary::Left, &int(64), work(4)), Err(Error::Limit));
    assert_eq!(
        x.binary(Binary::Left, &int(64), work(5)).unwrap().words(),
        &[0, 0, u32::MAX]
    );
    assert_eq!(x.words(), &[u32::MAX]);
}

#[test]
fn recycled_whole_word_shifts_cover_exact_and_overlapping_prefixes() {
    use ruvex_kernel::bigint::Buffers;
    for width in 1..=9 {
        for skip in 0..=7 {
            let n = width + skip;
            if n < 3 {
                continue;
            }
            let mut pool = Buffers::<1>::new(32);
            pool.recycle(BigInt::from_words(false, &vec![u32::MAX; n], LIMITS).unwrap());
            let input =
                BigInt::from_words(true, &[11, 22, 33, 44, 55, 66, 77, 88, 99][..width], LIMITS)
                    .unwrap();
            let count = int((skip * 32) as i64);
            let retained = pool.retained_words();
            let short = Limits {
                words: n - 1,
                ..LIMITS
            };
            assert_eq!(
                input.binary_in(Binary::Left, &count, short, &mut pool),
                Err(Error::Limit)
            );
            assert_eq!(pool.retained_words(), retained);
            let result = input
                .binary_in(
                    Binary::Left,
                    &count,
                    Limits { words: n, ..LIMITS },
                    &mut pool,
                )
                .unwrap();
            assert!(result.is_negative());
            assert_eq!(&result.words()[..skip], &vec![0; skip]);
            assert_eq!(&result.words()[skip..], input.words());
        }
    }
}

#[test]
fn inline_arithmetic_and_product_rows_observe_exact_limits() {
    use ruvex_kernel::bigint::Buffers;
    let mut pool = Buffers::<2>::new(64);
    for x in [0, 1, u32::MAX as i128, 1i128 << 32, u64::MAX as i128] {
        for y in [0, 1, u32::MAX as i128, 1i128 << 32, u64::MAX as i128] {
            for (x, y) in [(x, y), (-x, y), (x, -y), (-x, -y)] {
                let a = from_native(x);
                let b = from_native(y);
                for (op, expected) in [(Binary::Add, x + y), (Binary::Subtract, x - y)] {
                    let out = a.binary_in(op, &b, LIMITS, &mut pool).unwrap();
                    check(&out, expected);
                    pool.recycle(out);
                }
                let mag = x.unsigned_abs() * y.unsigned_abs();
                let n = (128 - mag.leading_zeros() as usize).div_ceil(32);
                let limits = Limits {
                    words: n.max(a.words().len()).max(b.words().len()),
                    ..LIMITS
                };
                let out = a
                    .binary_in(Binary::Multiply, &b, limits, &mut pool)
                    .unwrap();
                assert_eq!(out.words().len(), n);
                assert_eq!(out.is_negative(), mag != 0 && ((x < 0) ^ (y < 0)));
                for (i, &word) in out.words().iter().enumerate() {
                    assert_eq!(word, (mag >> (32 * i)) as u32);
                }
                pool.recycle(out);
            }
        }
    }
    // Leading product fits one limb, but a lower row forces the final carry.
    let x = BigInt::from_words(false, &[u32::MAX, u32::MAX, 1], LIMITS).unwrap();
    let y = int(1 << 31 | 1);
    assert_eq!(
        x.binary_in(
            Binary::Multiply,
            &y,
            Limits { words: 3, ..LIMITS },
            &mut pool
        ),
        Err(Error::Limit)
    );
    let out = x
        .binary_in(
            Binary::Multiply,
            &y,
            Limits { words: 4, ..LIMITS },
            &mut pool,
        )
        .unwrap();
    check(&out, ((1i128 << 65) - 1) * ((1i128 << 31) + 1));
}

#[test]
fn reused_sum_handles_cancellation_borrow_and_carry_limits() {
    use ruvex_kernel::bigint::Buffers;
    for width in [3, 4, 5, 8, 17, 63, 127] {
        let limits = Limits {
            words: width,
            ..LIMITS
        };
        let mut power = vec![0; width];
        power[width - 1] = 1;
        let max = vec![u32::MAX; width];
        let mut first = power.clone();
        first[0] = 1;
        let mut smaller = vec![u32::MAX; width - 1];
        let mut pool = Buffers::<1>::new(256);
        pool.recycle(BigInt::from_words(false, &max, limits).unwrap());
        let x = BigInt::from_words(false, &max, limits).unwrap();
        let before = pool.retained_words();
        assert_eq!(
            x.binary_in(Binary::Add, &int(1), limits, &mut pool),
            Err(Error::Limit)
        );
        assert_eq!(pool.retained_words(), before);
        let y = BigInt::from_words(false, &power, limits).unwrap();
        let diff = y
            .binary_in(Binary::Subtract, &int(1), limits, &mut pool)
            .unwrap();
        assert_eq!(diff.words(), smaller);
        smaller.push(1);
        for (a, b) in [
            (&max, &max),
            (&power, &smaller),
            (&power, &first),
            (&first, &max),
        ] {
            for signs in 0..4 {
                let x = BigInt::from_words(signs & 1 != 0, a, limits).unwrap();
                let y = BigInt::from_words(signs & 2 != 0, b, limits).unwrap();
                for op in [Binary::Add, Binary::Subtract] {
                    pool.clear();
                    pool.recycle(BigInt::from_words(false, &max, limits).unwrap());
                    let expected = x.binary(op, &y, LIMITS).unwrap();
                    let actual = x.binary_in(op, &y, LIMITS, &mut pool).unwrap();
                    assert_eq!(actual, expected);
                    assert_eq!(actual.is_negative(), expected.is_negative());
                }
            }
        }
    }
}

#[test]
fn pooled_single_division_outputs_match_pairs_at_scratch_boundaries() {
    use ruvex_kernel::bigint::Buffers;
    let mut pool = Buffers::<4>::new(256);
    for width in [1, 2, 3, 31, 32, 33, 64] {
        for signs in 0..4 {
            let divisor =
                BigInt::from_words(signs & 1 != 0, &vec![u32::MAX; width], LIMITS).unwrap();
            for size in [width, width + 1, width + 5] {
                for top in [1, u32::MAX] {
                    let mut input = vec![u32::MAX; size];
                    input[size - 1] = top;
                    let dividend = BigInt::from_words(signs & 2 != 0, &input, LIMITS).unwrap();
                    let (q, r) = dividend.div_rem(&divisor, LIMITS).unwrap();
                    let rem = dividend
                        .binary_in(Binary::Remainder, &divisor, LIMITS, &mut pool)
                        .unwrap();
                    let quot = dividend
                        .binary_in(Binary::Divide, &divisor, LIMITS, &mut pool)
                        .unwrap();
                    assert_eq!((q, r), (quot, rem));
                    let (q, r) = dividend.div_rem_in(&divisor, LIMITS, &mut pool).unwrap();
                    assert_eq!(
                        q.binary(Binary::Multiply, &divisor, LIMITS)
                            .unwrap()
                            .binary(Binary::Add, &r, LIMITS)
                            .unwrap(),
                        dividend
                    );
                    pool.recycle(q);
                    pool.recycle(r);
                }
            }
        }
    }
    pool.clear();
    let x = BigInt::from_words(true, &[u32::MAX; 64], LIMITS).unwrap();
    let r = x
        .binary_in(Binary::Remainder, &int(3), LIMITS, &mut pool)
        .unwrap();
    assert_eq!(r, int(0));
    assert_eq!(pool.retained_words(), 0);
    for op in [Binary::Divide, Binary::Remainder] {
        assert_eq!(
            x.binary_in(op, &int(0), LIMITS, &mut pool),
            Err(Error::DivisionByZero)
        );
        assert_eq!(
            x.binary_in(op, &int(1), Limits { work: 1, ..LIMITS }, &mut pool),
            Err(Error::Limit)
        );
    }
}

#[test]
fn shift_budget_covers_inline_spilled_and_early_returns() {
    use ruvex_kernel::bigint::Buffers;
    fn exercise<const N: usize>() {
        let mut pool = Buffers::<N>::new(64);
        for width in 0..=6 {
            let x = BigInt::from_words(true, &vec![1; width], LIMITS).unwrap();
            for shift in [-160i64, -64, -32, -1, 0, 1, 31, 32, 63, 64, 160] {
                let count = int(shift);
                for op in [Binary::Left, Binary::Right] {
                    let left = (op == Binary::Left) ^ (shift < 0);
                    let padding = if width != 0 && left {
                        shift.unsigned_abs() >> 5
                    } else {
                        0
                    };
                    let work = 1 + width as u64 + count.words().len() as u64 + padding;
                    let before = pool.retained_words();
                    assert_eq!(
                        x.binary_in(
                            op,
                            &count,
                            Limits {
                                work: work - 1,
                                ..LIMITS
                            },
                            &mut pool
                        ),
                        Err(Error::Limit)
                    );
                    assert_eq!(before, pool.retained_words());
                    let y = x
                        .binary_in(op, &count, Limits { work, ..LIMITS }, &mut pool)
                        .unwrap();
                    assert_eq!(y, x.binary(op, &count, LIMITS).unwrap());
                    pool.recycle(y);
                }
            }
            let huge = BigInt::from_words(false, &[0, 0, 1], LIMITS).unwrap();
            for op in [Binary::Left, Binary::Right] {
                assert_eq!(
                    x.binary_in(
                        op,
                        &huge,
                        Limits {
                            work: width as u64 + 3,
                            ..LIMITS
                        },
                        &mut pool
                    ),
                    Err(Error::Limit)
                );
                assert_eq!(
                    x.binary_in(op, &huge, Limits { words: 2, ..LIMITS }, &mut pool),
                    Err(Error::Limit)
                );
            }
        }
    }
    exercise::<0>();
    exercise::<4>();
}

#[test]
fn inline_logic_preserves_the_sign_beyond_the_low_word() {
    let max = i128::from(u64::MAX);
    let inputs = [0, 1, 1 << 31, 1 << 32, 1 << 63, max - 1, max];
    for a in inputs {
        for b in inputs {
            for (x, y) in [(a, b), (-a, b), (a, -b), (-a, -b)] {
                for (op, z) in [
                    (Binary::And, x & y),
                    (Binary::Or, x | y),
                    (Binary::Xor, x ^ y),
                ] {
                    let lhs = from_native(x);
                    let rhs = from_native(y);
                    check(&lhs.binary(op, &rhs, LIMITS).unwrap(), z);
                    let limited = lhs.binary(op, &rhs, Limits { words: 2, ..LIMITS });
                    if z.unsigned_abs() > u128::from(u64::MAX) {
                        assert_eq!(limited, Err(Error::Limit));
                    } else {
                        check(&limited.unwrap(), z);
                    }
                }
            }
        }
    }
}

#[test]
fn product_rows_cover_odd_tails_and_long_carries() {
    use ruvex_kernel::bigint::Buffers;
    let mut pool = Buffers::<2>::new(256);
    for n in [2, 3, 6, 7, 8, 9, 10, 15, 16, 17, 31] {
        for m in [2, 3, 7, 8, 9, 13, 16, 33] {
            let x = BigInt::from_words(false, &vec![u32::MAX; n], LIMITS).unwrap();
            let y = BigInt::from_words(true, &vec![u32::MAX; m], LIMITS).unwrap();
            // (B^n - 1)(B^m - 1) = B^(n+m) - B^n - B^m + 1.
            let mut words = vec![0; n + m];
            words[0] = 1;
            words[n.min(m)..].fill(u32::MAX);
            words[n.max(m)] -= 1;
            let z = x
                .binary_in(
                    Binary::Multiply,
                    &y,
                    Limits {
                        words: n + m,
                        ..LIMITS
                    },
                    &mut pool,
                )
                .unwrap();
            assert!(z.is_negative());
            assert_eq!(z.words(), words);
            pool.recycle(z);
            assert_eq!(
                x.binary_in(
                    Binary::Multiply,
                    &y,
                    Limits {
                        words: n + m - 1,
                        ..LIMITS
                    },
                    &mut pool
                ),
                Err(Error::Limit)
            );
        }
    }
}
