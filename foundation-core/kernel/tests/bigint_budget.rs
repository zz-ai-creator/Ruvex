use ruvex_kernel::bigint::{BigInt, Error, Limits};

#[test]
fn leading_zeros_are_charged_as_input_but_not_retained() {
    let mut padded = [0; 1024];
    padded[..3].copy_from_slice(&[7, 9, 11]);
    let limits = Limits {
        words: padded.len(),
        work: padded.len() as u64 + 1,
    };
    for insufficient in [
        Limits { words: 3, ..limits },
        Limits {
            work: limits.work - 1,
            ..limits
        },
    ] {
        assert_eq!(
            BigInt::from_words(true, &padded, insufficient),
            Err(Error::Limit)
        );
    }
    let big = BigInt::from_words(true, &padded, limits).unwrap();
    assert_eq!(big.words(), &[7, 9, 11]);
    assert!(big.is_negative());
    assert_eq!(big.retained_bytes(), 3 * size_of::<u32>());

    padded[2] = 0;
    let small = BigInt::from_words(false, &padded, limits).unwrap();
    assert_eq!(small.words(), &[7, 9]);
    assert_eq!(small.retained_bytes(), 0);
    padded.fill(0);
    let zero = BigInt::from_words(true, &padded, limits).unwrap();
    assert_eq!(zero, BigInt::from_i64(0));
    assert_eq!(zero.retained_bytes(), 0);
}
