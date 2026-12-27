use ruvex_kernel::{
    bigint::{BigInt, Destination, Limits},
    primitive::{Binary, Unary},
};
const FULL: Limits = Limits {
    words: 64,
    work: 1_000_000,
};
#[test]
fn destination_matches_owned_results() {
    use Binary::*;
    let mut slot = Destination::<4>::new(64);
    for n in [1, 2, 3, 8, 16] {
        for neg in [false, true] {
            let a = BigInt::from_words(neg, &vec![u32::MAX; n], FULL).unwrap();
            for b in [
                BigInt::from_i64(0),
                BigInt::from_i64(-33),
                BigInt::from_words(!neg, &[0, 0, 0, 1], FULL).unwrap(),
            ] {
                for op in [
                    Add,
                    Subtract,
                    Multiply,
                    Pow,
                    Divide,
                    Remainder,
                    And,
                    Or,
                    Xor,
                    Left,
                    Right,
                    LogicalRight,
                ] {
                    for limits in [
                        FULL,
                        Limits {
                            words: n,
                            work: 1000,
                        },
                        Limits { words: 64, work: 0 },
                    ] {
                        assert_eq!(
                            slot.binary(op, &a, &b, limits),
                            a.binary(op, &b, limits).as_ref().map_err(|e| *e),
                            "{op:?} {n}"
                        );
                    }
                }
            }
            for op in [
                Unary::Plus,
                Unary::Negate,
                Unary::Increment,
                Unary::Decrement,
                Unary::BitNot,
            ] {
                assert_eq!(
                    slot.unary(op, &a, FULL),
                    a.unary(op, FULL).as_ref().map_err(|e| *e)
                );
            }
        }
    }
}
#[test]
fn detach_and_error_preserve_independent_values() {
    let mut first = Destination::<2>::new(16);
    let mut second = Destination::<0>::new(0);
    let x = BigInt::from_words(false, &[123; 12], FULL).unwrap();
    let a = first.unary(Unary::BitNot, &x, FULL).unwrap();
    let b = second.unary(Unary::BitNot, a, FULL).unwrap();
    assert_eq!(b, &x);
    assert!(
        second
            .binary(Binary::Divide, a, &BigInt::from_i64(0), FULL)
            .is_err()
    );
    let saved = second.take();
    first.clear();
    assert_eq!(first.retained_bytes(), 0);
    assert_eq!(second.retained_bytes(), 0);
    assert_eq!(saved, x);
}

#[test]
fn quotient_scratch_and_remainder_survive_width_changes() {
    let mut slot = Destination::<2>::new(32);
    let mut seed = 73191u32;
    for i in 0..2048 {
        let mut make = |n, negative| {
            let v: Vec<_> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed
                })
                .collect();
            BigInt::from_words(negative, &v, FULL).unwrap()
        };
        let a = make(i % 39, i & 1 == 1);
        let b = make((i / 7) % 21, i & 2 != 0);
        for op in [Binary::Divide, Binary::Remainder] {
            let old = slot.current().words().to_vec();
            let neg = slot.current().is_negative();
            let limits = if i % 9 == 0 {
                Limits { work: 50, ..FULL }
            } else {
                FULL
            };
            let expected = a.binary(op, &b, limits);
            assert_eq!(
                slot.binary(op, &a, &b, limits),
                expected.as_ref().map_err(|e| *e)
            );
            if expected.is_err() {
                assert_eq!(slot.current().words(), old);
                assert_eq!(slot.current().is_negative(), neg);
            }
            assert!(slot.retained_bytes() - slot.current().retained_bytes() <= 32 * 4);
        }
    }
}

#[test]
fn independent_division_matches_both_outputs_across_scratch_boundary() {
    for width in [1, 2, 3, 31, 32, 33, 63] {
        for n in [width - 1, width, width + 1, 64] {
            for neg in [false, true] {
                let a = BigInt::from_words(neg, &vec![0x9abcdef0; n], FULL).unwrap();
                for high in [1, 0x80000000, u32::MAX] {
                    let mut digits = vec![0xfffffff1; width];
                    digits[width - 1] = high;
                    let b = BigInt::from_words(!neg, &digits, FULL).unwrap();
                    let (q, r) = a.div_rem(&b, FULL).unwrap();
                    assert_eq!(a.binary(Binary::Divide, &b, FULL).unwrap(), q);
                    assert_eq!(a.binary(Binary::Remainder, &b, FULL).unwrap(), r);
                    let charge = 1 + n as u64 + width as u64 + 96 * n as u64 * width as u64;
                    for op in [Binary::Divide, Binary::Remainder] {
                        assert!(
                            a.binary(
                                op,
                                &b,
                                Limits {
                                    words: 64,
                                    work: charge
                                }
                            )
                            .is_ok()
                        );
                        assert_eq!(
                            a.binary(
                                op,
                                &b,
                                Limits {
                                    words: 64,
                                    work: charge - 1
                                }
                            ),
                            Err(ruvex_kernel::bigint::Error::Limit)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn reused_shifts_round_and_shrink_at_word_boundaries() {
    let mut slot = Destination::<0>::new(0);
    let warm = BigInt::from_words(false, &[7; 9], FULL).unwrap();
    for words in [
        &[1, 0, 1][..],
        &[1, u32::MAX, u32::MAX, u32::MAX],
        &[u32::MAX; 6],
        &[0, 0, 0, 1],
    ] {
        for negative in [true, false] {
            let x = BigInt::from_words(negative, words, FULL).unwrap();
            for shift in [-64, -33, -32, -31, -1, 0, 1, 31, 32, 33, 64] {
                let count = BigInt::from_i64(shift);
                for op in [Binary::Left, Binary::Right] {
                    slot.unary(Unary::Negate, &warm, FULL).unwrap();
                    for max in [words.len() - 1, words.len(), 64] {
                        let limits = Limits { words: max, ..FULL };
                        let old = slot.current().words().to_vec();
                        let sign = slot.current().is_negative();
                        let expected = x.binary(op, &count, limits);
                        assert_eq!(
                            slot.binary(op, &x, &count, limits),
                            expected.as_ref().map_err(|e| *e)
                        );
                        if expected.is_err() {
                            assert_eq!(slot.current().words(), old);
                            assert_eq!(slot.current().is_negative(), sign);
                        }
                    }
                }
            }
        }
    }
}
