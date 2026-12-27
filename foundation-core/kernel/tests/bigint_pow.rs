use ruvex_kernel::{
    bigint::{BigInt, Buffers, Destination, Error, Limits},
    primitive::{Binary, Unary},
};

const FULL: Limits = Limits {
    words: 128,
    work: 1_000_000,
};

#[test]
fn powers_agree_with_repeated_multiplication_in_all_storage_modes() {
    let mut pool = Buffers::<2>::new(64);
    let mut destination = Destination::<2>::new(64);
    for base in [
        BigInt::from_i64(-3),
        BigInt::from_i64(5),
        BigInt::from_i64(-8),
        BigInt::from_words(true, &[0, 0, 16], FULL).unwrap(),
        BigInt::from_words(false, &[1, 0, 16], FULL).unwrap(),
    ] {
        let mut expected = BigInt::from_i64(1);
        for n in 0..=40 {
            let exponent = BigInt::from_i64(n);
            assert_eq!(base.binary(Binary::Pow, &exponent, FULL).unwrap(), expected);
            let pooled = base
                .binary_in(Binary::Pow, &exponent, FULL, &mut pool)
                .unwrap();
            assert_eq!(pooled, expected);
            pool.recycle(pooled);
            assert_eq!(
                destination.binary(Binary::Pow, &base, &exponent, FULL),
                Ok(&expected)
            );
            assert!(pool.retained_words() <= 64);
            expected = expected.binary(Binary::Multiply, &base, FULL).unwrap();
        }
    }
}

#[test]
fn zero_units_and_huge_exponents_are_resolved_without_expansion() {
    let zero = BigInt::from_i64(0);
    let one = BigInt::from_i64(1);
    let minus_one = BigInt::from_i64(-1);
    assert_eq!(zero.binary(Binary::Pow, &zero, FULL).unwrap(), one);
    assert_eq!(
        zero.binary(Binary::Pow, &zero, Limits { words: 0, ..FULL }),
        Err(Error::Limit)
    );
    for low in [0, 1] {
        let exp = BigInt::from_words(false, &[low, 0, 0, 0, 1], FULL).unwrap();
        let tight = Limits { words: 5, work: 7 };
        assert_eq!(zero.binary(Binary::Pow, &exp, tight).unwrap(), zero);
        assert_eq!(one.binary(Binary::Pow, &exp, tight).unwrap(), one);
        assert_eq!(
            minus_one.binary(Binary::Pow, &exp, tight).unwrap(),
            BigInt::from_i64(if low == 0 { 1 } else { -1 })
        );
        assert_eq!(
            one.binary(Binary::Pow, &exp, Limits { work: 6, ..tight }),
            Err(Error::Limit)
        );
        assert_eq!(
            one.binary(Binary::Pow, &exp, Limits { words: 4, ..tight }),
            Err(Error::Limit)
        );
        assert_eq!(
            BigInt::from_i64(2).binary(Binary::Pow, &exp, FULL),
            Err(Error::Limit)
        );
    }
    for base in [zero, one, minus_one, BigInt::from_i64(2)] {
        assert_eq!(
            base.binary(Binary::Pow, &BigInt::from_i64(-1), FULL),
            Err(Error::NegativeExponent)
        );
    }
}

#[test]
fn squarings_and_products_share_one_budget_and_never_publish_partial_results() {
    // 3^13 needs three squarings and two products, each costing four units.
    // 3^64 needs five one-word squarings and one two-word squaring.
    // 3^50 needs five one-word products, a two-by-one and a two-by-two.
    for (exp, work) in [(13, 23), (50, 38), (64, 32)] {
        let mut slot = Destination::<2>::new(64);
        let three = BigInt::from_i64(3);
        let large = BigInt::from_words(false, &[5, 6, 7], FULL).unwrap();
        slot.binary(Binary::Pow, &large, &BigInt::from_i64(1), FULL)
            .unwrap();
        let n = BigInt::from_i64(exp);
        assert_eq!(
            slot.binary(
                Binary::Pow,
                &three,
                &n,
                Limits {
                    work: work - 1,
                    ..FULL
                }
            ),
            Err(Error::Limit)
        );
        assert_eq!(slot.current(), &large);
        assert_eq!(
            slot.binary(Binary::Pow, &three, &BigInt::from_i64(-1), FULL),
            Err(Error::NegativeExponent)
        );
        assert_eq!(slot.current(), &large);
        assert_eq!(
            slot.binary(Binary::Pow, &three, &n, Limits { work, ..FULL }),
            Ok(&three.binary(Binary::Pow, &n, FULL).unwrap())
        );
    }
}

#[test]
fn four_word_square_accepts_the_full_unsigned_magnitude() {
    let x = BigInt::from_words(true, &[u32::MAX; 2], FULL).unwrap();
    let two = BigInt::from_i64(2);
    let expected = x.binary(Binary::Multiply, &x, FULL).unwrap();
    assert_eq!(x.binary(Binary::Pow, &two, FULL).unwrap(), expected);
    // Input cost 4, then one two-by-two product costing 9.
    let exact = Limits { words: 4, work: 13 };
    assert_eq!(x.binary(Binary::Pow, &two, exact).unwrap(), expected);
    for short in [Limits { work: 12, ..exact }, Limits { words: 3, ..exact }] {
        assert_eq!(x.binary(Binary::Pow, &two, short), Err(Error::Limit));
    }
}

#[test]
fn exact_capacity_and_direct_single_bit_placement() {
    let one_word = Limits { words: 1, ..FULL };
    let three = BigInt::from_i64(3);
    assert_eq!(
        three
            .binary(Binary::Pow, &BigInt::from_i64(20), one_word)
            .unwrap(),
        BigInt::from_i64(3_486_784_401)
    );
    assert_eq!(
        three.binary(Binary::Pow, &BigInt::from_i64(21), one_word),
        Err(Error::Limit)
    );
    let two = BigInt::from_i64(-2);
    let n = BigInt::from_i64(95);
    let exact = Limits { words: 3, work: 5 };
    let expected = BigInt::from_words(true, &[0, 0, 1 << 31], FULL).unwrap();
    assert_eq!(two.binary(Binary::Pow, &n, exact).unwrap(), expected);
    assert_eq!(
        two.binary(Binary::Pow, &n, Limits { work: 4, ..exact }),
        Err(Error::Limit)
    );
    assert_eq!(
        two.binary(Binary::Pow, &BigInt::from_i64(96), exact),
        Err(Error::Limit)
    );
}

#[test]
fn identity_and_single_bit_powers_reuse_the_destination_without_a_spare() {
    let mut slot = Destination::<0>::new(0);
    let one = BigInt::from_i64(1);
    let wide = BigInt::from_words(true, &[u32::MAX; 17], FULL).unwrap();
    let exact = Limits {
        words: 17,
        work: 19,
    };
    let copied = slot.binary(Binary::Pow, &wide, &one, exact).unwrap();
    assert_eq!(copied, &wide);
    let storage = copied.words().as_ptr();
    assert_ne!(storage, wide.words().as_ptr());

    let two = BigInt::from_i64(-2);
    let n = BigInt::from_i64(512);
    for short in [Limits { work: 18, ..exact }, Limits { words: 16, ..exact }] {
        for (x, y) in [(&wide, &one), (&two, &n)] {
            assert_eq!(slot.binary(Binary::Pow, x, y, short), Err(Error::Limit));
            assert_eq!(slot.current(), &wide);
        }
    }
    let result = slot.binary(Binary::Pow, &two, &n, exact).unwrap();
    assert_eq!(result.words().as_ptr(), storage);
    assert!(!result.is_negative());
    assert_eq!(result.words().split_last(), Some((&1, &[0; 16][..])));
    let copy = slot.binary(Binary::Pow, &wide, &one, exact).unwrap();
    assert_eq!(copy, &wide);
    assert_eq!(copy.words().as_ptr(), storage);

    // The requested bit index is 2^32, not zero.
    let base = BigInt::from_i64(1 << 16);
    let exponent = BigInt::from_i64(1 << 28);
    assert_eq!(
        slot.binary(Binary::Pow, &base, &exponent, FULL),
        Err(Error::Limit)
    );
    assert_eq!(slot.current(), &wide);
}

#[test]
fn single_bit_rows_match_owned_words_and_keep_the_same_budget() {
    let base = BigInt::from_i64(-2);
    let mut pool = Buffers::<1>::new(128);
    // Exercise every suffix of every shared row and the first heap result.
    for bit in 64..=2048 {
        let n = BigInt::from_i64(bit);
        let words = (bit as usize >> 5) + 1;
        let work = words as u64 + 2; // Three input units plus the zero words.
        let exact = Limits { words, work };
        let mut limbs = [0; 65];
        limbs[words - 1] = 1 << (bit & 31);
        let owned = BigInt::from_words(bit & 1 != 0, &limbs[..words], FULL).unwrap();
        let result = base.binary_in(Binary::Pow, &n, exact, &mut pool).unwrap();
        assert_eq!(result, owned);
        assert_eq!(result.cmp(&owned), core::cmp::Ordering::Equal);
        assert_eq!(result.retained_bytes() == 0, bit < 2048);
        for short in [
            Limits {
                work: work - 1,
                ..exact
            },
            Limits {
                words: words - 1,
                ..exact
            },
        ] {
            assert_eq!(base.binary(Binary::Pow, &n, short), Err(Error::Limit));
        }
        pool.recycle(result);
        assert_eq!(pool.retained_words() == 0, bit < 2048);
    }
}

#[test]
fn shared_powers_are_read_only_operands_and_replaceable_destinations() {
    use Binary::*;
    let two = BigInt::from_i64(-2);
    let one = BigInt::from_i64(1);
    let seven = BigInt::from_i64(7);
    for bit in [64, 95, 512, 2047] {
        let n = BigInt::from_i64(bit);
        let shared = two.binary(Pow, &n, FULL).unwrap();
        let owned = BigInt::from_words(shared.is_negative(), shared.words(), FULL).unwrap();
        let opposite = shared.unary(Unary::Negate, FULL).unwrap();
        assert_eq!(opposite, owned.unary(Unary::Negate, FULL).unwrap());
        assert_eq!(opposite.retained_bytes(), 0);
        assert_eq!(
            shared.unary(Unary::BitNot, FULL),
            owned.unary(Unary::BitNot, FULL)
        );

        for op in [
            Add, Subtract, Multiply, And, Or, Xor, Left, Right, Divide, Remainder,
        ] {
            let expected = owned.binary(op, &seven, FULL).unwrap();
            assert_eq!(shared.binary(op, &seven, FULL).unwrap(), expected);
            let mut slot = Destination::<0>::new(0);
            assert_eq!(slot.binary(Pow, &shared, &one, FULL), Ok(&owned));
            assert_eq!(slot.retained_bytes(), 0);
            assert_eq!(
                slot.binary(op, &shared, &seven, Limits { work: 0, ..FULL }),
                Err(Error::Limit)
            );
            assert_eq!(slot.current(), &owned);
            assert_eq!(slot.binary(op, &shared, &seven, FULL), Ok(&expected));
            assert_eq!(shared, owned);
        }
    }
}
