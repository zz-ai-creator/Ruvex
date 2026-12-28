use Scalar::*;
use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_object::{
    Key, Limits,
    direct::{Attributes, Objects},
};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

fn limits(properties: u32) -> Limits {
    Limits {
        objects: 3,
        shapes: 0,
        shape_keys: 0,
        properties,
        escapes: 1,
    }
}

fn exercise<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>) {
    let mut names = d.heap(150).unwrap();
    let keys: Vec<_> = (0..150)
        .map(|i| {
            let id = names.insert(i).unwrap();
            if i % 5 == 1 {
                Key::symbol(id)
            } else {
                Key::atom(id)
            }
        })
        .collect();
    let mut store = Objects::<L, N>::new(d, limits(115)).unwrap();
    let a = store.create().unwrap();
    let b = store.create().unwrap();
    store.set(b, keys[0], Null).unwrap();
    let mut model = Vec::new();
    let mut seed = 45111u32;
    for i in 0..5000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let k = keys[seed as usize % keys.len()];
        let at = model.iter().position(|&(name, _)| name == k);
        let mut edit = store.edit(a).unwrap();
        if seed & 4 == 0 {
            assert_eq!(edit.delete(k), Ok(at.is_some()));
            if let Some(at) = at {
                model.remove(at);
            }
        } else {
            let value = match seed % 6 {
                0 => Null,
                1 => Undefined,
                2 => Bool(true),
                3 => Object(b),
                4 => k.as_scalar(),
                _ => Number(i as f64),
            };
            let status = edit.set(k, value);
            if let Some(at) = at {
                status.unwrap();
                model[at] = (k, value);
            } else if model.len() == 114 {
                assert_eq!(status, Err(Error::Limit));
            } else {
                status.unwrap();
                model.push((k, value));
            }
        }
        assert_eq!(
            edit.fields().get(k).unwrap(),
            model.iter().find(|p| p.0 == k).map(|p| p.1)
        );
        if i % 23 == 0 {
            let view = edit.fields();
            assert_eq!(view.entries().len(), model.len());
            assert!(view.entries().map(Result::unwrap).eq(model.iter().copied()));
            let mut expected = model.iter();
            view.try_for_each_ref(|p| {
                let value = p.value()?;
                assert_eq!(expected.next(), Some(&(p.key(), value)));
                assert_eq!(view.get_ref(p.key()).unwrap().value()?, value);
                Ok(())
            })
            .unwrap();
            assert_eq!(expected.len(), 0);
            let mut order: Vec<_> = model.iter().map(|p| p.0).collect();
            order.sort_by_key(|k| k.is_symbol());
            assert!(store.own_keys(a).unwrap().eq(order));
            assert_eq!(store.property_count(), model.len() + 1);
        }
    }
    for (key, _) in model {
        assert!(store.delete(a, key).unwrap());
    }
    assert_eq!(store.property_count(), 1);
    assert_eq!(store.fields(b).unwrap().get(keys[0]), Ok(Some(Null)));
    store.remove(a).unwrap();
    let fresh = store.create().unwrap();
    assert_ne!(a, fresh);
    assert!(matches!(store.fields(a), Err(Error::Invalid)));
    assert_eq!(store.set(a, keys[0], Null), Err(Error::Invalid));
    assert_eq!(store.fields(fresh).unwrap().entries().len(), 0);
}
#[test]
fn ordered_model_across_storage_and_identity_changes() {
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Wide, 0>(d);
        exercise::<Wide, 4>(d);
        exercise::<Mixed, 1>(d);
        exercise::<Packed, 2>(d);
    });
}

#[test]
fn names_have_owner_generation_family_and_independent_lifetime() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut stable = d.table(4).unwrap();
        let k = Key::atom(stable.insert(58).unwrap());
        let mut names = d.heap(1).unwrap();
        let id = names.insert(81).unwrap();
        let [a, s] = [Key::atom(id), Key::symbol(id)];
        let mut store = Objects::<Mixed>::new(d, limits(4)).unwrap();
        let row = store.create().unwrap();
        for key in [s, k, a] {
            store.set(row, key, Bool(true)).unwrap();
        }
        let view = store.fields(row).unwrap();
        assert!(view.enumerable_keys().eq([k, a]));
        let mut entries = view.entries();
        assert_eq!(entries.nth(1).unwrap().unwrap().0, k);
        assert_eq!(entries.len(), 1);
        assert!(view.refs().map(|field| field.key()).eq([s, k, a]));
        let field = view.get_ref(k).unwrap();
        assert_eq!(*field.table_atom(&stable).unwrap().0, 58);
        assert!(field.atom(&names).is_err());
        assert!(view.get_ref(s).unwrap().atom(&names).is_err());
        let held = view.get_ref(a).unwrap();
        assert_eq!(*held.atom(&names).unwrap().0, 81);
        names.remove(id).unwrap();
        let next = Key::atom(names.insert(82).unwrap());
        assert!(held.atom(&names).is_err());
        assert_eq!(view.get(next), Ok(None));
        assert!(store.own_keys(row).unwrap().eq([k, a, s]));
        let mut calls = 0;
        assert_eq!(
            view.try_for_each_ref(|_| {
                calls += 1;
                Err(Error::Invalid)
            }),
            Err(Error::Invalid)
        );
        assert_eq!(calls, 1);
    });
}

#[test]
fn locked_data_survives_index_creation_compaction_and_reuse() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.table(96).unwrap();
        let keys: Vec<_> = (0..96)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut store = Objects::<Packed>::new(d, limits(96)).unwrap();
        let row = store.create().unwrap();
        let mut e = store.edit(row).unwrap();
        e.set(keys[0], Undefined).unwrap();
        let frozen = Attributes {
            writable: false,
            enumerable: false,
            configurable: false,
        };
        e.set_attributes(keys[0], frozen).unwrap();
        for &k in &keys[1..] {
            e.set(k, Null).unwrap();
        }
        assert!(e.fields().enumerable_keys().eq(keys[1..].iter().copied()));
        let full = store.retained_bytes();
        let mut e = store.edit(row).unwrap();
        for &k in &keys[1..] {
            assert!(e.delete(k).unwrap());
        }
        assert_eq!(e.set(keys[0], Null), Err(Error::Invalid));
        assert_eq!(
            e.set_attributes(keys[0], Attributes::default()),
            Err(Error::Invalid)
        );
        assert!(!e.delete(keys[0]).unwrap());
        assert_eq!(e.fields().attributes(keys[0]), Some(frozen));
        assert_eq!(e.fields().get(keys[0]), Ok(Some(Undefined)));
        assert!(store.retained_bytes() < full);
    });
}

#[test]
fn failed_packed_writes_and_relocation_keep_each_escape_owned_once() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.table(40).unwrap();
        let keys: Vec<_> = (0..40)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut store = Objects::<Packed>::new(d, limits(40)).unwrap();
        let a = store.create().unwrap();
        let b = store.create().unwrap();
        let bits = 0xfffa_0000_0000_0019;
        let nan = Number(f64::from_bits(bits));
        for &k in &keys[..28] {
            store.set(a, k, Null).unwrap();
        }
        store.set(a, keys[28], nan).unwrap();
        assert_eq!(store.escapes(), 1);
        assert_eq!(store.set(b, keys[0], nan), Err(Error::Limit));
        assert_eq!(store.set(a, keys[0], nan), Err(Error::Limit));
        assert_eq!(store.fields(a).unwrap().get(keys[0]), Ok(Some(Null)));
        assert_eq!(store.property_count(), 29);
        for &k in &keys[..28] {
            assert!(store.delete(a, k).unwrap());
        }
        assert_eq!(
            store
                .fields(a)
                .unwrap()
                .get_ref(keys[28])
                .unwrap()
                .number()
                .unwrap()
                .unwrap()
                .to_bits(),
            bits
        );
        store.remove(a).unwrap();
        assert_eq!(store.escapes(), 0);
        store.set(b, keys[0], nan).unwrap();
        store.delete(b, keys[0]).unwrap();
        assert_eq!(store.escapes(), 0);
    });
}

#[test]
fn replacement_in_a_full_row_preserves_order_and_quotas() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.table(34).unwrap();
        let names: Vec<_> = (0..34)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut store = Objects::<Mixed>::new(d, limits(33)).unwrap();
        let id = store.create().unwrap();
        let mut edit = store.edit(id).unwrap();
        for &key in &names[..33] {
            edit.set(key, Null).unwrap();
        }
        for i in 0..1000 {
            assert!(edit.delete(names[0]).unwrap());
            edit.set(names[32], Bool(false)).unwrap();
            edit.set(names[0], Number(i as f64)).unwrap();
            assert_eq!(edit.set(names[33], Undefined), Err(Error::Limit));
            let view = edit.fields();
            assert_eq!(view.get(names[0]), Ok(Some(Number(i as f64))));
            assert_eq!(view.get(names[32]), Ok(Some(Bool(false))));
            assert!(
                view.enumerable_keys()
                    .eq(names[1..33].iter().copied().chain([names[0]]))
            );
        }
        assert_eq!(store.property_count(), 33);
    });
}

fn shared_edits<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>, budget: u32) {
    let mut atoms = d.table(360).unwrap();
    let keys: Vec<_> = (0..360)
        .map(|i| {
            let id = atoms.insert(i).unwrap();
            if i % 13 == 0 {
                Key::symbol(id)
            } else {
                Key::atom(id)
            }
        })
        .collect();
    let mut store = Objects::<L, N>::new(
        d,
        Limits {
            shape_keys: budget,
            ..limits(800)
        },
    )
    .unwrap();
    let a = store.create().unwrap();
    let b = store.create().unwrap();
    let mut model = Vec::new();
    for (i, &key) in keys.iter().take(300).enumerate() {
        store.set(a, key, Number(i as f64)).unwrap();
        model.push((key, Number(i as f64)));
        if i < 71 {
            store.set(b, key, Null).unwrap();
        }
    }
    assert_eq!(store.fields(b).unwrap().get(keys[71]), Ok(None));
    for j in 0..800 {
        let pos = (j * 17 + 11) % model.len();
        let (key, _) = model.remove(pos);
        assert!(store.delete(a, key).unwrap());
        assert!(!store.delete(a, key).unwrap());
        assert_eq!(store.fields(a).unwrap().get(key), Ok(None));
        if j % 47 != 1 {
            store.set(a, key, Bool(true)).unwrap();
            model.push((key, Bool(true)));
        }
        if j % 61 == 0 {
            assert!(
                store
                    .fields(a)
                    .unwrap()
                    .entries()
                    .map(Result::unwrap)
                    .eq(model.iter().copied())
            );
        }
    }
    for &key in &keys[300..] {
        store.set(a, key, Object(b)).unwrap();
        model.push((key, Object(b)));
    }
    assert!(
        store
            .fields(a)
            .unwrap()
            .entries()
            .map(Result::unwrap)
            .eq(model.iter().copied())
    );
    for &(key, v) in &model {
        assert_eq!(store.fields(a).unwrap().get(key), Ok(Some(v)));
    }
    assert!(
        store
            .fields(b)
            .unwrap()
            .entries()
            .map(Result::unwrap)
            .eq(keys[..71].iter().map(|&k| (k, Null)))
    );
    assert_eq!(store.property_count(), model.len() + 71);
    store.remove(a).unwrap();
    store.remove(b).unwrap();
    assert_eq!(store.property_count(), 0);
}

#[test]
fn shared_prefix_promotion_isolation_and_divergence() {
    with_domain(NonZeroU64::MIN, |d| {
        shared_edits::<Mixed, 2>(d, 350);
        shared_edits::<Wide, 4>(d, 350);
        shared_edits::<Packed, 0>(d, 71);
        shared_edits::<Packed, 1>(d, 0);
    });
}

#[test]
fn descriptors_reuse_and_escape_failure_do_not_cross_receivers() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(32).unwrap();
        let names: Vec<_> = (0..32)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut s = Objects::<Packed>::new(
            d,
            Limits {
                shape_keys: 32,
                ..limits(48)
            },
        )
        .unwrap();
        let a = s.create().unwrap();
        let b = s.create().unwrap();
        for &k in &names[..24] {
            s.set(a, k, Null).unwrap();
            s.set(b, k, Null).unwrap();
        }
        let bits = 0xfffa_0000_0000_0881;
        let v = Number(f64::from_bits(bits));
        s.set(a, names[11], v).unwrap();
        assert!(s.delete(b, names[11]).unwrap());
        assert_eq!(s.set(b, names[11], v), Err(Error::Limit));
        assert_eq!(s.fields(b).unwrap().get(names[11]), Ok(None));
        assert_eq!(s.property_count(), 47);
        s.set(b, names[11], Undefined).unwrap();
        s.edit(a)
            .unwrap()
            .set_attributes(
                names[0],
                Attributes {
                    writable: false,
                    enumerable: false,
                    configurable: true,
                },
            )
            .unwrap();
        assert_eq!(
            s.fields(b).unwrap().attributes(names[0]),
            Some(Attributes::default())
        );
        assert!(s.delete(a, names[0]).unwrap());
        s.set(a, names[24], Null).unwrap();
        assert_eq!(
            s.fields(a).unwrap().attributes(names[24]),
            Some(Attributes::default())
        );
        for (i, &k) in names[..24].iter().enumerate() {
            if i != 0 && i != 11 {
                assert!(s.delete(a, k).unwrap());
            }
        }
        assert_eq!(
            s.fields(a)
                .unwrap()
                .get_ref(names[11])
                .unwrap()
                .number()
                .unwrap()
                .unwrap()
                .to_bits(),
            bits
        );
        s.remove(a).unwrap();
        assert_eq!(s.escapes(), 0);
        assert_eq!(s.fields(b).unwrap().get(names[11]), Ok(Some(Undefined)));
    });
}

#[test]
fn reinsert_uses_the_existing_slot_and_never_edits_a_sibling() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.table(1025).unwrap();
        let keys: Vec<_> = (0..1025)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut s = Objects::<Mixed>::new(
            d,
            Limits {
                shape_keys: 1025,
                ..limits(2048)
            },
        )
        .unwrap();
        let x = s.create().unwrap();
        let y = s.create().unwrap();
        for &k in &keys[..1024] {
            s.set(x, k, Null).unwrap();
            s.set(y, k, Undefined).unwrap();
        }
        let full = s.retained_bytes();
        assert!(s.delete(x, keys[0]).unwrap());
        s.set(x, keys[0], Object(y)).unwrap();
        assert_eq!(s.retained_bytes(), full);
        assert!(
            s.keys(x)
                .unwrap()
                .eq(keys[1..1024].iter().copied().chain([keys[0]]))
        );
        assert!(s.keys(y).unwrap().eq(keys[..1024].iter().copied()));
        assert!(s.delete(x, keys[2]).unwrap());
        s.set(x, keys[1024], Bool(false)).unwrap();
        assert!(s.delete(x, keys[4]).unwrap());
        s.set(x, keys[2], Bool(true)).unwrap();
        assert_eq!(s.fields(x).unwrap().get(keys[4]), Ok(None));
        assert_eq!(s.fields(x).unwrap().get(keys[1024]), Ok(Some(Bool(false))));
        assert_eq!(s.fields(x).unwrap().get(keys[2]), Ok(Some(Bool(true))));
        assert_eq!(s.fields(y).unwrap().get(keys[2]), Ok(Some(Undefined)));
        let view = s.fields(x).unwrap();
        let mut expected = view.entries();
        view.try_for_each_ref(|field| {
            assert_eq!(expected.next().unwrap()?, (field.key(), field.value()?));
            Ok(())
        })
        .unwrap();
        assert_eq!(expected.len(), 0);
    });
}

#[test]
fn shrinking_and_reusing_flags_cannot_change_a_shared_prefix() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.table(64).unwrap();
        let keys: Vec<_> = (0..64)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let mut s = Objects::<Mixed>::new(
            d,
            Limits {
                shape_keys: 64,
                ..limits(90)
            },
        )
        .unwrap();
        let a = s.create().unwrap();
        let b = s.create().unwrap();
        for &key in &keys[..48] {
            s.set(a, key, Undefined).unwrap();
        }
        for &key in &keys[..32] {
            s.set(b, key, Null).unwrap();
        }
        let locked = Attributes {
            writable: false,
            configurable: false,
            enumerable: false,
        };
        s.edit(a).unwrap().set_attributes(keys[47], locked).unwrap();
        for &key in &keys[..46] {
            assert!(s.delete(a, key).unwrap());
        }
        assert_eq!(s.fields(a).unwrap().attributes(keys[47]), Some(locked));
        assert!(!s.delete(a, keys[47]).unwrap());
        assert_eq!(s.set(a, keys[47], Bool(true)), Err(Error::Invalid));
        assert!(s.fields(a).unwrap().enumerable_keys().eq([keys[46]]));
        for &key in &keys[32..48] {
            s.set(b, key, Null).unwrap();
        }
        assert_eq!(
            s.fields(b).unwrap().attributes(keys[47]),
            Some(Attributes::default())
        );
    });
}
