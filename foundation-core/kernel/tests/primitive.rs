use core::num::NonZeroU64;
use ruvex_kernel::identity::with_domain;
use ruvex_kernel::primitive::{
    Binary, Equality, Fallback, Kind, Predicate, Relation, Unary, to_int32, to_uint32, truth,
};
use ruvex_kernel::value::Scalar::*;

#[test]
fn all_exponents_convert_modulo_32_bits() {
    // Independent floating-point oracle, including values outside i64.
    for sign in [0, 1u64 << 63] {
        for exponent in 0..2048u64 {
            for fraction in [0, 1, 0x9876_5432_10ab, (1u64 << 52) - 1] {
                let bits = sign | (exponent << 52) | fraction;
                let n = f64::from_bits(bits);
                let expected = if n.is_finite() {
                    (n.trunc() % 4_294_967_296.0) as i64 as u32
                } else {
                    0
                };
                assert_eq!(to_uint32(n), expected, "{bits:016x}");
                assert_eq!(to_int32(n), expected as i32, "{bits:016x}");
            }
        }
    }
}

#[test]
fn arithmetic_does_not_wrap_at_the_signed_integer_boundary() {
    let min = f64::from(i32::MIN);
    let max = f64::from(i32::MAX);
    for (op, n, expected) in [
        (Unary::Negate, min, 2_147_483_648.0),
        (Unary::Increment, max, 2_147_483_648.0),
        (Unary::Decrement, min, -2_147_483_649.0),
    ] {
        assert_eq!(op.checked(Number(n)), Ok(expected));
    }
    for (op, x, y, expected) in [
        (Binary::Add, max, max, 4_294_967_294.0),
        (Binary::Subtract, min, 1.0, -2_147_483_649.0),
        (Binary::Multiply, max, 3.0, 6_442_450_941.0),
        (Binary::Divide, min, -1.0, 2_147_483_648.0),
        (Binary::Divide, 1.0, -0.0, f64::NEG_INFINITY),
        (Binary::Remainder, -13.5, 5.0, -3.5),
        (Binary::Remainder, 9.0, f64::INFINITY, 9.0),
        (Binary::Add, f64::MAX, f64::MAX, f64::INFINITY),
    ] {
        assert_eq!(op.checked(Number(x), Number(y)), Ok(expected));
    }
}

#[test]
fn arithmetic_preserves_observable_signs_and_exceptional_results() {
    for n in [
        Unary::Plus.apply(-0.0),
        Unary::Negate.apply(0.0),
        Binary::Add.apply(-0.0, -0.0),
        Binary::Subtract.apply(-0.0, 0.0),
        Binary::Multiply.apply(-1.0, 0.0),
        Binary::Divide.apply(1.0, f64::NEG_INFINITY),
        Binary::Remainder.apply(-4.0, 2.0),
    ] {
        assert_eq!(n.to_bits(), (-0.0f64).to_bits());
    }
    assert_eq!(Unary::Negate.apply(-0.0).to_bits(), 0);
    let payload = f64::from_bits(0xffff_0123_4567_89ab);
    assert_eq!(Unary::Plus.apply(payload).to_bits(), payload.to_bits());
    for n in [
        Binary::Add.apply(payload, 0.0),
        Binary::Subtract.apply(f64::INFINITY, f64::INFINITY),
        Binary::Multiply.apply(f64::INFINITY, 0.0),
        Binary::Divide.apply(0.0, 0.0),
        Binary::Remainder.apply(1.0, 0.0),
        Binary::Remainder.apply(f64::INFINITY, 2.0),
    ] {
        assert!(n.is_nan());
    }
}

#[test]
fn bitwise_results_use_signed_values_except_for_logical_right() {
    assert_eq!(Unary::BitNot.checked(Number(f64::NAN)), Ok(-1.0));
    assert_eq!(Unary::BitNot.apply(4_294_967_295.75), 0.0);
    for (op, x, y, expected) in [
        (Binary::And, -1.0, 2_147_483_648.0, -2_147_483_648.0),
        (Binary::Or, f64::NAN, f64::INFINITY, 0.0),
        (Binary::Or, 4_294_967_296.5, 5.5, 5.0),
        (Binary::Xor, -7.25, 3.99, -6.0),
        (Binary::Left, 1.0, -1.0, -2_147_483_648.0),
        (Binary::Left, 1.0, 32.75, 1.0),
        (Binary::Left, 2_147_483_648.0, 1.0, 0.0),
        (Binary::Right, -3.5, 33.0, -2.0),
        (Binary::Right, -1.0, f64::NEG_INFINITY, -1.0),
        (Binary::LogicalRight, -1.0, 0.0, 4_294_967_295.0),
        (Binary::LogicalRight, -1.0, 4_294_967_297.0, 2_147_483_647.0),
    ] {
        assert_eq!(op.checked(Number(x), Number(y)), Ok(expected));
    }
}

#[test]
fn predicates_do_not_coerce_null_boolean_or_undefined() {
    for v in [Undefined, Null, Bool(false), Bool(true)] {
        assert_eq!(Predicate::Nullish.test(v), matches!(v, Undefined | Null));
        for p in [
            Predicate::Number,
            Predicate::Finite,
            Predicate::Integer,
            Predicate::SafeInteger,
            Predicate::NaN,
            Predicate::NegativeZero,
        ] {
            assert!(!p.test(v));
        }
    }
    for n in [
        -0.0,
        0.0,
        f64::from_bits(1),
        -0.5,
        1.0,
        -9_007_199_254_740_991.0,
        9_007_199_254_740_992.0,
        f64::MAX,
        f64::INFINITY,
        f64::NAN,
    ] {
        let v = Number(n);
        let integer = n.is_finite() && n.trunc() == n;
        assert!(Predicate::Number.test(v));
        assert!(!Predicate::Nullish.test(v));
        assert_eq!(Predicate::Finite.test(v), n.is_finite());
        assert_eq!(Predicate::NaN.test(v), n.is_nan());
        assert_eq!(Predicate::Integer.test(v), integer);
        assert_eq!(
            Predicate::SafeInteger.test(v),
            integer && n.abs() < 9_007_199_254_740_992.0
        );
        assert_eq!(
            Predicate::NegativeZero.test(v),
            n == 0.0 && n.is_sign_negative()
        );
    }
}

#[test]
fn unordered_relations_and_three_equality_modes() {
    let nan = Number(f64::from_bits(0xfffb_0000_0000_0001));
    for relation in [
        Relation::Less,
        Relation::LessEqual,
        Relation::Greater,
        Relation::GreaterEqual,
    ] {
        assert_eq!(relation.checked(nan, Number(0.0)), Ok(false));
        assert_eq!(relation.checked(Number(-1.0), nan), Ok(false));
        let inclusive = matches!(relation, Relation::LessEqual | Relation::GreaterEqual);
        assert_eq!(relation.checked(Number(0.0), Number(-0.0)), Ok(inclusive));
        assert_eq!(
            relation.checked(Number(-1.0), Number(f64::INFINITY)),
            Ok(matches!(relation, Relation::Less | Relation::LessEqual))
        );
    }
    for mode in [
        Equality::Strict,
        Equality::SameValue,
        Equality::SameValueZero,
    ] {
        assert_eq!(
            mode.checked(nan, Number(f64::NAN)),
            Ok(mode != Equality::Strict)
        );
        assert_eq!(
            mode.checked(Number(0.0), Number(-0.0)),
            Ok(mode != Equality::SameValue)
        );
        assert_eq!(mode.checked(Bool(true), Number(1.0)), Ok(false));
        assert_eq!(mode.checked(Undefined, Null), Ok(false));
        assert_eq!(mode.checked(Bool(false), Bool(true)), Ok(false));
        for v in [
            Undefined,
            Null,
            Bool(true),
            Number(0.0),
            Number(f64::INFINITY),
        ] {
            assert_eq!(mode.checked(v, v), Ok(true));
        }
    }
}

#[test]
fn truth_and_identity_leave_content_to_the_owner() {
    for v in [
        Undefined,
        Null,
        Bool(false),
        Number(0.0),
        Number(-0.0),
        Number(f64::NAN),
    ] {
        assert_eq!(truth(v), Ok(false));
    }
    for v in [
        Bool(true),
        Number(f64::from_bits(1)),
        Number(f64::NEG_INFINITY),
    ] {
        assert_eq!(truth(v), Ok(true));
    }
    with_domain(NonZeroU64::MIN, |d| {
        let mut objects = d.heap(2).unwrap();
        let mut symbols = d.heap(2).unwrap();
        let a = Object(objects.insert(()).unwrap());
        let b = Object(objects.insert(()).unwrap());
        let x = Symbol(symbols.insert(()).unwrap());
        let y = Symbol(symbols.insert(()).unwrap());
        let mut strings = d.heap(2).unwrap();
        let mut integers = d.heap(2).unwrap();
        let text = String(strings.insert("same").unwrap());
        let other = String(strings.insert("same").unwrap());
        let big = BigInt {
            negative: false,
            words: integers.insert([0u32]).unwrap(),
        };
        let zero = BigInt {
            negative: false,
            words: integers.insert([0u32]).unwrap(),
        };
        assert_eq!(truth(a), Ok(true));
        assert_eq!(truth(x), Ok(true));
        assert_eq!(truth(text), Err(Fallback::Truth(Kind::String)));
        assert_eq!(truth(big), Err(Fallback::Truth(Kind::BigInt)));
        for mode in [
            Equality::Strict,
            Equality::SameValue,
            Equality::SameValueZero,
        ] {
            for (left, right) in [(a, b), (x, y), (a, x), (text, big), (big, Number(0.0))] {
                assert_eq!(mode.checked(left, right), Ok(false));
            }
            assert_eq!(mode.checked(a, a), Ok(true));
            assert_eq!(mode.checked(x, x), Ok(true));
            for (left, right, kind) in [
                (text, other, Kind::String),
                (text, text, Kind::String),
                (big, zero, Kind::BigInt),
                (big, big, Kind::BigInt),
            ] {
                assert_eq!(
                    mode.checked(left, right),
                    Err(Fallback::Equality(mode, kind))
                );
            }
        }
    });
}

#[test]
fn fallback_preserves_both_kinds_in_source_order() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut objects = d.heap(1).unwrap();
        let mut strings = d.heap(1).unwrap();
        let mut symbols = d.heap(1).unwrap();
        let mut words = d.heap(1).unwrap();
        let operands = [
            (Undefined, Kind::Undefined),
            (Null, Kind::Null),
            (Bool(true), Kind::Boolean),
            (Object(objects.insert(()).unwrap()), Kind::Object),
            (String(strings.insert("42").unwrap()), Kind::String),
            (Symbol(symbols.insert(()).unwrap()), Kind::Symbol),
            (
                BigInt {
                    negative: true,
                    words: words.insert([7u32]).unwrap(),
                },
                Kind::BigInt,
            ),
            (Number(1.0), Kind::Number),
        ];
        for (left, a) in operands {
            assert_eq!(Kind::of(left), a);
            if a != Kind::Number {
                assert_eq!(
                    Unary::Plus.checked(left),
                    Err(Fallback::Unary(Unary::Plus, a))
                );
            }
            for (right, b) in operands {
                if (a, b) == (Kind::Number, Kind::Number) {
                    continue;
                }
                for op in [Binary::Add, Binary::Multiply, Binary::LogicalRight] {
                    assert_eq!(op.checked(left, right), Err(Fallback::Binary(op, a, b)));
                }
                let relation = Relation::Greater;
                assert_eq!(
                    relation.checked(left, right),
                    Err(Fallback::Relation(relation, a, b))
                );
            }
        }
    });
}

#[test]
fn number_predicates_cover_all_exponents_and_fraction_boundaries() {
    for sign in [0, 1u64 << 63] {
        for exponent in 0..2048u64 {
            for bit in 0..52 {
                for fraction in [1u64 << bit, (1u64 << (bit + 1)) - 1, (1u64 << bit) - 1] {
                    let bits = sign | (exponent << 52) | fraction;
                    let n = f64::from_bits(bits);
                    let whole = n.is_finite() && n.trunc() == n;
                    assert_eq!(Predicate::Integer.test(Number(n)), whole, "{bits:016x}");
                    assert_eq!(
                        Predicate::SafeInteger.test(Number(n)),
                        whole && n.abs() < 9_007_199_254_740_992.0,
                        "{bits:016x}"
                    );
                }
            }
        }
    }
}

#[test]
fn truncation_never_leaks_exponent_bits_into_the_low_word() {
    use ruvex_kernel::typed::{Endian, Kind, Value, ViewMut};
    let mut bytes = [0; 4];
    let mut values = vec![521_349_576.0];
    for exponent in [20u64, 21, 28, 31, 32, 51, 52, 62, 63, 64, 83, 84] {
        let boundary = (1023 + exponent) << 52;
        values.extend([boundary - 1, boundary, boundary + 1].map(f64::from_bits));
    }
    for n in values {
        for v in [n, -n] {
            let expected = (v.trunc() % 4_294_967_296.0) as i64 as u32;
            assert_eq!(to_uint32(v), expected);
            assert_eq!(Binary::Xor.apply(v, -1.0), f64::from(!expected as i32));
            for endian in [Endian::Little, Endian::Big] {
                ViewMut::new(&mut bytes, Kind::Uint32, endian, 0, 1)
                    .unwrap()
                    .set(0, Value::Number(v))
                    .unwrap();
                assert_eq!(
                    bytes,
                    match endian {
                        Endian::Little => expected.to_le_bytes(),
                        Endian::Big => expected.to_be_bytes(),
                    }
                );
            }
        }
    }
}
