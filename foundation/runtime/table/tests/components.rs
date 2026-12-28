use ruvex_table::{Bitmap, Cache, GrowError, compact};
#[test]
fn wrapped_positions() {
    assert_eq!(compact::capacity(usize::MAX), None);
    assert!(compact::build::<u8>(256, 512, |_| 0).is_err());
    assert!(compact::build::<u16>(8, 8, |_| 0).is_err());
    let keys = [8, 3, 9];
    let table = compact::build::<u8>(3, 8, |_| 7).unwrap();
    assert_eq!(compact::find(&table, &keys, &9, 7), Some(2));
    assert_eq!(compact::find(&table, &keys[..2], &9, 7), None);
    assert_eq!(compact::find(&[1u8; 8], &keys, &3, 0), None);
}
#[test]
fn bitmap_reference() {
    for n in [0, 1, 63, 64, 65, 129, 1001] {
        let mut b = Bitmap::new(n).unwrap();
        let mut v = vec![false; n];
        for i in (0..n).rev() {
            for value in [true, false, i % 3 == 0] {
                assert_eq!(b.set(i, value), Ok(v[i]));
                v[i] = value;
                assert_eq!(b.contains(i), v[i])
            }
        }
        assert_eq!(b.set(n, true), Err(GrowError::Invalid));
        assert!(!b.contains(usize::MAX));
        assert!(b.ones().eq((0..n).filter(|&i| v[i])));
        b.clear();
        assert_eq!(b.ones().next(), None);
    }
}
#[test]
fn cache_collision_and_ownership() {
    use std::rc::Rc;
    assert!(Cache::<i32, i32>::new(3).is_err());
    let mut c = Cache::new(2).unwrap();
    let a = Rc::new(1);
    c.insert(3, "first", 3, a.clone());
    assert_eq!(c.get(3, &"first", 3), Some(&a));
    assert!(c.get(3, &"first", 4).is_none());
    assert!(c.get(5, &"second", 3).is_none());
    assert!(c.invalidate(5, &"second").is_none());
    assert_eq!(c.insert(5, "second", 3, Rc::new(2)), Some(a.clone()));
    assert_eq!(Rc::strong_count(&a), 1);
    assert_eq!(c.invalidate(5, &"second"), Some(Rc::new(2)));
    c.insert(3, "first", 4, a.clone());
    c.clear();
    assert_eq!(Rc::strong_count(&a), 1);
}
