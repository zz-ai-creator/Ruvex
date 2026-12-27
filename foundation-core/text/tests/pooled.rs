use ruvex_text::{
    Error, Flat, Limits, TINY_LATIN1, TINY_UTF16, View,
    pooled::{Budget, with_pool},
};

const BUDGET: Budget = Budget {
    max_len: 128,
    latin1_bytes: 128,
    utf16_bytes: 256,
    live_per_width: 2,
    idle_per_width: 2,
};

#[test]
fn inline_values_need_no_spill_reservation() {
    let budget = Budget {
        max_len: TINY_LATIN1,
        latin1_bytes: 0,
        utf16_bytes: 0,
        live_per_width: 0,
        idle_per_width: 0,
    };
    with_pool(budget, |mut pool| {
        let empty = pool.copy(View::Utf16(&[])).unwrap();
        assert!(empty.is_empty() && empty.is_latin1());
        let narrow = pool.copy(View::Utf16(&[255; TINY_LATIN1])).unwrap();
        let wide = pool.copy(View::Utf16(&[256; TINY_UTF16])).unwrap();
        assert!(narrow.is_tiny() && narrow.is_latin1());
        assert!(wide.is_tiny() && !wide.is_latin1());
        assert_eq!(narrow.view(), View::Latin1(&[255; TINY_LATIN1]));
        for input in [
            View::Latin1(&[0; TINY_LATIN1 + 1]),
            View::Utf16(&[256; TINY_UTF16 + 1]),
        ] {
            assert!(matches!(pool.copy(input), Err(Error::Limit)));
        }
        pool.recycle(narrow);
        pool.recycle(wide);
        pool.recycle(empty);
        assert_eq!(pool.retained_bytes(), 0);
    })
    .unwrap();
}

#[test]
fn mixed_owners_retain_independent_views_and_exact_surrogate_units() {
    with_pool(BUDGET, |mut pool| {
        let mut words = [0x41; 48];
        words[..7].copy_from_slice(&[0xdc00, 0, 0xd835, 0xdc01, 0xdbff, 0xdfff, 0xd800]);
        let wide = pool.copy(View::Utf16(&words)).unwrap();
        words.fill(0);
        let view = wide.view();
        assert_eq!(wide.len(), 48);
        assert_eq!(wide.get(48), None);
        assert_eq!(view.code_point_at(0), Some(0xdc00));
        assert_eq!(view.code_point_at(2), Some(0x1d401));
        assert_eq!(view.code_point_at(4), Some(0x10ffff));
        assert_eq!(view.code_point_at(6), Some(0xd800));
        assert_eq!(view.slice(2..3).unwrap().code_point_at(0), Some(0xd835));
        let bytes = pool.copy(View::Latin1(&[7; 96])).unwrap();
        assert_eq!(pool.active(), 2);
        assert_eq!(pool.live_bytes(), 192);
        pool.recycle(bytes);
        assert_eq!(pool.idle_bytes(), 96);
        let smaller = pool.copy(View::Latin1(&[8; 32])).unwrap();
        assert_eq!(smaller.view(), View::Latin1(&[8; 32]));
        assert_eq!(smaller.get(32), None);
        // Reuse charges the full block even when only its prefix is visible.
        assert_eq!(pool.live_bytes(), 192);
        pool.recycle(smaller);
        pool.trim();
        assert_eq!(pool.live_bytes(), 96);
        assert_eq!(pool.idle_slots(), 0);
        assert_eq!(view.get(6), Some(0xd800));
        pool.recycle(wide);
        assert_eq!(pool.idle_bytes(), 96);
        assert!(pool.retained_bytes() > pool.idle_bytes());
        let before = pool.retained_bytes();
        pool.trim();
        assert_eq!(pool.retained_bytes(), before - 96);
        assert_eq!(pool.active(), 0);
    })
    .unwrap();
}

#[test]
fn failed_conversion_returns_partial_block_and_keeps_other_width_live() {
    let budget = Budget {
        max_len: 64,
        latin1_bytes: 25,
        utf16_bytes: 24,
        live_per_width: 1,
        idle_per_width: 1,
    };
    with_pool(budget, |mut pool| {
        let wide = pool.copy(View::Utf16(&[0xffff; 12])).unwrap();
        assert!(matches!(
            pool.copy(View::Utf16(&[4; 26])),
            Err(Error::Limit)
        ));
        assert_eq!(pool.active(), 1);
        assert_eq!(pool.live_bytes(), 24);
        // A known-width conversion can reject the entire request before
        // allocating. With an unhinted stream the partial allocation returns.
        assert_eq!(pool.idle_bytes(), 0);
        assert!(matches!(pool.from_latin1_iter([4; 26]), Err(Error::Limit)));
        assert_eq!(pool.active(), 1);
        assert_eq!(pool.live_bytes(), 24);
        assert_eq!(pool.idle_bytes(), 25);
        let narrow = pool.copy(View::Utf16(&[5; 25])).unwrap();
        assert_eq!(pool.active(), 2);
        assert_eq!(pool.live_bytes(), 49);
        assert!(matches!(
            pool.copy(View::Latin1(&[0; 23])),
            Err(Error::Limit)
        ));
        assert!(matches!(
            pool.copy(View::Utf16(&[256; 12])),
            Err(Error::Limit)
        ));
        assert_eq!(wide.get(11), Some(0xffff));
        assert_eq!(narrow.get(24), Some(5));
        pool.recycle(wide);
        pool.recycle(narrow);
        assert_eq!(pool.active(), 0);
        assert_eq!(pool.idle_bytes(), 49);
        assert_eq!(pool.idle_slots(), 2);
    })
    .unwrap();
}

#[test]
fn no_prefill_and_unrecycled_drops_remain_charged() {
    let budget = Budget {
        idle_per_width: 0,
        live_per_width: 1,
        ..BUDGET
    };
    with_pool(budget, |mut pool| {
        assert_eq!(pool.retained_bytes(), 0);
        let text = pool.copy(View::Latin1(&[1; 25])).unwrap();
        pool.recycle(text);
        assert_eq!(pool.retained_bytes(), 0);
        drop(pool.copy(View::Latin1(&[2; 64])).unwrap());
        pool.trim();
        assert_eq!(pool.active(), 1);
        assert_eq!(pool.live_bytes(), 64);
        assert_eq!(pool.idle_bytes(), 0);
        assert!(matches!(
            pool.copy(View::Latin1(&[3; 25])),
            Err(Error::Limit)
        ));
        let wide = pool.copy(View::Utf16(&[0x100; 25])).unwrap();
        pool.recycle(wide);
        assert_eq!(pool.retained_bytes(), 64);
    })
    .unwrap();
}

#[test]
fn recycled_storage_matches_flat_normalization_at_every_length() {
    let limits = Limits {
        max_len: BUDGET.max_len,
        payload_bytes: BUDGET.utf16_bytes,
    };
    with_pool(BUDGET, |mut pool| {
        for len in (0u16..=128).chain((0u16..=128).rev()) {
            let mut words: Vec<u16> = (0..len).map(|i| (i * 73) & 255).collect();
            for last in [255, 256, 0xd800, 0xdc00] {
                if let Some(unit) = words.last_mut() {
                    *unit = last;
                }
                let input = View::Utf16(&words);
                let flat = Flat::new(input, limits).unwrap();
                let text = pool.copy(input).unwrap();
                assert_eq!(text.view(), flat.view());
                assert_eq!(text.is_latin1(), flat.is_latin1());
                assert_eq!(text.is_tiny(), flat.is_tiny());
                pool.recycle(text);
                assert_eq!(pool.live_bytes(), 0);
                assert!(pool.idle_bytes() <= BUDGET.latin1_bytes + BUDGET.utf16_bytes);
                assert!(pool.idle_slots() <= 2 * BUDGET.idle_per_width);
            }
        }
    })
    .unwrap();
}

#[cfg(target_pointer_width = "64")]
#[test]
fn oversized_maximum_is_rejected_before_the_scope_opens() {
    let budget = Budget {
        max_len: u32::MAX as usize + 1,
        ..BUDGET
    };
    let result = with_pool::<()>(budget, |_| unreachable!());
    assert_eq!(result, Err(Error::Invalid));
}

#[test]
fn preserved_utf16_uses_only_the_wide_budget() {
    with_pool(BUDGET, |mut pool| {
        for n in [0, TINY_UTF16, TINY_UTF16 + 1, 128] {
            let units = &vec![255u16; n];
            let input = View::Utf16(units);
            let wide = pool.copy_preserving_width(input).unwrap();
            assert!(!wide.is_latin1());
            assert_eq!(wide.view(), input);
            let narrow = pool.copy(input).unwrap();
            assert!(narrow.is_latin1());
            assert_eq!(wide.view(), narrow.view());
            pool.recycle(narrow);
            pool.recycle(wide);
        }
    })
    .unwrap();
    with_pool(
        Budget {
            utf16_bytes: 0,
            ..BUDGET
        },
        |mut pool| {
            let input = View::Utf16(&[65; 128]);
            assert!(matches!(
                pool.copy_preserving_width(input),
                Err(Error::Limit)
            ));
            assert_eq!(pool.active(), 0);
            let narrow = pool.copy(input).unwrap();
            pool.recycle(narrow);
        },
    )
    .unwrap();
}

#[test]
fn exact_width_boundaries_hide_recycled_tails() {
    with_pool(BUDGET, |mut pool| {
        for n in (0..=128).rev() {
            let bytes = [0xff; 128];
            let words = [0xd800; 128];
            for (input, tiny) in [
                (View::Latin1(&bytes[..n]), TINY_LATIN1),
                (View::Utf16(&words[..n]), TINY_UTF16),
            ] {
                let owner = pool.copy_preserving_width(input).unwrap();
                assert_eq!(owner.is_tiny(), n <= tiny);
                assert_eq!(owner.is_latin1(), input.is_latin1());
                assert_eq!(owner.len(), n);
                for i in [0, n.saturating_sub(1), n, usize::MAX] {
                    assert_eq!(owner.get(i), input.get(i));
                }
                pool.recycle(owner);
                assert_eq!(pool.active(), 0);
            }
        }
    })
    .unwrap();
}

#[test]
fn batches_preserve_order_width_and_missing_units() {
    use ruvex_text::pooled::ReadBatch;
    with_pool(BUDGET, |mut pool| {
        assert_eq!(ReadBatch::new(&[], 0).unwrap().fold_at(0, 7, |_, _| 0), 7);
        let b = View::Latin1(&[255; 23]);
        let w = View::Utf16(&[0xd800; 12]);
        for pair in [
            [b, View::Latin1(&[])],
            [w, View::Utf16(&[0xdc00])],
            [b, w],
            [w, b],
        ] {
            let owners = pair.map(|v| pool.copy_preserving_width(v).unwrap());
            let budget = 2 * if pair[0].is_latin1() == pair[1].is_latin1() {
                size_of::<&[u8]>()
            } else {
                size_of::<View<'_>>()
            };
            assert!(matches!(
                ReadBatch::new(&owners, budget - 1),
                Err(Error::Limit)
            ));
            let batch = ReadBatch::new(&owners, budget).unwrap();
            assert!(batch.retained_bytes() >= budget);
            for i in [0, 1, 11, 12, 22, 23, usize::MAX] {
                assert_eq!(
                    batch.fold_at(i, Vec::new(), |mut out, v| {
                        out.push(v);
                        out
                    }),
                    pair.map(|v| v.get(i))
                );
            }
            drop(batch);
            for o in owners {
                pool.recycle(o);
            }
        }
    })
    .unwrap();
}

#[test]
fn direct_fold_preserves_order_and_odd_tails() {
    with_pool(BUDGET, |mut pool| {
        let owners = [
            View::Latin1(&[23; 23]),
            View::Utf16(&[0xd800; 12]),
            View::Latin1(&[]),
            View::Utf16(&[0xdc00]),
            View::Latin1(&[255]),
        ]
        .map(|v| pool.copy_preserving_width(v).unwrap());
        for start in 0..=owners.len() {
            for end in start..=owners.len() {
                let rows = &owners[start..end];
                for pos in [0, 1, 11, 12, 22, 23, usize::MAX] {
                    let observed =
                        ruvex_text::pooled::fold_at(rows, pos, Vec::new(), |mut v, x| {
                            v.push(x);
                            v
                        });
                    assert_eq!(
                        observed,
                        rows.iter().map(|o| o.get(pos)).collect::<Vec<_>>()
                    );
                }
            }
        }
        for o in owners {
            pool.recycle(o);
        }
    })
    .unwrap();
}

#[test]
fn scan_every_inline_length_and_overflow_boundary() {
    let bytes = core::array::from_fn::<_, { TINY_LATIN1 + 1 }, _>(|i| 255 - i as u8);
    let words = core::array::from_fn::<_, { TINY_UTF16 + 1 }, _>(|i| 0xd800 + i as u16);
    with_pool(BUDGET, |mut pool| {
        for n in 0..=bytes.len() {
            for m in 0..=words.len() {
                let input = [View::Latin1(&bytes[..n]), View::Utf16(&words[..m])];
                let owners = input.map(|v| pool.copy_preserving_width(v).unwrap());
                for i in (0..=bytes.len()).chain([usize::MAX]) {
                    let values =
                        ruvex_text::pooled::fold_at(&owners, i, Vec::new(), |mut out, v| {
                            out.push(v);
                            out
                        });
                    assert_eq!(values, input.map(|v| v.get(i)));
                }
                for o in owners {
                    pool.recycle(o);
                }
            }
        }
    })
    .unwrap();
}
