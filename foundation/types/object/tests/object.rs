use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, SLOTS, with_domain};
use ruvex_object::{Key, Limits, Objects, Root};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

fn limits() -> Limits {
    Limits {
        objects: 4,
        shapes: 64,
        shape_keys: 128,
        properties: 32,
        escapes: 1,
    }
}

fn sharing<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(2).unwrap();
    let a = names.insert('a').unwrap();
    let b = names.insert('b').unwrap();
    let keys = [Key::symbol(a), Key::atom(b), Key::atom(a), Key::symbol(b)];
    let mut store = Objects::<L>::new(d, limits()).unwrap();
    let initial = store.retained_bytes();
    let x = store.create().unwrap();
    let y = store.create().unwrap();
    let z = store.create().unwrap();
    assert!(store.fields(x).unwrap().get_ref(keys[1]).unwrap().is_none());
    assert_eq!(store.shape(x), store.shape(y));
    for (i, &key) in keys.iter().enumerate() {
        store.set(x, key, Scalar::Number(i as f64)).unwrap();
    }
    let field = store.fields(x).unwrap().get_ref(keys[1]).unwrap().unwrap();
    let (name, value) = field.atom(&names).unwrap();
    assert_eq!((*name, value.number().unwrap()), ('b', Some(1.0)));
    assert!(
        store
            .fields(x)
            .unwrap()
            .get_ref(keys[0])
            .unwrap()
            .unwrap()
            .atom(&names)
            .is_err()
    );
    assert_eq!((store.shape_count(), store.shape_key_count()), (5, 10));
    for key in keys {
        store.set(y, key, Scalar::Undefined).unwrap();
    }
    assert_eq!((store.shape_count(), store.shape_key_count()), (5, 10));
    assert_eq!(store.shape(x), store.shape(y));
    assert_eq!(store.keys(x).unwrap(), keys);
    assert_eq!(
        store.own_keys(x).unwrap().collect::<Vec<_>>(),
        [keys[1], keys[2], keys[0], keys[3]]
    );
    for &i in &[0, 2, 3] {
        store.set(z, keys[i], Scalar::Null).unwrap();
    }
    let before = store.shape_count();
    store.set(x, keys[1], Scalar::Bool(true)).unwrap();
    assert_eq!(store.shape(x), store.shape(y));
    assert_eq!(store.get(y, keys[1]).unwrap(), Some(Scalar::Undefined));
    assert_eq!(store.get(z, keys[1]).unwrap(), None);
    assert!(store.delete(x, keys[1]).unwrap());
    assert!(!store.delete(x, keys[1]).unwrap());
    assert_eq!(store.shape(x), store.shape(z));
    assert_eq!(store.shape_count(), before);
    assert_eq!(store.get(x, keys[2]).unwrap(), Some(Scalar::Number(2.0)));
    store.set(x, keys[1], Scalar::Null).unwrap();
    assert_ne!(store.shape(x), store.shape(y));
    assert_eq!(store.keys(x).unwrap(), [keys[0], keys[2], keys[3], keys[1]]);
    assert_eq!(
        store.own_keys(x).unwrap().collect::<Vec<_>>(),
        [keys[2], keys[1], keys[0], keys[3]]
    );
    assert!(store.retained_bytes() > initial);
    assert_eq!(store.property_count(), 11);
    store.remove(x).unwrap();
    store.remove(y).unwrap();
    store.remove(z).unwrap();
    assert!(store.is_empty());
    assert_eq!(store.property_count(), 0);
}

#[test]
fn shared_transitions_preserve_values_and_both_key_orders() {
    with_domain(NonZeroU64::MIN, |d| {
        sharing::<Wide>(d);
        sharing::<Mixed>(d);
        sharing::<Packed>(d);
    })
}

#[test]
fn owner_generation_and_key_kind_are_independent() {
    with_domain(NonZeroU64::MIN, |d| {
        let budget = Limits {
            objects: 1,
            ..limits()
        };
        let mut first = Objects::<Wide>::new(d, budget).unwrap();
        let mut second = Objects::<Wide>::new(d, budget).unwrap();
        let old = first.create().unwrap();
        let other = second.create().unwrap();
        assert_eq!(first.create(), Err(Error::Limit));
        assert_ne!(first.shape(old).unwrap(), second.shape(other).unwrap());
        first.remove(old).unwrap();
        let current = first.create().unwrap();
        assert_ne!(old, current);
        let mut names = d.heap(1).unwrap();
        let original = names.insert(0).unwrap();
        let key = Key::atom(original);
        for invalid in [old, other, original] {
            assert_eq!(first.get(invalid, key), Err(Error::Invalid));
            assert_eq!(first.set(invalid, key, Scalar::Null), Err(Error::Invalid));
            assert_eq!(first.shape(invalid), Err(Error::Invalid));
            assert_eq!(first.delete(invalid, key), Err(Error::Invalid));
            assert_eq!(first.remove(invalid), Err(Error::Invalid));
        }
        first.set(current, key, Scalar::Bool(true)).unwrap();
        assert_eq!(first.get(current, Key::symbol(original)).unwrap(), None);
        // A later generation must never match the same owner's old slot.
        names.remove(original).unwrap();
        let next = names.insert(1).unwrap();
        assert_eq!(first.get(current, Key::atom(next)).unwrap(), None);
        assert_eq!(first.len(), 1);
        assert_eq!(first.property_count(), 1);
    })
}

#[test]
fn shape_limits_apply_only_to_new_layouts_and_failed_deletes_are_atomic() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(2).unwrap();
        let a = Key::atom(names.insert('a').unwrap());
        let b = Key::atom(names.insert('b').unwrap());
        for budget in [
            Limits {
                shapes: 3,
                ..limits()
            },
            Limits {
                shape_keys: 3,
                ..limits()
            },
        ] {
            let mut store = Objects::<Wide>::new(d, budget).unwrap();
            for _ in 0..2 {
                let x = store.create().unwrap();
                store.set(x, a, Scalar::Null).unwrap();
                store.set(x, b, Scalar::Bool(true)).unwrap();
                let full = store.shape(x).unwrap();
                assert_eq!(store.delete(x, a), Err(Error::Limit));
                assert_eq!(store.shape(x).unwrap(), full);
                assert_eq!(store.keys(x).unwrap(), [a, b]);
                assert_eq!(store.get(x, a).unwrap(), Some(Scalar::Null));
                assert!(store.delete(x, b).unwrap());
                store.set(x, b, Scalar::Bool(false)).unwrap();
                assert_eq!(store.shape(x).unwrap(), full);
            }
            assert_eq!(
                (
                    store.shape_count(),
                    store.shape_key_count(),
                    store.property_count()
                ),
                (3, 3, 4)
            );
        }
    })
}

#[test]
fn invalid_and_empty_budgets_and_reclaimed_capacity() {
    with_domain(NonZeroU64::MIN, |d| {
        for bad in [
            Limits {
                shapes: 0,
                ..limits()
            },
            Limits {
                objects: SLOTS + 1,
                ..limits()
            },
            Limits {
                escapes: SLOTS + 1,
                ..limits()
            },
        ] {
            assert!(matches!(Objects::<Wide>::new(d, bad), Err(Error::Limit)));
        }
        let mut names = d.heap(1).unwrap();
        let k = Key::atom(names.insert(()).unwrap());
        for cap in [0, 1] {
            let mut store = Objects::<Mixed>::new(
                d,
                Limits {
                    properties: cap,
                    ..limits()
                },
            )
            .unwrap();
            let x = store.create().unwrap();
            let y = store.create().unwrap();
            if cap == 1 {
                store.set(x, k, Scalar::Undefined).unwrap();
                store.set(x, k, Scalar::Object(y)).unwrap();
            }
            let root = store.shape(y).unwrap();
            assert_eq!(store.set(y, k, Scalar::Bool(true)), Err(Error::Limit));
            assert_eq!(store.shape(y).unwrap(), root);
            store.remove(x).unwrap();
            assert_eq!(store.property_count(), 0);
            if cap == 1 {
                store.set(y, k, Scalar::Null).unwrap();
                assert_eq!(store.get(y, k).unwrap(), Some(Scalar::Null));
            }
        }
    })
}

fn escapes<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(2).unwrap();
    let a = Key::atom(names.insert(0).unwrap());
    let b = Key::atom(names.insert(1).unwrap());
    let mut store = Objects::<L>::new(d, limits()).unwrap();
    let x = store.create().unwrap();
    let y = store.create().unwrap();
    let nan = Scalar::Number(f64::from_bits(u64::MAX));
    store.set(x, a, nan).unwrap();
    store.set(y, a, Scalar::Bool(true)).unwrap();
    let shape = store.shape(x).unwrap();
    assert_eq!(store.set(x, b, nan), Err(Error::Limit));
    assert_eq!(store.set(y, a, nan), Err(Error::Limit));
    assert_eq!(store.get(y, a).unwrap(), Some(Scalar::Bool(true)));
    assert_eq!(store.get(x, b).unwrap(), None);
    assert_eq!(store.shape(x).unwrap(), shape);
    assert_eq!(
        (
            store.shape_count(),
            store.shape_key_count(),
            store.property_count()
        ),
        (2, 1, 2)
    );
    assert_eq!(store.escapes(), 1);
    assert!(matches!(store.get(x, a).unwrap(), Some(Scalar::Number(n)) if n.to_bits() == u64::MAX));
    assert!(store.delete(x, a).unwrap());
    assert_eq!(store.escapes(), 0);
    store.set(y, b, nan).unwrap();
    assert_eq!(store.escapes(), 1);
    store.remove(y).unwrap();
    assert_eq!((store.escapes(), store.property_count()), (0, 0));
}

#[test]
fn a_failed_escape_acquisition_never_publishes_a_shape_or_overwrites_a_value() {
    with_domain(NonZeroU64::MIN, |d| {
        escapes::<Packed>(d);
        escapes::<Mixed>(d);
    })
}

#[test]
fn even_inactive_shapes_retain_their_keys_but_cleared_cells_release_references() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(2).unwrap();
        let text = names.insert(7).unwrap();
        let a = Key::atom(text);
        let s = Key::symbol(names.insert(8).unwrap());
        let mut store = Objects::<Packed>::new(d, limits()).unwrap();
        let x = store.create().unwrap();
        let y = store.create().unwrap();
        store.set(x, a, Scalar::Object(y)).unwrap();
        store.set(x, s, Scalar::String(text)).unwrap();
        let mut roots = Vec::new();
        assert_eq!(store.visit_roots(|r| roots.push(r)).unwrap(), 5);
        assert_eq!(
            roots,
            [
                Root::Key(a),
                Root::Key(a),
                Root::Key(s),
                Root::Value(Scalar::Object(y)),
                Root::Value(Scalar::String(text)),
            ]
        );
        store.remove(x).unwrap();
        store.remove(y).unwrap();
        roots.clear();
        assert_eq!(store.visit_roots(|r| roots.push(r)).unwrap(), 3);
        assert_eq!(roots, [Root::Key(a), Root::Key(a), Root::Key(s)]);
    })
}

fn differential<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(5).unwrap();
    let keys = [0, 1, 2, 3, 4].map(|i| {
        let id = names.insert(i).unwrap();
        if i < 3 {
            Key::atom(id)
        } else {
            Key::symbol(id)
        }
    });
    // All ordered subsets of five distinct keys, including the empty one.
    let budget = Limits {
        objects: 4,
        properties: 20,
        shapes: 326,
        shape_keys: 1305,
        escapes: 0,
    };
    let mut store = Objects::<L>::new(d, budget).unwrap();
    let mut objects = [0; 4].map(|_| store.create().unwrap());
    let mut expected = [0; 4].map(|_| Vec::<(Key<'d>, Scalar<'d>)>::new());
    let mut seed = 953_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 13) as usize
    };
    for _ in 0..8192 {
        let index = next() % objects.len();
        let object = objects[index];
        let key = keys[next() % keys.len()];
        let row = &mut expected[index];
        let pos = row.iter().position(|entry| entry.0 == key);
        match next() % 23 {
            0 => {
                store.remove(object).unwrap();
                objects[index] = store.create().unwrap();
                assert_eq!(store.keys(object), Err(Error::Invalid));
                row.clear();
            }
            1..=9 => {
                assert_eq!(store.delete(object, key).unwrap(), pos.is_some());
                if let Some(i) = pos {
                    row.remove(i);
                }
            }
            _ => {
                let value = match next() % 4 {
                    0 => Scalar::Undefined,
                    1 => Scalar::Null,
                    2 => Scalar::Bool(next().is_multiple_of(2)),
                    _ => Scalar::Number(next() as f64),
                };
                store.set(object, key, value).unwrap();
                if let Some(i) = pos {
                    row[i].1 = value;
                } else {
                    row.push((key, value));
                }
            }
        }
        assert_eq!(
            store.property_count(),
            expected.iter().map(Vec::len).sum::<usize>()
        );
        let current = objects[index];
        for (&id, row) in objects.iter().zip(&expected) {
            assert!(
                store
                    .keys(id)
                    .unwrap()
                    .iter()
                    .copied()
                    .eq(row.iter().map(|entry| entry.0))
            );
            assert_eq!(
                store.shape(id).unwrap() == store.shape(current).unwrap(),
                store.keys(id).unwrap() == store.keys(current).unwrap()
            );
            for key in keys {
                let value = row.iter().find(|v| v.0 == key).map(|v| v.1);
                assert_eq!(store.get(id, key).unwrap(), value);
            }
        }
    }
}

#[test]
fn randomized_object_updates_match_independent_ordered_lists() {
    with_domain(NonZeroU64::MIN, |d| {
        differential::<Wide>(d);
        differential::<Mixed>(d);
        differential::<Packed>(d);
    })
}
