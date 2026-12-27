use core::cmp::Ordering::{self, Equal, Greater, Less};
use ruvex_kernel::{
    bigint::{BigInt, Limits},
    identity::Error,
};
use ruvex_ops::compare::{number, text};
use ruvex_text::View;

const LIMITS: Limits = Limits {
    words: 64,
    work: 100_000,
};

fn compare(integer: &BigInt, source: &str) -> Option<Ordering> {
    text(
        integer,
        source.encode_utf16(),
        LIMITS,
        source.encode_utf16().count(),
    )
    .unwrap()
}

#[test]
fn fractions_signs_booleans_signed_zero_and_nonfinite_numbers() {
    for n in [-2, -1, 0, 1, 2, 4_294_967_296, 4_503_599_627_370_495] {
        let integer = BigInt::from_i64(n);
        let exact = n as f64;
        for x in [
            f64::NEG_INFINITY,
            -1.75,
            -0.5,
            -f64::from_bits(1),
            -0.0,
            f64::from(false),
            f64::from(true),
            f64::from_bits(1),
            0.125,
            0.75,
            1.5,
            exact.next_down(),
            exact,
            exact.next_up(),
            f64::INFINITY,
            f64::NAN,
        ] {
            assert_eq!(number(&integer, x), exact.partial_cmp(&x), "{n} vs {x}");
        }
    }
}

#[test]
fn integers_on_either_side_of_a_rounded_number_remain_distinct() {
    let odd = BigInt::from_i64(9_007_199_254_740_993);
    assert_eq!(number(&odd, 9_007_199_254_740_992.0), Some(Greater));
    assert_eq!(number(&odd, 9_007_199_254_740_994.0), Some(Less));
    let negative = BigInt::from_i64(-9_007_199_254_740_993);
    assert_eq!(number(&negative, -9_007_199_254_740_992.0), Some(Less));
    assert_eq!(number(&negative, -9_007_199_254_740_994.0), Some(Greater));
    assert_eq!(
        number(&BigInt::from_i64(i64::MAX), 2f64.powi(63)),
        Some(Less)
    );
    assert_eq!(
        number(&BigInt::from_i64(i64::MIN), -2f64.powi(63)),
        Some(Equal)
    );
}

#[test]
fn exact_powers_span_all_binary64_integer_exponents() {
    for exponent in 0usize..=1023 {
        let mut words = [0u32; 32];
        words[exponent / 32] = 1 << (exponent % 32);
        let value = f64::from_bits(((exponent as u64) + 1023) << 52);
        for negative in [false, true] {
            let n = BigInt::from_words(negative, &words, LIMITS).unwrap();
            let x = if negative { -value } else { value };
            assert_eq!(number(&n, x), Some(Equal), "{exponent}");
            assert_eq!(number(&n, x.next_down()), Some(Greater), "{exponent}");
            assert_eq!(number(&n, x.next_up()), Some(Less), "{exponent}");
        }
    }
}

#[test]
fn low_words_matter_even_at_the_maximum_finite_binary64_value() {
    // (2^53 - 1) * 2^971 has its lowest set bit at word 30, bit 11.
    let mut words = [0u32; 32];
    words[30] = u32::MAX << 11;
    words[31] = u32::MAX;
    let max = BigInt::from_words(false, &words, LIMITS).unwrap();
    assert_eq!(number(&max, f64::MAX), Some(Equal));
    words[0] = 1;
    let above = BigInt::from_words(false, &words, LIMITS).unwrap();
    assert_eq!(number(&above, f64::MAX), Some(Greater));
    words[..30].fill(u32::MAX);
    words[30] -= 1;
    let below = BigInt::from_words(false, &words, LIMITS).unwrap();
    assert_eq!(number(&below, f64::MAX), Some(Less));
    let huge = BigInt::from_words(true, &[u32::MAX; 33], LIMITS).unwrap();
    assert_eq!(number(&huge, -f64::MAX), Some(Less));
    assert_eq!(number(&huge, f64::NEG_INFINITY), Some(Greater));
}

#[test]
fn integer_strings_accept_decimal_signs_unsigned_radices_and_ecmascript_spaces() {
    let zero = BigInt::from_i64(0);
    for value in [
        "",
        " ",
        "\r\n\t",
        "\u{feff}\u{2028}\u{3000}",
        "+00",
        "-0000000",
        "0x0",
        "0O0",
        "0B0",
    ] {
        assert_eq!(compare(&zero, value), Some(Equal), "{value:?}");
    }
    let n = BigInt::from_i64(255);
    for value in [
        "255",
        " +00255 ",
        "\u{a0}255\u{feff}",
        "0xfF",
        "0Xff",
        "0O377",
        "0b11111111",
    ] {
        assert_eq!(compare(&n, value), Some(Equal), "{value:?}");
    }
    assert_eq!(compare(&n, "0xfff"), Some(Less));
    assert_eq!(compare(&n, "0b1111111"), Some(Greater));
    let negative = BigInt::from_i64(-255);
    assert_eq!(compare(&negative, "-0255"), Some(Equal));
    assert_eq!(compare(&negative, "-254"), Some(Less));
    assert_eq!(compare(&negative, "-256"), Some(Greater));
    assert_eq!(compare(&negative, "-0"), Some(Less));
    let chunks = [
        View::Latin1(b"\xa0-0"),
        View::Utf16(&[50, 53]),
        View::Latin1(b"5\n"),
    ];
    assert_eq!(
        text(
            &negative,
            chunks.into_iter().flat_map(View::units),
            LIMITS,
            7
        ),
        Ok(Some(Equal))
    );
}

#[test]
fn decimal_and_radix_text_compare_beyond_the_binary64_precision_limit() {
    let max = BigInt::from_words(false, &[u32::MAX; 4], LIMITS).unwrap();
    for n in [u128::MAX - 1, u128::MAX] {
        let expected = Some(u128::MAX.cmp(&n));
        for value in [
            n.to_string(),
            format!("0b{n:b}"),
            format!("0o{n:o}"),
            format!("0x{n:x}"),
        ] {
            assert_eq!(compare(&max, &value), expected, "{value}");
        }
    }
    assert_eq!(
        compare(&max, "340282366920938463463374607431768211456"),
        Some(Less)
    );
    let two_to_1024 = format!("0x1{}", "0".repeat(256));
    let mut words = [0u32; 33];
    words[32] = 1;
    let huge = BigInt::from_words(false, &words, LIMITS).unwrap();
    assert_eq!(compare(&huge, &two_to_1024), Some(Equal));
    assert_eq!(
        compare(&huge, &format!("0x{}", "f".repeat(256))),
        Some(Greater)
    );
    assert_eq!(compare(&huge, &format!("{two_to_1024}0")), Some(Less));
}

#[test]
fn malformed_integers_are_unordered_including_signed_nondecimal_forms() {
    let n = BigInt::from_i64(1);
    for source in [
        "+",
        "-",
        "+ 1",
        "--1",
        "1.0",
        ".1",
        "1.",
        "1e0",
        "1E+0",
        "Infinity",
        "NaN",
        "1n",
        "1_0",
        "1 2",
        "0x",
        "0b ",
        "0O",
        "-0x1",
        "+0B1",
        "-0o1",
        "00x1",
        "0x+1",
        "0x1g",
        "0o8",
        "0b2",
        "0x 1",
        "１",
        "1\u{85}",
        "1\0",
        "\u{180e}1",
    ] {
        assert_eq!(compare(&n, source), None, "{source:?}");
    }
    assert_eq!(text(&n, [0x31, 0xd800].into_iter(), LIMITS, 2), Ok(None));
}

#[test]
fn work_word_and_unit_limits_report_errors_separately_from_syntax() {
    let n = BigInt::from_i64(42);
    let one = Limits { words: 1, work: 5 };
    assert_eq!(text(&n, "42".encode_utf16(), one, 2), Ok(Some(Equal)));
    assert_eq!(
        text(&n, "42".encode_utf16(), Limits { work: 4, ..one }, 2),
        Err(Error::Limit)
    );
    assert_eq!(
        text(&n, "0".encode_utf16(), Limits { words: 0, ..one }, 1),
        Err(Error::Limit)
    );
    let limits = Limits { words: 1, ..LIMITS };
    assert_eq!(
        text(&n, "4294967295".encode_utf16(), limits, 10),
        Ok(Some(Less))
    );
    assert_eq!(
        text(&n, "4294967296".encode_utf16(), limits, 10),
        Err(Error::Limit)
    );
    assert_eq!(
        text(&n, "0x100000000".encode_utf16(), limits, 11),
        Err(Error::Limit)
    );
    for value in [" 42 ", "1.2", "0x", "x1234"] {
        assert_eq!(
            text(&n, value.encode_utf16(), LIMITS, value.len() - 1),
            Err(Error::Limit)
        );
    }
    assert_eq!(
        text(&n, core::iter::repeat(0x20), LIMITS, 100),
        Err(Error::Limit)
    );
    assert_eq!(n.words(), &[42]);
}
