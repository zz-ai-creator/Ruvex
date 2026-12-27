use core::num::NonZeroU64;
use ruvex_identity::with_domain;
use ruvex_number::primitive::{Binary, to_uint32};
use ruvex_typed::{Buffer, Endian, Kind as Lane, Value};
use ruvex_value::{Column, Mixed, Packed, Scalar, Wide};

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
fn truncation_never_leaks_exponent_bits_into_the_low_word() {
    use ruvex_typed::{Endian, Kind, Value, ViewMut};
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
