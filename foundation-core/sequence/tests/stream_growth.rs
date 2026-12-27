use inline_storage::{
    Builder, Compact, Direct, Inline, Limits, ReusePolicy, Storage, with_pool_policy,
};

fn growth<B: Storage<u8>>() {
    let limits = Limits {
        live_spills: 4,
        max_len: 127,
        payload_bytes: 256,
        idle_slots: 3,
        empty_descriptors: 1,
    };
    with_pool_policy::<u8, B, _>(limits, ReusePolicy::SizeClasses, |pool| {
        let live = Builder::<u8, 4, B>::try_collect(pool, [1; 73]).unwrap();
        let medium = Inline::<u8, 4, B>::join(&[2; 14], &[], pool).unwrap();
        let large = Inline::<u8, 4, B>::join(&[3; 96], &[], pool).unwrap();
        let short = Inline::<u8, 4, B>::join(&[4; 8], &[], pool).unwrap();
        let large_ptr = large.as_slice().as_ptr();
        let medium_ptr = medium.as_slice().as_ptr();
        medium.recycle(pool);
        large.recycle(pool);
        short.recycle(pool);
        #[cfg(feature = "telemetry")]
        let before = pool.stats();
        let result = Builder::<u8, 4, B>::try_collect(pool, [5; 81]).unwrap();
        assert_eq!(result.as_slice().as_ptr(), large_ptr);
        assert_eq!(result.as_slice(), [5; 81]);
        assert_eq!((pool.idle_slots(), pool.idle_bytes()), (2, 22));
        // An outgrown block moves behind previously completed capacities.
        let next = Builder::<u8, 4, B>::try_collect(pool, [6; 13]).unwrap();
        assert_eq!(next.as_slice().as_ptr(), medium_ptr);
        assert_eq!(next.as_slice(), [6; 13]);
        assert_eq!(live.as_slice(), [1; 73]);
        assert_eq!((pool.live_bytes(), pool.idle_bytes()), (237, 8));
        #[cfg(feature = "telemetry")]
        {
            let after = pool.stats();
            assert_eq!(after.payload_allocations, before.payload_allocations);
            assert_eq!(after.growth_copied_bytes - before.growth_copied_bytes, 8);
        }
        next.recycle(pool);
        result.recycle(pool);
        live.recycle(pool);
        pool.trim();
        assert_eq!(
            (pool.active(), pool.live_bytes(), pool.idle_bytes()),
            (0, 0, 0)
        );
    })
    .unwrap();
}

#[test]
fn one_growth_transfer_can_reach_a_larger_recent_class() {
    growth::<Direct<u8>>();
    growth::<Compact<u8>>();
}
