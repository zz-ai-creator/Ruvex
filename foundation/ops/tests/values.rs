use ruvex_collection::{self as collection, Map};
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_number::primitive::{Binary, Equality, Relation};
use ruvex_object as object;
use ruvex_ops::{Fault, Hint, Limits, Values};
use ruvex_text::{View::Latin1, store::Budget};
use ruvex_value::{
    Layout, Mixed, Packed,
    Scalar::{self, *},
    Wide,
};
use std::num::NonZeroU64;

fn limits() -> Limits {
    Limits {
        strings: Budget {
            nodes: 256,
            units_per_string: 65536,
            payload_bytes: 65536,
            atoms: 64,
        },
        integer: bigint::Limits {
            words: 100,
            work: 1_000_000,
        },
        integers: 128,
        symbols: 64,
        objects: object::Limits {
            objects: 32,
            shapes: 64,
            shape_keys: 1024,
            properties: 512,
            escapes: 128,
        },
    }
}

fn operations<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut v = Values::<L>::new(d, limits(), 7).unwrap();
    let pa = String(v.text.atom(Latin1(b"0x2A")).unwrap());
    let pb = String(v.text.atom(Latin1(b"42")).unwrap());
    let pc = String(v.text.insert(Latin1(b"42")).unwrap());
    let n = v.integer(BigInt::from_i64(42)).unwrap();
    assert_eq!(v.binary(Binary::Subtract, pa, Null), Ok(Number(42.0)));
    assert_eq!(v.binary(Binary::Multiply, pb, Bool(true)), Ok(Number(42.0)));
    assert!(v.loose_equal(pa, n).unwrap());
    assert!(v.loose_equal(n, pb).unwrap());
    assert!(!v.loose_equal(pa, pb).unwrap());
    assert!(v.equals(Equality::Strict, pb, pc).unwrap());
    assert!(v.loose_equal(Undefined, Null).unwrap());
    assert_eq!(v.binary(Binary::Add, n, Bool(false)), Err(Fault::Type));
    let symbol = v.symbol().unwrap();
    assert_eq!(v.binary(Binary::Add, pa, symbol), Err(Fault::Type));
    assert_eq!(v.binary(Binary::Add, Null, Bool(true)), Ok(Number(1.0)));
    let o1 = v.objects.create().unwrap();
    let o2 = v.objects.create().unwrap();
    let mut seen = vec![];
    let x = v
        .binary_with(Binary::Add, Object(o1), Object(o2), |_, id, hint| {
            seen.push((id, hint));
            Ok(if id == o1 { pb } else { n })
        })
        .unwrap();
    assert_eq!(seen, [(o1, Hint::Default), (o2, Hint::Default)]);
    let String(k) = x else { panic!() };
    assert_eq!(v.text.flatten(k), Ok(Latin1(b"4242")));
    seen.clear();
    let error = v.binary_with(Binary::Subtract, Object(o1), Object(o2), |_, id, hint| {
        seen.push((id, hint));
        Ok(symbol)
    });
    assert_eq!(error, Err(Fault::Type));
    assert_eq!(seen, [(o1, Hint::Number)]);
    let mut m = Map::<L>::new(
        d,
        collection::Limits {
            entries: 8,
            escapes: 8,
        },
    )
    .unwrap();
    assert_eq!(m.set(&v, n, x), Ok(true));
    assert_eq!(m.set(&v, pc, pa), Ok(true));
    let same = v.integer(BigInt::from_i64(42)).unwrap();
    assert_eq!(m.get(&v, same), Ok(Some(x)));
    assert_eq!(m.get(&v, pb), Ok(Some(pa)));
    assert_eq!(m.get(&v, Number(42.0)), Ok(None));
    v.objects.remove(o1).unwrap();
    assert_eq!(
        v.binary(Binary::Add, Object(o1), Null),
        Err(Fault::Storage(Error::Invalid))
    );
    assert_eq!(m.has(&v, Object(o1)), Err(Error::Invalid));
}
#[test]
fn complete_inputs_and_conversions() {
    with_domain(NonZeroU64::MIN, |d| {
        operations::<Wide>(d);
        operations::<Packed>(d);
        operations::<Mixed>(d);
    });
}

#[test]
fn integers_keep_their_precision_in_both_directions() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Packed>::new(d, limits(), 0).unwrap();
        let large = v.integer(BigInt::from_i64((1i64 << 53) + 1)).unwrap();
        let low = Number((1u64 << 53) as f64);
        assert_eq!(v.relation(Relation::Greater, large, low), Ok(true));
        assert_eq!(v.relation(Relation::Less, low, large), Ok(true));
        assert_eq!(v.loose_equal(large, low), Ok(false));
        let s = String(v.text.insert(Latin1(b"9007199254740993")).unwrap());
        assert_eq!(v.loose_equal(large, s), Ok(true));
        let invalid = String(v.text.insert(Latin1(b"0.0")).unwrap());
        for op in [
            Relation::Less,
            Relation::LessEqual,
            Relation::Greater,
            Relation::GreaterEqual,
        ] {
            for value in [invalid, Number(f64::NAN), Undefined] {
                assert_eq!(v.relation(op, value, large), Ok(false));
                assert_eq!(v.relation(op, large, value), Ok(false));
            }
        }
        let prefix = String(v.text.insert(Latin1(b"x")).unwrap());
        for number in [0i64, i64::MIN, i64::MAX, -999999999, 1_000_000_000] {
            let integer = v.integer(BigInt::from_i64(number)).unwrap();
            let Scalar::String(id) = v.binary(Binary::Add, prefix, integer).unwrap() else {
                panic!()
            };
            let expected = format!("x{number}");
            assert_eq!(v.text.flatten(id).unwrap(), Latin1(expected.as_bytes()));
        }
    });
}

#[test]
fn direct_content_reads_reject_invalid_identical_and_mixed_operands() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut values = Values::<Mixed>::new(d, limits(), 11).unwrap();
        let mut other = Values::<Mixed>::new(d, limits(), 11).unwrap();
        let stale = String(values.text.insert(Latin1(b"old")).unwrap());
        values.text.collect(&[]).unwrap();
        let live = String(values.text.insert(Latin1(b"new")).unwrap());
        let foreign = String(other.text.insert(Latin1(b"new")).unwrap());
        let integer = values.integer(BigInt::from_i64(1)).unwrap();
        let Scalar::BigInt { words, .. } = integer else {
            unreachable!()
        };
        let wrong_sign = Scalar::BigInt {
            words,
            negative: true,
        };
        let foreign_int = other.integer(BigInt::from_i64(1)).unwrap();
        for (bad, valid) in [
            (stale, live),
            (foreign, live),
            (wrong_sign, integer),
            (foreign_int, integer),
        ] {
            assert_eq!(values.truth(bad), Err(Error::Invalid));
            for peer in [bad, valid, Null] {
                assert_eq!(
                    values.equals(Equality::Strict, bad, peer),
                    Err(Error::Invalid)
                );
                assert_eq!(
                    values.equals(Equality::Strict, peer, bad),
                    Err(Error::Invalid)
                );
            }
        }
    });
}
