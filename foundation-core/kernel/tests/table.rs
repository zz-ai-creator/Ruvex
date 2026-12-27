use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Error, SLOTS, with_domain},
    object::Key,
};

#[test]
fn ranges_are_disjoint_and_never_reissued() {
    with_domain(NonZeroU64::MIN, |d| {
        let before = d.remaining_owners();
        assert!(matches!(d.table::<u32>(SLOTS + 1), Err(Error::Limit)));
        assert_eq!(d.remaining_owners(), before);
        let mut low = d.heap(1).unwrap();
        let old = low.insert(1).unwrap();
        low.remove(old);
        let replaced = low.insert(2).unwrap();
        let mut table = d.table(257).unwrap();
        assert!(table.is_empty());
        let ids: Vec<_> = (0..257)
            .map(|n| table.insert(n * 17 + 3).unwrap())
            .collect();
        assert_eq!(table.insert(99), Err(Error::Limit));
        assert_eq!(table.len(), 257);
        let mut high = d.table(1).unwrap();
        let other = high.insert(1).unwrap();
        for id in [old, replaced, other] {
            assert_eq!(table.get(id), None);
            assert_eq!(Key::atom(id).table_value(&table), None);
        }
        for (n, id) in ids.iter().copied().enumerate() {
            assert_eq!(
                Key::atom(id).table_value(&table),
                Some(&(n as u32 * 17 + 3))
            );
            assert_eq!(Key::symbol(id).table_value(&table), None);
            assert_eq!(high.get(id), None);
            assert_eq!(low.get(id), None);
        }
        drop(table);
        let mut next = d.table(1).unwrap();
        next.insert(9).unwrap();
        assert_eq!(next.get(ids[0]), None);
    });
}

#[test]
fn full_width_zero_sized_table_and_last_owner() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut empty = d.table(0).unwrap();
        assert_eq!(empty.insert(()), Err(Error::Limit));
        while d.remaining_owners() > 1 {
            d.table::<()>(0).unwrap();
        }
        let mut t = d.table(SLOTS).unwrap();
        let first = t.insert(()).unwrap();
        for _ in 1..SLOTS - 1 {
            t.insert(()).unwrap();
        }
        let last = t.insert(()).unwrap();
        assert_ne!(first, last);
        assert_eq!(t.get(last), Some(&()));
        assert_eq!(Key::symbol(last).table_value(&t), None);
        assert_eq!(t.retained_bytes(), 0);
        assert_eq!(t.insert(()), Err(Error::Limit));
        assert!(matches!(d.table::<()>(1), Err(Error::Limit)));
    });
}
