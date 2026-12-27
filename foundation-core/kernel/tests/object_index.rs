use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Error, with_domain},
    object::{Key, Limits, Objects},
    value::{Mixed, Packed, Scalar},
};

#[test]
fn shared_large_shape_survives_deletion_reinsertion_and_key_family_changes() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(140).unwrap();
        let mut other = d.heap(140).unwrap();
        let mut keys = Vec::new();
        let mut absent = Vec::new();
        for _ in 0..128 {
            let id = atoms.insert(()).unwrap();
            let other_id = other.insert(()).unwrap();
            keys.extend([Key::atom(id), Key::symbol(id)]);
            absent.extend([Key::atom(other_id), Key::symbol(other_id)]);
        }
        let n = keys.len() as u32;
        let limits = Limits {
            objects: 2,
            shapes: 1 + n + 2,
            shape_keys: n * (n + 1) / 2 + 2 * n - 1,
            properties: 2 * n,
            escapes: 0,
        };
        let mut store = Objects::<Mixed>::new(d, limits).unwrap();
        let x = store.create().unwrap();
        let y = store.create().unwrap();
        for (i, &key) in keys.iter().enumerate() {
            store.set(x, key, Scalar::Number(i as f64)).unwrap();
            store.set(y, key, Scalar::Undefined).unwrap();
            assert_eq!(store.shape(x), store.shape(y));
        }
        assert_eq!(store.shape_count(), n as usize + 1);
        let old_shape = store.shape(x).unwrap();
        let removed = keys[63];
        for object in [x, y] {
            assert!(store.delete(object, removed).unwrap());
            assert_eq!(store.get(object, removed), Ok(None));
            store.set(object, removed, Scalar::Null).unwrap();
        }
        for object in [x, y] {
            let entries = store.fields(object).unwrap();
            let mut iter = entries.entries();
            assert_eq!(iter.len(), n as usize);
            for &key in store.keys(object).unwrap() {
                assert_eq!(
                    iter.next(),
                    Some(Ok((key, store.get(object, key).unwrap().unwrap())))
                );
            }
            assert_eq!(iter.next(), None);
        }
        assert_ne!(store.shape(x).unwrap(), old_shape);
        assert_eq!(store.shape(x), store.shape(y));
        assert_eq!(store.shape_count(), limits.shapes as usize);
        assert_eq!(store.shape_key_count(), limits.shape_keys as usize);
        for (i, &key) in keys.iter().enumerate() {
            let expected = if key == removed {
                Scalar::Null
            } else {
                Scalar::Number(i as f64)
            };
            assert_eq!(store.get(x, key), Ok(Some(expected)));
            assert_eq!(store.get(x, absent[i]), Ok(None));
        }
        keys.remove(63);
        keys.push(removed);
        assert_eq!(store.keys(x).unwrap(), keys);
        assert_eq!(store.own_keys(x).unwrap().last(), Some(removed));
        let shape = store.shape(x).unwrap();
        assert_eq!(store.delete(x, keys[30]), Err(Error::Limit));
        assert_eq!(store.shape(x).unwrap(), shape);
        assert_eq!(store.keys(x).unwrap(), keys);
    });
}

#[test]
fn failed_value_reservation_does_not_publish_a_partially_indexed_shape() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(2).unwrap();
        let slot = names.insert(()).unwrap();
        let key = Key::atom(slot);
        let symbol = Key::symbol(slot);
        let mut store = Objects::<Packed>::new(
            d,
            Limits {
                objects: 1,
                shapes: 3,
                shape_keys: 3,
                properties: 2,
                escapes: 0,
            },
        )
        .unwrap();
        let id = store.create().unwrap();
        store.set(id, key, Scalar::Bool(true)).unwrap();
        let old = store.shape(id).unwrap();
        let value = Scalar::Number(f64::from_bits(u64::MAX));
        assert_eq!(store.set(id, symbol, value), Err(Error::Limit));
        assert_eq!(store.shape(id).unwrap(), old);
        assert_eq!(store.shape_key_count(), 1);
        assert_eq!(store.get(id, symbol), Ok(None));
        assert_eq!(store.get(id, key), Ok(Some(Scalar::Bool(true))));
        store.set(id, symbol, Scalar::Null).unwrap();
        assert_eq!(store.get(id, symbol), Ok(Some(Scalar::Null)));
        assert_eq!(store.keys(id).unwrap(), [key, symbol]);
        names.remove(slot).unwrap();
        let replacement = names.insert(()).unwrap();
        assert_eq!(store.get(id, Key::atom(replacement)), Ok(None));
        assert_eq!(store.get(id, Key::symbol(replacement)), Ok(None));
    });
}
