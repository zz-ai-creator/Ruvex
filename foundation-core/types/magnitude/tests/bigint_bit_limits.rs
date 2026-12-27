use ruvex_magnitude::{BigInt, Buffers, Error, Limits};
use ruvex_number::primitive::Binary;

#[test]
fn signed_bitwise_results_cross_inline_and_budget_boundaries() {
    let mut pool = Buffers::<2>::new(16);
    let full = Limits { words: 3, work: 5 };
    let encode = |n: i128| {
        let digits = core::array::from_fn::<_, 3, _>(|i| (n.unsigned_abs() >> (32 * i)) as u32);
        BigInt::from_words(n < 0, &digits, full).unwrap()
    };
    let max = i128::from(u64::MAX);
    let values = [
        -max,
        -(1 << 63),
        -(1 << 32),
        -1,
        0,
        1,
        (1 << 32) - 1,
        1 << 32,
        1 << 63,
        max,
    ];
    for a in values {
        for b in values {
            let (x, y) = (encode(a), encode(b));
            for (op, z) in [
                (Binary::And, a & b),
                (Binary::Or, a | b),
                (Binary::Xor, a ^ b),
            ] {
                for words in 1..=3 {
                    let limits = Limits { words, ..full };
                    let expected = encode(z);
                    let result = if [x.words().len(), y.words().len(), expected.words().len()]
                        .into_iter()
                        .any(|n| n > words)
                    {
                        Err(Error::Limit)
                    } else {
                        Ok(expected)
                    };
                    assert_eq!(x.binary(op, &y, limits), result);
                    let actual = x.binary_in(op, &y, limits, &mut pool);
                    assert_eq!(actual, result);
                    if let Ok(v) = actual {
                        pool.recycle(v);
                    }
                }
            }
        }
    }
}

#[test]
fn mixed_width_logic_preserves_cancellation_and_carries() {
    let limits = Limits { words: 4, work: 9 };
    let encode = |x: i128| {
        let words = core::array::from_fn::<_, 4, _>(|i| (x.unsigned_abs() >> (i * 32)) as u32);
        BigInt::from_words(x < 0, &words, limits).unwrap()
    };
    let mut pool = Buffers::<3>::new(12);
    let mut values = vec![0, 1, -1];
    for shift in [32, 64, 95, 96, 126] {
        let x = 1i128 << shift;
        values.extend([x - 1, x, x + 1, 1 - x, -x, -x - 1]);
    }
    for &a in &values {
        for &b in &values {
            let x = encode(a);
            let y = encode(b);
            for (op, z) in [
                (Binary::And, a & b),
                (Binary::Or, a | b),
                (Binary::Xor, a ^ b),
            ] {
                let expected = encode(z);
                let actual = x.binary_in(op, &y, limits, &mut pool).unwrap();
                assert_eq!(actual, expected);
                assert_eq!(actual.is_negative(), z < 0);
                if expected.words().len() <= 2 {
                    assert_eq!(actual.retained_bytes(), 0);
                }
                pool.recycle(actual);
                assert_eq!(x.binary(op, &y, limits).unwrap(), expected);
            }
        }
    }
}

#[test]
fn logic_rejects_over_budget_inputs_before_consuming_spares() {
    let full = Limits {
        words: 64,
        work: 256,
    };
    for n in 1..=17 {
        for m in [1, n, n + 1] {
            let x = BigInt::from_words(true, &vec![7; n], full).unwrap();
            let y = BigInt::from_words(false, &vec![3; m], full).unwrap();
            for op in [Binary::And, Binary::Or, Binary::Xor] {
                let mut pool = Buffers::<1>::new(64);
                pool.recycle(BigInt::from_words(false, &vec![1; n.max(m).max(3)], full).unwrap());
                let spare = pool.retained_words();
                assert!(spare >= n.max(m));
                for limit in [
                    Limits {
                        words: n.max(m) - 1,
                        ..full
                    },
                    Limits {
                        work: (n + m) as u64,
                        ..full
                    },
                ] {
                    assert_eq!(x.binary_in(op, &y, limit, &mut pool), Err(Error::Limit));
                    assert_eq!(pool.retained_words(), spare);
                }
                let exact = Limits {
                    work: (n + m + 1) as u64,
                    ..full
                };
                assert_eq!(
                    x.binary_in(op, &y, exact, &mut pool),
                    x.binary(op, &y, full)
                );
            }
        }
    }
}
