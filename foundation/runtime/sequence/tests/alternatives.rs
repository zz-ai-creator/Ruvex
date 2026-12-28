use ruvex_sequence::{Buffers, Error, FixedVec, Growable, InlineVec, PagedVec, PooledVec};
fn check(v: &mut impl Growable<u32>) {
    for i in 0..17 {
        v.try_push(i).unwrap()
    }
    assert_eq!(v.try_push(17), Err(Error::Limit));
    assert_eq!(v.at(17), None);
    for i in 0..17 {
        assert_eq!(v.at(i), Some(&(i as u32)))
    }
}
#[test]
fn interchangeable() {
    check(&mut FixedVec::<_, 17>::default());
    check(&mut PooledVec::new(&mut Buffers::new(128), 0, 17).unwrap());
    let mut p = PagedVec::<_, 8>::new(17);
    check(&mut p);
    assert_eq!(p.chunks().map(|v| v.len()).collect::<Vec<_>>(), [8, 8, 1]);
    let mut v = InlineVec::<_, 4>::new(17);
    check(&mut v);
    let ptr = v.as_slice().as_ptr();
    let frozen = v.freeze().unwrap();
    assert_eq!(frozen.as_slice().as_ptr(), ptr);
    let owned = frozen.into_vec();
    assert_eq!(owned.as_ptr(), ptr);
    check(&mut InlineVec::<_, 0>::new(17));
    check(&mut InlineVec::<_, 24>::new(17));
}
