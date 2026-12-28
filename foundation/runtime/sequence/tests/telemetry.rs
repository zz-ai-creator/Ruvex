#![cfg(feature = "telemetry")]

use ruvex_sequence::{
    Builder, Compact, Direct, Inline, Limits, PoolStats, ReusePolicy, with_pool_policy,
};

fn limits() -> Limits {
    Limits {
        live_spills: 2,
        max_len: 64,
        payload_bytes: 64,
        idle_slots: 1,
        empty_descriptors: 1,
    }
}

#[test]
fn growth_reports_overlap_and_trim_keeps_the_high_water_marks() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        with_pool_policy::<u8, Direct<u8>, _>(limits(), policy, |p| {
            assert_eq!(p.stats(), PoolStats::default());
            let item = Builder::<u8, 4>::try_collect(p, [3; 33]).unwrap();
            let s = p.stats();
            assert_eq!((s.payload_allocations, s.payload_allocated_bytes), (4, 120));
            assert_eq!((s.descriptor_allocations, s.descriptor_hits), (0, 0));
            assert_eq!((s.evictions, s.evicted_bytes), (3, 56));
            assert_eq!(s.growth_copied_bytes, 56);
            assert_eq!(s.peak_payload_bytes, 64);
            assert_eq!(s.peak_transient_payload_bytes, 96);
            assert_eq!((s.peak_active, s.peak_live_bytes), (1, 64));
            assert_eq!((s.peak_idle_slots, s.peak_idle_bytes), (1, 64));
            item.recycle(p);
            let peak = p.retained_bytes();
            let item = Inline::<u8, 0>::join(&[9; 48], &[], p).unwrap();
            item.recycle(p);
            p.trim();
            let s = p.stats();
            assert_eq!(s.payload_hits, 1);
            assert_eq!((s.evictions, s.evicted_bytes), (4, 120));
            assert_eq!(s.peak_retained_bytes, peak);
            assert_eq!(s.metadata_allocations, 1);
            assert_eq!(s.metadata_allocated_bytes, size_of::<Direct<u8>>());
            assert_eq!(p.retained_bytes(), size_of::<Direct<u8>>());
        })
        .unwrap();
    }
}

#[test]
fn descriptor_and_stage_hits_are_separate_from_capacity_allocations() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        with_pool_policy::<u8, Compact<u8>, _>(limits(), policy, |p| {
            let a = Inline::<u8, 0, _>::join(&[1; 8], &[], p).unwrap();
            let b = Inline::<u8, 0, _>::join(&[2; 11], &[], p).unwrap();
            a.recycle(p);
            b.recycle(p);
            let header = size_of::<Box<[u8]>>();
            let handle = size_of::<Compact<u8>>();
            assert_eq!(p.retained_bytes(), 8 + 2 * header + 2 * handle);
            let s = p.stats();
            assert_eq!((s.peak_descriptors, s.peak_active), (1, 2));
            assert_eq!(
                (s.descriptor_allocations, s.descriptor_allocated_bytes),
                (2, 2 * header)
            );
            assert_eq!(
                (s.metadata_allocations, s.metadata_allocated_bytes),
                (2, 2 * handle)
            );
            let short = Builder::<u8, 4, _>::try_collect(p, [3; 4]).unwrap();
            short.recycle(p);
            let a = Builder::<u8, 4, _>::try_collect(p, [4; 8]).unwrap();
            let b = Inline::<u8, 0, _>::join(&[5; 10], &[], p).unwrap();
            let s = p.stats();
            assert_eq!((s.payload_hits, s.descriptor_hits), (2, 1));
            assert_eq!((s.payload_allocations, s.payload_allocated_bytes), (3, 29));
            assert_eq!(s.descriptor_allocations, 2);
            assert_eq!(s.evicted_bytes, 11);
            a.recycle(p);
            b.recycle(p);
            p.trim();
            assert_eq!(p.stats().evicted_bytes, s.payload_allocated_bytes);
        })
        .unwrap();
    }
}
