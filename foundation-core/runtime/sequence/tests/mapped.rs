use ruvex_sequence::{
    Compact, Direct, Error, Inline, Limits, ReusePolicy, Storage, with_pool_policy,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn checked<B: Storage<u8>>() {
    let limits = Limits {
        live_spills: 2,
        max_len: 96,
        payload_bytes: 96,
        idle_slots: 2,
        empty_descriptors: 2,
    };
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        with_pool_policy::<u8, B, _>(limits, policy, |pool| {
            let input: Vec<u16> = (0..96).collect();
            let mut visits = 0;
            let a = Inline::<u8, 8, B>::map_slice(
                &input,
                |x| {
                    assert_eq!(x, visits);
                    visits += 1;
                    (x + 3) as u8
                },
                pool,
            )
            .unwrap();
            assert_eq!(visits, 96);
            assert_eq!(a.as_slice()[95], 98);
            let base = a.as_slice().as_ptr();
            assert_eq!(pool.live_bytes(), 96);
            let small = Inline::<u8, 8, B>::map_slice(&input[..8], |n| n as u8, pool).unwrap();
            assert!(small.is_inline());
            assert_eq!(small.as_slice(), &[0, 1, 2, 3, 4, 5, 6, 7]);
            assert!(matches!(
                Inline::<u8, 8, B>::map_slice(&input[..9], |_| panic!("quota"), pool),
                Err(Error::Limit)
            ));
            a.recycle(pool);
            let b = Inline::<u8, 8, B>::map_slice(&input[..80], |n| n as u8, pool).unwrap();
            assert_eq!(base, b.as_slice().as_ptr());
            assert_eq!(b.as_slice().len(), 80);
            b.recycle(pool);
            let fail = |i| {
                if i == 17 {
                    panic!("conversion")
                }
                i as u8
            };
            for _ in 0..2 {
                assert!(
                    catch_unwind(AssertUnwindSafe(|| {
                        Inline::<u8, 8, B>::map_slice(&input, fail, pool)
                            .unwrap()
                            .recycle(pool);
                    }))
                    .is_err()
                );
                assert_eq!(
                    (pool.active(), pool.idle_bytes(), pool.live_bytes()),
                    (0, 0, 0)
                );
            }
            Inline::<u8, 8, B>::map_slice(&input, |x| x as u8, pool)
                .unwrap()
                .recycle(pool);
            assert_eq!(pool.idle_bytes(), 96);
        })
        .unwrap();
    }
}

#[test]
fn visits_each_element_once_and_recovers_reservations_on_unwind() {
    checked::<Direct<u8>>();
    checked::<Compact<u8>>();
}
