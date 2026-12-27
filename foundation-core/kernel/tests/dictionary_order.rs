use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::with_domain,
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Packed, Scalar},
};

#[test]
fn every_deletion_order_survives_moving_all_slots_and_reusing_the_last_one() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(6).unwrap();
        let keys: Vec<_> = (0..6)
            .map(|i| {
                let id = names.insert(i).unwrap();
                if i % 2 == 0 {
                    Key::symbol(id)
                } else {
                    Key::atom(id)
                }
            })
            .collect();
        let limits = Limits {
            objects: 2,
            properties: 12,
            escapes: 0,
        };
        let mut store = Dictionary::<Packed>::new(d, limits).unwrap();
        // Mixed-radix selection visits each permutation exactly once.
        for mut permutation in 0..(1..=keys.len()).product::<usize>() {
            let prefix = store.create().unwrap();
            let row = store.create().unwrap();
            for receiver in [prefix, row] {
                for &key in &keys {
                    store.set(receiver, key, key.as_scalar()).unwrap();
                }
            }
            store.remove(prefix).unwrap();
            assert_eq!(store.compact(), keys.len());

            let mut order = keys.clone();
            while !order.is_empty() {
                {
                    let fields = store.fields(row).unwrap();
                    let mut entries = fields.entries();
                    for (i, &key) in order.iter().enumerate() {
                        let item = (key, key.as_scalar());
                        assert_eq!(entries.len(), order.len() - i);
                        assert_eq!(entries.next(), Some(Ok(item)));
                        assert_eq!(fields.entry_at(i), Ok(Some(item)));
                    }
                    assert_eq!(entries.next(), None);
                }
                let at = permutation % order.len();
                permutation /= order.len();
                assert_eq!(store.delete(row, order.remove(at)), Ok(true));
                assert_eq!(store.compact(), 1);
                let mut expected = order.iter();
                store
                    .linearize()
                    .try_for_each(row, |key, value| {
                        assert_eq!(expected.next(), Some(&key));
                        assert_eq!(value, key.as_scalar());
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(expected.next(), None);
            }
            store.set(row, keys[0], Scalar::Null).unwrap();
            assert!(store.keys(row).unwrap().eq([keys[0]]));
            store.remove(row).unwrap();
            assert_eq!(store.compact(), 1);
        }
    });
}
