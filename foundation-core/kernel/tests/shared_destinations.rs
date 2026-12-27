use ruvex_kernel::{
    bigint::{Arithmetic, BigInt, Buffers, Limits, Logic},
    primitive::Binary,
};

const LIMITS: Limits = Limits {
    words: 128,
    work: 100_000,
};

fn check<const N: usize>(budget: usize) {
    let mut spare = Buffers::<N>::new(budget);
    let mut values: [BigInt; 7] = core::array::from_fn(|_| BigInt::from_i64(0));
    for width in 0..=33 {
        for other in [0, 1, width, 37] {
            for sign in 0..4 {
                let mut words = vec![0; width];
                if let Some(high) = words.last_mut() {
                    *high = 1;
                }
                let x = BigInt::from_words(sign & 1 != 0, &words, LIMITS).unwrap();
                let y = BigInt::from_words(sign & 2 != 0, &vec![u32::MAX; other], LIMITS).unwrap();
                for (i, dst) in values.iter_mut().enumerate() {
                    if i % 2 == 0 {
                        let (kind, op) = [
                            (Logic::And, Binary::And),
                            (Logic::Or, Binary::Or),
                            (Logic::Xor, Binary::Xor),
                        ][(width + i) % 3];
                        x.logic_into(kind, &y, dst, &mut spare, LIMITS).unwrap();
                        assert_eq!(*dst, x.binary(op, &y, LIMITS).unwrap());
                    } else {
                        let (kind, op) = [
                            (Arithmetic::Add, Binary::Add),
                            (Arithmetic::Subtract, Binary::Subtract),
                            (Arithmetic::Multiply, Binary::Multiply),
                        ][(width + i) % 3];
                        x.arithmetic_into(kind, &y, dst, &mut spare, LIMITS)
                            .unwrap();
                        assert_eq!(*dst, x.binary(op, &y, LIMITS).unwrap());
                    }
                    assert!(spare.retained_words() <= budget);
                }
                values.rotate_left(1);
            }
        }
    }
    spare.clear();
    assert_eq!(spare.retained_words(), 0);
}

#[test]
fn independent_results_share_a_bounded_pool_across_width_changes() {
    check::<0>(1024);
    check::<1>(32);
    check::<4>(0);
    check::<4>(1024);
}
