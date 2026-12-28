use ruvex_magnitude::{BigInt, Buffers, Destination, Error, Limits};
use ruvex_number::primitive::{Binary, Unary};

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

fn repeated_product(base: &BigInt, n: u32) -> BigInt {
    let limits = Limits {
        words: base.words().len() * n as usize,
        ..FULL
    };
    (0..n).fold(BigInt::from_i64(1), |acc, _| {
        acc.binary(Binary::Multiply, base, limits).unwrap()
    })
}

#[test]
fn wide_powers_cross_word_boundaries_and_propagate_carries() {
    let mut pool = Buffers::<2>::new(96);
    for (width, n) in [
        (8, 19),
        (9, 13),
        (15, 11),
        (16, 10),
        (17, 7),
        (31, 6),
        (32, 5),
        (33, 3),
        (63, 2),
        (64, 3),
        (65, 5),
    ] {
        let mut mixed = vec![u32::MAX; width];
        for (i, word) in mixed.iter_mut().enumerate().step_by(2) {
            *word = 0x9e37_79b9_u32.wrapping_mul(i as u32);
        }
        mixed[width - 1] = 1;
        for words in [&[u32::MAX; 65][..width], mixed.as_slice()] {
            for negative in [false, true] {
                let base = BigInt::from_words(negative, words, FULL).unwrap();
                let expected = repeated_product(&base, n);
                let exact = Limits {
                    words: expected.words().len(),
                    ..FULL
                };
                let exponent = BigInt::from_i64(i64::from(n));
                let value = base
                    .binary_in(Binary::Pow, &exponent, exact, &mut pool)
                    .unwrap();
                assert_eq!(value, expected, "width={width}, n={n}, negative={negative}");
                pool.recycle(value);
                assert!(pool.retained_words() <= 96);
            }
        }
    }
}

#[test]
fn all_ones_squares_match_the_closed_form_across_limb_boundaries() {
    // (B^m - 1)^2 = B^(2m) - 2 B^m + 1, where B = 2^32.
    let two = BigInt::from_i64(2);
    for width in [8, 9, 16, 17, 32, 33, 64, 65] {
        let base = BigInt::from_words(true, &[u32::MAX; 65][..width], FULL).unwrap();
        let exact = Limits {
            words: 2 * width,
            work: width as u64 + 2 + (width as u64 + 1).pow(2),
        };
        let square = base.binary(Binary::Pow, &two, exact).unwrap();
        let mut expected = vec![u32::MAX; 2 * width];
        expected[..width].fill(0);
        expected[0] = 1;
        expected[width] -= 1;
        assert!(!square.is_negative());
        assert_eq!(square.words(), expected, "width={width}");
    }
}

fn check_power_budget(base: &BigInt, n: u32, exact: Limits) {
    let expected = repeated_product(base, n);
    assert_eq!(expected.words().len(), exact.words);
    let exponent = BigInt::from_i64(i64::from(n));
    let mut pool = Buffers::<2>::new(32);
    let mut slot = Destination::<2>::new(32);
    let saved = BigInt::from_words(true, &[0xaaaa_aaaa; 32], FULL).unwrap();
    slot.binary(Binary::Pow, &saved, &BigInt::from_i64(1), FULL)
        .unwrap();
    for short in [
        Limits {
            work: exact.work - 1,
            ..exact
        },
        Limits {
            words: exact.words - 1,
            ..exact
        },
    ] {
        assert_eq!(
            base.binary_in(Binary::Pow, &exponent, short, &mut pool),
            Err(Error::Limit)
        );
        assert_eq!(
            slot.binary(Binary::Pow, base, &exponent, short),
            Err(Error::Limit)
        );
        assert_eq!(slot.current(), &saved);
        assert!(pool.retained_words() <= 32);
        assert!(slot.retained_bytes() - slot.current().retained_bytes() <= 32 * size_of::<u32>());
    }
    let value = base
        .binary_in(Binary::Pow, &exponent, exact, &mut pool)
        .unwrap();
    assert_eq!(value, expected);
    pool.recycle(value);
    assert!(pool.retained_words() <= 32);
    assert_eq!(
        slot.binary(Binary::Pow, base, &exponent, exact),
        Ok(&expected)
    );
    assert_eq!(slot.take(), expected);
    assert!(slot.retained_bytes() <= 32 * size_of::<u32>());
}

#[test]
fn consecutive_exponents_charge_each_intermediate_product() {
    // Both powers occupy 30 words. For 255, square widths are 1,1,1,2,4,8,15
    // and each square is followed by a product with the one-word base.
    // For 256, only the eight squares at widths 1,1,1,1,2,4,8,15 are needed.
    for base in [BigInt::from_i64(13), BigInt::from_i64(-13)] {
        for (n, work) in [(255, 522), (256, 390)] {
            check_power_budget(&base, n, Limits { words: 30, work });
        }
    }
}

#[test]
fn final_carry_can_exceed_the_leading_product_word_bound() {
    // Both cubes start with an 8-by-8 square and a 15-by-8 product.
    // Only the second needs a 23rd word, from carries below the top product.
    for (next, words) in [(0x4000_0000, 22), (0x8000_0000, 23)] {
        let mut limbs = [u32::MAX; 8];
        limbs[7] = 1625;
        limbs[6] = next;
        let base = BigInt::from_words(true, &limbs, FULL).unwrap();
        check_power_budget(&base, 3, Limits { words, work: 235 });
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
fn inline_power_replacement_clears_stale_words_and_preserves_failures() {
    let mut slot = Destination::<1>::new(16);
    let zero = BigInt::from_i64(0);
    let one = BigInt::from_i64(1);
    let minus = BigInt::from_i64(-1);
    let two_words = BigInt::from_i64(-(1_i64 << 43));
    let wide = BigInt::from_words(true, &[u32::MAX; 9], FULL).unwrap();
    let shared = BigInt::from_i64(2)
        .binary(Binary::Pow, &BigInt::from_i64(3072), FULL)
        .unwrap();
    let huge = BigInt::from_words(false, &[1, 2, 3], FULL).unwrap();

    for initial in [&two_words, &wide, &shared] {
        for (exp, expected, work) in [(&zero, &one, 1), (&one, &zero, 2), (&huge, &zero, 4)] {
            slot.clear();
            slot.binary(Binary::Pow, initial, &one, FULL).unwrap();
            let bytes = slot.retained_bytes();
            let exact = Limits {
                words: exp.words().len().max(1),
                work,
            };
            for (n, budget, error) in [
                (
                    exp,
                    Limits {
                        work: work - 1,
                        ..exact
                    },
                    Error::Limit,
                ),
                (&minus, Limits { words: 1, work: 1 }, Error::Limit),
                (&minus, FULL, Error::NegativeExponent),
                (&zero, Limits { words: 0, work: 1 }, Error::Limit),
            ] {
                assert_eq!(slot.binary(Binary::Pow, &zero, n, budget), Err(error));
                assert_eq!(slot.current(), initial);
                assert_eq!(slot.retained_bytes(), bytes);
            }
            assert_eq!(slot.binary(Binary::Pow, &zero, exp, exact), Ok(expected));
            assert_eq!(slot.current().retained_bytes(), 0);
            assert_eq!(slot.retained_bytes(), bytes);
            assert_eq!(slot.binary(Binary::Pow, &minus, &huge, FULL), Ok(&minus));
            assert_eq!(slot.retained_bytes(), bytes);
        }
    }
}

#[test]
fn single_bit_rows_match_owned_words_and_keep_the_same_budget() {
    let base = BigInt::from_i64(-2);
    let mut pool = Buffers::<1>::new(129);
    let limits = Limits { words: 129, ..FULL };
    // Exercise every suffix of every shared row and the first heap result.
    for bit in 64..=4096 {
        let n = BigInt::from_i64(bit);
        let words = (bit as usize >> 5) + 1;
        let work = words as u64 + 2; // Three input units plus the zero words.
        let exact = Limits { words, work };
        let mut limbs = [0; 129];
        limbs[words - 1] = 1 << (bit & 31);
        let owned = BigInt::from_words(bit & 1 != 0, &limbs[..words], limits).unwrap();
        let result = base.binary_in(Binary::Pow, &n, exact, &mut pool).unwrap();
        assert_eq!(result, owned);
        assert_eq!(result.cmp(&owned), core::cmp::Ordering::Equal);
        assert_eq!(result.retained_bytes() == 0, bit < 4096);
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
        assert_eq!(pool.retained_words() == 0, bit < 4096);
    }
}

#[test]
fn shared_powers_are_read_only_operands_and_replaceable_destinations() {
    use Binary::*;
    let two = BigInt::from_i64(-2);
    let one = BigInt::from_i64(1);
    let seven = BigInt::from_i64(7);
    for bit in [64, 95, 512, 2047, 2048, 3073, 4095] {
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

        // Multiplication and left shifts can grow beyond the last shared word.
        let expanded = Limits {
            words: FULL.words + 1,
            ..FULL
        };
        for op in [
            Add, Subtract, Multiply, And, Or, Xor, Left, Right, Divide, Remainder,
        ] {
            let expected = owned.binary(op, &seven, expanded).unwrap();
            assert_eq!(shared.binary(op, &seven, expanded).unwrap(), expected);
            let mut slot = Destination::<0>::new(0);
            assert_eq!(slot.binary(Pow, &shared, &one, FULL), Ok(&owned));
            assert_eq!(slot.retained_bytes(), 0);
            assert_eq!(
                slot.binary(op, &shared, &seven, Limits { work: 0, ..FULL }),
                Err(Error::Limit)
            );
            assert_eq!(slot.current(), &owned);
            assert_eq!(slot.binary(op, &shared, &seven, expanded), Ok(&expected));
            assert_eq!(shared, owned);
        }
    }
}

#[test]
fn final_square_reuses_storage_at_both_leading_limb_boundaries() {
    let mut dst = Destination::<0>::new(0);
    let seed = BigInt::from_words(true, &[u32::MAX; 80], FULL).unwrap();
    dst.binary(Binary::Pow, &seed, &BigInt::from_i64(1), FULL)
        .unwrap();
    let allocation = dst.current().words().as_ptr();
    let two = BigInt::from_i64(2);
    for width in [3usize, 4, 7, 8, 31, 32, 33] {
        for high in [0xffff, 0x10000] {
            let mut limbs = vec![u32::MAX; width];
            limbs[width - 1] = high;
            let value = BigInt::from_words(true, &limbs, FULL).unwrap();
            let expected = value.binary(Binary::Multiply, &value, FULL).unwrap();
            let exact = Limits {
                words: 2 * width - usize::from(high == 0xffff),
                work: (width + 2 + (width + 1).pow(2)) as u64,
            };
            assert_eq!(expected.words().len(), exact.words);
            let previous = dst.current().words().to_vec();
            let sign = dst.current().is_negative();
            assert_eq!(
                dst.binary(
                    Binary::Pow,
                    &value,
                    &two,
                    Limits {
                        work: exact.work - 1,
                        ..exact
                    }
                ),
                Err(Error::Limit)
            );
            assert_eq!(dst.current().words(), previous);
            assert_eq!(dst.current().is_negative(), sign);
            assert_eq!(dst.binary(Binary::Pow, &value, &two, exact), Ok(&expected));
            assert_eq!(dst.current().words().as_ptr(), allocation);
        }
    }
}

#[test]
fn consecutive_squares_spill_and_reuse_scratch_under_a_tight_pool_budget() {
    let mut dst = Destination::<2>::new(64);
    let limits = Limits {
        words: 1024,
        work: 10_000_000,
    };
    for n in [16, 32, 12, 24, 17, 8] {
        let base = BigInt::from_words(true, &[0xfedc_ba98; 17], limits).unwrap();
        let mut expected = BigInt::from_i64(1);
        for _ in 0..n {
            expected = expected.binary(Binary::Multiply, &base, limits).unwrap();
        }
        assert_eq!(
            dst.binary(Binary::Pow, &base, &BigInt::from_i64(n), limits),
            Ok(&expected)
        );
        assert!(dst.retained_bytes() - dst.current().retained_bytes() <= 64 * size_of::<u32>());
    }
}

#[test]
fn mixed_power_chain_charges_exact_widths_and_reuses_the_final_product() {
    let mut dst = Destination::<0>::new(0);
    let limits = Limits { words: 256, ..FULL };
    let seed = BigInt::from_words(true, &[0xaaaa_aaaa; 256], limits).unwrap();
    dst.binary(Binary::Pow, &seed, &BigInt::from_i64(1), limits)
        .unwrap();
    let allocation = dst.current().words().as_ptr();
    let exp = BigInt::from_i64(13);

    // For B = 2^32, (B^w - 1)^k occupies kw words, whereas
    // (B^(w-1) + 1)^k occupies k(w-1) + 1, for every k in this chain.
    for width in [2usize, 3, 5, 6, 11, 16, 17] {
        for full in [true, false] {
            let mut words = vec![u32::MAX; width];
            if !full {
                words.fill(0);
                words[0] = 1;
                words[width - 1] = 1;
            }
            let len = |k: usize| if full { k * width } else { k * (width - 1) + 1 };
            let cost = |a, b| ((len(a) + 1) * (len(b) + 1)) as u64;
            // The exponent prefixes are 1, 2, 3, 6, 12 and 13.
            let work =
                width as u64 + 2 + cost(1, 1) + cost(2, 1) + cost(3, 3) + cost(6, 6) + cost(12, 1);
            let exact = Limits {
                words: len(13),
                work,
            };
            for negative in [false, true] {
                let base = BigInt::from_words(negative, &words, limits).unwrap();
                let expected = repeated_product(&base, 13);
                assert_eq!(expected.words().len(), exact.words);
                assert_eq!(base.binary(Binary::Pow, &exp, exact).unwrap(), expected);

                let old = dst.current().words().to_vec();
                let sign = dst.current().is_negative();
                for short in [
                    Limits {
                        work: work - 1,
                        ..exact
                    },
                    Limits {
                        words: exact.words - 1,
                        ..exact
                    },
                ] {
                    assert_eq!(
                        dst.binary(Binary::Pow, &base, &exp, short),
                        Err(Error::Limit)
                    );
                    assert_eq!(dst.current().words(), old);
                    assert_eq!(dst.current().is_negative(), sign);
                }
                // Allow room for a possible high carry before overwriting the old value.
                let room = Limits {
                    words: len(12) + width,
                    work,
                };
                assert_eq!(dst.binary(Binary::Pow, &base, &exp, room), Ok(&expected));
                assert_eq!(dst.current().words().as_ptr(), allocation);
            }
        }
    }
}

#[test]
fn intermediate_product_crosses_the_inline_boundary_only_on_a_carry() {
    // The first square has 22 words. Its product with the 11-word
    // base occupies either 32 or 33 words before the final square.
    for (leading, width) in [(1 << 16, 32), (1 << 22, 33)] {
        let mut words = [0; 11];
        words[0] = 1;
        words[10] = leading;
        let x = BigInt::from_words(true, &words, FULL).unwrap();
        assert_eq!(repeated_product(&x, 3).words().len(), width);
        let mut dst = Destination::<2>::new(128);
        let expected = repeated_product(&x, 6);
        let n = BigInt::from_i64(6);
        assert_eq!(dst.binary(Binary::Pow, &x, &n, FULL), Ok(&expected));
        if width == 32 {
            assert_eq!(dst.retained_bytes(), dst.current().retained_bytes());
        }
        let before = dst.current().words().to_vec();
        let tight = Limits {
            words: expected.words().len() - 1,
            ..FULL
        };
        assert_eq!(dst.binary(Binary::Pow, &x, &n, tight), Err(Error::Limit));
        assert_eq!(dst.current().words(), before);
    }
}

#[test]
fn exact_small_cube_skips_the_optional_high_word() {
    let mut pool = Buffers::<1>::new(8);
    for (base, len) in [(2_642_245, 2), (2_642_246, 3)] {
        let x = BigInt::from_i64(-base);
        let expected = repeated_product(&x, 3);
        assert_eq!(expected.words().len(), len);
        let n = BigInt::from_i64(3);
        let limits = Limits { words: 3, ..FULL };
        let result = x.binary_in(Binary::Pow, &n, limits, &mut pool).unwrap();
        assert_eq!(result, expected);
        assert_eq!(pool.retained_words(), 0);
        if len == 2 {
            assert_eq!(result.retained_bytes(), 0);
        }
    }
}
