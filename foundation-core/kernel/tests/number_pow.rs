use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::with_domain,
    primitive::{Binary, Fallback, Kind},
    typed::{Buffer, Endian, Kind as Lane, Value},
    value::{Column, Mixed, Packed, Scalar, Wide},
};

#[test]
fn exponentiation_observes_sign_and_exponent_precedence() {
    const INF: f64 = f64::INFINITY;
    const NEG: f64 = f64::NEG_INFINITY;
    const NAN: f64 = f64::NAN;
    let cases: &[(f64, f64, f64)] = &[
        (NAN, 0., 1.),
        (NAN, -0., 1.),
        (0., 0., 1.),
        (1., NAN, NAN),
        (-1., INF, NAN),
        (1., NEG, NAN),
        (-1., NEG, NAN),
        (-2., 0.5, NAN),
        (-0., 0.5, 0.),
        (-0., 3., -0.),
        (-0., 4., 0.),
        (-0., -3., NEG),
        (-0., -2., INF),
        (0., -1., INF),
        (0., NEG, INF),
        (NEG, 0.5, INF),
        (NEG, 3., NEG),
        (NEG, -3., -0.),
        (NEG, -2., 0.),
        (-2., INF, INF),
        (-2., NEG, 0.),
        (-0.5, NEG, INF),
        (-0.5, INF, 0.),
        (-1., 9_007_199_254_740_991., -1.),
        (-1., 9_007_199_254_740_992., 1.),
        (-2., -1075., -0.),
        (2., -1074., f64::from_bits(1)),
        (2., 1024., INF),
        (f64::from_bits(1), 1., f64::from_bits(1)),
        (f64::from_bits(1), -1., INF),
        (-3., 5., -243.),
        (-3., -3., -1. / 27.),
        (9., 0.5, 3.),
        (4., -0.5, 0.5),
        (1.0_f64.next_up(), f64::MAX, INF),
        (1.0_f64.next_down(), f64::MAX, 0.),
        (-3., f64::from_bits(1), NAN),
    ];
    for &(x, y, want) in cases {
        let got = Binary::Pow.apply(x, y);
        assert!(
            got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()),
            "{x} ** {y} = {got:?}, expected {want:?}"
        );
    }
    assert_eq!(
        Binary::Pow.checked(Scalar::Null, Scalar::Number(2.)),
        Err(Fallback::Binary(Binary::Pow, Kind::Null, Kind::Number))
    );
}

#[test]
fn powers_near_rounding_and_range_boundaries() {
    // A host pow implementation may lose dozens of ulps when a large
    // exponent magnifies the error in log(x) near one. Round the exact
    // binary64 inputs raised to integer powers at 180 and 360 decimal
    // digits, then round once to binary64. Both precisions agree.
    for (x, y, bits) in [
        (1.0_f64.next_up(), 1e18, 0x53f4_4a12_826f_5073),
        (1.0_f64.next_down(), -1e18, 0x49f2_0479_72b7_28a1),
        (1.0_f64.next_up(), -1e18, 0x2be9_3c23_bab3_4b75),
        (1.0_f64.next_down(), 1e18, 0x35ec_6ab6_c6b3_f2f9),
    ] {
        let got = Binary::Pow.apply(x, y);
        assert!(
            got.to_bits().abs_diff(bits) <= 1,
            "{x:?} ** {y:?} = {got:?}"
        );
    }
    for (x, y) in [
        (f64::MAX, 0.5),
        (f64::from_bits(1), 0.5),
        (0.125, 357.75),
        (2., 1024.0_f64.next_down()),
        (2., (-1075.0_f64).next_up()),
        (0.1, 3.),
        (1.005, 365.),
        (1.5, -777.),
        (1e-150, 2.1),
        (1e105, -3.),
        (101., 0.25),
    ] {
        let got = Binary::Pow.apply(x, y);
        let expected = x.powf(y);
        assert!(
            got.to_bits().abs_diff(expected.to_bits()) <= 1,
            "{x:?} ** {y:?} = {got:?}, expected {expected:?}"
        );
    }
}

#[test]
fn register_aliases_and_typed_writeback_use_the_same_operator() {
    with_domain(NonZeroU64::MIN, |d| {
        macro_rules! check {
            ($layout:ty) => {{
                let mut col = Column::<$layout>::new(d, 0, 2, 4).unwrap();
                col.set_register(0, Scalar::Number(-2.)).unwrap();
                col.set_register(1, Scalar::Number(5.)).unwrap();
                col.binary(1, Binary::Pow, 0, 1).unwrap();
                assert_eq!(col.register(1), Ok(Scalar::Number(-32.)));
            }};
        }
        check!(Wide);
        check!(Mixed);
        check!(Packed);
    });
    let mut buf = Buffer::new(2, 2).unwrap();
    let mut view = buf.view_mut(Lane::Uint8, Endian::NATIVE, 0, 2).unwrap();
    view.set(0, Value::Number(3.)).unwrap();
    view.set(1, Value::Number(6.)).unwrap();
    view.binary(0, 0, Binary::Pow, 1).unwrap();
    assert_eq!(view.get(0), Ok(Value::Number(217.)));
}

#[test]
fn log_reduction_is_continuous_across_table_boundaries() {
    for index in 0..128 {
        let edge = 1.0 + f64::from(2 * index + 1) * (1.0 / 256.0);
        for y in [0.5, 3.25, 1023.5, -1017.75] {
            for x in [edge.next_down(), edge, edge.next_up()] {
                let got = Binary::Pow.apply(x, y);
                let want = x.powf(y);
                assert!(got.to_bits().abs_diff(want.to_bits()) <= 1, "{x:?} ** {y}");
            }
        }
    }
}

#[test]
fn optimized_powers_preserve_rounding_at_midpoints_and_extremes() {
    // MPFR binary64, round to nearest ties to even. Repeated binary64
    // multiplication would give a different last bit on these small powers.
    let cases: &[(f64, f64, f64)] = &[
        (1.0_f64.next_down(), 0.5, 1.0_f64.next_down()),
        (4503599627370495.5, 0.5, 67108864.0_f64.next_down()),
        (f64::MAX, 0.5, 1.3407807929942596e154),
        (
            40.593600374041586,
            -1.498838830689607e-17,
            1.0_f64.next_down(),
        ),
        (40.593600374041586, 2.997677661379214e-17, 1.0_f64.next_up()),
        (1.01, 3.0, 1.0303010000000001),
        (-1.01, 3.0, -1.0303010000000001),
        (0.1, 4.0, 0.00010000000000000002),
        (0.1, 5.0, 1.0000000000000003e-5),
        (-5.12345678, 7.0, -92670.50695222816),
        (1.1250000000000002, 11.0, 3.653236153651968),
        (1.01, 16.0, 1.1725786449236988),
        (
            0.9999997727199501,
            3101858086.885486,
            6.706536785616185e-307,
        ),
        (
            1.450458003348034e-112,
            -0.9138633518397836,
            1.6036210941526393e102,
        ),
        (
            92456.47938193192,
            62.073822866796405,
            1.7976931348621556e308,
        ),
    ];
    for &(x, y, expected) in cases {
        assert_eq!(
            Binary::Pow.apply(x, y).to_bits(),
            expected.to_bits(),
            "{x:?} ** {y:?}"
        );
    }
}

#[test]
fn integer_power_shortcuts_respect_the_normal_exponent_limits() {
    for k in [
        -359, -358, -341, -340, -256, -64, 63, 64, 255, 339, 340, 341, 342,
    ] {
        let first = f64::from_bits(((k + 1023) as u64) << 52);
        for x in [first.next_down(), first, first.next_up(), first * 1.75] {
            for n in [3., 4., 4.5, 5., 7., 12., 16., 17.] {
                for x in [-x, x] {
                    let result = Binary::Pow.apply(x, n);
                    let expected = x.powf(n);
                    if expected.is_nan() {
                        assert!(result.is_nan());
                    } else if expected.is_infinite() || expected == 0.0 {
                        assert_eq!(result.to_bits(), expected.to_bits(), "{x} ** {n}");
                    } else {
                        assert!(
                            result.to_bits().abs_diff(expected.to_bits()) <= 1,
                            "{x} ** {n}"
                        );
                    }
                }
            }
        }
    }
}
