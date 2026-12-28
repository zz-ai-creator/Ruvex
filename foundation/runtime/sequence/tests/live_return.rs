use ruvex_sequence::{
    Builder, Compact, Direct, Inline, Limits, ReusePolicy, Storage, Writer, with_pool_policy,
};

fn at_capacity<B: Storage<u16>>(policy: ReusePolicy, slots: usize) {
    let limits = Limits {
        live_spills: 2,
        max_len: 16,
        payload_bytes: 48,
        idle_slots: slots,
        empty_descriptors: 1,
    };
    with_pool_policy::<u16, B, _>(limits, policy, |p| {
        let first = Inline::<u16, 0, B>::join(&[1; 16], &[], p).unwrap();
        let second = Inline::<u16, 0, B>::join(&[2; 8], &[], p).unwrap();
        let address = first.as_slice().as_ptr();
        assert_eq!((p.active(), p.live_bytes()), (2, 48));
        first.recycle(p);
        assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (1, 16, 32));

        // Nine visible units still own the entire sixteen-unit block.
        let shorter = Builder::<u16, 8, B>::try_collect(p, [3; 9]).unwrap();
        assert_eq!(shorter.as_slice().as_ptr(), address);
        assert_eq!(shorter.as_slice(), [3; 9]);
        assert_eq!((p.live_bytes(), p.idle_bytes()), (48, 0));
        shorter.recycle(p);

        // A short build leaves the block staged in one cache slot.
        let tiny = Builder::<u16, 8, B>::try_collect(p, [4; 3]).unwrap();
        assert!(tiny.is_inline());
        assert_eq!(second.as_slice(), [2; 8]);
        assert_eq!((p.active(), p.idle_slots(), p.idle_bytes()), (1, 1, 32));
        second.recycle(p);
        tiny.recycle(p);
        assert_eq!((p.active(), p.live_bytes()), (0, 0));
        assert_eq!(p.idle_slots(), slots);
        assert_eq!(p.idle_bytes(), if slots == 1 { 32 } else { 48 });
        let descriptors = usize::from(slots == 1 && B::HEADER != 0);
        assert_eq!(p.empty_descriptors(), descriptors);
        #[cfg(feature = "telemetry")]
        {
            let stats = p.stats();
            assert_eq!(stats.payload_allocations, 2);
            assert_eq!(stats.evicted_bytes, 48 - p.idle_bytes());
            assert_eq!(stats.peak_payload_bytes, 48);
        }
        p.trim();
        assert_eq!(
            (p.idle_bytes(), p.idle_slots(), p.empty_descriptors()),
            (0, 0, 0)
        );
    })
    .unwrap();
}

#[test]
fn live_returns_transfer_full_charges_and_respect_staged_slots() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        for slots in [1, 2] {
            at_capacity::<Direct<u16>>(policy, slots);
            at_capacity::<Compact<u16>>(policy, slots);
        }
    }
}

fn after_growth<B: Storage<u8>>(policy: ReusePolicy, slots: usize) {
    let limits = Limits {
        live_spills: 1,
        max_len: 16,
        payload_bytes: 16,
        idle_slots: slots,
        empty_descriptors: 1,
    };
    with_pool_policy::<u8, B, _>(limits, policy, |p| {
        let mut row = Inline::<u8, 0, B>::join(&[5; 8], &[], p).unwrap();
        row.push(6, p).unwrap();
        // The old eight bytes were credited toward the growing block.
        assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (1, 16, 0));
        assert_eq!(row.as_slice(), &[5, 5, 5, 5, 5, 5, 5, 5, 6]);
        row.recycle(p);
        assert_eq!((p.active(), p.live_bytes()), (0, 0));
        assert_eq!(p.idle_bytes(), 16 * slots);
        p.trim();
        // Cancelling a writer also returns a fully charged live allocation.
        let mut writer = Writer::<u8, 8, B>::new(p);
        for x in 0..9 {
            writer.push(x).unwrap();
        }
        drop(writer);
        assert_eq!((p.active(), p.live_bytes()), (0, 0));
        assert_eq!((p.idle_slots(), p.idle_bytes()), (slots, 16 * slots));
        if slots == 0 {
            assert_eq!(p.retained_bytes(), 0);
        }
    })
    .unwrap();
}

#[test]
fn growth_credit_and_writer_cancellation_have_distinct_charges() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        for slots in [0, 1] {
            after_growth::<Direct<u8>>(policy, slots);
            after_growth::<Compact<u8>>(policy, slots);
        }
    }
}
