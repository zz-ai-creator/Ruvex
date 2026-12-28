use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_number::primitive::{Binary, Relation, Unary};
use ruvex_object as object;
use ruvex_ops::{Fault, Hint, Limits, Values};
use ruvex_text::{View::Latin1, store::Budget};
use ruvex_value::{Packed, Scalar::*};

fn values<'d>(domain: &mut Domain<'d>) -> Values<'d, Packed> {
    let limits = Limits {
        strings: Budget {
            nodes: 16,
            units_per_string: 128,
            payload_bytes: 1024,
            atoms: 0,
        },
        integers: 8,
        integer: bigint::Limits {
            words: 8,
            work: 256,
        },
        symbols: 4,
        objects: object::Limits {
            objects: 4,
            shapes: 4,
            shape_keys: 8,
            properties: 8,
            escapes: 4,
        },
    };
    Values::new(domain, limits, 0).unwrap()
}

#[test]
fn explicit_hints_only_reach_objects_and_results_must_be_live_primitives() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let id = v.objects.create().unwrap();
        let obj = Object(id);
        let text = String(v.text.insert(Latin1(b"42")).unwrap());
        for hint in [Hint::Default, Hint::Number, Hint::String] {
            assert_eq!(
                v.to_primitive_with(text, hint, |_, _, _| panic!()),
                Ok(text)
            );
            assert_eq!(
                v.to_primitive_with(obj, hint, |_, k, h| {
                    assert_eq!((k, h), (id, hint));
                    Ok(text)
                }),
                Ok(text)
            );
        }
        assert_eq!(
            v.to_primitive_with(obj, Hint::String, |_, _, _| Ok(obj)),
            Err(Fault::Type)
        );
        v.collect_text(&[]).unwrap();
        let invalid = Err(Fault::Storage(Error::Invalid));
        assert_eq!(
            v.to_primitive_with(obj, Hint::Number, |_, _, _| Ok(text)),
            invalid
        );
        assert_eq!(
            v.to_primitive_with(text, Hint::Number, |_, _, _| panic!()),
            invalid
        );
        v.objects.remove(id).unwrap();
        assert_eq!(
            v.to_primitive_with(obj, Hint::Default, |_, _, _| panic!()),
            invalid
        );
    });
}

#[test]
fn unary_uses_number_hint_and_preserves_the_numeric_kind() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let obj = Object(v.objects.create().unwrap());
        let text = String(v.text.insert(Latin1(b"42")).unwrap());
        let big = v.integer(BigInt::from_i64(42)).unwrap();
        assert_eq!(v.unary(Unary::Negate, obj), Err(Fault::ConversionRequired));
        assert_eq!(
            v.unary_with(Unary::Negate, text, |_, _, _| panic!()),
            Ok(Number(-42.0))
        );
        for primitive in [text, big] {
            let result = v
                .unary_with(Unary::Negate, obj, |_, id, hint| {
                    assert_eq!(Object(id), obj);
                    assert_eq!(hint, Hint::Number);
                    Ok(primitive)
                })
                .unwrap();
            if primitive == text {
                assert_eq!(result, Number(-42.0));
            } else {
                assert_eq!(v.resolve(result), Ok(&BigInt::from_i64(-42)));
            }
        }
    });
}

#[test]
fn equality_only_converts_an_object_paired_with_a_non_nullish_primitive() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let obj = Object(v.objects.create().unwrap());
        let other = Object(v.objects.create().unwrap());
        for (a, b, expected) in [
            (obj, obj, true),
            (obj, other, false),
            (Null, obj, false),
            (obj, Undefined, false),
            (Bool(true), Number(1.0), true),
        ] {
            assert_eq!(v.loose_equal_with(a, b, |_, _, _| panic!()), Ok(expected));
        }
        let symbol = v.symbol().unwrap();
        let one = String(v.text.insert(Latin1(b"1")).unwrap());
        for (value, result) in [(symbol, symbol), (Bool(true), one)] {
            for (a, b) in [(value, obj), (obj, value)] {
                assert_eq!(v.loose_equal(a, b), Err(Fault::ConversionRequired));
                let mut calls = 0;
                assert_eq!(
                    v.loose_equal_with(a, b, |_, id, hint| {
                        calls += 1;
                        assert_eq!((Object(id), hint), (obj, Hint::Default));
                        Ok(result)
                    }),
                    Ok(true)
                );
                assert_eq!(calls, 1);
            }
        }
    });
}

#[test]
fn relations_convert_in_source_order_before_deciding_string_or_numeric_comparison() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let a = v.objects.create().unwrap();
        let b = v.objects.create().unwrap();
        let ten = String(v.text.insert(Latin1(b"10")).unwrap());
        let two = String(v.text.insert(Latin1(b"2")).unwrap());
        assert_eq!(
            v.relation(Relation::Less, Object(a), two),
            Err(Fault::ConversionRequired)
        );
        for (op, expected) in [
            (Relation::Less, true),
            (Relation::LessEqual, true),
            (Relation::Greater, false),
            (Relation::GreaterEqual, false),
        ] {
            let mut calls = vec![];
            let result = v.relation_with(op, Object(a), Object(b), |_, id, hint| {
                calls.push((id, hint));
                Ok(if id == a { ten } else { two })
            });
            assert_eq!(calls, [(a, Hint::Number), (b, Hint::Number)]);
            assert_eq!(result, Ok(expected));
            assert_eq!(v.relation_with(op, ten, two, |_, _, _| panic!()), result);
        }
        let symbol = v.symbol().unwrap();
        let mut calls = vec![];
        let result = v.relation_with(Relation::Greater, Object(a), Object(b), |_, id, _| {
            calls.push(id);
            if id == a {
                Ok(symbol)
            } else {
                Err(Fault::Storage(Error::Limit))
            }
        });
        assert_eq!(result, Err(Fault::Storage(Error::Limit)));
        assert_eq!(calls, [a, b]);
    });
}

#[test]
fn failed_left_conversion_stops_and_a_removed_right_object_is_never_passed() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let a = v.objects.create().unwrap();
        let b = v.objects.create().unwrap();
        let mut calls = vec![];
        let result = v.relation_with(Relation::Less, Object(a), Object(b), |_, id, _| {
            calls.push(id);
            Err(Fault::ConversionRequired)
        });
        assert_eq!(result, Err(Fault::ConversionRequired));
        assert_eq!(calls, [a]);
        calls.clear();
        let result = v.binary_with(Binary::Add, Object(a), Object(b), |v, id, _| {
            calls.push(id);
            v.objects.remove(b)?;
            Ok(Number(1.0))
        });
        assert_eq!(result, Err(Fault::Storage(Error::Invalid)));
        assert_eq!(calls, [a]);
    });
}

#[test]
fn addition_rechecks_left_result_after_right_callback() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let a = v.objects.create().unwrap();
        let b = v.objects.create().unwrap();
        let result = v.binary_with(Binary::Add, Object(a), Object(b), |v, id, _| {
            if id == a {
                Ok(v.symbol()?)
            } else {
                assert_eq!(v.collect_symbols(&[])?, 1);
                Ok(Number(1.0))
            }
        });
        assert_eq!(result, Err(Fault::Storage(Error::Invalid)));
    });
}

#[test]
fn pow_converts_left_to_numeric_before_observing_right() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = values(d);
        let a = v.objects.create().unwrap();
        let b = v.objects.create().unwrap();
        let base = v.integer(BigInt::from_i64(-3)).unwrap();
        let exponent = v.integer(BigInt::from_i64(5)).unwrap();
        let mut calls = vec![];
        let power = v
            .binary_with(Binary::Pow, Object(a), Object(b), |_, id, hint| {
                calls.push((id, hint));
                Ok(if id == a { base } else { exponent })
            })
            .unwrap();
        assert_eq!(calls, [(a, Hint::Number), (b, Hint::Number)]);
        assert_eq!(v.resolve(power), Ok(&BigInt::from_i64(-243)));
        assert_eq!(v.binary(Binary::Pow, base, Number(5.0)), Err(Fault::Type));
        assert_eq!(
            v.binary(Binary::Pow, base, base),
            Err(Fault::Integer(bigint::Error::NegativeExponent))
        );
        let text = String(v.text.insert(Latin1(b"0x10")).unwrap());
        assert_eq!(v.binary(Binary::Pow, text, Number(0.5)), Ok(Number(4.0)));
        let symbol = v.symbol().unwrap();
        assert_eq!(
            v.binary_with(Binary::Pow, symbol, Object(b), |_, _, _| panic!()),
            Err(Fault::Type)
        );
    });
}
