use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_number::primitive::Binary::{self, *};
use ruvex_value::{Column, Layout, Mixed, Packed, Scalar, Wide};

const OPS: [Binary; 11] = [
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    And,
    Or,
    Xor,
    Left,
    Right,
    LogicalRight,
];

fn equivalent<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut c = Column::<L>::new(d, 0, 3, 3).unwrap();
    let conflict = f64::from_bits(0xfffb_0100_0000_00ab);
    let inputs = [-0.0, 0.0, -2.375, 4_294_967_297.0, f64::INFINITY, conflict];
    for x in inputs {
        for y in inputs {
            for op in OPS {
                for dst in 0..=2 {
                    c.set_register(0, Scalar::Number(x)).unwrap();
                    c.set_register(1, Scalar::Number(y)).unwrap();
                    c.set_register(2, Scalar::Null).unwrap();
                    let expected = op
                        .checked(c.register(0).unwrap(), c.register(1).unwrap())
                        .unwrap();
                    c.binary(dst, op, 0, 1).unwrap();
                    let Scalar::Number(actual) = c.register(dst).unwrap() else {
                        panic!("unexpected register kind")
                    };
                    if expected.is_nan() {
                        // IEEE arithmetic can select any quiet NaN.
                        assert!(actual.is_nan());
                    } else {
                        assert_eq!(actual.to_bits(), expected.to_bits());
                    }
                }
            }
        }
    }
    let sentinel = conflict.to_bits();
    let key = d.heap(1).unwrap().insert(1u32).unwrap();
    for other in [
        Scalar::Bool(true),
        Scalar::Null,
        Scalar::Undefined,
        Scalar::String(key),
        Scalar::Object(key),
        Scalar::Symbol(key),
        Scalar::BigInt {
            negative: true,
            words: key,
        },
    ] {
        c.set_register(0, other).unwrap();
        c.set_register(1, Scalar::Number(conflict)).unwrap();
        for op in OPS {
            let n = c.escapes();
            for (l, r) in [(0, 1), (1, 0), (3, 1), (1, usize::MAX)] {
                assert_eq!(c.binary(1, op, l, r), Err(Error::Invalid));
                assert_eq!(c.register(0), Ok(other));
                let Scalar::Number(saved) = c.register(1).unwrap() else {
                    panic!("overwritten register")
                };
                assert_eq!(saved.to_bits(), sentinel);
                assert_eq!(c.escapes(), n);
            }
            assert_eq!(c.binary(3, op, 1, 1), Err(Error::Invalid));
        }
    }
}

#[test]
fn all_register_operators_match_full_decoding_and_leave_failed_writes_untouched() {
    with_domain(NonZeroU64::MIN, |d| {
        equivalent::<Wide>(d);
        equivalent::<Packed>(d);
        equivalent::<Mixed>(d);
    })
}
