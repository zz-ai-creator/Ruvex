use ruvex_memory::{Bin, Block, Buffers, Error, class, with_pages};
#[test]
fn class_and_rollback() {
    assert_eq!(class(0), Err(Error::Invalid));
    assert_eq!(class(usize::MAX), Err(Error::Limit));
    assert_eq!(with_pages::<u64, _>(32, 12, |_| ()), Err(Error::Limit));
    with_pages::<u64, _>(64 * 1024, 3, |pool| {
        let idle = pool.retained_bytes();
        let mut slots = Vec::new();
        for i in 0..12 {
            let id = pool.take(111).unwrap();
            pool.get_mut(&id).fill(i);
            slots.push((i, id));
        }
        let full = pool.retained_bytes();
        assert_eq!(pool.take(111).err(), Some(Error::Limit));
        assert_eq!(pool.retained_bytes(), full);
        for i in [8, 4, 0, 5, 3, 2, 1, 0, 3, 2, 1, 0] {
            let (v, id) = slots.remove(i);
            assert_eq!(pool.get(&id), [v; 111]);
            pool.release(id);
        }
        assert_eq!(idle, pool.retained_bytes());
        for n in [1, 512, 2, 511, 32, 128] {
            let id = pool.take(n).unwrap();
            pool.get_mut(&id).fill(8);
            assert_eq!(pool.get(&id), vec![8; n]);
            pool.release(id);
        }
        assert_eq!(pool.take(513).err(), Some(Error::Limit));
    })
    .unwrap();
}
#[test]
fn random_slot_reuse() {
    with_pages::<u8, _>(256 << 10, 32, |pool| {
        let base = pool.retained_bytes();
        let mut ids = Vec::new();
        let mut state = 101u32;
        for i in 0..30000 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            if ids.is_empty() || state >> 31 == 0 {
                let n = 1 + (state as usize % 900);
                if let Ok(key) = pool.take(n) {
                    pool.get_mut(&key).fill(i as u8);
                    ids.push((key, i as u8, n));
                }
            } else {
                let (id, v, n) = ids.swap_remove(state as usize % ids.len());
                assert_eq!(pool.get(&id), vec![v; n]);
                pool.release(id);
            }
        }
        for (id, v, n) in ids {
            assert_eq!(pool.get(&id), vec![v; n]);
            pool.release(id);
        }
        assert_eq!(base, pool.retained_bytes());
    })
    .unwrap();
}
#[test]
fn buffers_and_bins() {
    let mut b = Bin::<u64, 4, 1>::new();
    for n in [1, 4, 4, 8] {
        b.put(Block::try_new(n).unwrap())
    }
    assert_eq!(b.bytes(), 32);
    let owned = b.take().unwrap();
    assert!(b.take().is_none());
    assert_eq!(owned.as_slice(), &[0; 4]);
    let mut a = Buffers::<u32>::new(4096);
    let x = a.take(13).unwrap();
    let p = x.as_ptr();
    a.recycle(x);
    let reused = a.take(11).unwrap();
    assert_eq!(reused.as_ptr(), p);
    a.clear();
    assert_eq!(a.retained_bytes(), 0);
    let mut a = Buffers::<u8>::new(0);
    let x = a.take(15).unwrap();
    a.recycle(x);
    assert_eq!(a.retained_bytes(), 0);
}

#[test]
fn reuse_and_trim_under_pressure() {
    with_pages::<u32, _>(16384, 2, |p| {
        p.retain_empty(true);
        let base = p.retained_bytes();
        let pinned = p.take(3).unwrap();
        p.get_mut(&pinned).fill(42);
        for n in [1024, 256, 2, 512, 32] {
            let a = p.take(n).unwrap();
            let addr = p.get(&a).as_ptr();
            p.release(a);
            let b = p.take(n).unwrap();
            assert_eq!(addr, p.get(&b).as_ptr());
            p.release(b);
        }
        p.trim();
        assert_eq!(p.get(&pinned), &[42; 3]);
        p.release(pinned);
        assert!(p.retained_bytes() > base);
        p.retain_empty(false);
        assert_eq!(base, p.retained_bytes());
    })
    .unwrap();
}
