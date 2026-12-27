use ruvex_kernel::bigint::{BigInt, Limits};

#[test]
fn replace_both_results_or_preserve_both_values() {
    let full = Limits {
        words: 128,
        work: 2_000_000,
    };
    let mut q = BigInt::from_i64(-3);
    let mut r = BigInt::from_i64(5);
    for n in [0, 1, 2, 3, 4, 7, 64, 128, 16] {
        for m in [3, 1, 2, 0, 4, 16, 128, 7, 64] {
            for signs in 0..4 {
                for pattern in [1, 0x80000000, u32::MAX] {
                    let a = BigInt::from_words(signs & 1 != 0, &vec![pattern; n], full).unwrap();
                    let b = BigInt::from_words(signs & 2 != 0, &vec![u32::MAX; m], full).unwrap();
                    for limits in [
                        full,
                        Limits { words: 1, ..full },
                        Limits { work: 0, ..full },
                    ] {
                        let before = (
                            BigInt::from_words(q.is_negative(), q.words(), full).unwrap(),
                            BigInt::from_words(r.is_negative(), r.words(), full).unwrap(),
                        );
                        let actual = a.div_rem_into(&b, &mut q, &mut r, limits);
                        match a.div_rem(&b, limits) {
                            Ok((quotient, remainder)) => {
                                actual.unwrap();
                                assert_eq!(q, quotient);
                                assert_eq!(r, remainder);
                            }
                            Err(err) => {
                                assert_eq!(actual, Err(err));
                                assert_eq!(q, before.0);
                                assert_eq!(r, before.1);
                            }
                        }
                    }
                }
            }
        }
    }
}
