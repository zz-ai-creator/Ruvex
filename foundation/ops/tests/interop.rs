use core::num::NonZeroU64;
use ruvex_identity::{Domain, with_domain};
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_number::primitive::Relation::{Greater, GreaterEqual, Less, LessEqual};
use ruvex_object as object;
use ruvex_ops::{Limits, Values};
use ruvex_text::{View::Latin1, store::Budget};
use ruvex_value::{
    Layout, Mixed, Packed,
    Scalar::{Number, String},
    Wide,
};

const LIMITS: Limits = Limits {
    strings: Budget {
        nodes: 16,
        units_per_string: 1024,
        payload_bytes: 4096,
        atoms: 0,
    },
    integers: 4,
    integer: bigint::Limits {
        words: 4,
        work: 4096,
    },
    symbols: 0,
    objects: object::Limits {
        objects: 1,
        shapes: 2,
        shape_keys: 1,
        properties: 1,
        escapes: 1,
    },
};

fn comparisons<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut v = Values::<L>::new(d, LIMITS, 7).unwrap();
    let minus_one = v.integer(BigInt::from_i64(-1)).unwrap();
    let minus_two = v.integer(BigInt::from_i64(-2)).unwrap();
    let minus_33 = v.integer(BigInt::from_i64(-33)).unwrap();
    let one = v.integer(BigInt::from_i64(1)).unwrap();

    // IsLooselyEqual compares two Strings by code units regardless of storage.
    let head = v.text.insert(Latin1(b"a")).unwrap();
    let tail = v.text.insert(Latin1(&[b'a'; 600])).unwrap();
    let rope = v.text.join(head, tail).unwrap();
    let flat = v.text.insert(Latin1(&[b'a'; 601])).unwrap();
    assert!(v.text.depth(rope).unwrap() > 0);
    assert_eq!(v.text.depth(flat), Ok(0));
    assert_eq!(v.loose_equal(String(rope), String(flat)), Ok(true));
    assert_eq!(v.loose_equal(String(flat), String(rope)), Ok(true));

    let fraction = v.text.insert(Latin1(b"1.5")).unwrap();
    let spaces = v.text.insert(Latin1(&[b' '; 600])).unwrap();
    let decimal = v.text.join(fraction, spaces).unwrap();
    assert!(v.text.depth(decimal).unwrap() > 0);
    let relations =
        |a, b| [Less, LessEqual, Greater, GreaterEqual].map(|op| v.relation(op, a, b).unwrap());
    // IsLessThan uses StringToBigInt here. A fractional string is unordered.
    assert_eq!(relations(one, String(decimal)), [false; 4]);
    assert_eq!(relations(String(decimal), one), [false; 4]);

    // When the absolute exponents differ, ordering still depends on sign.
    for (a, b) in [
        (minus_33, Number(-2.5)),
        (minus_33, Number(-0.5)),
        (minus_two, Number(-0.5)),
        (Number(-2.5), minus_one),
        (minus_one, Number(-0.5)),
    ] {
        assert_eq!(relations(a, b), [true, true, false, false]);
        assert_eq!(relations(b, a), [false, false, true, true]);
    }
}

#[test]
fn primitive_comparisons_across_layouts() {
    with_domain(NonZeroU64::MIN, |d| {
        comparisons::<Wide>(d);
        comparisons::<Packed>(d);
        comparisons::<Mixed>(d);
    });
}
