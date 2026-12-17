use super::*;
use alloc::{string::ToString, vec};
fn small(n: i128) -> Integer {
    let v = n.unsigned_abs();
    Integer::normalized(n < 0, (0..4).map(|i| (v >> (i * 32)) as u32).collect())
}
#[test]
fn powering_tracks_resources_and_signs() {
    let mut work = DEFAULT_WORK;
    let mut b = Budget::new(&mut work, 8 << 20);
    for base in -20i128..=20 {
        for n in 0..=27 {
            assert_eq!(
                small(base)
                    .borrow()
                    .power(small(i128::from(n)).borrow(), &mut b)
                    .unwrap(),
                small(base.pow(n))
            );
        }
    }
    for (base, n, answer) in [
        (-1, i128::MAX, -1),
        (-1, i128::MAX - 1, 1),
        (0, 0, 1),
        (0, i128::MAX, 0),
    ] {
        assert_eq!(
            small(base)
                .borrow()
                .power(small(n).borrow(), &mut b)
                .unwrap(),
            small(answer)
        );
    }
    let x = small(2);
    assert_eq!(
        x.borrow().power(small(-1).borrow(), &mut b),
        Err(Error::NegativeExponent)
    );
    assert_eq!(
        x.borrow().power(small(i128::MAX).borrow(), &mut b),
        Err(Error::Limit)
    );
    assert_eq!(
        x.borrow()
            .power(small(127).borrow(), &mut Budget::new(&mut 9999, 12)),
        Err(Error::Limit)
    );
    assert_eq!(
        x.borrow()
            .power(small(127).borrow(), &mut Budget::new(&mut 1, 1024)),
        Err(Error::Work)
    );
}
#[test]
fn signed_division_products_and_carries() {
    let mut work = 1_000_000_000;
    let mut cap = Budget::new(&mut work, 64 << 20);
    let mut seed = 7458617360957436823u128;
    for i in 0..4000 {
        seed = seed
            .wrapping_mul(0x2360ed051fc65da44385df649fccf645)
            .wrapping_add(123);
        let a = (seed as i128) >> (i % 126 + 1);
        let b = ((seed.rotate_left(59) as i128) >> (i % 94 + 33)) | 1;
        let (x, y) = (small(a), small(b));
        let (x, y) = (x.borrow(), y.borrow());
        if let Some(n) = a.checked_mul(b) {
            assert_eq!(x.multiply(y, &mut cap).unwrap(), small(n));
        }
        assert_eq!(x.add(y, &mut cap).unwrap(), small(a + b));
        assert_eq!(x.subtract(y, &mut cap).unwrap(), small(a - b));
        assert_eq!(
            x.div_rem(y, &mut cap).unwrap(),
            (small(a / b), small(a % b))
        );
        assert_eq!(x.compare(y), a.cmp(&b));
        assert_eq!(x.decimal(&mut cap).unwrap(), a.to_string());
        assert_eq!(
            Integer::parse(a.unsigned_abs().to_string().as_bytes(), 10, a < 0, &mut cap).unwrap(),
            small(a)
        );
    }
}
#[test]
fn wide_product_and_division_round_trip() {
    let mut w = DEFAULT_WORK;
    let mut cap = Budget::new(&mut w, 64 << 20);
    let a = Integer::parse(&[b'f'; 1024], 16, false, &mut cap).unwrap();
    let b = Integer::parse(&[b'9'; 520], 10, true, &mut cap).unwrap();
    let c = a.borrow().multiply(b.borrow(), &mut cap).unwrap();
    let (q, r) = c.borrow().div_rem(a.borrow(), &mut cap).unwrap();
    assert_eq!(q, b);
    assert_eq!(r, small(0));
    assert_eq!(a.words, vec![u32::MAX; 128]);
    assert_eq!(
        a.borrow()
            .add(small(1).borrow(), &mut cap)
            .unwrap()
            .words
            .len(),
        129
    );
}
#[test]
fn string_integer_grammar() {
    let mut w = DEFAULT_WORK;
    let mut cap = Budget::new(&mut w, 1 << 20);
    for (t, n) in [
        (" -005 ", -5),
        ("\u{feff}0b001", 1),
        ("0o20", 16),
        ("0xff", 255),
        (" \n", 0),
        ("-0", 0),
    ] {
        assert_eq!(
            Integer::from_text(&t.encode_utf16().collect::<Vec<_>>(), &mut cap).unwrap(),
            small(n)
        );
    }
    for t in [
        "-0x1", "+0b10", "-", "1_0", "1e0", "1.0", "1n", "0o8", "0b", "Infinity",
    ] {
        assert_eq!(
            Integer::from_text(&t.encode_utf16().collect::<Vec<_>>(), &mut cap),
            Err(Error::Syntax)
        );
    }
}
#[test]
fn fractional_and_wide_number_order() {
    use Ordering::*;
    for (a, b, order) in [
        (0, f64::from_bits(1), Less),
        (0, -0.0, Equal),
        (-2, -2.1, Greater),
        (-3, -2.9, Less),
        (1, 1.5, Less),
        (1, f64::MAX, Less),
        (0, f64::NEG_INFINITY, Greater),
        ((1 << 53) + 1, (1u64 << 53) as f64, Greater),
        (1 << 93, (1u128 << 93) as f64, Equal),
    ] {
        assert_eq!(small(a).borrow().compare_float(b), Some(order));
    }
    assert_eq!(small(1).borrow().compare_float(f64::NAN), None);
    let mut digits = [0u32; 32];
    digits[31] = 0xffffffff;
    digits[30] = 0xfffff800;
    assert_eq!(
        Ref::new(false, &digits).compare_float(f64::MAX),
        Some(Equal)
    );
}
#[test]
fn enforce_limits_and_domain() {
    let x = Ref::new(true, &[123, 456]);
    assert_eq!(
        x.multiply(x, &mut Budget::new(&mut 3, 1024)),
        Err(Error::Work)
    );
    assert_eq!(
        x.multiply(x, &mut Budget::new(&mut 4, 15)),
        Err(Error::Limit)
    );
    assert_eq!(
        x.div_rem(Ref::new(false, &[]), &mut Budget::new(&mut 0, 0)),
        Err(Error::DivisionByZero)
    );
}

#[test]
fn infinite_sign_and_shift_rounding() {
    let mut w = DEFAULT_WORK;
    let mut cap = Budget::new(&mut w, 4 << 20);
    for a in [
        0,
        -1,
        1,
        3,
        -8,
        i128::MAX,
        i128::MIN,
        -4294967297,
        4294967295,
    ] {
        for b in [-1, 0, 42, -13, 4294967296, i128::MIN] {
            let (x, y) = (small(a), small(b));
            for (op, v) in [(BitOp::And, a & b), (BitOp::Or, a | b), (BitOp::Xor, a ^ b)] {
                assert_eq!(
                    x.borrow().bitwise(y.borrow(), op, &mut cap).unwrap(),
                    small(v)
                );
            }
        }
        for shift in 0..128 {
            let x = small(a);
            let count = small(i128::from(shift));
            let minus = small(-i128::from(shift));
            assert_eq!(
                x.borrow().shift(count.borrow(), false, &mut cap).unwrap(),
                small(a >> shift)
            );
            assert_eq!(
                x.borrow().shift(minus.borrow(), true, &mut cap).unwrap(),
                small(a >> shift)
            );
            let wide = x.borrow().shift(count.borrow(), true, &mut cap).unwrap();
            assert_eq!(
                wide.borrow()
                    .shift(count.borrow(), false, &mut cap)
                    .unwrap(),
                x
            );
        }
    }
    assert_eq!(
        small(-5)
            .borrow()
            .shift(small(1 << 100).borrow(), false, &mut cap)
            .unwrap(),
        small(-1)
    );
    assert_eq!(
        small(2)
            .borrow()
            .shift(small(1 << 100).borrow(), true, &mut cap),
        Err(Error::Limit)
    );
}

#[test]
fn exact_binary64_and_all_radices() {
    let mut work = DEFAULT_WORK;
    let mut b = Budget::new(&mut work, 8 << 20);
    for n in [
        -0.0,
        0.0,
        -1.,
        1.,
        4294967295.,
        4294967296.,
        -9007199254740992.,
        1e100,
        -f64::MAX,
        f64::MAX,
    ] {
        let i = Integer::from_number(n, &mut b).unwrap().unwrap();
        assert_eq!(i.borrow().as_number(), n);
        if n == 0. {
            assert_eq!(i, small(0));
        }
    }
    for n in [
        0.5,
        -0.5,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE,
    ] {
        assert!(Integer::from_number(n, &mut b).unwrap().is_none());
    }
    for n in [0, 1, -1, i128::MAX, i128::MIN, (1i128 << 108) + 123456789] {
        for base in 2..=36 {
            let buf = small(n).borrow().radix_units(base, &mut b).unwrap();
            let actual = alloc::string::String::from_utf16(&buf).unwrap();
            assert_eq!(i128::from_str_radix(&actual, base), Ok(n));
            assert_eq!(actual.starts_with('-'), n < 0);
            assert!(!actual.trim_start_matches('-').starts_with('0') || actual == "0");
        }
    }
}

#[test]
fn width_conversion_checks_every_sign_boundary() {
    let mut work = DEFAULT_WORK;
    let mut b = Budget::new(&mut work, 8 << 20);
    for bits in 0..=125 {
        let cap = 1i128 << bits;
        for n in [
            0,
            1,
            -1,
            cap,
            cap - 1,
            cap / 2,
            cap / 2 + 1,
            -cap / 2,
            -cap / 2 - 1,
            -cap,
            i128::MIN,
            i128::MAX,
        ] {
            for signed in [false, true] {
                let value = small(n);
                let rem = n.rem_euclid(cap);
                let expected = if signed && rem * 2 >= cap {
                    rem - cap
                } else {
                    rem
                };
                let result = value
                    .borrow()
                    .narrow(bits, signed, &mut b)
                    .unwrap()
                    .unwrap_or(value);
                assert_eq!(result, small(expected), "{bits} {signed} {n}");
            }
        }
    }
    let mut tiny = Budget::new(&mut work, 0);
    let width = (1u64 << 53) - 1;
    assert!(
        small(-42)
            .borrow()
            .narrow(width, true, &mut tiny)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        small(-42).borrow().narrow(width, false, &mut tiny),
        Err(Error::Limit)
    );
    assert_eq!(
        small(-42).borrow().radix_units(36, &mut tiny),
        Err(Error::Limit)
    );
    let mut empty = 0;
    assert_eq!(
        small(42)
            .borrow()
            .narrow(4, false, &mut Budget::new(&mut empty, 128)),
        Err(Error::Work)
    );
}
