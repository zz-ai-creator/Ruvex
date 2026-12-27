use inline_storage::{Builder, Compact, Direct, Error, Inline, Limits, Storage, Writer, with_pool};

fn limits(slots: usize) -> Limits {
    Limits {
        max_len: 128,
        payload_bytes: 512,
        live_spills: 4,
        idle_slots: slots,
        empty_descriptors: 3,
    }
}
fn interleave<B: Storage<u8>>() {
    for slots in [0, 1, 4] {
        with_pool::<u8, B, _>(limits(slots), |pool| {
            for i in 0..64u8 {
                let prefix = Builder::<u8, 4, B>::try_collect(pool, [i; 3]).unwrap();
                let large = Inline::<u8, 4, B>::join(&[42; 7], &[77; 8], pool).unwrap();
                let mut writer = Writer::<u8, 4, B>::new(pool);
                for j in 0..31 {
                    writer.push(j).unwrap();
                }
                let middle = writer.finish();
                let mut small = Builder::<u8, 8, B>::try_collect(pool, [0, 7, 3]).unwrap();
                for j in 3..12 {
                    small.push(j, pool).unwrap();
                }
                assert_eq!(small.as_slice(), [0, 7, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
                assert!(prefix.is_inline());
                assert_eq!(prefix.as_slice(), [i; 3]);
                assert_eq!(middle.as_slice(), &Vec::from_iter(0..31));
                assert_eq!(&large.as_slice()[7..], &[77; 8]);
                assert_eq!(pool.active(), 3);
                prefix.recycle(pool);
                small.recycle(pool);
                large.recycle(pool);
                middle.recycle(pool);
                assert_eq!(pool.live_bytes(), 0);
                if slots == 0 {
                    assert_eq!(pool.retained_bytes(), 0)
                }
                if i % 3 == 0 {
                    pool.trim()
                }
            }
        })
        .unwrap()
    }
}
#[test]
fn builder_inline_and_writer_share_one_quota() {
    interleave::<Compact<u8>>();
    interleave::<Direct<u8>>();
}
#[test]
fn unhinted_iteration_and_error_cleanup() {
    struct Stream(u8);
    impl Iterator for Stream {
        type Item = u8;
        fn size_hint(&self) -> (usize, Option<usize>) {
            panic!("unexpected hint")
        }
        fn next(&mut self) -> Option<u8> {
            self.0 = self.0.checked_sub(1)?;
            Some(self.0)
        }
    }
    with_pool::<u8, Direct<u8>, _>(limits(2), |p| {
        assert!(matches!(
            Builder::<u8, 16>::try_collect(p, Stream(129)),
            Err(Error::Limit)
        ));
        assert_eq!(p.active(), 0);
        let a = Builder::<u8, 16>::try_collect(p, Stream(9)).unwrap();
        assert_eq!(a.as_slice(), [8, 7, 6, 5, 4, 3, 2, 1, 0]);
        a.recycle(p)
    })
    .unwrap()
}
#[test]
fn growth_never_calls_default_on_a_spill() {
    #[derive(Clone, Copy)]
    struct Item(u8);
    impl Default for Item {
        fn default() -> Self {
            panic!("no user code during transfer")
        }
    }
    with_pool::<Item, Direct<Item>, _>(limits(2), |p| {
        let a = Builder::<Item, 4>::try_collect(p, (0..31).map(Item)).unwrap();
        assert_eq!(a.as_slice()[30].0, 30);
        a.recycle(p);
    })
    .unwrap()
}
#[test]
fn forgotten_zero_cache_lease_is_charged_and_reclaimed() {
    with_pool::<u8, Direct<u8>, _>(limits(0), |p| {
        for _ in 0..3 {
            let mut a = Builder::<u8, 8>::new(p);
            a.push(7).unwrap();
            core::mem::forget(a);
            assert_eq!((p.live_bytes(), p.idle_bytes(), p.active()), (16, 0, 1));
        }
        let v = Inline::<u8, 8>::join(&[6; 9], &[], p).unwrap();
        assert_eq!((p.live_bytes(), p.idle_bytes(), p.active()), (9, 0, 1));
        v.recycle(p);
        assert_eq!(p.retained_bytes(), 0);
    })
    .unwrap();
}
