use ruvex_magnitude::{BigInt, Limits};
use ruvex_number::primitive::Unary;
#[test]
fn destination_is_canonical_and_transactional() {
    let full = Limits {
        words: 131,
        work: 1000,
    };
    let mut dst = BigInt::from_i64(0);
    for n in [128, 4, 3, 2, 1, 0, 3, 17, 64] {
        for neg in [false, true] {
            for pattern in [0, 1, u32::MAX, 0x55555555] {
                let mut a = vec![pattern; n];
                if pattern == 0 && n > 0 {
                    a[n - 1] = 1;
                }
                let x = BigInt::from_words(neg, &a, full).unwrap();
                for words in [n + 1, n, n.saturating_sub(1)] {
                    for work in [1000, 0] {
                        let limits = Limits { words, work };
                        let old = BigInt::from_words(dst.is_negative(), dst.words(), full).unwrap();
                        let before = dst.retained_bytes();
                        let reference = x.unary(Unary::BitNot, limits);
                        let actual = x.complement_into(&mut dst, limits);
                        match reference {
                            Ok(expected) => {
                                actual.unwrap();
                                assert_eq!(dst, expected);
                            }
                            Err(e) => {
                                assert_eq!(actual, Err(e));
                                assert_eq!(dst, old);
                                assert_eq!(dst.retained_bytes(), before);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn reusable_shift_matches_owned_at_word_boundaries() {
    use ruvex_number::primitive::Binary;
    let full = Limits {
        words: 130,
        work: 1000,
    };
    for n in [3, 4, 5, 16, 128] {
        for neg in [true, false] {
            for pattern in [0, 1, u32::MAX, 0xabc01234] {
                let mut a = vec![pattern; n];
                if pattern == 0 {
                    a[n - 1] = 1;
                }
                let x = BigInt::from_words(neg, &a, full).unwrap();
                for shift in [
                    -129,
                    -64,
                    -32,
                    -1,
                    0,
                    1,
                    31,
                    32,
                    33,
                    63,
                    64,
                    65,
                    4096,
                    i64::MAX,
                ] {
                    let c = BigInt::from_i64(shift);
                    for left in [true, false] {
                        for l in [
                            full,
                            Limits {
                                words: n,
                                work: 1000,
                            },
                            Limits {
                                words: 130,
                                work: n as u64 + 1,
                            },
                        ] {
                            let mut dst = BigInt::from_words(true, &[2, 3, 4], full).unwrap();
                            let expected =
                                x.binary(if left { Binary::Left } else { Binary::Right }, &c, l);
                            let result = x.shift_into(&c, left, &mut dst, l);
                            match expected {
                                Ok(value) => {
                                    result.unwrap();
                                    assert_eq!(dst, value);
                                }
                                Err(e) => {
                                    assert_eq!(result, Err(e));
                                    assert_eq!(dst.words(), &[2, 3, 4]);
                                    assert!(dst.is_negative());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn complement_reuses_equal_width_across_partial_carry_chains() {
    let limits = Limits {
        words: 129,
        work: 1024,
    };
    for n in [3, 4, 17, 128] {
        for negative in [false, true] {
            let mut dst = BigInt::from_words(false, &vec![1; n], limits).unwrap();
            let bytes = dst.retained_bytes();
            for prefix in 0..n {
                let mut words = vec![5; n];
                words[..prefix].fill(if negative { 0 } else { u32::MAX });
                let x = BigInt::from_words(negative, &words, limits).unwrap();
                x.complement_into(&mut dst, limits).unwrap();
                words[..prefix].fill(if negative { u32::MAX } else { 0 });
                words[prefix] = if negative { 4 } else { 6 };
                assert_eq!(dst.words(), words);
                assert_eq!(dst.is_negative(), !negative);
                assert_eq!(dst.retained_bytes(), bytes);
            }
        }
    }
}
