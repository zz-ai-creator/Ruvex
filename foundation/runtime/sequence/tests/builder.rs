use ruvex_sequence::{Builder, Compact, Direct, Error, Limits, Parts, Storage, with_pool};

fn limits(payload_bytes: usize, max_len: usize, live_spills: usize, idle_slots: usize) -> Limits {
    Limits {
        payload_bytes,
        max_len,
        live_spills,
        idle_slots,
        empty_descriptors: 4,
    }
}

fn differential<B: Storage<u16>, const N: usize>() {
    let mut seed = 17u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) as u16
    };
    for idle in [0, 3] {
        let budget = limits(1024, 257, 1, idle);
        with_pool::<u16, B, _>(budget, |pool| {
            for _ in 0..512 {
                let mut expected = Vec::new();
                let mut builder = Builder::<u16, N, B>::new(pool);
                assert!(builder.as_slice().is_empty());
                for _ in 0..usize::from(next()) % (budget.max_len + 1) {
                    let value = next();
                    builder.push(value).unwrap();
                    expected.push(value);
                    assert_eq!(builder.as_slice(), expected);
                }
                let item = builder.finish();
                assert_eq!(item.as_slice(), expected);
                assert_eq!(item.is_inline(), expected.len() <= N);
                assert_eq!(pool.active(), usize::from(!item.is_inline()));
                assert!(pool.live_bytes() + pool.idle_bytes() <= budget.payload_bytes);
                item.recycle(pool);
                assert_eq!((pool.active(), pool.live_bytes()), (0, 0));
                assert!(pool.idle_bytes() <= budget.payload_bytes);
                if idle == 0 {
                    assert_eq!(pool.retained_bytes(), 0);
                }
            }
            pool.trim();
            assert_eq!(pool.idle_bytes(), 0);
        })
        .unwrap();
    }
}

#[test]
fn random_growth_and_recycling_match_vec() {
    differential::<Direct<u16>, 8>();
    differential::<Compact<u16>, 7>();
    differential::<Direct<u16>, 0>();
    differential::<Compact<u16>, 0>();
}

fn short<B: Storage<u16>>() {
    // A partial payload budget can run out while the prefix still fits inline.
    for budget in [
        limits(0, 12, 1, 1),
        limits(64, 12, 0, 1),
        limits(5, 12, 1, 1),
    ] {
        with_pool::<u16, B, _>(budget, |pool| {
            for n in 0..=7 {
                let expected = (0..n).collect::<Vec<u16>>();
                let mut builder = Builder::<u16, 7, B>::new(pool);
                for &value in &expected {
                    builder.push(value).unwrap();
                }
                if n == 7 {
                    assert_eq!(builder.push(8), Err(Error::Limit));
                }
                assert_eq!(builder.as_slice(), expected);
                let item = builder.finish();
                assert!(item.is_inline());
                assert_eq!(item.as_slice(), expected);
                assert_eq!((pool.active(), pool.live_bytes()), (0, 0));
                item.recycle(pool);
            }
        })
        .unwrap();
    }
}

#[test]
fn short_values_survive_missing_or_partial_spill_budget() {
    short::<Direct<u16>>();
    short::<Compact<u16>>();
}

fn constrained<B: Storage<u16>>() {
    // The outer value occupies one slot and exactly 22 bytes. Independently
    // exhaust slots, payload bytes, then the per-sequence length limit.
    for (budget, allowed) in [
        (limits(64, 11, 1, 2), 4),
        (limits(22, 11, 2, 2), 4),
        (limits(39, 11, 2, 2), 8),
        (limits(64, 11, 2, 2), 11),
    ] {
        with_pool::<u16, B, _>(budget, |pool| {
            let mut outer = Builder::<u16, 4, B>::new(pool);
            for _ in 0..11 {
                outer.push(99).unwrap();
            }
            let outer = outer.finish();
            for _ in 0..2 {
                let mut builder = Builder::<u16, 4, B>::new(pool);
                let expected = (0..allowed).collect::<Vec<u16>>();
                for &value in &expected {
                    builder.push(value).unwrap();
                }
                for rejected in [42, 43] {
                    assert_eq!(builder.push(rejected), Err(Error::Limit));
                    assert_eq!(builder.as_slice(), expected);
                }
                let item = builder.finish();
                assert_eq!(item.as_slice(), expected);
                assert_eq!(item.is_inline(), allowed <= 4);
                assert_eq!(outer.as_slice(), [99; 11]);
                assert_eq!(pool.active(), 1 + usize::from(allowed > 4));
                assert!(pool.live_bytes() + pool.idle_bytes() <= budget.payload_bytes);
                item.recycle(pool);
                assert_eq!((pool.active(), pool.live_bytes()), (1, 22));
            }
            outer.recycle(pool);
            assert_eq!((pool.active(), pool.live_bytes()), (0, 0));
        })
        .unwrap();
    }
}

#[test]
fn failed_growth_preserves_prefix_and_other_live_values() {
    constrained::<Direct<u16>>();
    constrained::<Compact<u16>>();
}

fn max_len<B: Storage<u16>>() {
    for max in [0, 3, 7, 8, 31] {
        with_pool::<u16, B, _>(limits(128, max, 1, 2), |pool| {
            for _ in 0..2 {
                let mut builder = Builder::<u16, 7, B>::new(pool);
                let expected = (0..max as u16).collect::<Vec<_>>();
                for &value in &expected {
                    builder.push(value).unwrap();
                }
                assert_eq!(builder.push(77), Err(Error::Limit));
                assert_eq!(builder.as_slice(), expected);
                let item = builder.finish();
                assert_eq!(item.as_slice(), expected);
                assert_eq!(item.is_inline(), max <= 7);
                item.recycle(pool);
            }
        })
        .unwrap();
    }
}

#[test]
fn max_len_applies_before_and_after_spilling() {
    max_len::<Direct<u16>>();
    max_len::<Compact<u16>>();
}

fn cancel<B: Storage<u16>>() {
    with_pool::<u16, B, _>(limits(128, 100, 1, 1), |pool| {
        for n in [64, 0, 3, 35, 64] {
            let mut builder = Builder::<u16, 7, B>::new(pool);
            for value in 0..n {
                builder.push(value).unwrap();
            }
            if n == 64 {
                assert_eq!(builder.push(80), Err(Error::Limit));
            }
            drop(builder);
            assert_eq!((pool.active(), pool.live_bytes()), (0, 0));
            assert_eq!(pool.idle_bytes(), 128);
        }
        pool.trim();
        assert_eq!(pool.idle_bytes(), 0);
    })
    .unwrap();
}

#[test]
fn cancellation_returns_the_reservation_even_after_failure() {
    cancel::<Direct<u16>>();
    cancel::<Compact<u16>>();
}

fn handoff<B: Storage<u16>>() {
    // Filling the entire budget leaves exactly one reusable block on recycle,
    // regardless of which capacities were used during the initial growth.
    with_pool::<u16, B, _>(limits(514, 257, 1, 1), |pool| {
        let mut recycled = None;
        for n in [257, 129] {
            let mut builder = Builder::<u16, 7, B>::new(pool);
            assert!(builder.as_slice().is_empty());
            let expected = (0..n).rev().collect::<Vec<u16>>();
            for &value in &expected {
                builder.push(value).unwrap();
            }
            let address = builder.as_slice().as_ptr();
            if let Some(previous) = recycled {
                assert_eq!(address, previous);
            }
            let item = builder.finish();
            assert!(!item.is_inline());
            assert_eq!(item.as_slice().as_ptr(), address);
            assert_eq!(item.as_slice(), expected);
            assert_eq!((pool.active(), pool.live_bytes()), (1, 514));
            recycled = Some(address);
            item.recycle(pool);
            assert_eq!((pool.active(), pool.idle_bytes()), (0, 514));
        }
    })
    .unwrap();
}

#[test]
fn finish_transfers_the_payload_on_cold_and_warm_builds() {
    handoff::<Direct<u16>>();
    handoff::<Compact<u16>>();
}

fn published_tail<B: Storage<u16>>() {
    with_pool::<u16, B, _>(limits(256, 17, 2, 2), |pool| {
        for n in 0..=4 {
            let old = Builder::<u16, 4, B>::try_collect(pool, 1..=17).unwrap();
            old.recycle(pool);
            let item = Builder::<u16, 4, B>::try_collect(pool, 42..42 + n).unwrap();
            let Parts::Local(used, values) = item.into_parts() else {
                panic!("expected an inline result");
            };
            assert_eq!(u16::from(used), n);
            let (prefix, tail) = values.split_at(usize::from(used));
            assert!(prefix.iter().copied().eq(42..42 + n));
            assert!(
                tail.iter().all(|&value| value == u16::default()),
                "{values:?}"
            );
        }
    })
    .unwrap();
}

#[test]
fn short_results_hide_recycled_slots() {
    published_tail::<Direct<u16>>();
    published_tail::<Compact<u16>>();
}
