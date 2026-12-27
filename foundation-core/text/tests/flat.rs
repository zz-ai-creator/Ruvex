use core::cell::Cell;
use core::hash::{Hash, Hasher};
use inline_storage::{Compact, Direct, Inline, Limits as PoolLimits, with_pool};
use ruvex_text::{Error, Flat, Limits, TINY_LATIN1, TINY_UTF16, View};
use std::collections::hash_map::DefaultHasher;

fn budget(max_len: usize, payload_bytes: usize) -> Limits {
    Limits {
        max_len,
        payload_bytes,
    }
}

fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

#[test]
fn both_widths_cross_the_inline_boundary_at_their_exact_budgets() {
    assert_eq!(size_of::<Flat>(), 24);
    assert_eq!((TINY_LATIN1, TINY_UTF16), (22, 11));
    let empty = Flat::concat(&[], budget(0, 0)).unwrap();
    assert!(empty.is_empty() && empty.is_tiny());
    assert_eq!(empty.get(0), None);
    assert_eq!(empty.slice(0..0), Some(View::Utf16(&[])));
    for (unit, width, threshold) in [(255u16, 1, TINY_LATIN1), (256, 2, TINY_UTF16)] {
        for n in [threshold - 1, threshold, threshold + 1, 100] {
            let source = vec![unit; n];
            let charge = if n > threshold { n * width } else { 0 };
            let text = Flat::from_utf16(&source, budget(n, charge)).unwrap();
            assert_eq!(text.is_tiny(), n <= threshold);
            assert_eq!(text.is_latin1(), width == 1);
            assert_eq!(text.retained_bytes(), charge);
            assert_eq!(text.view(), View::Utf16(&source));
            assert_eq!(text.get(n - 1), Some(unit));
            assert_eq!(text.get(n), None);
            assert_eq!(text.get(usize::MAX), None);
            assert_eq!(
                Flat::from_utf16(&source, budget(n - 1, charge)),
                Err(Error::Limit)
            );
            if charge != 0 {
                assert_eq!(
                    Flat::from_utf16(&source, budget(n, charge - 1)),
                    Err(Error::Limit)
                );
            }
        }
    }
}

#[test]
fn all_code_units_and_slices_inside_pairs_are_preserved() {
    let all: Vec<u16> = (0..=u16::MAX).collect();
    let text = Flat::from_utf16(&all, budget(all.len(), all.len() * 2)).unwrap();
    assert!(text.units().eq(all.iter().copied()));
    assert!(text.units().rev().eq(all.iter().rev().copied()));
    assert_eq!(text.units().len(), all.len());
    let source = [0xdc00, 0, 0xd83d, 0xde00, 0xd800, 0xffff];
    let tiny = Flat::from_utf16(&source, budget(source.len(), 0)).unwrap();
    assert_eq!(tiny.slice(2..3), Some(View::Utf16(&[0xd83d])));
    assert_eq!(tiny.slice(3..4), Some(View::Utf16(&[0xde00])));
    let end = 2;
    assert_eq!(tiny.slice(4..end), None);
    assert_eq!(tiny.slice(0..usize::MAX), None);
    assert_eq!(tiny.slice(7..7), None);
    assert_eq!(tiny.slice(6..6), Some(View::Utf16(&[])));
    assert_eq!(
        tiny.slice(1..5).unwrap().slice(1..3),
        Some(View::Utf16(&source[2..4]))
    );
    let rejoined = Flat::join(
        tiny.slice(0..3).unwrap(),
        tiny.slice(3..6).unwrap(),
        budget(6, 0),
    );
    assert_eq!(rejoined.unwrap(), tiny);
}

#[test]
fn hashing_equality_and_order_use_code_units_across_storage_widths() {
    for n in [0, 1, 11, 12, 22, 23, 256] {
        let bytes: Vec<u8> = (0..n).map(|v| v as u8).collect();
        let words: Vec<u16> = bytes.iter().copied().map(u16::from).collect();
        let limits = budget(n, 2 * n);
        let a = Flat::from_latin1(&bytes, limits).unwrap();
        let b = Flat::adopt_utf16(words.into_boxed_slice(), limits).unwrap();
        assert!(a.is_latin1() && !b.is_latin1());
        assert!(b.view().fits_latin1());
        assert_eq!(a, b);
        assert_eq!(a.cmp(&b), core::cmp::Ordering::Equal);
        assert_eq!(a.view(), b);
        assert_eq!(a, b.view());
        assert_eq!(hash(&a), hash(&b));
        assert_eq!(hash(a.view()), hash(b.view()));
        assert_eq!(hash(&a), hash(b.view()));
    }
    assert_ne!(View::Latin1(&[0]), View::Utf16(&[256]));
    assert_ne!(View::Latin1(&[0]), View::Utf16(&[0, 0]));
    assert!(View::Latin1(&[255]) < View::Utf16(&[256]));
    // UTF-16 code unit order differs from Unicode scalar value order here.
    assert!(View::Utf16(&[0xd800, 0xdc00]) < View::Utf16(&[0xe000]));
}

#[test]
fn adoption_and_borrowed_subranges_retain_the_supplied_allocation() {
    let bytes = vec![0x80u8; 80].into_boxed_slice();
    let first = bytes[15..].as_ptr();
    let text = Flat::adopt_latin1(bytes, budget(80, 80)).unwrap();
    let View::Latin1(slice) = text.slice(15..35).unwrap() else {
        panic!("unexpected width")
    };
    assert_eq!(slice.as_ptr(), first);
    let words = vec![0x80u16; 80].into_boxed_slice();
    let first = words[15..].as_ptr();
    let wide = Flat::adopt_utf16(words, budget(80, 160)).unwrap();
    let View::Utf16(slice) = wide.slice(15..35).unwrap() else {
        panic!("unexpected width")
    };
    assert_eq!(slice.as_ptr(), first);
    assert_eq!(wide.retained_bytes(), 160);
    let narrow = Flat::new(wide.view(), budget(80, 80)).unwrap();
    assert_eq!(narrow.retained_bytes(), 80);
    assert_eq!(narrow, wide);
    assert_eq!(
        Flat::adopt_utf16(vec![0; 80].into_boxed_slice(), budget(80, 159)),
        Err(Error::Limit)
    );
    assert_eq!(
        Flat::adopt_utf16(vec![0; 2].into_boxed_slice(), budget(1, 0)),
        Err(Error::Limit)
    );
    assert_eq!(
        Flat::adopt_latin1(vec![0; 80].into_boxed_slice(), budget(80, 79)),
        Err(Error::Limit)
    );
}

#[test]
fn chunked_construction_checks_total_length_and_promoted_width() {
    let parts = [
        View::Latin1(&[255; 10]),
        View::Utf16(&[]),
        View::Utf16(&[0; 12]),
        View::Latin1(&[128]),
        View::Utf16(&[0xd800]),
    ];
    let narrow = Flat::concat(&parts[..4], budget(23, 23)).unwrap();
    assert_eq!(narrow.retained_bytes(), 23);
    let expected: Vec<_> = parts.iter().flat_map(|v| v.units()).collect();
    let text = Flat::from_chunks(parts.into_iter(), budget(24, 48)).unwrap();
    assert_eq!(text.retained_bytes(), 48);
    assert_eq!(text.view(), View::Utf16(&expected));
    assert_eq!(Flat::concat(&parts, budget(23, 48)), Err(Error::Limit));
    assert_eq!(Flat::concat(&parts, budget(24, 47)), Err(Error::Limit));
    assert_eq!(
        Flat::join(narrow.view(), parts[4], budget(24, 48)),
        Ok(text)
    );
}

#[test]
fn shared_iterator_state_cannot_overrun_truncate_or_widen_a_reservation() {
    for (first, second) in [
        (View::Latin1(&[4]), View::Utf16(&[256])),
        (View::Latin1(&[4]), View::Latin1(&[1, 2])),
        (View::Utf16(&[256]), View::Latin1(&[])),
        (View::Latin1(&[1; 23]), View::Latin1(&[1; 24])),
        (View::Latin1(&[1; 23]), View::Utf16(&[256; 23])),
        (View::Utf16(&[256; 12]), View::Latin1(&[1; 11])),
    ] {
        let measured = Cell::new(false);
        let chunks = core::iter::once_with(|| {
            if measured.replace(true) {
                second
            } else {
                first
            }
        });
        assert_eq!(
            Flat::from_chunks(chunks, budget(24, 48)),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn views_borrow_both_inline_and_spilled_sequences_without_claiming_the_pool() {
    let limits = PoolLimits {
        live_spills: 2,
        max_len: 64,
        payload_bytes: 512,
        idle_slots: 1,
        empty_descriptors: 0,
    };
    let owned = with_pool::<u8, Direct<u8>, _>(limits, |pool| {
        let bytes = Inline::<u8, 4>::join(&[7; 31], &[8], pool).unwrap();
        let View::Latin1(slice) = View::from(&bytes) else {
            panic!("unexpected width")
        };
        assert_eq!(slice.as_ptr(), bytes.as_slice().as_ptr());
        let owned = Flat::new(View::from(&bytes), budget(32, 32)).unwrap();
        bytes.recycle(pool);
        assert_eq!(pool.active(), 0);
        owned
    })
    .unwrap();
    assert_eq!(owned.get(31), Some(8));
    with_pool::<u16, Compact<u16>, _>(limits, |pool| {
        let words = Inline::<u16, 4, Compact<u16>>::join(&[0xd800], &[0], pool).unwrap();
        assert_eq!(View::from(&words), View::Utf16(&[0xd800, 0]));
        assert_eq!(pool.active(), 0);
        words.recycle(pool);
    })
    .unwrap();
}
