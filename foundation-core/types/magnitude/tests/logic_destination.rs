use ruvex_magnitude::{BigInt, Buffers, Limits, Logic};
use ruvex_number::primitive::Binary;
#[test]
fn alternating_widths() {
    let full = Limits {
        words: 130,
        work: 10000,
    };
    let mut dst = BigInt::from_i64(0);
    for cap in [0, 3, 1024] {
        let mut spare = Buffers::<1>::new(cap);
        for n in [1, 2, 3, 4, 16, 64, 128] {
            for m in [1, 2, 3, n] {
                for sign in 0..4 {
                    for a in [0, 1, u32::MAX] {
                        let mut src = vec![a; n];
                        if a == 0 {
                            src[n - 1] = 1;
                        }
                        let x = BigInt::from_words(sign & 1 != 0, &src, full).unwrap();
                        let y =
                            BigInt::from_words(sign & 2 != 0, &vec![u32::MAX; m], full).unwrap();
                        for (kind, op) in [
                            (Logic::And, Binary::And),
                            (Logic::Or, Binary::Or),
                            (Logic::Xor, Binary::Xor),
                        ] {
                            for words in [130, n, n - 1] {
                                let l = Limits { words, ..full };
                                let old = BigInt::from_words(dst.is_negative(), dst.words(), full)
                                    .unwrap();
                                let expected = x.binary(op, &y, l);
                                let res = x.logic_into(kind, &y, &mut dst, &mut spare, l);
                                match expected {
                                    Ok(z) => {
                                        res.unwrap();
                                        assert_eq!(dst, z);
                                    }
                                    Err(e) => {
                                        assert_eq!(res, Err(e));
                                        assert_eq!(dst, old);
                                    }
                                }
                                assert!(spare.retained_words() <= cap);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn simultaneous_borrow_and_carry_match_signed_native_words() {
    let limits = Limits {
        words: 8,
        work: 1024,
    };
    let integer = |x: i128| {
        let words: [u32; 4] = core::array::from_fn(|i| (x.unsigned_abs() >> (32 * i)) as u32);
        BigInt::from_words(x < 0, &words, limits).unwrap()
    };
    let mut dst = integer(0);
    let mut spare = Buffers::<1>::new(8);
    let mut inputs = vec![i128::MIN, i128::MAX, 0, -1, 1];
    for shift in [31, 32, 63, 64, 95, 96, 126] {
        let bit = 1i128 << shift;
        for n in [bit - 1, bit, bit + 1] {
            inputs.extend([n, -n]);
        }
    }
    for &x in &inputs {
        for &y in &inputs {
            let a = integer(x);
            let b = integer(y);
            for (kind, expected) in [(Logic::And, x & y), (Logic::Or, x | y), (Logic::Xor, x ^ y)] {
                a.logic_into(kind, &b, &mut dst, &mut spare, limits)
                    .unwrap();
                assert_eq!(dst, integer(expected));
            }
        }
    }
}

#[test]
fn independent_borrow_runs_cross_destination_boundaries() {
    let limits = Limits {
        words: 132,
        work: 1024,
    };
    let power = |n: usize| {
        let mut words = vec![0; n + 1];
        words[n] = 1;
        BigInt::from_words(true, &words, limits).unwrap()
    };
    let mut dst = BigInt::from_i64(0);
    let mut spare = Buffers::<2>::new(264);
    for i in [0, 1, 2, 3, 7, 8, 16, 65, 128] {
        for j in [128, 64, 17, 8, 4, 2, 1, 0] {
            let (a, b) = (power(i), power(j));
            let (lo, hi) = (i.min(j), i.max(j));
            // Negative powers have a run of low zero words and infinite ones above.
            let mut span = vec![0; hi];
            span[lo..].fill(u32::MAX);
            for (kind, expected) in [
                (Logic::And, power(hi)),
                (Logic::Or, power(lo)),
                (
                    Logic::Xor,
                    BigInt::from_words(false, &span, limits).unwrap(),
                ),
            ] {
                a.logic_into(kind, &b, &mut dst, &mut spare, limits)
                    .unwrap();
                assert_eq!(dst, expected);
            }
        }
    }
}
