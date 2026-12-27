use ruvex_kernel::{
    identity::Error,
    typed::{
        Buffer, Endian,
        Endian::{Big, Little},
        Float16Bits,
        Kind::{self, *},
        Value::{BigInt, BigUint, Number},
        View, ViewMut,
    },
};

#[test]
fn exact_kind_and_width_are_required_even_for_empty_views() {
    let mut b = Buffer::new(8, 8).unwrap();
    for kind in [
        Int8,
        Uint8,
        Uint8Clamped,
        Int16,
        Uint16,
        Int32,
        Uint32,
        Float16,
        Float32,
        Float64,
        BigInt64,
        BigUint64,
    ] {
        for count in [0, 8 / kind.width()] {
            let mut view = b.view_mut(kind, Little, 0, count).unwrap();
            macro_rules! check {
                ($ty:ty, $pattern:pat) => {
                    if matches!(kind, $pattern) {
                        let lanes = view.lanes::<$ty>().unwrap();
                        assert_eq!(lanes.len(), count);
                        assert_eq!(lanes.is_empty(), count == 0);
                        assert_eq!(lanes.endian(), Little);
                        assert_eq!(lanes.get(count), Err(Error::Invalid));
                        let mut lanes = view.lanes_mut::<$ty>().unwrap();
                        assert_eq!(lanes.len(), count);
                        assert_eq!(lanes.is_empty(), count == 0);
                        assert!(lanes.slice_mut(count..count).unwrap().is_empty());
                    } else {
                        assert!(matches!(view.lanes::<$ty>(), Err(Error::Invalid)));
                        assert!(matches!(view.lanes_mut::<$ty>(), Err(Error::Invalid)));
                    }
                };
            }
            check!(i8, Int8);
            check!(u8, Uint8 | Uint8Clamped);
            check!(i16, Int16);
            check!(u16, Uint16);
            check!(i32, Int32);
            check!(u32, Uint32);
            check!(i64, BigInt64);
            check!(u64, BigUint64);
            check!(Float16Bits, Float16);
            check!(f32, Float32);
            check!(f64, Float64);
        }
    }
    assert_eq!(b.as_bytes(), [0; 8]);
}

#[test]
fn integer_lanes_share_storage_with_converted_values_and_keep_full_precision() {
    for endian in [Little, Big] {
        macro_rules! check {
            ($kind:expr, $ty:ty, $raw:expr, $dynamic:expr) => {{
                let mut bytes = [0; 8];
                let x: $ty = $raw;
                let mut view = ViewMut::new(&mut bytes, $kind, endian, 0, 1).unwrap();
                view.lanes_mut::<$ty>().unwrap().set(0, x).unwrap();
                assert_eq!(view.get(0), Ok($dynamic));
                assert_eq!(view.lanes::<$ty>().unwrap().get(0), Ok(x));
                let expected = if endian == Big {
                    x.to_be_bytes()
                } else {
                    x.to_le_bytes()
                };
                assert_eq!(view.as_bytes(), expected);
                bytes.fill(0);
                let mut view = ViewMut::new(&mut bytes, $kind, endian, 0, 1).unwrap();
                view.set(0, $dynamic).unwrap();
                assert_eq!(view.lanes::<$ty>().unwrap().get(0), Ok(x));
            }};
        }
        check!(Int8, i8, -128, Number(-128.0));
        check!(Uint8, u8, 255, Number(255.0));
        check!(Uint8Clamped, u8, 251, Number(251.0));
        check!(Int16, i16, -30000, Number(-30000.0));
        check!(Uint16, u16, 60001, Number(60001.0));
        check!(Int32, i32, i32::MIN, Number(f64::from(i32::MIN)));
        check!(Uint32, u32, u32::MAX, Number(f64::from(u32::MAX)));
        check!(BigInt64, i64, i64::MIN + 1, BigInt(i64::MIN + 1));
        check!(BigUint64, u64, u64::MAX, BigUint(u64::MAX));
    }
}

#[test]
fn borrowed_subviews_check_ranges_and_preserve_outer_bytes() {
    let mut bytes = [0xa5; 23];
    // Force a misaligned physical address. The offset stays aligned
    // relative to the supplied slice, as in the dynamic view API.
    let skip = usize::from(bytes.as_ptr().addr().is_multiple_of(4));
    let data = &mut bytes[skip..skip + 20];
    assert!(View::new(data, Uint32, Big, 1, 2).is_err());
    assert!(ViewMut::new(data, Uint32, Big, 4, 5).is_err());
    let mut view = ViewMut::new(data, Uint32, Big, 4, 3).unwrap();
    let mut lanes = view.lanes_mut::<u32>().unwrap();
    assert_eq!(lanes.endian(), Big);
    let mut inner = lanes.slice_mut(1..3).unwrap();
    inner.set(0, 0x1122_3344).unwrap();
    inner.as_chunks_mut()[1] = [5, 6, 7, 8];
    assert_eq!(inner.get(1), Ok(0x0506_0708));
    assert_eq!(inner.set(2, 0), Err(Error::Invalid));
    assert_eq!(inner.set(usize::MAX, 0), Err(Error::Invalid));
    assert_eq!(inner.get(usize::MAX), Err(Error::Invalid));
    let zero = 0;
    assert!(lanes.slice_mut(1..zero).is_err());
    assert!(lanes.slice_mut(0..usize::MAX).is_err());
    let shared = lanes.as_read();
    assert!(shared.slice(2..4).is_err());
    let inner = shared.slice(1..3).unwrap();
    assert_eq!(inner.get(0), Ok(0x1122_3344));
    assert_eq!(inner.as_chunks(), &[[17, 34, 51, 68], [5, 6, 7, 8]]);
    assert_eq!(view.get(2), Ok(Number(f64::from(0x0506_0708u32))));
    assert_eq!(&data[..8], &[0xa5; 8]);
    assert_eq!(&data[16..], &[0xa5; 4]);
    let shared = View::new(data, Uint32, Little, 8, 2).unwrap();
    assert_eq!(shared.lanes::<u32>().unwrap().get(0), Ok(0x4433_2211));
}

#[test]
fn floating_point_views_exchange_raw_bits_without_rounding() {
    for endian in [Big, Little] {
        let mut storage = [0u8; 8];
        let mut half = ViewMut::new(&mut storage, Float16, endian, 0, 1).unwrap();
        let mut lanes = half.lanes_mut::<Float16Bits>().unwrap();
        for raw in 0..=u16::MAX {
            let bits = Float16Bits(raw);
            lanes.set(0, bits).unwrap();
            assert_eq!(lanes.get(0), Ok(bits));
            assert_eq!(Float16Bits::from_number(bits.to_number()), bits);
            let encoded = if endian == Little {
                raw.to_le_bytes()
            } else {
                raw.to_be_bytes()
            };
            assert_eq!(lanes.as_read().as_chunks()[0], encoded);
        }
        let mut view = ViewMut::new(&mut storage, Float32, endian, 0, 1).unwrap();
        let mut lanes = view.lanes_mut::<f32>().unwrap();
        for raw in [1, 0x8000_0000, 0x7f80_0000, 0x7f80_1234, 0xffc1_2345] {
            lanes.set(0, f32::from_bits(raw)).unwrap();
            assert_eq!(lanes.get(0).unwrap().to_bits(), raw);
            let encoded = if endian == Little {
                raw.to_le_bytes()
            } else {
                raw.to_be_bytes()
            };
            assert_eq!(lanes.as_read().as_chunks()[0], encoded);
        }
        let mut view = ViewMut::new(&mut storage, Float64, endian, 0, 1).unwrap();
        let mut lanes = view.lanes_mut::<f64>().unwrap();
        for raw in [
            1,
            (-0.0f64).to_bits(),
            0x7ff0_0000_0000_0001,
            0xfffa_1234_5678_90ab,
        ] {
            lanes.set(0, f64::from_bits(raw)).unwrap();
            assert_eq!(lanes.get(0).unwrap().to_bits(), raw);
            let encoded = if endian == Little {
                raw.to_le_bytes()
            } else {
                raw.to_be_bytes()
            };
            assert_eq!(lanes.as_read().as_chunks()[0], encoded);
        }
    }
}

#[test]
fn native_order_matches_target_bytes() {
    let bytes = i32::MIN.to_ne_bytes();
    let v = View::new(&bytes, Kind::Int32, Endian::NATIVE, 0, 1).unwrap();
    assert_eq!(v.lanes::<i32>().unwrap().get(0), Ok(i32::MIN));
}
