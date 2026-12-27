use inline_storage::{
    Builder, Compact, Direct, Inline, Limits, ReusePolicy, Storage, with_pool_policy,
};

fn budget() -> Limits {
    Limits {
        live_spills: 4,
        max_len: 256,
        payload_bytes: 1024,
        idle_slots: 3,
        empty_descriptors: 1,
    }
}

fn resume<B: Storage<u8>>() {
    with_pool_policy::<u8, B, _>(budget(), ReusePolicy::SizeClasses, |p| {
        let first = Builder::<u8, 4, B>::try_collect(p, [5; 73]).unwrap();
        let original = first.as_slice().as_ptr();
        first.recycle(p);
        assert_eq!((p.idle_slots(), p.idle_bytes()), (1, 128));
        #[cfg(feature = "telemetry")]
        let before = p.stats();
        for value in 1..20 {
            let completed = Builder::<u8, 4, B>::try_collect(p, [value; 91]).unwrap();
            assert_eq!(completed.as_slice(), [value; 91]);
            assert_eq!(completed.as_slice().as_ptr(), original);
            completed.recycle(p);
        }
        #[cfg(feature = "telemetry")]
        {
            let after = p.stats();
            assert_eq!(after.payload_allocations, before.payload_allocations);
            assert_eq!(after.growth_copied_bytes, before.growth_copied_bytes);
            assert_eq!(after.payload_hits, before.payload_hits + 19);
        }
        // The first short build can use the previous large allocation,
        // but its actual length cannot refresh the larger class.
        let shorter = Builder::<u8, 4, B>::try_collect(p, [7; 5]).unwrap();
        assert_eq!(shorter.as_slice().as_ptr(), original);
        shorter.recycle(p);
        let short = Builder::<u8, 4, B>::try_collect(p, [9; 6]).unwrap();
        assert_eq!((p.live_bytes(), p.idle_bytes()), (8, 128));
        assert_eq!(short.as_slice(), [9; 6]);
        let large = Inline::<u8, 4, B>::join(&[2; 71], &[], p).unwrap();
        assert_eq!(large.as_slice().as_ptr(), original);
        short.recycle(p);
        large.recycle(p);
    })
    .unwrap();
}

#[test]
fn repeated_unhinted_streams_reuse_the_completed_class_then_decay() {
    resume::<Direct<u8>>();
    resume::<Compact<u8>>();
}

#[test]
fn trim_and_cancel_do_not_carry_large_capacity_into_a_cold_stream() {
    with_pool_policy::<u8, Direct<u8>, _>(budget(), ReusePolicy::SizeClasses, |p| {
        Builder::<u8, 4>::try_collect(p, [1; 121])
            .unwrap()
            .recycle(p);
        p.trim();
        {
            let mut unfinished = Builder::<u8, 4>::new(p);
            for _ in 0..73 {
                unfinished.push(8).unwrap();
            }
        }
        assert_eq!(p.idle_bytes(), 128);
        let small = Builder::<u8, 4>::try_collect(p, [5; 6]).unwrap();
        assert_eq!((p.live_bytes(), p.idle_bytes()), (8, 128));
        small.recycle(p);
        p.trim();
        assert_eq!(p.idle_slots(), 0);
    })
    .unwrap();
}

// The leading lease is small. Its peer still needs the previous band.
// Reuse must not turn two funded short rows into a quota failure when
// another live spill cannot fit alongside two oversized reservations.
fn overlap<B: Storage<u8>>() {
    for full in [true, false] {
        let mut limits = budget();
        if !full {
            limits.payload_bytes = 256;
        }
        with_pool_policy::<u8, B, _>(limits, ReusePolicy::SizeClasses, |p| {
            let a = Builder::<u8, 4, B>::try_collect(p, [1; 99]).unwrap();
            let b = Builder::<u8, 4, B>::try_collect(p, [2; 91]).unwrap();
            let ptr = a.as_slice().as_ptr();
            a.recycle(p);
            b.recycle(p);
            assert_eq!(p.idle_bytes(), 256);
            #[cfg(feature = "telemetry")]
            let before = p.stats();
            let first = Builder::<u8, 4, B>::try_collect(p, [3; 6]).unwrap();
            if full {
                let second = Builder::<u8, 4, B>::try_collect(p, [4; 87]).unwrap();
                assert_eq!(second.as_slice().as_ptr(), ptr);
                assert_eq!(second.as_slice(), [4; 87]);
                #[cfg(feature = "telemetry")]
                {
                    assert_eq!(p.stats().payload_allocations, before.payload_allocations);
                    assert_eq!(p.stats().growth_copied_bytes, before.growth_copied_bytes);
                }
                second.recycle(p);
            } else {
                let second = Builder::<u8, 4, B>::try_collect(p, [5; 6]).unwrap();
                let third = Builder::<u8, 4, B>::try_collect(p, [6; 58]).unwrap();
                assert_eq!(second.as_slice(), [5; 6]);
                assert_eq!(third.as_slice(), [6; 58]);
                assert!(p.live_bytes() + p.idle_bytes() <= limits.payload_bytes);
                second.recycle(p);
                third.recycle(p);
            }
            assert_eq!(first.as_slice(), [3; 6]);
            first.recycle(p);
            p.trim();
            assert_eq!((p.active(), p.idle_bytes()), (0, 0));
        })
        .unwrap();
    }
}

#[test]
fn a_short_first_row_cannot_starve_a_concurrent_peer() {
    overlap::<Direct<u8>>();
    overlap::<Compact<u8>>();
}

#[cfg(feature = "telemetry")]
#[test]
fn no_second_best_fit_search_for_an_unavailable_starter() {
    with_pool_policy::<u8, Direct<u8>, _>(budget(), ReusePolicy::SizeClasses, |p| {
        let mut held = Vec::new();
        for n in [17, 27, 39] {
            held.push(Inline::<u8, 4>::join(&[9; 40][..n], &[], p).unwrap());
        }
        for item in held {
            item.recycle(p);
        }
        let before = p.stats();
        let small = Builder::<u8, 4>::try_collect(p, [7; 5]).unwrap();
        assert_eq!(small.as_slice(), [7; 5]);
        let after = p.stats();
        assert_eq!(after.fit_probes, before.fit_probes);
        assert_eq!(after.payload_allocations, before.payload_allocations + 1);
        assert_eq!(after.evicted_bytes, before.evicted_bytes + 39);
        assert_eq!(p.idle_bytes(), 17 + 27);
        small.recycle(p);
        assert_eq!(p.idle_slots(), 3);
    })
    .unwrap();
}
