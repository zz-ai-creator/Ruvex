use ruvex_sequence::{
    BoundedVec, Buffers, Contiguous, Error, FixedVec, InlineVec, PagedVec, PooledVec, ReusableVec,
    Sequence,
};
use ruvex_sequence::{BulkWrite, Growable, StdVec};

fn edits(v: &mut impl ruvex_sequence::Growable<u32>) {
    let mut model = Vec::new();
    let mut seed = 0x138cd030_u32;
    for _ in 0..12000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let i = (seed >> 8) as usize % 43;
        match seed >> 28 {
            0 => {
                v.clear();
                model.clear();
            }
            1 => {
                v.truncate(i);
                model.truncate(i);
            }
            2..=4 => assert_eq!(v.pop(), model.pop()),
            5 => {
                if let Some(x) = v.get_mut(i) {
                    *x = seed;
                }
                if let Some(x) = model.get_mut(i) {
                    *x = seed;
                }
            }
            _ => {
                if model.len() == v.limit() {
                    assert_eq!(v.try_push(seed), Err(Error::Limit));
                } else {
                    model.push(seed);
                    v.try_push(seed).unwrap();
                }
            }
        }
        assert_eq!(v.len(), model.len());
        assert!((v.len()..=v.limit()).contains(&v.capacity()));
        assert_eq!(v.get(v.len()), None);
        for (i, x) in model.iter().enumerate() {
            assert_eq!(v.get(i), Some(x));
        }
    }
}

#[test]
fn same_edits_across_storage_policies() {
    edits(&mut BoundedVec::new(19));
    edits(&mut ReusableVec::new(19, 32));
    edits(&mut FixedVec::<_, 19>::default());
    edits(&mut InlineVec::<_, 4>::new(19));
    edits(&mut PagedVec::<_, 4>::new(19));
    edits(&mut PooledVec::new(&mut Buffers::new(2048), 0, 19).unwrap());
    edits(&mut FixedVec::<_, 0>::default());
    edits(&mut PagedVec::<_, 1>::new(0));
}

fn batch(
    mut v: impl Contiguous<u32>
    + ruvex_sequence::Transferable<u32>
    + ruvex_sequence::Reservable<u32>
    + ruvex_sequence::BulkWrite<u32>,
) {
    v.try_extend_from_slice(&[1, 2, 3]).unwrap();
    v.try_reserve(5).unwrap();
    assert_eq!(v.capacity(), 8);
    let start = v.as_slice().as_ptr();
    v.as_mut_slice()[2] = 4;
    assert_eq!(v.try_reserve(usize::MAX), Err(Error::Limit));
    assert_eq!(v.try_extend_from_slice(&[5; 6]), Err(Error::Limit));
    assert_eq!(v.as_slice(), [1, 2, 4]);
    v.try_extend_from_slice(&[5; 5]).unwrap();
    v.try_extend_from_slice(&[]).unwrap();
    assert_eq!(start, v.as_slice().as_ptr());
    assert_eq!(
        v.try_into_vec().unwrap().as_slice(),
        [1, 2, 4, 5, 5, 5, 5, 5]
    );
}
#[test]
fn atomic_bulk_and_transfer() {
    batch(BoundedVec::new(8));
    batch(ReusableVec::new(8, 4));
    batch(InlineVec::<_, 3>::new(8));
    batch(FixedVec::<_, 8>::default());
    batch(PooledVec::new(&mut Buffers::new(1024), 0, 8).unwrap());
    let v = vec![1, 2, 3];
    let addr = v.as_ptr();
    let Err(v) = BoundedVec::from_standard(StdVec::from_vec(v), 2) else {
        panic!()
    };
    let owner = BoundedVec::from_standard(v, 3).unwrap();
    let standard = owner.into_vec();
    assert_eq!(standard.as_ptr(), addr);
    let mut v = ReusableVec::new(64, 8);
    v.try_push(1u64).unwrap();
    let addr = v.as_ptr();
    let transferred = v.take();
    assert_eq!(transferred.as_ptr(), addr);
    assert!(v.is_empty());
}
#[test]
fn reuse_retains_only_declared_idle_bytes() {
    let mut v = ReusableVec::<u16>::new(128, 16);
    v.try_extend_from_slice(&[1; 8]).unwrap();
    let addr = v.as_ptr();
    v.clear();
    v.try_push(2).unwrap();
    assert_eq!(addr, v.as_ptr());
    v.try_extend_from_slice(&[3; 8]).unwrap();
    v.clear();
    assert_eq!(v.retained_bytes(), 0);
    let mut z = BoundedVec::<()>::new(2);
    z.try_extend_from_slice(&[(); 2]).unwrap();
    assert_eq!(z.try_push(()), Err(Error::Limit));
    assert_eq!(z.retained_bytes(), 0);
}
#[test]
fn paged_prefix_and_noncopy_drops() {
    let x = std::rc::Rc::new(9);
    let mut v = PagedVec::<_, 4>::new(13);
    for _ in 0..13 {
        v.try_push(x.clone()).unwrap();
    }
    v.truncate(4);
    assert_eq!(std::rc::Rc::strong_count(&x), 5);
    v.pop();
    v.try_push(x.clone()).unwrap();
    v.clear();
    assert_eq!(std::rc::Rc::strong_count(&x), 1);
    assert_eq!(v.chunks().count(), 0);
}

#[test]
fn local_spill_and_page_boundaries() {
    let full = FixedVec::from_array([1, 2]);
    assert_eq!(full.into_array().ok(), Some([1, 2]));
    let mut small = InlineVec::<_, 2>::new(5);
    small.try_extend_from_slice(&[1, 2, 3]).unwrap();
    assert!(!small.try_reinline());
    small.pop();
    assert!(small.try_reinline());
    assert_eq!(&*small, &[1, 2]);
    let mut pages = PagedVec::<_, 4>::new(11);
    pages.try_push(1).unwrap();
    let address = pages.get(0).unwrap() as *const _;
    pages.try_append_pages(&[2; 10]).unwrap();
    assert_eq!(pages.get(0).unwrap() as *const _, address);
    assert_eq!(pages.try_append_pages(&[1]), Err(Error::Limit));
    for chunk in pages.chunks_mut() {
        chunk[0] = 3;
    }
    assert_eq!(
        pages.chunks().flatten().copied().collect::<Vec<_>>(),
        [3, 2, 2, 2, 3, 2, 2, 2, 3, 2, 2]
    );
}
#[test]
fn scoped_return_and_detach() {
    let mut pool = Buffers::new(2048);
    let detached = PooledVec::copy_in(&mut pool, &[1, 2, 3], 4)
        .unwrap()
        .into_vec();
    assert_eq!(detached.as_slice(), [1, 2, 3]);
    let mut v = ReusableVec::<u32>::new(40, 16);
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        v.with_scratch(|s| {
            s.try_extend_from_slice(&[1; 16]).unwrap();
            panic!("interrupted writer")
        })
    }));
    assert!(failed.is_err());
    assert!(v.is_empty());
    assert_eq!(v.retained_bytes(), 0);
}

#[test]
fn standard_layout_transfer_and_refill() {
    use core::mem::{align_of, size_of};
    assert_eq!(size_of::<StdVec<u8>>(), size_of::<Vec<u8>>());
    assert_eq!(align_of::<StdVec<u64>>(), align_of::<Vec<u64>>());
    #[cfg(target_pointer_width = "64")]
    assert_eq!(size_of::<StdVec<u64>>(), 24);
    let mut standard = StdVec::<u32>::new();
    edits(&mut standard);

    let mut standard = StdVec::from_vec(vec![3, 4]);
    let ptr = standard.as_ptr();
    let v = standard.take().into_vec();
    assert_eq!(v.as_ptr(), ptr);
    assert!(standard.is_empty());
    let mut reusable = ReusableVec::<u32>::new(32, 0);
    reusable.try_refill(&[1; 16]).unwrap();
    let ptr = reusable.as_ptr();
    reusable.try_refill(&[2; 8]).unwrap();
    assert_eq!(reusable.as_ptr(), ptr);
    assert_eq!(reusable.try_refill(&[3; 33]), Err(Error::Limit));
    assert_eq!(&*reusable, &[2; 8]);
    reusable.clear();
    assert_eq!(reusable.retained_bytes(), 0);
}

#[test]
fn standard_overflow_and_zero_sized_elements() {
    use ruvex_sequence::{BulkWrite, Reservable};
    let mut v = StdVec::from_vec(vec![()]);
    for result in [
        v.try_reserve(usize::MAX),
        v.try_reserve_exact(usize::MAX),
        Reservable::try_reserve(&mut v, usize::MAX),
    ] {
        assert_eq!(result, Err(Error::Limit));
    }
    v.try_extend_from_slice(&[(), ()]).unwrap();
    assert_eq!(v.len(), 3);
    assert_eq!(v.retained_bytes(), 0);
    assert_eq!(v.into_boxed_slice().len(), 3);
}
