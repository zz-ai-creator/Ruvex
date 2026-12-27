use ruvex_kernel::identity::{Error, with_domain};
use ruvex_text::{
    View::*,
    store::{Budget, Store},
};
use std::num::NonZeroU64;
const B: Budget = Budget {
    nodes: 4096,
    units_per_string: 131072,
    payload_bytes: 1 << 20,
    atoms: 512,
};

#[test]
fn slices_detach_or_share_the_original_base() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut t = Store::new(d, B, 9).unwrap();
        let s = t.insert(Latin1(&[42; 4096])).unwrap();
        let part = t.slice(s, 0..2048).unwrap();
        let view = t.slice(part, 512..1536).unwrap();
        let detached = t.slice(view, 15..80).unwrap();
        let tiny = t.slice(view, 0..10).unwrap();
        assert_eq!(t.payload_bytes(), 4096 + 65);
        assert_eq!(t.collect(&[view, detached, tiny]), Ok(1));
        assert_eq!(t.length(part), Err(Error::Invalid));
        assert_eq!(t.get(view, 1023), Ok(Some(42)));
        assert_eq!(t.get(view, 1024), Ok(None));
        assert_eq!(t.collect(&[tiny, detached]), Ok(2));
        assert_eq!(t.collect(&[part, tiny]), Err(Error::Invalid));
        assert_eq!(t.payload_bytes(), 65);
        assert_eq!(t.node_count(), 2);
        assert_eq!(t.slice(tiny, 0..11), Err(Error::Invalid));
        assert_eq!(t.collect(&[]), Ok(2));
        assert_eq!(t.payload_bytes(), 0);
    });
}
#[test]
fn hash_and_atoms_remain_equal_across_representations_and_sweeps() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut t = Store::new(d, B, 1).unwrap();
        let abc = t.atom(Latin1(b"abc")).unwrap();
        assert_eq!(t.atom(Utf16(&[97, 98, 99])), Ok(abc));
        for i in 0..511u16 {
            t.atom(Utf16(&[0xd800, i])).unwrap();
        }
        assert_eq!(t.atom(Latin1(b"abcd")), Err(Error::Limit));
        assert_eq!(t.atom(Latin1(b"abc")), Ok(abc));
        assert_eq!(t.collect(&[abc]), Ok(511));
        let a = t.insert(Latin1(&[0x80; 256])).unwrap();
        let b = t.insert(Utf16(&[0xd800, 0x26, 0xdfff])).unwrap();
        let pair = t.join(a, b).unwrap();
        let key = t.concat(&[a, b]).unwrap();
        assert_eq!(t.hash(pair), t.hash(key));
        assert_eq!(t.equal(pair, key), Ok(true));
        assert_eq!(t.intern(key), Ok(key));
        assert_eq!(t.intern(pair), Ok(key));
        assert_eq!(t.get(pair, 256), Ok(Some(0xd800)));
        let s = t.slice(pair, 255..258).unwrap();
        assert_eq!(t.view(s), Ok(Some(Utf16(&[128, 0xd800, 38]))));
        let mut foreign = Store::new(d, B, 1).unwrap();
        let other = foreign.atom(Latin1(b"abc")).unwrap();
        assert_eq!(t.collect(&[pair, other]), Err(Error::Invalid));
        assert_eq!(t.collect(&[pair, abc]), Ok(2));
        assert_eq!(t.atom_count(), 1);
        assert_eq!(t.view(pair), Ok(None));
        assert_eq!(t.intern(pair), Ok(pair));
        assert_eq!(t.depth(pair), Ok(0));
        assert_eq!(t.collect(&[pair]), Ok(3));
        assert_eq!(t.atom_count(), 1);
        assert_eq!(t.flatten(pair).unwrap().len(), 259);
        assert_eq!(t.hash(abc), Err(Error::Invalid));
    });
}

#[test]
fn bounded_joins_survive_deep_append_and_shared_children() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut t = Store::new(d, B, 0).unwrap();
        let unit = t.insert(Utf16(&[0xd800, 255])).unwrap();
        let mut a = unit;
        for step in 1..=1000 {
            a = t.join(a, unit).unwrap();
            assert!(t.depth(a).unwrap() <= 24);
            if step % 43 == 0 {
                t.collect(&[a, unit]).unwrap();
            }
        }
        let pair = t.join(a, a).unwrap();
        let expected = [0xd800, 255].repeat(2002);
        let before = t.hash(pair).unwrap();
        assert_eq!(t.flatten(pair), Ok(Utf16(&expected)));
        assert_eq!(t.hash(pair), Ok(before));
        t.collect(&[pair]).unwrap();
        assert_eq!(t.node_count(), 1);
        assert_eq!(t.payload_bytes(), expected.len() * 2);
    });
}

#[test]
fn failed_flatten_does_not_detach_children() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut t = Store::new(
            d,
            Budget {
                payload_bytes: 64,
                ..B
            },
            3,
        )
        .unwrap();
        let f = t.insert(Latin1(&[33; 64])).unwrap();
        let r = t.join(f, f).unwrap();
        assert_eq!(t.flatten(r), Err(Error::Limit));
        assert_eq!(t.intern(r), Err(Error::Limit));
        assert_eq!(t.payload_bytes(), 64);
        assert_eq!(t.collect(&[r]), Ok(0));
        assert_eq!(t.get(r, 99), Ok(Some(33)));
        assert_eq!(t.atom_count(), 0);
    });
}

#[test]
fn slicing_shared_subtrees_only_reads_the_selected_leaves() {
    with_domain(NonZeroU64::MIN, |d| {
        let size = 23usize << 24;
        let mut store = Store::new(
            d,
            Budget {
                nodes: 40,
                units_per_string: size,
                payload_bytes: 23,
                atoms: 0,
            },
            3,
        )
        .unwrap();
        let pattern = b"abcdefghijklmnopqrstuvw";
        let mut repeated = store.insert(Latin1(pattern)).unwrap();
        for _ in 0..24 {
            repeated = store.join(repeated, repeated).unwrap();
        }
        assert_eq!(store.depth(repeated), Ok(24));
        for (range, expected) in [
            (0..1, "a"),
            (size - 1..size, "w"),
            (size / 2 - 2..size / 2 + 2, "vwab"),
            (size..size, ""),
        ] {
            let piece = store.slice(repeated, range).unwrap();
            assert_eq!(store.view(piece), Ok(Some(Latin1(expected.as_bytes()))));
        }
        assert_eq!(store.payload_bytes(), 23);
    })
}
