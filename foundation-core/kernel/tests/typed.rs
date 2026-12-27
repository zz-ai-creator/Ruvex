use ruvex_kernel::identity::Error;
use ruvex_kernel::primitive::Binary;
use ruvex_kernel::typed::{
    Buffer,
    Endian::{Big, Little},
    Kind::{self, *},
    Region,
    Value::{self, *},
    View, ViewMut,
};

const ALL: [Kind; 12] = [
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
];

fn number(value: Value) -> f64 {
    let Number(n) = value else {
        panic!("expected a Number")
    };
    n
}

#[test]
fn fixed_budgets_alignment_and_overflow_guards() {
    assert!(matches!(Buffer::new(10, 9), Err(Error::Limit)));
    assert!(matches!(
        Buffer::new(usize::MAX, usize::MAX),
        Err(Error::Limit)
    ));
    let empty = Buffer::new(0, 0).unwrap();
    assert!(empty.view(Float64, Big, 0, 0).unwrap().is_empty());
    let mut buffer = Buffer::new(64, 64).unwrap();
    assert_eq!(buffer.retained_bytes(), 64);
    assert_eq!(buffer.as_bytes(), &[0; 64]);
    for kind in ALL {
        let width = kind.width();
        assert!(buffer.view(kind, Little, 64, 0).is_ok());
        for (offset, len) in [
            (64, 1),
            (72, 0),
            (usize::MAX, 1),
            (8, usize::MAX),
            (8, 64 / width),
        ] {
            assert!(matches!(
                buffer.view(kind, Little, offset, len),
                Err(Error::Invalid)
            ));
            assert!(matches!(
                buffer.view_mut(kind, Big, offset, len),
                Err(Error::Invalid)
            ));
        }
        if width > 1 {
            assert!(matches!(buffer.view(kind, Big, 1, 0), Err(Error::Invalid)));
            assert!(matches!(
                buffer.view_mut(kind, Big, width - 1, 1),
                Err(Error::Invalid)
            ));
        }
        let mut v = buffer.view_mut(kind, Big, 8, 56 / width).unwrap();
        assert_eq!((v.kind(), v.endian(), v.as_bytes().len()), (kind, Big, 56));
        assert_eq!(v.get(v.len()), Err(Error::Invalid));
        assert_eq!(v.get(usize::MAX), Err(Error::Invalid));
        assert_eq!(v.set(usize::MAX, Number(5.0)), Err(Error::Invalid));
        assert_eq!(v.copy_within(0..usize::MAX, 0), Err(Error::Invalid));
        assert_eq!(v.copy_within(0..1, usize::MAX), Err(Error::Invalid));
        let end = 0;
        assert_eq!(v.copy_within(1..end, 0), Err(Error::Invalid));
        v.copy_within(v.len()..v.len(), v.len()).unwrap();
    }
    assert_eq!(buffer.as_bytes(), &[0; 64]);
}

#[test]
fn endian_and_signedness_are_explicit_on_borrowed_buffers() {
    let mut bytes = [0xaa; 12];
    let mut v = ViewMut::new(&mut bytes, Uint32, Big, 4, 1).unwrap();
    v.set(0, Number(0xfedc_ba98u32 as f64)).unwrap();
    assert_eq!(
        bytes,
        [
            0xaa, 0xaa, 0xaa, 0xaa, 0xfe, 0xdc, 0xba, 0x98, 0xaa, 0xaa, 0xaa, 0xaa
        ]
    );
    assert_eq!(
        View::new(&bytes, Int16, Big, 4, 1).unwrap().get(0),
        Ok(Number(-292.0))
    );
    assert_eq!(
        View::new(&bytes, Uint16, Little, 4, 1).unwrap().get(0),
        Ok(Number(0xdcfeu16 as f64))
    );
    assert_eq!(
        View::new(&bytes, Int8, Little, 4, 1).unwrap().get(0),
        Ok(Number(-2.0))
    );
}

#[test]
fn integer_conversions_truncate_before_reducing_modulo_lane_width() {
    for kind in [Int8, Uint8, Int16, Uint16, Int32, Uint32] {
        let mut bytes = [0; 4];
        let mut view = ViewMut::new(&mut bytes, kind, Little, 0, 1).unwrap();
        let modulus = (1u64 << (8 * kind.width())) as f64;
        for n in [
            -4_294_967_297.9,
            -257.75,
            -1.9,
            -0.0,
            1.9,
            255.5,
            65_538.25,
            4_294_967_297.5,
            9_007_199_254_740_994.0,
            f64::MAX,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let mut expected = if n.is_finite() {
                n.trunc().rem_euclid(modulus)
            } else {
                0.0
            };
            if matches!(kind, Int8 | Int16 | Int32) && expected >= modulus / 2.0 {
                expected -= modulus;
            }
            view.set(0, Number(n)).unwrap();
            let actual = number(view.get(0).unwrap());
            assert_eq!(actual, expected, "{kind:?} {n}");
            if actual == 0.0 {
                assert_eq!(actual.to_bits(), 0);
            }
        }
    }
}

#[test]
fn clamped_midpoints_round_to_the_even_neighbor() {
    let mut bytes = [0];
    let mut view = ViewMut::new(&mut bytes, Uint8Clamped, Big, 0, 1).unwrap();
    for floor in 0..255 {
        let low = f64::from(floor);
        let mid = low + 0.5;
        let nearest = if floor % 2 == 0 { low } else { low + 1.0 };
        for (n, expected) in [
            (mid.next_down(), low),
            (mid, nearest),
            (mid.next_up(), low + 1.0),
        ] {
            view.set(0, Number(n)).unwrap();
            assert_eq!(view.get(0), Ok(Number(expected)));
        }
    }
    for (n, expected) in [
        (f64::NAN, 0.0),
        (f64::NEG_INFINITY, 0.0),
        (f64::INFINITY, 255.0),
        (256.0, 255.0),
    ] {
        view.set(0, Number(n)).unwrap();
        assert_eq!(view.get(0), Ok(Number(expected)));
    }
}

#[test]
fn every_binary16_payload_expands_and_round_trips() {
    for raw in 0..=u16::MAX {
        let mut bytes = raw.to_be_bytes();
        let mut view = ViewMut::new(&mut bytes, Float16, Big, 0, 1).unwrap();
        let n = number(view.get(0).unwrap());
        let sign = if raw & 0x8000 == 0 { 1.0 } else { -1.0 };
        let exponent = i32::from((raw >> 10) & 31);
        let fraction = f64::from(raw & 1023);
        if exponent == 31 && fraction != 0.0 {
            assert!(n.is_nan());
        } else {
            let magnitude = match exponent {
                0 => fraction * 2f64.powi(-24),
                31 => f64::INFINITY,
                _ => (1.0 + fraction / 1024.0) * 2f64.powi(exponent - 15),
            };
            assert_eq!(n.to_bits(), (sign * magnitude).to_bits(), "{raw:04x}");
        }
        view.set(0, Number(n)).unwrap();
        assert_eq!(u16::from_be_bytes(bytes), raw);
    }
}

#[test]
fn binary16_rounding_covers_both_sides_of_every_finite_transition() {
    use ruvex_kernel::typed::Float16Bits;
    for low in 0u16..0x7c00 {
        let left = Float16Bits(low).to_number();
        let right = if low == 0x7bff {
            65536.0
        } else {
            Float16Bits(low + 1).to_number()
        };
        let midpoint = (left + right) * 0.5;
        for (x, expected) in [
            (midpoint.next_down(), low),
            (midpoint, low + (low & 1)),
            (midpoint.next_up(), low + 1),
        ] {
            assert_eq!(Float16Bits::from_number(x).0, expected);
            assert_eq!(Float16Bits::from_number(-x).0, expected | 0x8000);
        }
    }
}

#[test]
fn floating_lanes_preserve_zero_signs_and_same_kind_copy_preserves_nan_bits() {
    for kind in [Float16, Float32, Float64] {
        let mut bytes = [0; 8];
        let mut v = ViewMut::new(&mut bytes, kind, Big, 0, 1).unwrap();
        for input in [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, 3.5] {
            v.set(0, Number(input)).unwrap();
            assert_eq!(number(v.get(0).unwrap()).to_bits(), input.to_bits());
        }
        v.set(0, Number(f64::from_bits(0x7ff0_0000_0000_0001)))
            .unwrap();
        assert!(number(v.get(0).unwrap()).is_nan());
    }
    let raw = f64::from_bits(0xfffb_1234_5678_abcd);
    let mut bytes = [0; 8];
    ViewMut::new(&mut bytes, Float64, Little, 0, 1)
        .unwrap()
        .set(0, Number(raw))
        .unwrap();
    assert_eq!(bytes, raw.to_le_bytes());
    let signaling = 0x7f80_0123u32;
    let input = signaling.to_le_bytes();
    let src = View::new(&input, Float32, Little, 0, 1).unwrap();
    let mut dst = ViewMut::new(&mut bytes, Float32, Big, 0, 2).unwrap();
    dst.copy_from(1, src).unwrap();
    assert_eq!(&bytes[4..], &signaling.to_be_bytes());
}

#[test]
fn bigint_lanes_reinterpret_low_bits_and_reject_numbers_before_writing() {
    let mut b = Buffer::new(16, 16).unwrap();
    let mut signed = b.view_mut(BigInt64, Little, 0, 2).unwrap();
    signed.set(0, BigUint(u64::MAX)).unwrap();
    signed.set(1, BigInt(i64::MIN)).unwrap();
    assert_eq!(signed.get(0), Ok(BigInt(-1)));
    assert_eq!(signed.get(1), Ok(BigInt(i64::MIN)));
    assert_eq!(signed.set(1, Number(0.0)), Err(Error::Invalid));
    assert_eq!(signed.binary(1, 1, Binary::Add, 0), Err(Error::Invalid));
    let unsigned = b.view(BigUint64, Little, 0, 2).unwrap();
    assert_eq!(unsigned.get(0), Ok(BigUint(u64::MAX)));
    assert_eq!(unsigned.get(1), Ok(BigUint(1 << 63)));
    let mut bytes = [0; 16];
    let mut numbers = ViewMut::new(&mut bytes, Float64, Little, 0, 2).unwrap();
    assert_eq!(numbers.set(0, BigInt(0)), Err(Error::Invalid));
    assert_eq!(numbers.set(0, BigUint(0)), Err(Error::Invalid));
    assert_eq!(numbers.copy_from(0, unsigned), Err(Error::Invalid));
    assert_eq!(bytes, [0; 16]);
    let before = b.as_bytes().to_vec();
    let from = Region::new(BigUint64, Little, 0, 2);
    assert_eq!(
        b.copy(Region::new(Float64, Little, 0, 2), from, 16),
        Err(Error::Invalid)
    );
    assert_eq!(b.as_bytes(), before);
    b.copy(Region::new(BigInt64, Big, 0, 2), from, 16).unwrap();
    assert_eq!(
        b.view(BigInt64, Big, 0, 2).unwrap().get(1),
        Ok(BigInt(i64::MIN))
    );
}

#[test]
fn overlapping_memmoves_preserve_original_bytes_and_endian() {
    let mut b = Buffer::new(8, 8).unwrap();
    b.as_bytes_mut().copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    b.view_mut(Uint16, Big, 0, 4)
        .unwrap()
        .copy_within(0..3, 1)
        .unwrap();
    assert_eq!(b.as_bytes(), &[1, 2, 1, 2, 3, 4, 5, 6]);
    b.copy(
        Region::new(Uint16, Little, 0, 3),
        Region::new(Uint16, Big, 2, 3),
        0,
    )
    .unwrap();
    assert_eq!(b.as_bytes(), &[2, 1, 4, 3, 6, 5, 5, 6]);
}

#[test]
fn overlapping_uint8_to_clamped_uses_the_original_source() {
    // SetTypedArrayFromTypedArray reads a snapshot even for equal-width kinds.
    let mut buffer = Buffer::new(4, 4).unwrap();
    buffer.as_bytes_mut().copy_from_slice(&[1, 2, 3, 4]);
    let src = Region::new(Uint8, Little, 0, 3);
    let dst = Region::new(Uint8Clamped, Little, 1, 3);
    buffer.copy(dst, src, 3).unwrap();
    assert_eq!(buffer.as_bytes(), &[1, 1, 2, 3]);
}

#[test]
fn overlapping_conversions_have_bounded_scratch_and_atomic_errors() {
    let mut b = Buffer::new(16, 16).unwrap();
    b.as_bytes_mut()[..4].copy_from_slice(&[1, 2, 3, 255]);
    let bytes = Region::new(Uint8, Little, 0, 4);
    let words = Region::new(Uint16, Big, 0, 4);
    let before = b.as_bytes().to_vec();
    assert_eq!(b.copy(words, bytes, 3), Err(Error::Limit));
    assert_eq!(
        b.copy(Region { len: 3, ..words }, bytes, 4),
        Err(Error::Invalid)
    );
    assert_eq!(
        b.copy(
            Region {
                byte_offset: 12,
                ..words
            },
            bytes,
            4
        ),
        Err(Error::Invalid)
    );
    assert_eq!(b.as_bytes(), before);
    b.copy(words, bytes, 4).unwrap();
    assert_eq!(&b.as_bytes()[..8], &[0, 1, 0, 2, 0, 3, 0, 255]);
    let tail = Region {
        byte_offset: 12,
        ..bytes
    };
    b.copy(tail, words, 0).unwrap();
    assert_eq!(&b.as_bytes()[12..], &[1, 2, 3, 255]);
    let signed = Region { kind: Int8, ..tail };
    b.copy(
        Region {
            kind: Int16,
            ..words
        },
        signed,
        0,
    )
    .unwrap();
    assert_eq!(&b.as_bytes()[..8], &[0, 1, 0, 2, 0, 3, 255, 255]);
    b.copy(
        Region {
            byte_offset: 4,
            ..bytes
        },
        words,
        8,
    )
    .unwrap();
    assert_eq!(&b.as_bytes()[4..8], &[1, 2, 3, 255]);
}

#[test]
fn primitive_operations_read_lhs_and_rhs_before_aliasing_stores() {
    let mut bytes = [0; 2];
    let mut v = ViewMut::new(&mut bytes, Uint8, Little, 0, 2).unwrap();
    v.set(0, Number(255.0)).unwrap();
    v.set(1, Number(3.0)).unwrap();
    v.binary(1, 0, Binary::Add, 1).unwrap();
    assert_eq!(v.get(1), Ok(Number(2.0)));
    v.binary(0, 0, Binary::Left, 1).unwrap();
    assert_eq!(v.get(0), Ok(Number(252.0)));
    assert_eq!(v.binary(0, 1, Binary::Divide, 2), Err(Error::Invalid));
    assert_eq!(v.get(0), Ok(Number(252.0)));
    let mut v = ViewMut::new(&mut bytes, Uint8Clamped, Little, 0, 2).unwrap();
    v.set(0, Number(5.0)).unwrap();
    v.binary(0, 0, Binary::Divide, 1).unwrap();
    assert_eq!(v.get(0), Ok(Number(2.0)));
}

/// View offsets are relative to the slice. Its address can be misaligned
/// for the scalar even when the requested byte offset is valid.
#[test]
fn all_widths_use_only_the_requested_bytes_at_every_address_residue() {
    let cases = [
        (Int8, Number(-73.), 0xb7),
        (Uint8, Number(207.), 0xcf),
        (Uint8Clamped, Number(253.), 0xfd),
        (Int16, Number(-259.), 0xfefd),
        (Uint16, Number(4660.), 0x1234),
        (Int32, Number(-65537.), 0xfffe_ffff),
        (Uint32, Number(305419896.), 0x1234_5678),
        (Float16, Number(-1.5), 0xbe00),
        (Float32, Number(-1.5), 0xbfc0_0000),
        (Float64, Number(-1.5), 0xbff8_0000_0000_0000),
        (BigInt64, BigInt(-2), u64::MAX - 1),
        (
            BigUint64,
            BigUint(0x8102_0304_0506_0708),
            0x8102_0304_0506_0708,
        ),
    ];
    for (kind, value, bits) in cases {
        let w = kind.width();
        for endian in [Little, Big] {
            let mut bytes = [0xa5; 48];
            for prefix in 0..8 {
                bytes.fill(0xa5);
                let start = prefix + 3 * w;
                let mut expected = bytes;
                for i in 0..w {
                    let shift = if endian == Little { i } else { w - 1 - i };
                    expected[start + i] = (bits >> (8 * shift)) as u8;
                }
                let mut view = ViewMut::new(&mut bytes[prefix..], kind, endian, w, 3).unwrap();
                view.set(2, value).unwrap();
                assert_eq!(view.get(2), Ok(value));
                for index in [3, usize::MAX] {
                    assert_eq!(view.set(index, value), Err(Error::Invalid));
                    assert_eq!(view.get(index), Err(Error::Invalid));
                }
                assert_eq!(bytes, expected);
            }
        }
    }
}

#[test]
fn bulk_copy_matches_original_source_for_all_kinds_and_byte_orders() {
    const LEN: usize = 37;
    let mut input = [0u8; LEN * 8 + 32];
    let mut seed = 931u64;
    for byte in &mut input {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        *byte = (seed >> 56) as u8;
    }
    for from in ALL {
        for to in ALL {
            for source_order in [Little, Big] {
                for target_order in [Little, Big] {
                    for (a, b) in [(8, 16), (16, 8), (8, 8)] {
                        let mut buf = Buffer::new(input.len(), input.len()).unwrap();
                        buf.as_bytes_mut().copy_from_slice(&input);
                        let src = Region::new(from, source_order, a, LEN);
                        let dst = Region::new(to, target_order, b, LEN);
                        if from.is_bigint() != to.is_bigint() {
                            assert_eq!(buf.copy(dst, src, usize::MAX), Err(Error::Invalid));
                            assert_eq!(buf.as_bytes(), &input);
                            continue;
                        }
                        let mut expected = input;
                        if from == to {
                            let w = from.width();
                            for i in 0..LEN {
                                for j in 0..w {
                                    let k = if source_order == target_order {
                                        j
                                    } else {
                                        w - 1 - j
                                    };
                                    expected[b + i * w + j] = input[a + i * w + k];
                                }
                            }
                        } else {
                            let source = View::new(&input, from, source_order, a, LEN).unwrap();
                            let mut target =
                                ViewMut::new(&mut expected, to, target_order, b, LEN).unwrap();
                            for i in 0..LEN {
                                target.set(i, source.get(i).unwrap()).unwrap();
                            }
                            assert_eq!(
                                buf.copy(dst, src, LEN * from.width() - 1),
                                Err(Error::Limit)
                            );
                            assert_eq!(buf.as_bytes(), &input);
                        }
                        let scratch = if from == to { 0 } else { LEN * from.width() };
                        buf.copy(dst, src, scratch).unwrap();
                        assert_eq!(buf.as_bytes(), &expected, "{src:?} -> {dst:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn same_kind_offset_overflow_and_empty_tail_are_checked_before_writing() {
    for kind in ALL {
        let width = kind.width();
        let data = [0x5a; 16];
        let src = View::new(&data, kind, Little, 0, 2).unwrap();
        let empty = View::new(&[], kind, Little, 0, 0).unwrap();
        let mut output = [0xa5; 32];
        let mut dst = ViewMut::new(&mut output, kind, Little, 0, 3).unwrap();
        for offset in [2, 3, usize::MAX / width, usize::MAX] {
            assert_eq!(dst.copy_from(offset, src), Err(Error::Invalid));
        }
        dst.copy_from(3, empty).unwrap();
        assert_eq!(dst.copy_from(4, empty), Err(Error::Invalid));
        assert_eq!(dst.as_bytes(), &[0xa5; 32][..3 * width]);
        dst.copy_from(1, src).unwrap();
        assert_eq!(&output[..width], &[0xa5; 8][..width]);
        assert_eq!(&output[width..3 * width], &data[..2 * width]);
        assert!(output[3 * width..].iter().all(|&b| b == 0xa5));
    }
}

#[test]
fn integer_bulk_conversion_matches_scalar_at_sign_and_clamp_boundaries() {
    let values = [
        -2147483648.,
        -32769.,
        -129.,
        -1.,
        0.,
        127.,
        128.,
        255.,
        256.,
        65535.,
        2147483648.,
        4294967295.,
    ];
    let n = values.len();
    for &from in &ALL[..7] {
        for se in [Little, Big] {
            let mut source = [0; 48];
            let mut writer = ViewMut::new(&mut source, from, se, 0, n).unwrap();
            for (i, x) in values.into_iter().enumerate() {
                writer.set(i, Number(x)).unwrap();
            }
            for &to in &ALL[..10] {
                for de in [Little, Big] {
                    let src = View::new(&source, from, se, 0, n).unwrap();
                    let mut expected = [0xab; 112];
                    let mut actual = expected;
                    let mut scalar = ViewMut::new(&mut expected, to, de, 0, n + 2).unwrap();
                    for i in 0..n {
                        scalar.set(i + 1, src.get(i).unwrap()).unwrap();
                    }
                    ViewMut::new(&mut actual, to, de, 0, n + 2)
                        .unwrap()
                        .copy_from(1, src)
                        .unwrap();
                    assert_eq!(actual, expected, "{from:?} -> {to:?} {se:?} {de:?}");
                }
            }
        }
    }
}

#[test]
fn float_integer_spans_match_scalar_across_exponents_and_signs() {
    fn verify(kind: Kind, bytes: &[u8]) {
        let n = bytes.len() / kind.width();
        let source = View::new(bytes, kind, Little, 0, n).unwrap();
        for dest in [Uint32, Uint8Clamped] {
            let mut actual = vec![0; n * dest.width()];
            let mut expected = actual.clone();
            ViewMut::new(&mut actual, dest, Big, 0, n)
                .unwrap()
                .copy_from(0, source)
                .unwrap();
            let mut scalar = ViewMut::new(&mut expected, dest, Big, 0, n).unwrap();
            for i in 0..n {
                scalar.set(i, source.get(i).unwrap()).unwrap();
            }
            assert!(actual == expected, "{kind:?} -> {dest:?}");
        }
    }
    let half: Vec<_> = (0..=u16::MAX).flat_map(u16::to_le_bytes).collect();
    verify(Float16, &half);
    let mut single = Vec::new();
    for high in 0..512u32 {
        for fraction in [0, 1, 0x3fffff, 0x400000, 0x7ffffe, 0x7fffff] {
            single.extend_from_slice(&((high << 23) | fraction).to_le_bytes());
        }
    }
    verify(Float32, &single);
}

#[test]
fn binary16_rounding_uses_original_binary64_midpoints() {
    for (low, midpoint) in [
        (0u16, 2f64.powi(-25)),
        (1, 3.0 * 2f64.powi(-25)),
        (0x03ff, 2f64.powi(-14) - 2f64.powi(-25)),
        (0x3c00, 1.0 + 2f64.powi(-11)),
        (0x3c01, 1.0 + 3.0 * 2f64.powi(-11)),
        (0x7bff, 65_520.0),
    ] {
        let even = low + (low & 1);
        for (n, raw) in [
            (midpoint.next_down(), low),
            (midpoint, even),
            (midpoint.next_up(), low + 1),
        ] {
            for (number, expected) in [(n, raw), (-n, raw | 0x8000)] {
                let mut bytes = [0; 2];
                ViewMut::new(&mut bytes, Float16, Little, 0, 1)
                    .unwrap()
                    .set(0, Number(number))
                    .unwrap();
                assert_eq!(u16::from_le_bytes(bytes), expected);
            }
        }
    }
}
