use ruvex_memory::{AdaptivePool, Block, Error, Scratch, grow_to, reserve_to, try_box};
#[test]
fn absolute_limits() {
    assert_eq!(grow_to::<u64>(8, 9, 10), Ok(10));
    assert_eq!(grow_to::<u32>(1, usize::MAX, usize::MAX), Err(Error::Limit));
    let mut v = ruvex_memory::StdVec::from_vec(vec![5]);
    assert_eq!(reserve_to(&mut v, 4, 3), Err(Error::Limit));
    assert_eq!(v.as_slice(), [5]);
    assert_eq!(*try_box(()).unwrap(), [()]);
}
#[test]
fn independent_owners() {
    let mut p = AdaptivePool::<u64>::new(640);
    assert!(matches!(p.acquire(0), Err(Error::Invalid)));
    let a = p.acquire(7).unwrap();
    let addr = a.as_slice().as_ptr();
    p.recycle(a);
    assert_eq!(p.footprint().payload, 64);
    let a = p.acquire(5).unwrap();
    assert_eq!(a.as_slice().as_ptr(), addr);
    for i in 1..100 {
        let b = p.acquire(i).unwrap();
        p.recycle(b);
        assert!(p.retained_bytes() <= 640);
    }
    p.clear();
    p.recycle(Block::try_new(3).unwrap());
    assert_eq!(p.retained_bytes(), 0);
    drop(p);
    assert_eq!(a.as_slice(), [0; 8]);
}
#[test]
fn scoped_pair_and_unwind() {
    let mut s = Scratch::<i32, 4>::new(32, 512);
    s.with(4, |x| x.fill(6)).unwrap();
    assert_eq!(s.retained_bytes(), 0);
    assert_eq!(s.with_pair(usize::MAX, 1, |_, _| ()), Err(Error::Limit));
    assert_eq!(s.with(33, |_| ()), Err(Error::Limit));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.with(10, |x| {
            x.fill(45);
            panic!()
        })
    }));
    assert!(s.retained_bytes() > 0);
    s.with_pair(6, 4, |x, y| {
        assert_eq!(x, [0; 6]);
        x.fill(9);
        assert_eq!(y, [0; 4])
    })
    .unwrap();
    s.trim();
    assert_eq!(s.retained_bytes(), 0);
}
