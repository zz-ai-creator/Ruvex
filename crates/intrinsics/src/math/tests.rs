use super::*;
extern crate std;

#[test]
fn all_positive_half_intervals_and_reflections() {
    fn half(n: u32) -> f64 {
        let exponent = n >> 10;
        let m = n & 1023;
        if exponent == 0 {
            f64::from(m) / 16777216.0
        } else {
            f64::from_bits((u64::from(exponent + 1008) << 52) | (u64::from(m) << 42))
        }
    }
    for i in 0..=0x7bff {
        let a = half(i);
        let b = half(i + 1);
        let mid = (a + b) / 2.0;
        let hi = if i == 0x7bff { f64::INFINITY } else { b };
        for (v, expected) in [
            (a, a),
            (mid.next_down(), a),
            (mid, if i % 2 == 0 { a } else { hi }),
            (mid.next_up(), hi),
        ] {
            assert_eq!(f16round(v).to_bits(), expected.to_bits());
            assert_eq!(f16round(-v).to_bits(), (-expected).to_bits());
        }
    }
    assert!(f16round(f64::NAN).is_nan());
    assert_eq!(f16round(f64::NEG_INFINITY), f64::NEG_INFINITY);
}

#[test]
fn portable_root_and_integral_rounding_across_binary_exponents() {
    let mut state = 0xd9a407afc138bc11_u64;
    for exponent in 0..=2046_u64 {
        for i in 0..12 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let bits = (exponent << 52)
                | (match i {
                    0 => 0,
                    1 => 1,
                    2 => u64::MAX,
                    _ => state,
                } & ((1 << 52) - 1));
            let v = f64::from_bits(bits);
            assert_eq!(sqrt(v).to_bits(), v.sqrt().to_bits());
            for x in [v, -v] {
                assert_eq!(
                    round(x, Rounding::TowardZero).to_bits(),
                    x.trunc().to_bits()
                );
                assert_eq!(round(x, Rounding::Up).to_bits(), x.ceil().to_bits());
                assert_eq!(round(x, Rounding::Down).to_bits(), x.floor().to_bits());
                let expected = if x - x.trunc() == -0.5 {
                    x.trunc()
                } else {
                    x.round()
                };
                assert_eq!(round(x, Rounding::Nearest).to_bits(), expected.to_bits());
            }
        }
    }
    assert_eq!(sqrt(-0.0).to_bits(), (-0.0_f64).to_bits());
    assert!(sqrt(-1.0).is_nan());
    assert!(sqrt(f64::NAN).is_nan());
    assert_eq!(sqrt(f64::INFINITY), f64::INFINITY);
}

#[track_caller]
fn within_four_steps(a: f64, b: f64, x: f64) {
    if a.is_nan() && b.is_nan() {
        return;
    }
    assert!(
        a.to_bits().abs_diff(b.to_bits()) <= 4,
        "input {x}, {a} vs {b}"
    );
}

#[test]
fn octants_zeros_poles_and_extreme_exponents() {
    let check = |x: f64| {
        let (s, c) = sin_cos(x);
        within_four_steps(s, x.sin(), x);
        within_four_steps(c, x.cos(), x);
        within_four_steps(s / c, x.tan(), x);
        within_four_steps(asin(x), x.asin(), x);
        within_four_steps(acos(x), x.acos(), x);
        within_four_steps(atan2(x, 1.), x.atan(), x);
        // Host asinh/acosh can overflow internally when squaring finite inputs.
        // At this magnitude their corrections to ln(2|x|) are below one ulp.
        let large = x.abs().ln() + core::f64::consts::LN_2;
        let sh = if x.abs() > 1e150 {
            large
        } else {
            x.abs().asinh()
        };
        let ch = if x > 1e150 { large } else { x.acosh() };
        within_four_steps(asinh(x), sh.copysign(x), x);
        within_four_steps(acosh(x), ch, x);
    };
    let poles = [
        -0.0,
        0.0,
        -1.0,
        1.0,
        -f64::MAX,
        f64::MAX,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NAN,
    ];
    for x in poles {
        check(x);
        for y in poles {
            within_four_steps(atan2(y, x), y.atan2(x), x);
        }
    }
    for i in -256..=256 {
        let x = f64::from(i) * core::f64::consts::FRAC_PI_2;
        check(x);
        check(x.next_down());
        check(x.next_up());
        check(f64::from(i) / 256.);
    }
    for i in 0..=2046 {
        let a = f64::from_bits((i << 52) | 0xacea3d9743e62);
        check(a);
        check(-a);
    }
}

#[test]
fn random_range_and_bucket_smoke_check() {
    let mut buckets = [0usize; 16];
    for i in 1..=65536 {
        let x = random(42, i);
        assert!((0.0..1.0).contains(&x));
        buckets[(x * 16.0) as usize] += 1;
    }
    assert!(buckets.iter().all(|b| (3600..4600).contains(b)));
}

#[test]
fn binary16_all_patterns_and_canonical_nans() {
    for bits in 0..=u16::MAX {
        let value = super::half_value(bits);
        let nan = (bits & 0x7fff) > 0x7c00;
        assert_eq!(nan, value.is_nan());
        assert_eq!(super::half_bits(value), if nan { 0x7e00 } else { bits });
    }
    assert_eq!(super::half_value(0x8000).to_bits(), (-0f64).to_bits());
    assert_eq!(super::half_value(1), 1. / 16777216.);
    assert_eq!(super::half_value(0x7bff), 65504.);
    assert_eq!(super::half_bits(1. + 1. / 2048.), 0x3c00);
}
