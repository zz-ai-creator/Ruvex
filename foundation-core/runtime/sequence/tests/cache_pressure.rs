use ruvex_sequence::{
    Builder, Compact, Direct, Inline, Limits, ReusePolicy, Storage, with_pool_policy,
};

fn limits(n: usize) -> Limits {
    Limits {
        live_spills: n,
        max_len: 1024,
        payload_bytes: 8 * n,
        idle_slots: n,
        empty_descriptors: n,
    }
}
fn pressure<B: Storage<u8>>() {
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        let config = Limits {
            payload_bytes: 8,
            ..limits(2)
        };
        with_pool_policy::<u8, B, _>(config, policy, |p| {
            Inline::<u8, 0, B>::join(&[1; 8], &[], p)
                .unwrap()
                .recycle(p);
            let a = Inline::<u8, 0, B>::join(&[2], &[], p).unwrap();
            let b = Inline::<u8, 0, B>::join(&[3], &[], p).unwrap();
            assert_eq!(a.as_slice(), &[2]);
            assert_eq!(b.as_slice(), &[3]);
            assert_eq!((p.active(), p.live_bytes()), (2, 2));
            a.recycle(p);
            b.recycle(p);
        })
        .unwrap();
    }
}

#[test]
fn spare_capacity_does_not_crowd_out_another_small_join() {
    pressure::<Direct<u8>>();
    pressure::<Compact<u8>>();
}

fn preserve<B: Storage<u8>>() {
    with_pool_policy::<u8, B, _>(limits(16), ReusePolicy::Stack, |p| {
        let a = Inline::<u8, 0, B>::join(&[1; 16], &[], p).unwrap();
        let b = Inline::<u8, 0, B>::join(&[2; 4], &[], p).unwrap();
        let addr = a.as_slice().as_ptr();
        a.recycle(p);
        b.recycle(p);
        let first = Builder::<u8, 0, B>::try_collect(p, [9; 29]).unwrap();
        assert_eq!((p.active(), p.live_bytes(), p.idle_bytes()), (1, 32, 16));
        let second = Builder::<u8, 0, B>::try_collect(p, [7; 15]).unwrap();
        assert_eq!(second.as_slice().as_ptr(), addr);
        assert_eq!(first.as_slice(), [9; 29]);
        assert_eq!(second.as_slice(), [7; 15]);
        first.recycle(p);
        second.recycle(p);
        assert_eq!(p.idle_bytes(), 48);
    })
    .unwrap();
}

#[test]
fn a_growing_stack_lease_leaves_spares_for_its_successor() {
    preserve::<Direct<u8>>();
    preserve::<Compact<u8>>();
}

fn equal_spares<B: Storage<u8>>() {
    const N: usize = 1024;
    with_pool_policy::<u8, B, _>(limits(N), ReusePolicy::SizeClasses, |p| {
        let mut rows = Vec::with_capacity(N);
        for _ in 0..N {
            rows.push(Inline::<u8, 0, B>::join(&[1; 4], &[], p).unwrap());
        }
        for a in rows.drain(..) {
            a.recycle(p);
        }
        for _ in 0..N {
            rows.push(Inline::<u8, 0, B>::join(&[1; 3], &[], p).unwrap());
        }
        #[cfg(feature = "telemetry")]
        assert_eq!(p.stats().fit_probes, N * 2 - 1);
        assert_eq!(p.live_bytes(), N * 4);
        for a in rows {
            a.recycle(p);
        }
        p.trim();
        let x = Inline::<u8, 0, B>::join(&[1; 3], &[], p).unwrap();
        let a = Inline::<u8, 0, B>::join(&[1; 4], &[], p).unwrap();
        let b = Inline::<u8, 0, B>::join(&[1; 4], &[], p).unwrap();
        a.recycle(p);
        b.recycle(p);
        let y = Inline::<u8, 0, B>::join(&[1; 3], &[], p).unwrap();
        let addr = x.as_slice().as_ptr();
        x.recycle(p);
        y.recycle(p);
        let shortest = Inline::<u8, 0, B>::join(&[2; 3], &[], p).unwrap();
        assert_eq!(shortest.as_slice().as_ptr(), addr);
        shortest.recycle(p);
    })
    .unwrap();
}
#[test]
fn repeated_non_exact_best_fit_and_new_smaller_spare() {
    equal_spares::<Direct<u8>>();
    equal_spares::<Compact<u8>>();
}
