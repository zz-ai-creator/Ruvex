use ruvex_kernel::{
    bigint::{Arithmetic, BigInt, Buffers, Limits},
    primitive::Binary,
};
#[test]
fn alternating_arithmetic_widths() {
    let full = Limits {
        words: 130,
        work: 10000,
    };
    let mut dst = BigInt::from_i64(0);
    for cap in [0, 3, 1024] {
        let mut spare = Buffers::<1>::new(cap);
        for n in [1, 2, 3, 4, 16, 64, 128] {
            for m in [1, 2, 3, n] {
                for sign in 0..4 {
                    for a in [0, 1, u32::MAX] {
                        let mut src = vec![a; n];
                        if a == 0 {
                            src[n - 1] = 1;
                        }
                        let x = BigInt::from_words(sign & 1 != 0, &src, full).unwrap();
                        let y =
                            BigInt::from_words(sign & 2 != 0, &vec![u32::MAX; m], full).unwrap();
                        for (kind, op) in [
                            (Arithmetic::Add, Binary::Add),
                            (Arithmetic::Subtract, Binary::Subtract),
                            (Arithmetic::Multiply, Binary::Multiply),
                        ] {
                            for words in [130, n, n - 1] {
                                let l = Limits { words, ..full };
                                let old = BigInt::from_words(dst.is_negative(), dst.words(), full)
                                    .unwrap();
                                let expected = x.binary(op, &y, l);
                                let res = x.arithmetic_into(kind, &y, &mut dst, &mut spare, l);
                                match expected {
                                    Ok(z) => {
                                        res.unwrap();
                                        assert_eq!(dst, z);
                                    }
                                    Err(e) => {
                                        assert_eq!(res, Err(e));
                                        assert_eq!(dst, old);
                                    }
                                }
                                assert!(spare.retained_words() <= cap);
                            }
                        }
                    }
                }
            }
        }
    }
}
