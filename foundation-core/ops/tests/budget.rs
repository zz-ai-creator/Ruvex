use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, SLOTS, with_domain};
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_number::primitive::Binary;
use ruvex_object::{self as object, Objects};
use ruvex_ops::{Fault, Limits, Values};
use ruvex_text::{
    View::{Latin1, Utf16},
    store::Budget,
};
use ruvex_value::{
    Layout, Mixed, Packed,
    Scalar::{Bool, Number, String},
    Wide,
};

fn limits() -> Limits {
    Limits {
        strings: Budget {
            nodes: 2,
            units_per_string: 2,
            payload_bytes: 0,
            atoms: 0,
        },
        integers: 1,
        integer: bigint::Limits {
            words: 3,
            work: 128,
        },
        symbols: 1,
        objects: object::Limits {
            objects: 1,
            shapes: 2,
            shape_keys: 1,
            properties: 1,
            escapes: 1,
        },
    }
}

#[test]
fn failed_conversion_does_not_consume_the_last_node() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut limit = limits();
        limit.strings.units_per_string = 1;
        let mut values = Values::<Wide>::new(d, limit, 0).unwrap();
        let key = values.text.insert(Latin1(b"x")).unwrap();
        let prefix = String(key);
        let one = Number(1.0);
        let big = values.integer(BigInt::from_i64(123)).unwrap();
        for (a, b) in [
            (prefix, one),
            (one, prefix),
            (prefix, big),
            (Bool(false), prefix),
        ] {
            assert_eq!(
                values.binary(Binary::Add, a, b),
                Err(Fault::Storage(Error::Limit))
            );
            assert_eq!(values.text.node_count(), 1);
            assert_eq!(values.text.payload_bytes(), 0);
            assert_eq!(values.text.view(key), Ok(Some(Latin1(b"x"))));
        }
        let symbol = values.symbol().unwrap();
        assert_eq!(values.binary(Binary::Add, prefix, symbol), Err(Fault::Type));
        values.text.insert(Latin1(b"y")).unwrap();
        assert_eq!(values.text.node_count(), 2);
    });
}

#[test]
fn mixed_add_needs_only_one_new_node_in_either_order() {
    with_domain(NonZeroU64::MIN, |d| {
        for first in [false, true] {
            let mut values = Values::<Packed>::new(d, limits(), 0).unwrap();
            let text = String(values.text.insert(Utf16(&[0xd800])).unwrap());
            let num = Number(1.0);
            let (a, b, expected) = if first {
                (num, text, [49, 0xd800])
            } else {
                (text, num, [0xd800, 49])
            };
            let String(result) = values.binary(Binary::Add, a, b).unwrap() else {
                panic!("expected a string");
            };
            assert_eq!(values.text.view(result), Ok(Some(Utf16(&expected))));
            assert_eq!(values.text.node_count(), 2);
            assert_eq!(values.text.payload_bytes(), 0);
        }
    });
}

#[test]
fn decimal_payload_is_committed_once_or_not_at_all() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut limit = limits();
        let expected = b"id:-18446744073709551616";
        limit.strings.units_per_string = expected.len();
        limit.strings.payload_bytes = expected.len();
        let mut values = Values::<Mixed>::new(d, limit, 0).unwrap();
        let big = BigInt::from_words(true, &[0, 0, 1], limit.integer).unwrap();
        let integer = values.integer(big).unwrap();
        let text = String(values.text.insert(Latin1(b"id:")).unwrap());
        let String(result) = values.binary(Binary::Add, text, integer).unwrap() else {
            panic!("expected decimal text");
        };
        assert_eq!(values.text.view(result), Ok(Some(Latin1(expected))));
        assert_eq!(values.text.payload_bytes(), expected.len());
        assert_eq!(values.text.node_count(), 2);

        limit.strings.payload_bytes -= 1;
        let mut values = Values::<Mixed>::new(d, limit, 0).unwrap();
        let big = BigInt::from_words(true, &[0, 0, 1], limit.integer).unwrap();
        let integer = values.integer(big).unwrap();
        let text = String(values.text.insert(Latin1(b"id:")).unwrap());
        assert_eq!(
            values.binary(Binary::Add, text, integer),
            Err(Fault::Storage(Error::Limit))
        );
        assert_eq!(values.text.node_count(), 1);
        assert_eq!(values.text.payload_bytes(), 0);
        assert!(values.binary(Binary::Add, text, Number(5.0)).is_ok());
    });
}

fn cancelled() -> BigInt {
    let larger = bigint::Limits {
        words: 64,
        work: 256,
    };
    let mut words = [9; 64];
    let a = BigInt::from_words(false, &words, larger).unwrap();
    words[2] = 8;
    let b = BigInt::from_words(false, &words, larger).unwrap();
    b.binary(Binary::Subtract, &a, larger).unwrap()
}

#[test]
fn importing_a_short_difference_respects_the_destination_budget() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut values = Values::<Packed>::new(d, limits(), 0).unwrap();
        let too_big =
            BigInt::from_words(false, &[0, 0, 0, 1], bigint::Limits { words: 4, work: 5 }).unwrap();
        assert_eq!(values.integer(too_big), Err(Error::Limit));
        let id = values.integer(cancelled()).unwrap();
        let n = values.resolve(id).unwrap();
        assert_eq!(n.words(), &[0, 0, 1]);
        assert!(n.is_negative());
        assert!(n.retained_bytes() <= limits().integer.words * size_of::<u32>());
        assert_eq!(values.integer(BigInt::from_i64(0)), Err(Error::Limit));
        assert_eq!(values.resolve(id).unwrap(), &cancelled());
    });
}

fn check_owners<L: for<'d> Layout<'d>>(d: &mut Domain<'_>) {
    let valid = limits();
    let before = d.remaining_owners();
    for _ in 0..8 {
        for target in 0..7 {
            let mut invalid = valid;
            match target {
                0 => invalid.strings.nodes = SLOTS + 1,
                1 => invalid.strings.atoms = invalid.strings.nodes + 1,
                2 => invalid.objects.objects = SLOTS + 1,
                3 => invalid.objects.escapes = SLOTS + 1,
                4 => invalid.objects.shapes = 0,
                5 => invalid.integers = SLOTS + 1,
                _ => invalid.symbols = SLOTS + 1,
            }
            assert!(matches!(Values::<L>::new(d, invalid, 0), Err(Error::Limit)));
            assert_eq!(d.remaining_owners(), before);
        }
    }
    let needed = 3 + Objects::<L>::required_owners(valid.objects);
    while d.remaining_owners() >= 2 * needed {
        d.heap::<()>(0).unwrap();
    }
    let _live = Values::<L>::new(d, valid, 0).unwrap();
    assert_eq!(d.remaining_owners(), needed - 1);
    assert!(matches!(Values::<L>::new(d, valid, 0), Err(Error::Limit)));
    assert_eq!(d.remaining_owners(), needed - 1);
}

#[test]
fn rejected_constructors_never_issue_partial_owners() {
    with_domain(NonZeroU64::MIN, check_owners::<Wide>);
    with_domain(NonZeroU64::MIN, check_owners::<Packed>);
    with_domain(NonZeroU64::MIN, check_owners::<Mixed>);
}
