use core::cell::Cell;
use ruvex_text::{Error, Flat, Limits, TINY_LATIN1, TINY_UTF16, View};

fn exact(words: &[u16]) -> Limits {
    let n = words.len();
    let wide = words.iter().any(|&word| word > 255);
    let payload_bytes = if wide && n > TINY_UTF16 {
        n * 2
    } else if !wide && n > TINY_LATIN1 {
        n
    } else {
        0
    };
    Limits {
        max_len: n,
        payload_bytes,
    }
}

#[test]
fn alternating_chunks_preserve_mixed_width_units_at_exact_budgets() {
    let bytes: Vec<_> = (0u8..=255).collect();
    let words: Vec<_> = bytes.iter().copied().map(u16::from).collect();
    for n in [
        0, 1, 7, 8, 9, 11, 12, 15, 16, 17, 22, 23, 31, 32, 33, 129, 256,
    ] {
        for split in 0..=n {
            let left = View::Latin1(&bytes[..split]);
            for middle in [&[][..], &[0x00ff][..], &[0xd800, 0x0000, 0xdc00][..]] {
                let parts = [
                    left,
                    View::Utf16(&[]),
                    View::Utf16(middle),
                    View::Latin1(&[]),
                    View::Utf16(&words[split..n]),
                    left,
                ];
                let expected =
                    [&words[..split], middle, &words[split..n], &words[..split]].concat();
                let limits = exact(&expected);
                let text = Flat::from_chunks(parts.iter().copied(), limits).unwrap();
                assert_eq!(text.retained_bytes(), limits.payload_bytes);
                assert_eq!(text.view(), View::Utf16(&expected));
                assert_eq!(text, Flat::from_utf16(&expected, limits).unwrap());
                assert_eq!(text.is_latin1(), middle.iter().all(|&unit| unit <= 255));
                assert_eq!(text.get(text.len()), None);
                assert_eq!(text.get(usize::MAX), None);
                for (i, &unit) in expected.iter().enumerate() {
                    assert_eq!(text.get(i), Some(unit));
                }
                if limits.payload_bytes != 0 {
                    let short = Limits {
                        payload_bytes: limits.payload_bytes - 1,
                        ..limits
                    };
                    assert_eq!(Flat::concat(&parts, short), Err(Error::Limit));
                }
            }
        }
    }
}

#[test]
fn any_high_byte_blocks_narrowing_in_a_bulk_segment_or_its_tail() {
    for n in 1..=65 {
        let mut words = vec![255u16; n];
        assert!(View::Utf16(&words).fits_latin1());
        for i in 0..n {
            for wide in [256, 0x8000, 0xffff] {
                words[i] = wide;
                assert!(!View::Utf16(&words).fits_latin1());
                let flat = Flat::from_utf16(&words, exact(&words)).unwrap();
                assert!(!flat.is_latin1());
                assert_eq!(flat.get(i), Some(wide));
            }
            words[i] = 255;
        }
    }
}

#[test]
fn mixed_order_matches_unsigned_utf16_lexicographic_order() {
    let bytes: Vec<_> = (0u8..=255).rev().collect();
    let words: Vec<_> = bytes.iter().copied().map(u16::from).collect();
    for n in [0, 1, 7, 8, 11, 12, 16, 22, 23, 32, 127, 255, 256] {
        for i in 0..=n {
            let prefix = View::Latin1(&bytes[..i]);
            let whole = View::Utf16(&words[..n]);
            assert_eq!(prefix.cmp(&whole), i.cmp(&n));
            assert_eq!(whole.cmp(&prefix), n.cmp(&i));
            if i == n {
                continue;
            }
            let mut changed = words[..n].to_vec();
            for unit in [0, 0xff, 0x100, 0xd800, 0xffff] {
                changed[i] = unit;
                let left = View::Latin1(&bytes[..n]);
                let right = View::Utf16(&changed);
                let order = words[..n].cmp(&changed);
                assert_eq!(left.cmp(&right), order);
                assert_eq!(right.cmp(&left), order.reverse());
                assert_eq!(left == right, order.is_eq());
                assert_eq!(whole.cmp(&right), order);
            }
        }
    }
}

#[test]
fn changed_chunks_fail_before_overrun_or_publication_even_after_a_valid_prefix() {
    for prefix in [&[7u8; 5][..], &[7u8; 48][..]] {
        for next in [
            View::Utf16(&[1, 256, 2]),
            View::Latin1(&[1, 2]),
            View::Latin1(&[1, 2, 3, 4]),
        ] {
            let first = Cell::new(true);
            let chunks =
                core::iter::once(View::Latin1(prefix)).chain(core::iter::once_with(|| {
                    if first.replace(false) {
                        View::Utf16(&[1, 2, 3])
                    } else {
                        next
                    }
                }));
            let n = prefix.len() + 3;
            let limits = Limits {
                max_len: n,
                payload_bytes: n,
            };
            assert_eq!(Flat::from_chunks(chunks, limits), Err(Error::Invalid));
            let valid = Flat::join(View::Latin1(prefix), View::Utf16(&[1, 2, 3]), limits).unwrap();
            assert_eq!(valid.get(n - 1), Some(3));
        }
    }
}

#[test]
fn mixed_order_preserves_first_difference_and_prefixes() {
    use ruvex_text::View;
    let bytes: [u8; 97] = core::array::from_fn(|i| (i * 131) as u8);
    let expected = bytes.map(u16::from);
    for n in 0..=bytes.len() {
        let a = View::Latin1(&bytes[..n]);
        for m in [n.saturating_sub(1), n, (n + 1).min(bytes.len())] {
            let mut words = expected;
            for i in 0..=m {
                if i < m {
                    words[i] = [0, 255, 256, 0xd800, 0xdc00, 0xffff][i % 6];
                }
                let b = View::Utf16(&words[..m]);
                let order = expected[..n].cmp(&words[..m]);
                assert_eq!(a.cmp(&b), order);
                assert_eq!(b.cmp(&a), order.reverse());
                assert_eq!(a == b, order.is_eq());
                words = expected;
            }
        }
    }
}

#[test]
fn wide_order_uses_unsigned_code_units_at_every_block_offset() {
    use ruvex_text::View;
    let a: [u16; 81] = core::array::from_fn(|i| [0, 0xff, 0x100, 0xd800, 0xffff][i % 5]);
    for n in 0..=a.len() {
        for m in [n.saturating_sub(1), n, (n + 1).min(a.len())] {
            for i in 0..=m {
                let mut b = a;
                if i < m {
                    b[i] = b[i].wrapping_add(1);
                    if i + 1 < m {
                        b[i + 1] = !a[i + 1];
                    }
                }
                let x = View::Utf16(&a[..n]);
                let y = View::Utf16(&b[..m]);
                let order = a[..n].cmp(&b[..m]);
                assert_eq!(x.cmp(&y), order);
                assert_eq!(y.cmp(&x), order.reverse());
                assert_eq!(x == y, order.is_eq());
            }
        }
    }
}

#[test]
fn latin_order_matches_slices_for_overlapping_blocks_and_prefixes() {
    use ruvex_text::View;
    let a: [u8; 41] = core::array::from_fn(|i| (i * 197) as u8);
    for n in 0..=a.len() {
        for m in 0..=a.len() {
            for i in 0..=m {
                let mut b = a;
                if i < m {
                    b[i] ^= 0x80;
                    if i + 1 < m {
                        b[i + 1] = !b[i + 1];
                    }
                }
                let x = View::Latin1(&a[..n]);
                let y = View::Latin1(&b[..m]);
                let order = a[..n].cmp(&b[..m]);
                assert_eq!(x.cmp(&y), order);
                assert_eq!(y.cmp(&x), order.reverse());
                assert_eq!(x == y, order.is_eq());
            }
        }
    }
}
