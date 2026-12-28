use core::cell::Cell;
use ruvex_identity::Error;
use ruvex_ops::parse::number;
use ruvex_text::View;

fn parse(s: &str) -> f64 {
    number(s.encode_utf16(), s.encode_utf16().count()).unwrap()
}

#[test]
fn trims_exact_ecmascript_spacing_without_consuming_internal_separators() {
    for space in [
        0x0009, 0x000a, 0x000b, 0x000c, 0x000d, 0x0020, 0x00a0, 0x1680, 0x2000, 0x2001, 0x2002,
        0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f,
        0x205f, 0x3000, 0xfeff,
    ] {
        let input = [space, 0x2d, 0x30, space];
        assert_eq!(
            number(input.into_iter(), 4).unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert_eq!(number([space; 2].into_iter(), 2).unwrap().to_bits(), 0);
        assert!(number([0x31, space, 0x32].into_iter(), 3).unwrap().is_nan());
    }
    for excluded in [0, 0x0085, 0x180e, 0x200b, 0x2060, 0xd800, 0xdfff, 0xfffe] {
        assert!(number([excluded, 0x31].into_iter(), 2).unwrap().is_nan());
        assert!(number([0x31, excluded].into_iter(), 2).unwrap().is_nan());
    }
    assert_eq!(number(core::iter::empty(), 0).unwrap().to_bits(), 0);
    assert_eq!(parse("\u{feff}\t\n0xFF\r\u{3000}"), 255.0);
}

#[test]
fn signed_decimal_forms_round_once_and_preserve_negative_zero() {
    for (s, expected) in [
        ("00000077", 77.0),
        ("08", 8.0),
        ("+.25", 0.25),
        ("-3.", -3.0),
        ("1.e+02", 100.0),
        ("-.1E1", -1.0),
        ("003.12500E-1", 0.3125),
        ("-0", -0.0),
        ("-.000e+9999", -0.0),
        ("-1e-9999", -0.0),
        ("2.4703282292062327e-324", 0.0),
        ("2.4703282292062328e-324", f64::from_bits(1)),
        ("1.7976931348623157e308", f64::MAX),
        ("1.7976931348623159e308", f64::INFINITY),
        ("-1e9999", f64::NEG_INFINITY),
        ("Infinity", f64::INFINITY),
        ("+Infinity", f64::INFINITY),
        (" -Infinity ", f64::NEG_INFINITY),
        (
            "1.00000000000000011102230246251565404236316680908203125",
            1.0,
        ),
        (
            "1.00000000000000011102230246251565404236316680908203126",
            1.0f64.next_up(),
        ),
    ] {
        assert_eq!(parse(s).to_bits(), expected.to_bits(), "{s}");
    }
}

#[test]
fn invalid_tokens_are_nan_instead_of_prefix_parses_or_host_extensions() {
    for s in [
        ".",
        "+",
        "-",
        "-.",
        "+.",
        "1e",
        ".e0",
        "1.2.3",
        "--1",
        "-+1",
        "2e+",
        "0e-+2",
        "1e3.0",
        "1_000",
        "1,25",
        "1p2",
        "1f",
        "42n",
        "0x",
        "0X ",
        "0b",
        "0o",
        "0b2",
        "0o8",
        "0x1.0",
        "0x1p1",
        "0x_10",
        "0x1n",
        "+0x1",
        "-0B0",
        "-0o1",
        "00x10",
        "++Infinity",
        "Infinity0",
        "infinity",
        "Inf",
        "-inf",
        "+INFINITY",
        "NaN",
        "null",
        "true",
        "- 1",
        "0 x1",
        "1\0",
        "１",
    ] {
        assert!(parse(s).is_nan(), "{s:?}");
    }
}

#[test]
fn radix_literals_match_independent_integer_casts_across_the_u128_range() {
    for (s, expected) in [
        ("0x0000", 0.0),
        ("0x00aBcd", 43981.0),
        ("0XfF", 255.0),
        ("0b000101", 5.0),
        ("0B10", 2.0),
        ("0o777", 511.0),
        ("0O01", 1.0),
    ] {
        assert_eq!(parse(s), expected);
    }
    for exponent in 0u32..128 {
        let base = 1u128 << exponent;
        let half = 1u128 << exponent.saturating_sub(53);
        for n in [
            base - 1,
            base,
            base + half,
            base + half + 1,
            base + 3 * half,
            u128::MAX - base,
        ] {
            for s in [format!("0b{n:b}"), format!("0O{n:o}"), format!("0x{n:X}")] {
                assert_eq!(parse(&s).to_bits(), (n as f64).to_bits(), "{s}");
            }
        }
    }
}

#[test]
fn distant_sticky_bits_and_the_binary64_overflow_boundary() {
    let leading = format!("0b1{}1{}", "0".repeat(52), "0".repeat(969));
    let power = f64::from_bits(0x7fe0_0000_0000_0000);
    assert_eq!(parse(&format!("{leading}0")), power);
    assert_eq!(parse(&format!("{leading}1")), power.next_up());
    let max = format!("0b{}{}", "1".repeat(53), "0".repeat(971));
    let below = format!("0b{}0{}", "1".repeat(53), "1".repeat(970));
    let midpoint = format!("0b{}{}", "1".repeat(54), "0".repeat(970));
    assert_eq!(parse(&max), f64::MAX);
    assert_eq!(parse(&below), f64::MAX);
    assert_eq!(parse(&midpoint), f64::INFINITY);
    let overflow = format!("0x1{}", "0".repeat(4096));
    assert_eq!(parse(&overflow), f64::INFINITY);
    assert!(parse(&format!("{overflow}g")).is_nan());
    assert_eq!(parse(&format!("0o{}77", "0".repeat(4096))), 63.0);
}

#[test]
fn bounded_consumption_includes_invalid_input_and_trailing_space() {
    for s in [
        " ",
        " 1 ",
        "0b1 ",
        "0x1g2",
        "\u{200b}12",
        "x\u{1f600}",
        "1 2",
    ] {
        let len = s.encode_utf16().count();
        assert_eq!(number(s.encode_utf16(), len - 1), Err(Error::Limit));
    }
    assert_eq!(number(core::iter::repeat(0x30), 31), Err(Error::Limit));
    let reads = Cell::new(0);
    let units = View::Latin1(b"\xa0-42.5\n")
        .units()
        .inspect(|_| reads.set(reads.get() + 1));
    assert_eq!(number(units, usize::MAX), Ok(-42.5));
    assert_eq!(reads.get(), 7);
    let fragments = [
        View::Latin1(b"0"),
        View::Utf16(&[0x78, 0x61]),
        View::Latin1(b"f"),
    ];
    assert_eq!(
        number(fragments.into_iter().flat_map(View::units), 4),
        Ok(175.0)
    );
}

#[test]
fn decimal_scratch_replacement_preserves_bits_and_limits() {
    use ruvex_ops::parse::{number, number_with};
    use ruvex_sequence::{BoundedVec, FixedVec, ReusableVec};
    let mut owner = ReusableVec::new(256, 128);
    let mut plain = BoundedVec::new(256);
    for s in [
        "",
        " -0 ",
        "0xFFFFFFFFFFFFFFFF",
        "0b10",
        "0o77",
        "3.5e+17",
        "10 bad",
        "1234567890123456789012345678901234567890",
        "1.7976931348623157e308",
        "-Infinity",
    ] {
        let chars: Vec<_> = s.encode_utf16().collect();
        let iter = chars.iter().copied();
        let expected = number(iter.clone(), 256).unwrap().to_bits();
        assert_eq!(
            number_with(iter.clone(), 256, &mut plain)
                .unwrap()
                .to_bits(),
            expected
        );
        assert_eq!(
            number_with(iter.clone(), 256, &mut owner)
                .unwrap()
                .to_bits(),
            expected
        );
        assert_eq!(
            number(iter.filter(|_| true), 256).unwrap().to_bits(),
            expected
        );
    }
    let mut tiny = FixedVec::<u8, 1>::default();
    assert!(number_with("12".encode_utf16(), 4, &mut tiny).is_err());
    assert_eq!(
        number_with("0xff".encode_utf16(), 4, &mut tiny).unwrap(),
        255.0
    );
    assert!(number_with("!   ".encode_utf16(), 3, &mut owner).is_err());
}

#[test]
fn long_decimal_admission_counts_units_even_after_rejection() {
    use ruvex_ops::parse::number;
    let mut units = [u16::from(b'1'); 129];
    for invalid in [false, true] {
        if invalid {
            units[1] = u16::from(b'!');
        }
        let source = units.iter().copied();
        assert!(number(source.clone(), 128).is_err());
        assert!(number(source.clone().filter(|_| true), 128).is_err());
        assert_eq!(number(source, 129).unwrap().is_nan(), invalid);
    }
}

#[test]
fn contiguous_numbers_preserve_stream_rules_and_budget() {
    use ruvex_ops::parse::number_view;
    for bytes in [
        b"".as_slice(),
        b"\xa0 -0\t",
        b"+Infinity",
        b"+0x1",
        b"0o",
        b"1e-",
        b"0x00aF",
        b"0b102",
        b".25E+1",
        b"1\x002",
        b"1\xa02",
        b"\x85",
        b"0.1e-323",
    ] {
        let view = View::Latin1(bytes);
        let expected = number(view.units(), bytes.len()).unwrap();
        let actual = number_view(view, bytes.len()).unwrap();
        assert!(expected.to_bits() == actual.to_bits() || expected.is_nan() && actual.is_nan());
        if !bytes.is_empty() {
            assert_eq!(number_view(view, bytes.len() - 1), Err(Error::Limit));
        }
    }
    for bit in 53..128 {
        let midpoint = (1u128 << bit) + (1u128 << (bit - 53));
        for n in [
            midpoint - 1,
            midpoint,
            midpoint + 1,
            midpoint + (2u128 << (bit - 53)),
        ] {
            for s in [format!("0x00{n:x}"), format!("0o{n:o}"), format!("0b{n:b}")] {
                assert_eq!(
                    number_view(View::Latin1(s.as_bytes()), s.len()).unwrap(),
                    n as f64
                );
                assert_eq!(parse(&s), n as f64);
            }
        }
    }
}
