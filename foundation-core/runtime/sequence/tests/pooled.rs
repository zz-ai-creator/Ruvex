use ruvex_sequence::{Buffers, Error, PooledVec};
#[test]
fn transfer_cancellation_and_limits() {
    let mut p = Buffers::<u32>::new(4096);
    let mut v = PooledVec::new(&mut p, 8, 8).unwrap();
    for i in 0..8 {
        v.push(i).unwrap();
    }
    let addr = v.as_ptr();
    assert_eq!(v.push(9), Err(Error::Limit));
    drop(v);
    let mut v = PooledVec::new(&mut p, 8, 8).unwrap();
    assert_eq!(addr, v.as_ptr());
    assert!(v.is_empty());
    v.push(10).unwrap();
    let owned = v.into_vec();
    p.clear();
    assert_eq!(addr, owned.as_ptr());
    assert_eq!(owned.as_slice(), [10]);
    let mut v = PooledVec::new(&mut p, 0, 11).unwrap();
    for i in 0..11 {
        v.push(i).unwrap();
    }
    assert_eq!(&*v, &(0..11).collect::<Vec<_>>());
}

#[test]
fn unknown_length_reuses_larger_class() {
    let mut pool = Buffers::<u32>::new(8192);
    let mut v = PooledVec::new(&mut pool, 0, 513).unwrap();
    for i in 0..513 {
        v.push(i).unwrap();
    }
    let ptr = v.as_ptr();
    drop(v);
    let mut next = PooledVec::new(&mut pool, 0, 513).unwrap();
    next.push(1).unwrap();
    assert_eq!(next.as_ptr(), ptr);
    for i in 1..513 {
        next.push(i).unwrap();
    }
    assert_eq!(next.as_ptr(), ptr);
}

#[test]
fn handoff_and_capacity_fallback() {
    use ruvex_sequence::{
        Builder, Compact, Direct, Inline, Limits, ReusePolicy, Storage, with_pool_policy,
    };
    fn exercise<B: Storage<u32>>(policy: ReusePolicy) {
        let mut scratch = Buffers::new(4096);
        with_pool_policy::<u32, B, _>(
            Limits {
                max_len: 16,
                payload_bytes: 64,
                live_spills: 1,
                idle_slots: 1,
                empty_descriptors: 1,
            },
            policy,
            |pool| {
                let staged = Builder::<_, 2, B>::try_collect(pool, 0..9).unwrap();
                staged.recycle(pool);
                for n in [2, 13, 16, 9] {
                    let mut v = PooledVec::new(&mut scratch, n, 32).unwrap();
                    for i in 0..n {
                        v.push(i as u32).unwrap();
                    }
                    let ptr = v.as_ptr();
                    let out: Inline<_, 2, B> = v.finish(pool).unwrap();
                    assert_eq!(out.is_inline(), n <= 2);
                    if n > 2 {
                        assert_eq!(ptr, out.as_slice().as_ptr());
                    }
                    assert_eq!(out.as_slice(), (0..n as u32).collect::<Vec<_>>());
                    assert!(pool.live_bytes() + pool.idle_bytes() <= 64);
                    out.recycle(pool);
                }
                let mut v = PooledVec::new(&mut scratch, 32, 32).unwrap();
                for i in 0..8 {
                    v.push(i).unwrap();
                }
                let out: Inline<_, 2, B> = v.finish(pool).unwrap();
                assert_eq!(out.as_slice(), &[0, 1, 2, 3, 4, 5, 6, 7]);
                let mut other = PooledVec::new(&mut scratch, 4, 4).unwrap();
                for i in 0..4 {
                    other.push(i).unwrap();
                }
                assert!(matches!(other.finish::<2, B>(pool), Err(Error::Limit)));
                out.recycle(pool);
                assert_eq!(pool.active(), 0);
            },
        )
        .unwrap();
    }
    for policy in [ReusePolicy::Stack, ReusePolicy::SizeClasses] {
        exercise::<Direct<u32>>(policy);
        exercise::<Compact<u32>>(policy);
    }
}
