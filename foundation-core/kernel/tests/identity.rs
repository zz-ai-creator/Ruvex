use ruvex_kernel::identity::{Error, SLOTS, with_domain};
use std::num::NonZeroU64;
#[test]
fn rollover_preserves_old_tickets_and_never_wraps() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut a = d.heap(1).unwrap();
        let first = a.insert(0u64).unwrap();
        let old = a.export(first).unwrap();
        let mut k = first;
        assert_eq!(a.rekey_empty(d), Err(Error::Invalid));
        for i in 1..u16::MAX {
            k = a.renew(k, u64::from(i)).unwrap();
        }
        assert_eq!(a.renew(k, 33), Err(Error::Limit));
        assert_eq!(a.renew(first, 44), Err(Error::Invalid));
        assert_eq!(a.get(k), Some(&65534));
        assert_eq!(a.import(&old), None);
        let last = a.export(k).unwrap();
        assert_eq!(a.get_many([first, k]), None);
        assert_eq!(a.get_many([k, k]), Some([&65534, &65534]));
        assert_eq!(a.remove(k), Some(65534));
        assert_eq!(a.retired(), 1);
        assert!(!a.can_insert());
        a.rekey_empty(d).unwrap();
        let fresh = a.insert(88).unwrap();
        assert_ne!(first, fresh);
        assert_eq!(a.import(&old), None);
        assert_eq!(a.import(&last), None);
        assert_eq!(a.get(first), None);
        assert_eq!(a.get(fresh), Some(&88));
    });
}
#[test]
fn full_page_plus_one() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut p = d.pages(SLOTS + 1).unwrap();
        let first = p.try_insert(0u32).unwrap();
        for j in 1..SLOTS {
            p.try_insert(j).unwrap();
        }
        let last = p.try_insert(SLOTS).unwrap();
        assert_eq!(p.len(), SLOTS as usize + 1);
        assert_eq!(p.get(last), Some(&SLOTS));
        let ticket = p.export(last).unwrap();
        assert_eq!(p.import(&ticket), Some(last));
        assert_eq!(p.try_insert(42), Err((Error::Limit, 42)));
        assert_eq!(p.remove(first), Some(0));
        assert_eq!(p.remove(last), Some(SLOTS));
        let a = p.try_insert(23).unwrap();
        assert_eq!(p.import(&ticket), None);
        *p.get_mut(a).unwrap() = 42;
        assert_eq!(p.get(a), Some(&42));
        assert_eq!(p.get(first), None);
        assert_eq!(p.get(last), None);
        assert_eq!(p.iter().count(), SLOTS as usize);
    });
}
#[test]
fn move_only_rows_and_failed_inserts_return_ownership() {
    struct Item<'a>(&'a std::cell::Cell<u32>);
    impl Drop for Item<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1)
        }
    }
    let removed = std::cell::Cell::new(0);
    with_domain(NonZeroU64::MIN, |d| {
        let mut h = d.heap(1).unwrap();
        let x = h.insert(Item(&removed)).unwrap();
        let (e, b) = h.try_insert(Item(&removed)).err().unwrap();
        assert_eq!(e, Error::Limit);
        let a = h.remove(x).unwrap();
        assert_eq!(removed.get(), 0);
        drop(a);
        h.insert(b).unwrap();
        assert_eq!(removed.get(), 1);
    });
    assert_eq!(removed.get(), 2);
}
