use ruvex_magnitude::{BigInt, Buffers, Error, Limits};
use ruvex_number::primitive::Binary::*;
const L: Limits = Limits {
    words: 128,
    work: 2000000,
};
#[test]
fn independent_results_and_bounds() {
    let mut pool = Buffers::<2>::new(12);
    let a = BigInt::from_words(true, &[0, 0, 0, 7], L).unwrap();
    let b = BigInt::from_words(false, &[7, 9, 2], L).unwrap();
    let saved = a.binary_in(Xor, &b, L, &mut pool).unwrap();
    for _ in 0..20 {
        for op in [
            Add, Subtract, Multiply, And, Or, Xor, Left, Right, Divide, Remainder,
        ] {
            let amount = BigInt::from_i64(39);
            let rhs = if matches!(op, Left | Right) {
                &amount
            } else {
                &b
            };
            let result = a.binary_in(op, rhs, L, &mut pool).unwrap();
            assert_eq!(result, a.binary(op, rhs, L).unwrap());
            pool.recycle(result);
            assert!(pool.retained_words() <= 12);
        }
    }
    assert_eq!(
        a.binary_in(Multiply, &b, Limits { words: 4, ..L }, &mut pool),
        Err(Error::Limit)
    );
    assert_eq!(saved, a.binary(Xor, &b, L).unwrap());
    pool.recycle(saved);
    assert!((1..=12).contains(&pool.retained_words()));
}
#[test]
fn no_oversized_retention() {
    let mut pool = Buffers::<1>::new(4);
    pool.recycle(BigInt::from_words(false, &[1; 5], L).unwrap());
    assert_eq!(pool.retained_words(), 0);
    pool.recycle(BigInt::from_words(false, &[1; 4], L).unwrap());
    let x = BigInt::from_words(false, &[1; 3], L).unwrap();
    pool.recycle(x);
    assert_eq!(pool.retained_words(), 4);
}

#[test]
fn recycled_logic_overwrites_all_words_and_handles_borrow_runs() {
    for n in [3, 4, 7, 8, 9, 16, 33] {
        for i in 0..n {
            for j in 0..n {
                let mut x = vec![u32::MAX; n];
                let mut y = vec![1; n];
                x[..i].fill(0);
                y[..j].fill(0);
                let a = BigInt::from_words(true, &x, L).unwrap();
                for negative in [false, true] {
                    let b = BigInt::from_words(negative, &y, L).unwrap();
                    for op in [And, Or, Xor] {
                        let mut pool = Buffers::<1>::new(n);
                        pool.recycle(BigInt::from_words(false, &vec![0xdead_beef; n], L).unwrap());
                        let limit = Limits { words: n, ..L };
                        assert_eq!(
                            a.binary_in(op, &b, limit, &mut pool),
                            a.binary(op, &b, limit)
                        );
                    }
                }
            }
        }
    }
}
