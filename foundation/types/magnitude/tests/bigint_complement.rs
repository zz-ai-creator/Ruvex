use ruvex_magnitude::{BigInt, Buffers, Limits};
use ruvex_number::primitive::{Binary, Unary};
#[test]
fn complement_preserves_xor_limits_and_sign() {
    let full = Limits {
        words: 130,
        work: 1000000,
    };
    let mut pool = Buffers::<3>::new(1024);
    let minus_one = BigInt::from_i64(-1);
    for len in 0..=128 {
        for negative in [false, true] {
            for pattern in [0, u32::MAX, 0x55555555, 1] {
                let mut digits = vec![pattern; len];
                if pattern == 0 && len > 0 {
                    digits[len - 1] = 1;
                }
                let x = BigInt::from_words(negative, &digits, full).unwrap();
                for limit in [len.saturating_sub(1), len, len + 1] {
                    for work in [len as u64 + 1, len as u64 + 2, 1000000] {
                        let l = Limits { words: limit, work };
                        let expected = x.binary(Binary::Xor, &minus_one, l);
                        let actual = x.unary_in(Unary::BitNot, l, &mut pool);
                        assert_eq!(actual, expected);
                        assert_eq!(x.unary(Unary::BitNot, l), expected);
                        if let Ok(v) = actual {
                            assert_eq!(v.unary(Unary::BitNot, full).unwrap(), x);
                            pool.recycle(v);
                        }
                        assert!(pool.retained_words() <= 1024);
                    }
                }
            }
        }
    }
}

#[test]
fn inline_complement_matches_signed_arithmetic_at_word_boundaries() {
    let full = Limits { words: 3, work: 16 };
    let mut pool = Buffers::<1>::new(16);
    for magnitude in [
        0,
        1,
        2,
        (1u64 << 32) - 1,
        1u64 << 32,
        (1u64 << 32) + 1,
        1u64 << 63,
        u64::MAX - 1,
        u64::MAX,
    ] {
        for negative in [false, true] {
            let value = if negative {
                -i128::from(magnitude)
            } else {
                i128::from(magnitude)
            };
            let expected = !value;
            let abs = expected.unsigned_abs();
            let x = BigInt::from_words(
                negative,
                &[magnitude as u32, (magnitude >> 32) as u32],
                full,
            )
            .unwrap();
            let y = BigInt::from_words(
                expected < 0,
                &[abs as u32, (abs >> 32) as u32, (abs >> 64) as u32],
                full,
            )
            .unwrap();
            let actual = x.unary_in(Unary::BitNot, full, &mut pool).unwrap();
            assert_eq!(actual, y);
            assert_eq!(actual.is_negative(), expected < 0);
            assert_eq!(actual.words().len(), y.words().len());
            pool.recycle(actual);
        }
    }
}

#[test]
fn complement_handles_each_carry_boundary_with_reused_storage() {
    let limits = Limits {
        words: 66,
        work: 1024,
    };
    let mut pool = Buffers::<1>::new(66);
    for len in [3, 4, 7, 16, 32, 65] {
        for run in 0..=len {
            for negative in [false, true] {
                let mut input = vec![0x87234567; len];
                input[..run].fill(if negative { 0 } else { u32::MAX });
                if negative && run + 1 == len {
                    input[run] = 1;
                }
                let x = BigInt::from_words(negative, &input, limits).unwrap();
                let expected = x
                    .binary(Binary::Xor, &BigInt::from_i64(-1), limits)
                    .unwrap();
                let result = x.unary_in(Unary::BitNot, limits, &mut pool).unwrap();
                assert_eq!(result, expected);
                assert_eq!(result.unary(Unary::BitNot, limits).unwrap(), x);
                if result.words().len() <= 2 {
                    assert_eq!(result.retained_bytes(), 0);
                }
                pool.recycle(result);
            }
        }
    }
}
