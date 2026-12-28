use ruvex_sequence::{Compact, Direct, Error, Inline, Limits, Storage, with_pool};

fn cap(bytes: usize, max_len: usize, live_spills: usize, idle_slots: usize) -> Limits {
    Limits {
        live_spills,
        max_len,
        payload_bytes: bytes,
        idle_slots,
        empty_descriptors: 128,
    }
}
#[test]
fn layouts() {
    #[cfg(target_pointer_width = "64")]
    {
        assert_eq!(size_of::<Inline<u8, 14, Compact<u8>>>(), 16);
        assert_eq!(size_of::<Inline<u16, 7, Compact<u16>>>(), 16);
        assert_eq!(size_of::<Inline<u8, 16, Direct<u8>>>(), 24);
        assert_eq!(size_of::<Inline<u16, 8, Direct<u16>>>(), 24);
    }
}
#[test]
fn invalid() {
    assert_eq!(
        with_pool::<(), Direct<()>, _>(cap(1, 10, 1, 0), |_| ()),
        Err(Error::Invalid)
    );
    #[cfg(target_pointer_width = "64")]
    assert_eq!(
        with_pool::<u16, Compact<u16>, _>(cap(1, usize::MAX, 1, 1), |_| ()),
        Err(Error::Invalid)
    );
}
fn budget<B: Storage<u8>>() {
    with_pool::<u8, B, _>(cap(12, 15, 2, 2), |p| {
        let mut first = Inline::<u8, 2, B>::join(&[5; 4], &[], p).unwrap();
        let last = Inline::<u8, 2, B>::join(&[7; 8], &[], p).unwrap();
        assert_eq!(p.live_bytes(), 12);
        assert_eq!(first.push(1, p), Err(Error::Limit));
        assert_eq!(first.as_slice(), [5; 4]);
        assert!(matches!(
            Inline::<u8, 2, B>::join(&[3; 3], &[], p),
            Err(Error::Limit)
        ));
        last.recycle(p);
        assert_eq!(p.idle_bytes(), 8);
        assert!(matches!(
            Inline::<u8, 2, B>::join(&[3; 9], &[], p),
            Err(Error::Limit)
        ));
        assert_eq!(p.idle_bytes(), 8);
        for i in 0..8 {
            first.push(i, p).unwrap()
        }
        assert_eq!(first.as_slice(), [5, 5, 5, 5, 0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(first.push(1, p), Err(Error::Limit));
        assert_eq!(p.live_bytes(), 12);
        first.recycle(p);
        assert_eq!(p.active(), 0);
        let mut reused = Inline::<u8, 2, B>::join(&[1, 2], &[3], p).unwrap();
        assert_eq!(reused.as_slice(), [1, 2, 3]);
        reused.push(9, p).unwrap();
        assert_eq!(reused.as_slice(), [1, 2, 3, 9]);
        reused.recycle(p);
        p.trim();
        assert_eq!((p.live_bytes(), p.idle_bytes()), (0, 0));
    })
    .unwrap();
}
#[test]
fn failed_growth_and_recycling() {
    budget::<Compact<u8>>();
    budget::<Direct<u8>>()
}
fn boundaries<B: Storage<u16>>() {
    with_pool::<u16, B, _>(cap(128, 32, 3, 1), |p| {
        let mut x = Inline::<u16, 7, B>::new(p);
        for i in 0..7 {
            x.push(i, p).unwrap();
        }
        assert!(x.is_inline());
        assert_eq!(p.retained_bytes(), 0);
        x.push(7, p).unwrap();
        assert!(!x.is_inline());
        let borrowed = x.as_slice();
        let y = Inline::<u16, 7, B>::join(borrowed, borrowed, p).unwrap();
        assert_eq!(&y.as_slice()[..8], borrowed);
        y.recycle(p);
        for i in 8..32 {
            x.push(i, p).unwrap()
        }
        assert_eq!(x.push(32, p), Err(Error::Limit));
        assert_eq!(x.as_slice(), (0..32).collect::<Vec<_>>());
        x.recycle(p);
        assert!(p.idle_bytes() <= 64);
    })
    .unwrap();
    with_pool::<u16, B, _>(cap(0, 255, 0, 0), |p| {
        let mut x = Inline::<u16, 255, B>::new(p);
        for i in 0..255 {
            x.push(i, p).unwrap()
        }
        assert_eq!(x.push(100, p), Err(Error::Limit));
        assert_eq!(x.as_slice().len(), 255);
        x.recycle(p);
        let mut z = Inline::<u16, 0, B>::new(p);
        assert_eq!(z.push(3, p), Err(Error::Limit));
        z.recycle(p);
    })
    .unwrap();
}
#[test]
fn wide_and_maximum_inline() {
    boundaries::<Direct<u16>>();
    boundaries::<Compact<u16>>()
}
fn reuse<B: Storage<u8>>() {
    with_pool::<u8, B, _>(cap(64, 64, 1, 1), |p| {
        let x = Inline::<u8, 0, B>::join(&[3; 32], &[], p).unwrap();
        let pos = x.as_slice().as_ptr();
        x.recycle(p);
        let size = p.retained_bytes();
        for i in 0..140000 {
            let x = Inline::<u8, 0, B>::join(&[i as u8; 16], &[], p).unwrap();
            assert_eq!(pos, x.as_slice().as_ptr());
            assert_eq!(x.as_slice(), [i as u8; 16]);
            x.recycle(p);
            assert_eq!(p.retained_bytes(), size);
        }
        let x = Inline::<u8, 0, B>::join(&[8], &[], p).unwrap();
        drop(x);
        assert_eq!(p.active(), 1);
        assert!(matches!(
            Inline::<u8, 0, B>::join(&[0], &[], p),
            Err(Error::Limit)
        ));
    })
    .unwrap();
}
#[test]
fn repeated_reuse_and_conservative_drop() {
    reuse::<Direct<u8>>();
    reuse::<Compact<u8>>()
}
fn random<B: Storage<u8>>() {
    with_pool::<u8, B, _>(cap(8192, 256, 32, 8), |p| {
        let mut items = Vec::<(Inline<u8, 14, B>, Vec<u8>)>::new();
        let mut s = 31u32;
        for _ in 0..50000 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (s >> 16) as usize % 64;
            if items.is_empty() || (items.len() < 32 && s >> 28 < 5) {
                let a = vec![s as u8; n];
                let b = vec![(s >> 8) as u8; n / 2];
                let x = Inline::<u8, 14, B>::join(&a, &b, p).unwrap();
                items.push((x, [a, b].concat()))
            } else {
                let i = s as usize % items.len();
                if s >> 28 > 10 {
                    let (x, expected) = items.swap_remove(i);
                    assert_eq!(x.as_slice(), expected);
                    x.recycle(p)
                } else {
                    let (x, expected) = &mut items[i];
                    for j in 0..n {
                        if expected.len() == 256 {
                            assert_eq!(x.push(2, p), Err(Error::Limit));
                            break;
                        }
                        x.push(j as u8, p).unwrap();
                        expected.push(j as u8);
                    }
                    assert_eq!(x.as_slice(), expected);
                }
            }
            assert!(p.live_bytes() + p.idle_bytes() <= 8192);
            assert_eq!(
                p.active(),
                items.iter().filter(|(v, _)| !v.is_inline()).count()
            );
        }
        for (x, expected) in items {
            assert_eq!(x.as_slice(), expected);
            x.recycle(p)
        }
        assert_eq!(p.live_bytes(), 0);
    })
    .unwrap();
}
#[test]
fn differential() {
    random::<Direct<u8>>();
    random::<Compact<u8>>()
}

#[test]
fn descriptors_do_not_retain_payloads_above_limit() {
    with_pool::<u8, Compact<u8>, _>(cap(256, 32, 8, 2), |p| {
        let batch = (0..8)
            .map(|i| Inline::<u8, 14, _>::join(&[i; 32], &[], p).unwrap())
            .collect::<Vec<_>>();
        assert_eq!((p.live_bytes(), p.idle_bytes(), p.active()), (256, 0, 8));
        for x in batch {
            x.recycle(p)
        }
        assert_eq!((p.live_bytes(), p.idle_bytes(), p.active()), (0, 64, 0));
        let kept = p.retained_bytes();
        assert!(kept > 64);
        for _ in 0..10 {
            let batch = (0..8)
                .map(|i| Inline::<u8, 14, _>::join(&[i; 30], &[], p).unwrap())
                .collect::<Vec<_>>();
            for (i, x) in batch.into_iter().enumerate() {
                assert_eq!(x.as_slice(), [i as u8; 30]);
                x.recycle(p);
            }
            assert_eq!(p.retained_bytes(), kept);
        }
        p.trim();
        assert_eq!(p.idle_bytes(), 0);
        assert_eq!(p.retained_bytes(), 2 * size_of::<Compact<u8>>());
    })
    .unwrap()
}
#[test]
fn zero_cache_releases_payload_and_header() {
    with_pool::<u8, Compact<u8>, _>(cap(48, 32, 2, 0), |p| {
        let a = Inline::<u8, 0, _>::join(&[5; 32], &[], p).unwrap();
        let mut b = Inline::<u8, 2, _>::new(p);
        for x in 0..16 {
            b.push(x, p).unwrap()
        }
        assert_eq!(b.push(0, p), Err(Error::Limit));
        assert_eq!(p.retained_bytes(), 48 + 2 * size_of::<Box<[u8]>>());
        a.recycle(p);
        b.recycle(p);
        assert_eq!(p.retained_bytes(), 0);
    })
    .unwrap();
}

#[test]
fn empty_descriptor_cache_is_bounded() {
    for budget in [0, 1, 4, 64] {
        let mut l = cap(4096, 32, 1024, 1);
        l.empty_descriptors = budget;
        with_pool::<u8, Compact<u8>, _>(l, |p| {
            for _ in 0..3 {
                let v = (0..1024)
                    .map(|_| Inline::<u8, 0, _>::join(&[7; 4], &[], p).unwrap())
                    .collect::<Vec<_>>();
                for x in v {
                    x.recycle(p)
                }
                assert_eq!(p.idle_bytes(), 4);
                assert_eq!(
                    p.retained_bytes(),
                    4 + (1 + budget) * (size_of::<Compact<u8>>() + size_of::<Box<[u8]>>())
                );
            }
            p.trim();
            assert_eq!(p.retained_bytes(), size_of::<Compact<u8>>());
        })
        .unwrap()
    }
}

#[test]
fn length_checks_apply_to_both_representations() {
    with_pool::<u8, Direct<u8>, _>(cap(100, 3, 8, 3), |p| {
        let mut short = Inline::<u8, 16>::new(p);
        let mut spill = Inline::<u8, 1>::new(p);
        for v in [7, 8, 9] {
            short.push(v, p).unwrap();
            spill.push(v, p).unwrap()
        }
        assert_eq!(short.push(5, p), Err(Error::Limit));
        assert_eq!(spill.push(5, p), Err(Error::Limit));
        assert_eq!(short.as_slice(), [7, 8, 9]);
        assert_eq!(short.as_slice(), spill.as_slice());
        assert!(matches!(
            Inline::<u8, 16>::join(&[0; 4], &[], p),
            Err(Error::Limit)
        ));
        short.recycle(p);
        spill.recycle(p);
        let mut again = Inline::<u8, 1>::join(&[3, 4], &[], p).unwrap();
        again.push(5, p).unwrap();
        assert_eq!(again.push(6, p), Err(Error::Limit));
        assert_eq!(again.as_slice(), [3, 4, 5]);
        again.recycle(p)
    })
    .unwrap()
}
#[test]
fn writer_early_exit_and_equality() {
    use ruvex_sequence::Writer;
    with_pool::<u8, Direct<u8>, _>(cap(512, 100, 1, 1), |p| {
        {
            let mut w = Writer::<u8, 0>::new(p);
            w.push(1).unwrap();
        }
        assert_eq!(p.active(), 0);
        for n in 0..=100 {
            let mut w = Writer::<u8, 16>::new(p);
            for i in 0..n {
                w.push(i).unwrap()
            }
            if n == 100 {
                assert_eq!(w.push(9), Err(Error::Limit))
            }
            let item = w.finish();
            assert_eq!(item.as_slice(), (0..n).collect::<Vec<u8>>());
            item.recycle(p)
        }
        let mut w = Writer::<u8, 128>::new(p);
        for i in 0..100 {
            w.push(i).unwrap()
        }
        assert_eq!(w.push(33), Err(Error::Limit));
        w.finish().recycle(p)
    })
    .unwrap();
    with_pool::<u16, Compact<u16>, _>(cap(14, 100, 1, 1), |p| {
        let mut w = Writer::<u16, 7, _>::new(p);
        for i in 0..7 {
            w.push(i).unwrap()
        }
        assert_eq!(w.push(77), Err(Error::Limit));
        let x = w.finish();
        assert_eq!(x.as_slice(), [0, 1, 2, 3, 4, 5, 6]);
        x.recycle(p)
    })
    .unwrap()
}
