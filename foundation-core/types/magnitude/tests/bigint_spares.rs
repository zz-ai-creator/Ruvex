use ruvex_magnitude::{BigInt, Buffers, Error, Limits};
use ruvex_number::primitive::{Binary, Unary};
const FULL: Limits = Limits {
    words: 256,
    work: 10000000,
};
#[test]
fn results_outlive_spares() {
    let mut cache = Buffers::<3>::new(1024);
    let x = BigInt::from_words(true, &[u32::MAX; 19], FULL).unwrap();
    let y = BigInt::from_words(false, &[7; 9], FULL).unwrap();
    let (q, r) = x.div_rem_in(&y, FULL, &mut cache).unwrap();
    let check = x.div_rem(&y, FULL).unwrap();
    for _ in 0..12 {
        let result = x.binary_in(Binary::Divide, &y, FULL, &mut cache).unwrap();
        assert_eq!(result, q);
        cache.recycle(result);
        let rem = x
            .binary_in(Binary::Remainder, &y, FULL, &mut cache)
            .unwrap();
        assert_eq!(rem, r);
        cache.recycle(rem);
    }
    assert!(cache.retained_words() > 0);
    cache.clear();
    assert_eq!(cache.retained_words(), 0);
    assert_eq!((q, r), check);
}
#[test]
fn dirty_buffers_and_errors() {
    let mut cache = Buffers::<2>::new(88);
    let x = BigInt::from_words(false, &[u32::MAX; 20], FULL).unwrap();
    for _ in 0..2 {
        cache.recycle(x.unary(Unary::Negate, FULL).unwrap());
    }
    let zero = BigInt::from_i64(0);
    let before = cache.retained_words();
    assert_eq!(
        x.div_rem_in(&zero, FULL, &mut cache),
        Err(Error::DivisionByZero)
    );
    assert_eq!(
        x.unary_in(Unary::Negate, Limits { work: 0, ..FULL }, &mut cache),
        Err(Error::Limit)
    );
    assert_eq!(cache.retained_words(), before);
    assert_eq!(
        x.unary_in(Unary::BitNot, Limits { words: 20, ..FULL }, &mut cache),
        Err(Error::Limit)
    );
    assert!(cache.retained_words() <= 88);
    for n in [1, 8, 3, 24, 7, 18] {
        let y = BigInt::from_words(true, &vec![17; n], FULL).unwrap();
        let (q, r) = x.div_rem_in(&y, FULL, &mut cache).unwrap();
        let product = q.binary_in(Binary::Multiply, &y, FULL, &mut cache).unwrap();
        assert_eq!(
            product
                .binary_in(Binary::Add, &r, FULL, &mut cache)
                .unwrap(),
            x
        );
        assert!(!r.is_negative());
        cache.recycle(q);
        cache.recycle(r);
        cache.recycle(product);
        assert!(cache.retained_words() <= 88);
    }
}

#[test]
fn capacity_hint_preserves_budget_and_miss_order() {
    let mut pool = Buffers::<3>::new(64);
    assert!(!pool.prefer_capacity(8));
    let mut bytes = Vec::new();
    for n in [16, 8, 4] {
        let x = BigInt::from_words(false, &vec![9; n], FULL).unwrap();
        bytes.push(x.retained_bytes());
        pool.recycle(x);
    }
    let before = pool.retained_words();
    assert!(!pool.prefer_capacity(2));
    assert!(!pool.prefer_capacity(65));
    let a = BigInt::from_words(false, &[1; 4], FULL).unwrap();
    let first = a.unary_in(Unary::Negate, FULL, &mut pool).unwrap();
    assert_eq!(first.retained_bytes(), bytes[2]);
    pool.recycle(first);
    assert!(pool.prefer_capacity(7));
    assert_eq!(before, pool.retained_words());
    let b = BigInt::from_words(true, &[3; 7], FULL).unwrap();
    let result = b.unary_in(Unary::Negate, FULL, &mut pool).unwrap();
    assert_eq!(result.retained_bytes(), bytes[1]);
    assert_eq!(result, b.unary(Unary::Negate, FULL).unwrap());
    pool.recycle(result);
    assert_eq!(before, pool.retained_words());
    assert!(pool.prefer_capacity(16));
    pool.clear();
    assert_eq!(pool.retained_words(), 0);
}

#[test]
fn negation_preserves_canonical_magnitude_and_independent_ownership() {
    let mut pool = Buffers::<2>::new(128);
    pool.recycle(BigInt::from_words(false, &[9; 96], FULL).unwrap());
    for n in [0, 1, 2, 3, 4, 64, 7, 128] {
        for neg in [false, true] {
            let mut digits = vec![0; n + 2];
            if n != 0 {
                digits[n - 1] = u32::MAX;
            }
            let input = BigInt::from_words(neg, &digits, FULL).unwrap();
            let before = pool.retained_words();
            let short = Limits {
                words: n,
                work: n as u64,
            };
            assert_eq!(
                input.unary_in(Unary::Negate, short, &mut pool),
                Err(Error::Limit)
            );
            assert_eq!(pool.retained_words(), before);
            let exact = Limits {
                words: n,
                work: n as u64 + 1,
            };
            let result = input.unary_in(Unary::Negate, exact, &mut pool).unwrap();
            assert_eq!(result.words(), &digits[..n]);
            assert_eq!(result.is_negative(), n != 0 && !neg);
            assert_eq!(input.unary(Unary::Negate, exact).unwrap(), result);
            assert_eq!(result.unary(Unary::Negate, exact).unwrap(), input);
            if n <= 2 {
                assert_eq!(before, pool.retained_words());
            }
            if n > 2 {
                assert_ne!(input.words().as_ptr(), result.words().as_ptr());
            }
            pool.recycle(result);
            assert_eq!(input.words(), &digits[..n]);
            assert!(pool.retained_words() <= 128);
        }
    }
}

#[test]
fn normalized_inline_results_return_scratch_without_aliasing() {
    for width in [3, 4, 16, 32, 128] {
        let x = BigInt::from_words(false, &vec![7; width], FULL).unwrap();
        for keep in 0..=2 {
            let mut digits = vec![7; width];
            for word in &mut digits[..keep] {
                *word ^= 1;
            }
            let y = BigInt::from_words(false, &digits, FULL).unwrap();
            let mut pool = Buffers::<1>::new(width);
            let fresh = x.binary_in(Binary::Xor, &y, FULL, &mut pool).unwrap();
            assert_eq!(fresh.words(), &[1; 2][..keep]);
            assert_eq!(fresh.retained_bytes(), 0);
            assert_eq!(pool.retained_words(), 0);
            pool.recycle(x.unary(Unary::Negate, FULL).unwrap());
            let z = x.binary_in(Binary::Xor, &y, FULL, &mut pool).unwrap();
            assert_eq!(z.words(), &[1; 2][..keep]);
            assert_eq!(z.retained_bytes(), 0);
            assert_eq!(pool.retained_words(), width);
            let w = x.unary_in(Unary::Negate, FULL, &mut pool).unwrap();
            assert_eq!(pool.retained_words(), 0);
            assert_eq!(w.words(), x.words());
            assert_eq!(z.words(), &[1; 2][..keep]);
            pool.recycle(w);
            pool.recycle(z);
            assert_eq!(pool.retained_words(), width);
            let mut tight = Buffers::<1>::new(width - 1);
            let result = x.binary_in(Binary::Xor, &y, FULL, &mut tight).unwrap();
            assert_eq!(tight.retained_words(), 0);
            assert_eq!(result.words(), &[1; 2][..keep]);
        }
    }
}

#[test]
fn normalization_reuses_spares_for_growth_and_remainders() {
    let mut pool = Buffers::<1>::new(8);
    let wide = BigInt::from_words(false, &[0, 0, 0, 0, 1], FULL).unwrap();
    let almost = BigInt::from_words(false, &[u32::MAX; 4], FULL).unwrap();
    let diff = wide
        .binary_in(Binary::Subtract, &almost, FULL, &mut pool)
        .unwrap();
    assert_eq!(diff.words(), &[1]);
    let capacity = pool.retained_words();
    assert_eq!(capacity, 5);
    pool.recycle(almost);
    assert_eq!(pool.retained_words(), capacity);
    let max = BigInt::from_words(false, &[u32::MAX; 2], FULL).unwrap();
    let grown = max.unary_in(Unary::Increment, FULL, &mut pool).unwrap();
    assert_eq!(grown.words(), &[0, 0, 1]);
    assert_eq!(grown.retained_bytes(), capacity * 4);
    assert_eq!(pool.retained_words(), 0);
    let (q, r) = wide.div_rem_in(&grown, FULL, &mut pool).unwrap();
    assert_eq!(q.words(), grown.words());
    assert!(r.is_zero());
    assert_eq!(pool.retained_words(), 3);
    pool.clear();
    assert_eq!(pool.retained_words(), 0);
    assert_eq!(diff.words(), &[1]);
}

#[test]
fn cancelling_high_words_do_not_expand_a_smaller_spare() {
    let mut pool = Buffers::<1>::new(64);
    let a = BigInt::from_words(false, &[0x55; 32], FULL).unwrap();
    pool.recycle(BigInt::from_words(false, &[3; 4], FULL).unwrap());
    for keep in 0..32 {
        let mut words = [0xaa; 37];
        words[..keep].fill(0xff);
        let b = BigInt::from_words(false, &words, FULL).unwrap();
        for (x, y) in [(&a, &b), (&b, &a)] {
            let actual = x.binary_in(Binary::And, y, FULL, &mut pool).unwrap();
            assert_eq!(actual.words(), &[0x55; 32][..keep]);
            assert!(!actual.is_negative());
            if keep <= 2 {
                assert_eq!(actual.retained_bytes(), 0);
                assert_eq!(pool.retained_words(), 4);
            } else {
                assert_eq!(actual.retained_bytes(), keep.max(4) * 4);
            }
            pool.recycle(actual);
        }
    }
    let before = pool.retained_words();
    assert_eq!(
        a.binary_in(Binary::Xor, &a, Limits { words: 31, ..FULL }, &mut pool),
        Err(Error::Limit)
    );
    assert_eq!(pool.retained_words(), before);
}
