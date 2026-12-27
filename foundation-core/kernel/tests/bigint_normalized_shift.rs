use ruvex_kernel::{
    bigint::{BigInt, Buffers, Limits},
    primitive::Binary,
};

#[test]
fn shifts_preserve_canonical_magnitude_and_round_down() {
    let limits = Limits {
        words: 4,
        work: 256,
    };
    let mut pool = Buffers::<2>::new(8);
    for x in [
        i64::MIN,
        -4294967297,
        -4294967296,
        -3,
        -1,
        0,
        1,
        3,
        4294967296,
        i64::MAX,
    ] {
        let input = BigInt::from_i64(x);
        for shift in 0..=64 {
            let count = BigInt::from_i64(shift);
            for (op, result) in [
                (Binary::Left, i128::from(x) << shift),
                (Binary::Right, i128::from(x) >> shift),
            ] {
                let words =
                    core::array::from_fn::<_, 4, _>(|i| (result.unsigned_abs() >> (32 * i)) as u32);
                let expected = BigInt::from_words(result < 0, &words, limits).unwrap();
                let actual = input.binary_in(op, &count, limits, &mut pool).unwrap();
                assert_eq!(actual, expected);
                assert_eq!(input.binary(op, &count, limits).unwrap(), expected);
                pool.recycle(actual);
            }
        }
    }
}

#[test]
fn inline_shift_respects_word_and_work_limits() {
    use ruvex_kernel::bigint::Error;
    let limits = Limits { words: 2, work: 4 };
    let max = BigInt::from_words(true, &[u32::MAX; 2], limits).unwrap();
    let one = BigInt::from_i64(1);
    assert_eq!(max.binary(Binary::Left, &one, limits), Err(Error::Limit));
    assert_eq!(
        max.binary(Binary::Right, &one, limits).unwrap(),
        BigInt::from_i64(i64::MIN)
    );
    let count = BigInt::from_i64(32);
    assert_eq!(
        one.binary(Binary::Left, &count, Limits { work: 3, ..limits }),
        Err(Error::Limit)
    );
    assert_eq!(
        one.binary(Binary::Left, &count, limits).unwrap(),
        BigInt::from_i64(1_i64 << 32)
    );
    assert_eq!(
        BigInt::from_i64(1 << 31).binary(Binary::Left, &one, Limits { words: 1, ..limits }),
        Err(Error::Limit)
    );
    let huge = BigInt::from_words(false, &[0, 1], limits).unwrap();
    assert_eq!(one.binary(Binary::Left, &huge, limits), Err(Error::Limit));
    assert_eq!(
        BigInt::from_i64(-1)
            .binary(Binary::Right, &huge, limits)
            .unwrap(),
        BigInt::from_i64(-1)
    );
}

#[test]
fn initialized_buffers_match_owned_shifts_across_word_boundaries() {
    let limits = Limits {
        words: 64,
        work: 256,
    };
    for n in 3..=18 {
        for negative in [false, true] {
            for top in [1, u32::MAX] {
                let mut words = vec![u32::MAX; n];
                words[n - 1] = top;
                let input = BigInt::from_words(negative, &words, limits).unwrap();
                for amount in [-65, -64, -33, -32, -31, -1, 0, 1, 31, 32, 33, 64, 65] {
                    let count = BigInt::from_i64(amount);
                    for op in [Binary::Left, Binary::Right] {
                        let expected = input.binary(op, &count, limits).unwrap();
                        let right = matches!(op, Binary::Right) ^ (amount < 0);
                        let width = if right {
                            n - (amount.unsigned_abs() as usize >> 5)
                        } else {
                            expected.words().len()
                        };
                        let mut pool = Buffers::<1>::new(64);
                        pool.recycle(
                            BigInt::from_words(false, &vec![0xdead_beef; width], limits).unwrap(),
                        );
                        assert_eq!(
                            input.binary_in(op, &count, limits, &mut pool).unwrap(),
                            expected
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn pooled_and_owned_shifts_agree_at_inline_and_budget_edges() {
    let mut pool = Buffers::<2>::new(12);
    for x in [0, 1, -1, 3, -3, i64::MIN, i64::MAX] {
        let value = BigInt::from_i64(x);
        for amount in [-65, -64, -63, -32, -1, 0, 1, 31, 32, 63, 64, 65, 1i64 << 32] {
            let count = BigInt::from_i64(amount);
            for op in [Binary::Left, Binary::Right] {
                for words in 0..=5 {
                    for work in 0..=7 {
                        let limits = Limits { words, work };
                        let result = value.binary_in(op, &count, limits, &mut pool);
                        assert_eq!(
                            result,
                            value.binary(op, &count, limits),
                            "{x} {op:?} {amount} {limits:?}"
                        );
                        if let Ok(v) = result {
                            pool.recycle(v);
                        }
                    }
                }
            }
        }
    }
}
