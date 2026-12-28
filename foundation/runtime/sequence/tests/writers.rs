use ruvex_sequence::{
    BoundedVec, Buffers, BulkWrite, Error, FixedVec, Growable, InlineVec, PagedVec, PooledVec,
    ReusableVec, Sequence, StdVec, Writable,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

fn contract(v: &mut (impl Writable<u32> + AsRef<[u32]>)) {
    v.try_push(1).unwrap();
    assert!(matches!(v.try_writer(usize::MAX), Err(Error::Limit)));
    assert_eq!(v.as_ref(), &[1]);
    {
        let mut w = v.try_writer(3).unwrap();
        assert_eq!(w.remaining(), 3);
        w.try_push(2).unwrap();
        assert_eq!(w.remaining(), 2);
    }
    assert_eq!(v.as_ref(), &[1, 2]);
    let mut w = v.try_writer(1).unwrap();
    w.try_push(3).unwrap();
    assert_eq!(w.try_push(4), Err(Error::Limit));
    v.try_writer(0).unwrap().fill_with(|| unreachable!());
    v.try_writer(2).unwrap().fill_with(|| 4);
    assert_eq!(v.as_ref(), &[1, 2, 3, 4, 4]);
    if v.limit() == 5 {
        assert!(matches!(v.try_writer(1), Err(Error::Limit)));
    }
    v.clear();
    let mut i = 0;
    let unwind = catch_unwind(AssertUnwindSafe(|| {
        v.try_writer(5).unwrap().fill_with(|| {
            i += 1;
            assert_ne!(i, 4);
            i
        });
    }));
    assert!(unwind.is_err());
    assert_eq!(v.as_ref(), &[1, 2, 3]);
}

#[test]
fn preflight_and_partial_commit() {
    contract(&mut StdVec::new());
    contract(&mut BoundedVec::new(5));
    contract(&mut ReusableVec::new(5, 0));
    contract(&mut FixedVec::<_, 5>::default());
    contract(&mut InlineVec::<_, 5>::new(5));
    let mut spill = InlineVec::<_, 2>::new(5);
    contract(&mut spill);
    assert!(!spill.is_inline());
    let mut pool = Buffers::new(1024);
    contract(&mut PooledVec::new(&mut pool, 0, 5).unwrap());
}

#[test]
fn heap_transfer_owns_each_item_once() {
    let x = Rc::new(());
    let mut v = ReusableVec::new(5, 0);
    v.try_writer(5).unwrap().fill_with(|| x.clone());
    assert_eq!(Rc::strong_count(&x), 6);
    let ptr = v.as_ptr();
    let transferred = v.take().into_vec();
    assert_eq!(ptr, transferred.as_ptr());
    assert_eq!(v.capacity(), 0);
    drop(transferred);
    assert_eq!(Rc::strong_count(&x), 1);
    let mut z = BoundedVec::new(2);
    z.try_writer(2).unwrap().fill_with(|| ());
    assert!(matches!(z.try_writer(1), Err(Error::Limit)));
    assert_eq!(z.retained_bytes(), 0);
}

#[test]
fn retained_pages_are_empty_and_hidden() {
    let mut v = PagedVec::<u32, 4>::new(10);
    v.try_append_pages(&[1; 10]).unwrap();
    let first = v.chunks().next().unwrap().as_ptr();
    v.clear_retain(32);
    assert_eq!(v.capacity(), 8);
    assert_eq!(v.chunks().count() + v.chunks_mut().count(), 0);
    assert_eq!(v.pop(), None);
    assert!(v.get(0).is_none());
    v.try_push(7).unwrap();
    assert_eq!(first, v.chunks().next().unwrap().as_ptr());
    v.try_extend_from_slice(&[2, 3]).unwrap();
    assert_eq!(v.chunks().count(), 1);
    assert_eq!(v.try_append_pages(&[9; 8]), Err(Error::Limit));
    assert_eq!(v.pop(), Some(3));
    v.try_append_pages(&[8; 8]).unwrap();
    assert_eq!(v.chunks().map(<[_]>::len).collect::<Vec<_>>(), [4, 4, 2]);
    v.truncate(3);
    v.clear_retain(16);
    v.clear();
    assert_eq!(v.capacity(), 0);
    let x = Rc::new(());
    let mut v = PagedVec::<_, 2>::new(10);
    for _ in 0..7 {
        v.try_push(x.clone()).unwrap();
    }
    v.clear_retain(usize::MAX);
    assert_eq!(Rc::strong_count(&x), 1);
    v.try_push(x.clone()).unwrap();
    assert!(v.pop().is_some());
    assert_eq!(v.capacity(), 0);
}

#[test]
fn shared_limits_recheck_foreign_prefixes() {
    let policy = ruvex_sequence::ReuseLimits::new(3, 0);
    let mut v = StdVec::new();
    v.try_push(1u32).unwrap();
    policy.try_writer(&mut v, 2).unwrap().fill_with(|| 9);
    assert_eq!(v.as_slice(), &[1, 9, 9]);
    assert!(matches!(policy.try_writer(&mut v, 1), Err(Error::Limit)));
    v.try_push(7).unwrap();
    assert!(matches!(policy.try_writer(&mut v, 0), Err(Error::Limit)));
    policy.reset(&mut v);
    assert_eq!(v.capacity(), 0);
    let mut local = [0; 1];
    let mut len = 2;
    assert!(matches!(
        ruvex_sequence::BatchWriter::local(&mut local, &mut len, 0),
        Err(Error::Limit)
    ));
}

#[test]
fn only_owned_limits_increase_the_header() {
    let word = size_of::<usize>();
    assert_eq!(size_of::<StdVec<u32>>(), size_of::<Vec<u32>>());
    assert_eq!(
        size_of::<BoundedVec<u32>>(),
        size_of::<StdVec<u32>>() + word
    );
    assert_eq!(
        size_of::<ReusableVec<u32>>(),
        size_of::<StdVec<u32>>() + 2 * word
    );
}

#[test]
fn page_reuse_preserves_the_live_view_after_mixed_edits() {
    let mut seed = 0x218a_9ce3_u32;
    let mut pages = PagedVec::<u32, 8>::new(51);
    let mut model = Vec::new();
    for _ in 0..8192 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = (seed as usize >> 10) & 63;
        match seed >> 28 {
            0..=1 => {
                pages.clear_retain(n * 4);
                model.clear();
                assert!(pages.capacity() <= n);
            }
            2 => {
                pages.truncate(n);
                model.truncate(n);
            }
            3..=4 => assert_eq!(pages.pop(), model.pop()),
            5 => {
                for slot in pages.chunks_mut().flatten() {
                    *slot ^= seed;
                }
                for slot in &mut model {
                    *slot ^= seed;
                }
            }
            _ => {
                let data = [seed; 16];
                let count = if seed & 1 == 0 { 1 } else { n & 15 };
                let result = if count == 1 {
                    pages.try_push(seed)
                } else {
                    pages.try_append_pages(&data[..count])
                };
                if model.len() + count > pages.limit() {
                    assert_eq!(result, Err(Error::Limit));
                } else {
                    result.unwrap();
                    model.extend_from_slice(&data[..count]);
                }
            }
        }
        assert_eq!(pages.len(), model.len());
        assert!(pages.chunks().flatten().eq(model.iter()));
        assert_eq!(pages.chunks().count(), model.len().div_ceil(8));
        assert_eq!(pages.get(model.len()), None);
    }
}

#[test]
fn truncate_zero_releases_live_and_retained_pages() {
    for n in 0..=17 {
        let mut pages = PagedVec::<u32, 4>::new(17);
        for retain in [false, true] {
            pages.try_append_pages(&[1; 17][..n]).unwrap();
            if retain {
                pages.clear_retain(128);
            }
            pages.truncate(0);
            assert_eq!(
                (pages.len(), pages.capacity(), pages.chunks().count()),
                (0, 0, 0)
            );
        }
    }
}

#[test]
fn reserved_writer_never_expands_a_preflighted_range() {
    let mut v = StdVec::new();
    v.try_push(9u8).unwrap();
    let start = v.as_ptr();
    let space = v.capacity() - 1;
    assert!(matches!(
        ruvex_sequence::BatchWriter::reserved(&mut v, usize::MAX),
        Err(Error::Limit)
    ));
    assert!(matches!(
        ruvex_sequence::BatchWriter::reserved(&mut v, space + 1),
        Err(Error::Limit)
    ));
    ruvex_sequence::BatchWriter::reserved(&mut v, space)
        .unwrap()
        .fill_with(|| 5);
    assert_eq!(v.as_ptr(), start);
    assert_eq!(v.len(), space + 1);
    assert_eq!(v[0], 9);
    assert!(v[1..].iter().all(|&x| x == 5));
}
