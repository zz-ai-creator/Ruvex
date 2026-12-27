use ruvex_kernel::bigint::{BigInt, Error, Limits};

const LIMIT: Limits = Limits {
    words: 34,
    work: 4096,
};

#[test]
fn exact_integer_inputs_and_limits() {
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        -0.5,
        1.25,
        -999.875,
        4503599627370495.5,
    ] {
        assert_eq!(BigInt::from_f64(value, LIMIT), Err(Error::NonInteger));
    }
    for value in [0., -0.] {
        let n = BigInt::from_f64(value, LIMIT).unwrap();
        assert_eq!(n, BigInt::from_i64(0));
        assert_eq!(n.to_f64().to_bits(), 0);
    }
    for (value, words) in [
        (1., 1),
        (4294967296., 2),
        (18446744073709551616., 3),
        (f64::MAX, 32),
    ] {
        let fit = Limits {
            words,
            work: words as u64 + 1,
        };
        assert_eq!(BigInt::from_f64(value, fit).unwrap().to_f64(), value);
        assert_eq!(
            BigInt::from_f64(
                value,
                Limits {
                    words: words - 1,
                    ..fit
                }
            ),
            Err(Error::Limit)
        );
        assert_eq!(
            BigInt::from_f64(
                value,
                Limits {
                    work: words as u64,
                    ..fit
                }
            ),
            Err(Error::Limit)
        );
    }
}

#[test]
fn signed_and_unsigned_casts_agree() {
    let mut bits = 0x52d20bd6754f1a8du128;
    for i in 0..65536 {
        bits = bits
            .wrapping_mul(0xda942042e4dd58b5)
            .wrapping_add(0x1442695040888963407);
        let value = bits >> (i % 128);
        let limbs = [
            value as u32,
            (value >> 32) as u32,
            (value >> 64) as u32,
            (value >> 96) as u32,
        ];
        for negative in [true, false] {
            let n = BigInt::from_words(negative, &limbs, LIMIT).unwrap();
            let expected = if negative && value != 0 {
                -(value as f64)
            } else {
                value as f64
            };
            assert_eq!(n.to_f64().to_bits(), expected.to_bits());
        }
    }
}

#[test]
fn integer_round_trips_cover_all_exponents() {
    let mut state = 5u64;
    for exp in 0..=1023u64 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let frac = state & ((1u64 << 52) - 1) & (u64::MAX << 52u64.saturating_sub(exp));
        for sign in [0, 1u64 << 63] {
            let bits = sign | ((1023 + exp) << 52) | frac;
            let n = BigInt::from_f64(f64::from_bits(bits), LIMIT).unwrap();
            assert_eq!(n.to_f64().to_bits(), bits);
        }
    }
}

#[test]
fn carry_sticky_and_overflow() {
    let cast = |limbs: &[u32]| BigInt::from_words(false, limbs, LIMIT).unwrap().to_f64();
    // 2^128 + half an ulp. Extra low bits break the exact even tie.
    let power = f64::from_bits((1023 + 128) << 52);
    assert_eq!(cast(&[0, 0, 1 << 11, 0, 1]), power);
    assert_eq!(cast(&[1, 0, 1 << 11, 0, 1]).to_bits(), power.to_bits() + 1);
    assert_eq!(cast(&[0, 0, 3 << 11, 0, 1]).to_bits(), power.to_bits() + 2);
    let mut a = [u32::MAX; 32];
    a[..30].fill(0);
    a[30] = u32::MAX << 10;
    assert_eq!(cast(&a), f64::INFINITY);
    a[30] -= 1;
    a[..30].fill(u32::MAX);
    assert_eq!(cast(&a), f64::MAX);
    assert_eq!(cast(&[u32::MAX; 33]), f64::INFINITY);
}
