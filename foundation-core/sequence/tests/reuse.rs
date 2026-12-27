use inline_storage::{
    Builder, Compact, Direct, Error, Inline, Limits, ReusePolicy, Storage, Writer, with_pool_policy,
};

fn limits(payload_bytes: usize, idle_slots: usize) -> Limits {
    Limits {
        live_spills: 4,
        max_len: 192,
        payload_bytes,
        idle_slots,
        empty_descriptors: 2,
    }
}

fn fit<B: Storage<u8>>() {
    with_pool_policy::<u8, B, _>(limits(256, 3), ReusePolicy::SizeClasses, |p| {
        let a = Inline::<u8, 0, B>::join(&[0; 12], &[], p).unwrap();
        let b = Inline::<u8, 0, B>::join(&[1; 15], &[], p).unwrap();
        let c = Inline::<u8, 0, B>::join(&[2; 80], &[], p).unwrap();
        let addresses = [
            a.as_slice().as_ptr(),
            b.as_slice().as_ptr(),
            c.as_slice().as_ptr(),
        ];
        b.recycle(p);
        a.recycle(p);
        c.recycle(p);
        let a = Inline::<u8, 0, B>::join(&[3; 9], &[], p).unwrap();
        assert_eq!(a.as_slice().as_ptr(), addresses[0]);
        let c = Inline::<u8, 0, B>::join(&[4; 67], &[], p).unwrap();
        assert_eq!(c.as_slice().as_ptr(), addresses[2]);
        let small = Inline::<u8, 0, B>::join(&[5; 8], &[], p).unwrap();
        assert_eq!((p.live_bytes(), p.idle_bytes()), (12 + 80 + 8, 15));
        let b = Inline::<u8, 0, B>::join(&[6; 13], &[], p).unwrap();
        assert_eq!(b.as_slice().as_ptr(), addresses[1]);
        assert_eq!(a.as_slice(), [3; 9]);
        assert_eq!(b.as_slice(), [6; 13]);
        assert_eq!(c.as_slice(), [4; 67]);
        assert_eq!(small.as_slice(), [5; 8]);
        for item in [a, b, c, small] {
            item.recycle(p);
        }
        assert_eq!((p.idle_slots(), p.idle_bytes()), (3, 107));
    })
    .unwrap();
}

#[test]
fn smallest_fit_stays_within_the_requested_band() {
    fit::<Direct<u8>>();
    fit::<Compact<u8>>();
}

#[test]
fn byte_pressure_preserves_smaller_spares() {
    with_pool_policy::<u8, Direct<u8>, _>(limits(100, 3), ReusePolicy::SizeClasses, |p| {
        let a = Inline::<u8, 0>::join(&[1; 12], &[], p).unwrap();
        let address = a.as_slice().as_ptr();
        let b = Inline::<u8, 0>::join(&[2; 60], &[], p).unwrap();
        a.recycle(p);
        b.recycle(p);
        let c = Inline::<u8, 0>::join(&[3; 75], &[], p).unwrap();
        assert_eq!((p.live_bytes(), p.idle_bytes()), (75, 12));
        let d = Inline::<u8, 0>::join(&[4; 10], &[], p).unwrap();
        assert_eq!(d.as_slice().as_ptr(), address);
        assert_eq!(c.as_slice(), [3; 75]);
        c.recycle(p);
        d.recycle(p);
    })
    .unwrap();
}

fn staged<B: Storage<u8>>() {
    with_pool_policy::<u8, B, _>(limits(200, 2), ReusePolicy::SizeClasses, |p| {
        let a = Inline::<u8, 0, B>::join(&[0; 48], &[], p).unwrap();
        let b = Inline::<u8, 0, B>::join(&[1; 80], &[], p).unwrap();
        a.recycle(p);
        b.recycle(p);
        {
            let mut builder = Builder::<u8, 4, B>::new(p);
            builder.push(7).unwrap();
        }
        assert_eq!((p.active(), p.idle_slots(), p.idle_bytes()), (0, 2, 56));
        assert_eq!(p.empty_descriptors(), usize::from(B::HEADER > 0));
        let item = Builder::<u8, 4, B>::try_collect(p, [9; 9]).unwrap();
        assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (1, 16, 48));
        p.trim();
        assert_eq!(
            (p.idle_slots(), p.idle_bytes(), p.empty_descriptors()),
            (0, 0, 0)
        );
        assert_eq!(p.retained_bytes(), 16 + B::HEADER + size_of::<B>() * 2);
        assert_eq!(item.as_slice(), [9; 9]);
        item.recycle(p);
        assert_eq!(p.active(), 0);
    })
    .unwrap();
}

#[test]
fn a_stage_miss_uses_one_slot_even_when_all_cached_payloads_are_too_large() {
    staged::<Direct<u8>>();
    staged::<Compact<u8>>();
}

fn constrained<B: Storage<u16>>() {
    for slots in [0, 1, 2, 8] {
        let budget = limits(127, slots);
        with_pool_policy::<u16, B, _>(budget, ReusePolicy::SizeClasses, |p| {
            for i in 0_u16..64 {
                let outer = Inline::<u16, 7, B>::join(&[i; 12], &[], p).unwrap();
                let mut builder = Builder::<u16, 7, B>::new(p);
                for v in 0..51 {
                    builder.push(v).unwrap();
                }
                assert_eq!(builder.push(99), Err(Error::Limit));
                assert_eq!(builder.as_slice(), (0..51).collect::<Vec<u16>>());
                if i.is_multiple_of(2) {
                    drop(builder);
                } else {
                    let item = builder.finish();
                    assert_eq!(p.live_bytes(), 126);
                    item.recycle(p);
                }
                assert_eq!(outer.as_slice(), [i; 12]);
                assert_eq!(p.active(), 1);
                outer.recycle(p);
                assert!(p.idle_bytes() <= budget.payload_bytes);
                assert!(p.idle_slots() <= slots);
                assert!(p.empty_descriptors() <= budget.empty_descriptors);
                if slots == 0 {
                    assert_eq!(p.retained_bytes(), 0);
                }
                #[cfg(feature = "telemetry")]
                {
                    let stats = p.stats();
                    assert!(stats.peak_payload_bytes <= budget.payload_bytes);
                    assert!(stats.peak_idle_slots <= slots);
                    assert!(stats.peak_descriptors <= budget.empty_descriptors);
                    assert_eq!(
                        stats.payload_allocated_bytes - stats.evicted_bytes,
                        p.idle_bytes()
                    );
                }
            }
        })
        .unwrap();
    }
}

#[test]
fn pressure_and_cancellation_preserve_the_other_live_spill() {
    constrained::<Direct<u16>>();
    constrained::<Compact<u16>>();
}

#[test]
fn forgotten_stages_and_writer_growth_share_reservations() {
    for slots in [0, 1, 5] {
        with_pool_policy::<u8, Compact<u8>, _>(limits(128, slots), ReusePolicy::SizeClasses, |p| {
            let mut builder = Builder::<u8, 4, _>::new(p);
            builder.push(1).unwrap();
            core::mem::forget(builder);
            assert_eq!(p.idle_slots(), usize::from(slots != 0));
            assert_eq!(p.live_bytes() + p.idle_bytes(), 8);
            let mut writer = Writer::<u8, 4, _>::new(p);
            for i in 0..128 {
                writer.push(i).unwrap();
            }
            assert_eq!(writer.push(7), Err(Error::Limit));
            let item = writer.finish();
            assert_eq!(item.as_slice(), (0..128).collect::<Vec<u8>>());
            item.recycle(p);
            p.trim();
            assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (0, 0, 0));
        })
        .unwrap();
    }
}

fn mixed<B: Storage<u16>>(policy: ReusePolicy, slots: usize) {
    let budget = limits(431, slots);
    with_pool_policy::<u16, B, _>(budget, policy, |p| {
        let mut values = Vec::<(Inline<u16, 7, B>, Vec<u16>)>::new();
        let mut seed = 85_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 12) as usize
        };
        for _ in 0..1024 {
            if values.is_empty() || (values.len() < 6 && random().is_multiple_of(2)) {
                let n = random() % 200;
                let expected: Vec<_> = (0..n).map(|_| random() as u16).collect();
                let result = match random() % 3 {
                    0 => Inline::join(&expected[..n / 2], &expected[n / 2..], p),
                    1 => Builder::try_collect(p, expected.iter().copied()),
                    _ => {
                        let mut writer = Writer::new(p);
                        expected
                            .iter()
                            .try_for_each(|&v| writer.push(v))
                            .map(|()| writer.finish())
                    }
                };
                match result {
                    Ok(item) => values.push((item, expected)),
                    Err(e) => {
                        assert_eq!(e, Error::Limit);
                        assert!(n > 7);
                    }
                }
            } else {
                let index = random() % values.len();
                match random() % 4 {
                    0 => p.trim(),
                    1 => {
                        let (item, expected) = &mut values[index];
                        for _ in 0..random() % 48 {
                            let next = random() as u16;
                            match item.push(next, p) {
                                Ok(()) => expected.push(next),
                                Err(e) => {
                                    assert_eq!(e, Error::Limit);
                                    break;
                                }
                            }
                        }
                    }
                    _ => values.swap_remove(index).0.recycle(p),
                }
            }
            for (item, expected) in &values {
                assert_eq!(item.as_slice(), expected);
                assert_eq!(item.is_inline(), expected.len() <= 7);
                assert!(expected.len() <= budget.max_len);
            }
            let charged = p.live_bytes() + p.idle_bytes();
            assert_eq!(
                p.active(),
                values.iter().filter(|v| !v.0.is_inline()).count()
            );
            assert!(p.active() <= budget.live_spills);
            assert!(charged <= budget.payload_bytes);
            assert!(p.idle_slots() <= slots);
            assert!(p.empty_descriptors() <= budget.empty_descriptors);
            assert!(p.retained_bytes() >= charged);
            #[cfg(feature = "telemetry")]
            {
                let stats = p.stats();
                assert_eq!(stats.payload_allocated_bytes - stats.evicted_bytes, charged);
                assert!(stats.peak_retained_bytes >= p.retained_bytes());
            }
        }
        for (value, _) in values {
            value.recycle(p);
        }
        p.trim();
        assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (0, 0, 0));
    })
    .unwrap();
}

#[test]
fn mixed_streams_joins_and_recycling_match_committed_prefixes() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        for slots in [0, 1, 4, 16] {
            mixed::<Direct<u16>>(policy, slots);
            mixed::<Compact<u16>>(policy, slots);
        }
    }
}
