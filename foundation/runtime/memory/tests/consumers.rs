use ruvex_memory::{
    BufferStack, Error, Snapshot, Workspace, ensure_len, reserve_pair, row_growth, words32, words64,
};
#[test]
fn pair_growth_keeps_the_live_prefix_and_checks_limits() {
    let mut x = ruvex_memory::StdVec::from_vec(vec![1u32]);
    let mut y = ruvex_memory::StdVec::from_vec(vec![2u64]);
    reserve_pair(&mut x, &mut y, 3, 3).unwrap();
    assert_eq!(reserve_pair(&mut x, &mut y, 4, 3), Err(Error::Limit));
    assert_eq!((&x[..], &y[..]), (&[1][..], &[2][..]));
    ensure_len(&mut y, 0, 0).unwrap();
    assert_eq!(y.as_slice(), [2]);
    assert_eq!(row_growth::<u64>(2, 8, 48, 12, 2), Ok((3, 6)));
    assert_eq!(row_growth::<u64>(3, 8, 48, 12, 2), Err(Error::Limit));
}
#[test]
fn words_share_byte_classes_and_bound_retention() {
    let mut a = words32::Window::<1>::new();
    let mut b = words64::Window::<1>::new();
    for n in [32, 64, 128, 256] {
        for _ in 0..2 {
            a.recycle(words32::Block::try_new(n / 4).unwrap());
            b.recycle(words64::Block::try_new(n / 8).unwrap());
        }
        assert_eq!(a.retained_bytes(), n);
        assert_eq!(b.retained_bytes(), n);
        let v = a.take(n / 4).unwrap();
        let w = b.take(n / 8).unwrap();
        a.clear();
        b.clear();
        assert_eq!(v.as_slice().len(), n / 4);
        assert_eq!(w.as_slice().len(), n / 8);
    }
}
#[test]
fn workspace_and_snapshot_reuse_obey_caps() {
    let mut pool = BufferStack::<u32, 2>::new(16);
    let mut w = Workspace::<u32, 2>::default();
    w.space(9, &mut pool).unwrap().fill(5);
    w.recycle(&mut pool);
    assert_eq!(pool.retained_words(), 9);
    assert_eq!(w.space(8, &mut pool).unwrap().len(), 8);
    assert_eq!(pool.retained_words(), 0);
    w.recycle(&mut pool);
    pool.clear();
    assert_eq!(pool.count(), 0);
    let mut snap = Snapshot::new(5);
    assert_eq!(snap.capture(&[1; 5]).unwrap(), [1; 5]);
    assert_eq!(snap.capture(&[2; 6]), Err(Error::Limit));
    assert_eq!(snap.capture(&[3; 2]).unwrap(), [3; 2]);
    assert_eq!(snap.retained_bytes(), 5);
    snap.trim();
    assert_eq!(snap.retained_bytes(), 0);
}

#[test]
fn exact_output_rejects_incomplete_or_excess_chunks_without_growing() {
    use ruvex_memory::{Output, OutputData};
    for len in [2, 3] {
        let mut data = Output::<u16, 2>::new(len, 6).unwrap();
        data.copy(&[7]).unwrap();
        assert_eq!(data.convert(&[8u8; 3], u16::from), Err(Error::Invalid));
        data.convert(&[8u8; 2][..len - 1], u16::from).unwrap();
        assert_eq!(data.copy(&[9]), Err(Error::Invalid));
        match data.finish().unwrap() {
            OutputData::Tiny(v) => assert_eq!(v.as_slice(), [7, 8]),
            OutputData::Payload(v) => assert_eq!(v.as_slice(), [7, 8, 8]),
        }
        assert_eq!(
            Output::<u16, 2>::new(len, 6).unwrap().finish(),
            Err(Error::Invalid)
        );
    }
    assert!(matches!(Output::<u16, 2>::new(3, 5), Err(Error::Limit)));
}

#[test]
fn interrupted_conversion_can_be_retried_without_publishing_a_prefix() {
    use ruvex_memory::{Output, OutputData};
    for len in [3, 4] {
        let mut data = Output::<u16, 3>::new(len, 8).unwrap();
        data.copy(&[7]).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            data.convert(&[1, 2], |unit| {
                assert_ne!(unit, 2);
                unit
            })
            .unwrap();
        }));
        assert!(result.is_err());
        data.copy(&[8; 3][..len - 1]).unwrap();
        match data.finish().unwrap() {
            OutputData::Tiny(v) => assert_eq!(v.as_slice(), [7, 8, 8]),
            OutputData::Payload(v) => assert_eq!(v.as_slice(), [7, 8, 8, 8]),
        }
    }
}

#[test]
fn initialized_workspace_preserves_prefix_and_failed_resize() {
    use ruvex_memory::{filled, resize_exact};
    let mut values = filled(5, 13u32).unwrap();
    let ptr = values.as_ptr();
    resize_exact(&mut values, 2, 7).unwrap();
    resize_exact(&mut values, 5, 9).unwrap();
    assert_eq!(ptr, values.as_ptr());
    assert_eq!(values.as_slice(), &[13, 13, 9, 9, 9]);
    assert_eq!(
        resize_exact(&mut values, usize::MAX, 0),
        Err(ruvex_memory::Error::Limit)
    );
    assert_eq!(values.as_slice(), &[13, 13, 9, 9, 9]);
    resize_exact(&mut values, 0, 0).unwrap();
    assert!(values.is_empty());
    assert_eq!(values.as_ptr(), ptr);
}
