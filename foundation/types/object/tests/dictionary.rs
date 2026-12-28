use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, SLOTS, with_domain};
use ruvex_object::{
    Key, Root,
    dictionary::{Dictionary, Limits},
};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

fn limits(objects: u32, properties: u32) -> Limits {
    Limits {
        objects,
        properties,
        escapes: 1,
    }
}

#[test]
fn invalid_budgets_and_stale_recipients_cannot_consume_live_slots() {
    with_domain(NonZeroU64::MIN, |d| {
        let owners = d.remaining_owners();
        for bad in [
            limits(SLOTS + 1, 0),
            Limits {
                escapes: SLOTS + 1,
                ..limits(1, 1)
            },
        ] {
            assert!(matches!(
                Dictionary::<Packed>::new(d, bad),
                Err(Error::Limit)
            ));
            assert_eq!(d.remaining_owners(), owners);
        }
        let budget = limits(1, 1);
        let mut store = Dictionary::<Packed>::new(d, budget).unwrap();
        assert_eq!(
            owners - d.remaining_owners(),
            Dictionary::<Packed>::required_owners(budget)
        );
        let mut foreign = Dictionary::<Packed>::new(d, limits(1, 0)).unwrap();
        let other = foreign.create().unwrap();
        let old = store.create().unwrap();
        let mut names = d.heap(1).unwrap();
        let key = Key::atom(names.insert(()).unwrap());
        assert_eq!(foreign.set(other, key, Scalar::Null), Err(Error::Limit));
        assert_eq!(store.create(), Err(Error::Limit));
        store.set(old, key, Scalar::Object(other)).unwrap();
        store.remove(old).unwrap();
        assert!(store.is_empty());
        assert_eq!(store.visit_roots(|_| panic!("retained dead root")), Ok(0));
        let row = store.create().unwrap();
        assert_eq!(store.get(row, key), Ok(None));
        store.set(row, key, Scalar::Undefined).unwrap();
        for invalid in [old, other, key.handle()] {
            assert_eq!(store.get(invalid, key), Err(Error::Invalid));
            assert_eq!(store.set(invalid, key, Scalar::Null), Err(Error::Invalid));
            assert_eq!(store.delete(invalid, key), Err(Error::Invalid));
            assert_eq!(store.remove(invalid), Err(Error::Invalid));
            assert!(matches!(store.fields(invalid), Err(Error::Invalid)));
            assert!(matches!(store.keys(invalid), Err(Error::Invalid)));
            assert!(matches!(store.own_keys(invalid), Err(Error::Invalid)));
        }
        assert_eq!(store.get(row, key), Ok(Some(Scalar::Undefined)));
        assert_eq!((store.len(), store.property_count()), (1, 1));
    });
}

fn atomic<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(6).unwrap();
    let keys: Vec<_> = (0..6)
        .map(|_| Key::atom(names.insert(()).unwrap()))
        .collect();
    let mut store = Dictionary::<L>::new(d, limits(2, 7)).unwrap();
    let x = store.create().unwrap();
    let y = store.create().unwrap();
    let nan = Scalar::Number(f64::from_bits(u64::MAX));
    store.set(y, keys[0], nan).unwrap();
    for &key in &keys[..5] {
        store.set(x, key, Scalar::Object(y)).unwrap();
    }
    {
        let mut editor = store.edit(x).unwrap();
        assert_eq!(editor.replace(keys[5], nan), Ok(false));
        assert_eq!(editor.replace(keys[1], nan), Err(Error::Limit));
        assert_eq!(editor.replace(keys[1], Scalar::Null), Ok(true));
        assert_eq!(editor.replace(keys[1], Scalar::Object(y)), Ok(true));
    }
    // Fail on a fresh slot, an overwrite and a slot previously held by another row.
    assert_eq!(store.set(x, keys[5], nan), Err(Error::Limit));
    assert_eq!(store.set(x, keys[1], nan), Err(Error::Limit));
    store.set(y, keys[3], Scalar::Null).unwrap();
    assert_eq!(store.delete(y, keys[3]), Ok(true));
    assert_eq!(store.set(x, keys[5], nan), Err(Error::Limit));
    assert_eq!(store.get(x, keys[1]), Ok(Some(Scalar::Object(y))));
    assert_eq!(store.get(x, keys[5]), Ok(None));
    assert_eq!(store.keys(x).unwrap().collect::<Vec<_>>(), keys[..5]);
    assert_eq!((store.property_count(), store.escapes()), (6, 1));
    assert_eq!(store.visit_roots(|_| {}), Ok(11));
    assert_eq!(store.refresh_escapes(d), Ok(false));
    assert_eq!(store.reclaim_escapes(d), Ok(0));
    store.set(x, keys[5], Scalar::Null).unwrap();
    assert_eq!(store.set(y, keys[3], Scalar::Null), Err(Error::Limit));
    store.set(x, keys[5], Scalar::Bool(true)).unwrap();
    assert_eq!(store.delete(y, keys[0]), Ok(true));
    store.set(x, keys[5], nan).unwrap();
    let Some(Scalar::Number(n)) = store.get(x, keys[5]).unwrap() else {
        panic!("lost escape");
    };
    assert_eq!(n.to_bits(), u64::MAX);
    store.remove(x).unwrap();
    assert_eq!((store.escapes(), store.property_count()), (0, 0));
    assert_eq!(store.visit_roots(|_| {}), Ok(0));
}

#[test]
fn escape_exhaustion_preserves_order_values_and_free_list() {
    with_domain(NonZeroU64::MIN, |d| {
        atomic::<Packed>(d);
        atomic::<Mixed>(d);
    });
}

#[test]
fn wrapped_collision_cluster_survives_deleting_any_position_and_shrinking() {
    with_domain(NonZeroU64::MIN, |d| {
        // These positions share the final bucket under Fibonacci hashing for
        // the first owner's first generation and capacities up to 64.
        let mut names = d.heap(945).unwrap();
        let keys: Vec<_> = (0..945)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        let cluster = [
            46, 101, 135, 190, 279, 334, 368, 423, 512, 567, 656, 711, 745, 800, 889, 944,
        ]
        .map(|i| keys[i]);
        let mut store = Dictionary::<Wide>::new(d, limits(1, 16)).unwrap();
        let row = store.create().unwrap();
        for (i, &key) in cluster.iter().enumerate() {
            store.set(row, key, Scalar::Number(i as f64)).unwrap();
        }
        let bytes = store.retained_bytes();
        let mut order = cluster.to_vec();
        for i in (0..128).map(|i| (i * 7) % 16) {
            let removed = cluster[i];
            assert_eq!(store.delete(row, removed), Ok(true));
            assert_eq!(store.delete(row, removed), Ok(false));
            order.retain(|&key| key != removed);
            for (j, &key) in cluster.iter().enumerate() {
                assert_eq!(
                    store.get(row, key),
                    Ok((i != j).then_some(Scalar::Number(j as f64)))
                );
            }
            store.set(row, removed, Scalar::Number(i as f64)).unwrap();
            order.push(removed);
            assert!(store.keys(row).unwrap().eq(order.iter().copied()));
        }
        assert_eq!(store.retained_bytes(), bytes);
        while let Some(key) = order.pop() {
            assert_eq!(store.delete(row, key), Ok(true));
            assert_eq!(store.get(row, key), Ok(None));
            assert!(store.keys(row).unwrap().eq(order.iter().copied()));
            for &other in &order {
                assert!(store.get(row, other).unwrap().is_some());
            }
        }
    });
}

fn churn<'d, L: Layout<'d>>(d: &mut Domain<'d>, maintain: bool) {
    let mut names = d.heap(24).unwrap();
    let mut keys = Vec::new();
    for _ in 0..24 {
        let id = names.insert(()).unwrap();
        keys.extend([Key::atom(id), Key::symbol(id)]);
    }
    let mut store = Dictionary::<L>::new(d, limits(3, 144)).unwrap();
    let mut rows = [(); 3].map(|_| store.create().unwrap());
    let mut model = [(); 3].map(|_| Vec::<(Key<'d>, Scalar<'d>)>::new());
    let mut seed = 0x5b749d61u32;
    for step in 1..=4096u32 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let i = seed as usize % rows.len();
        let row = rows[i];
        let key = keys[(seed >> 8) as usize % keys.len()];
        let entries = &mut model[i];
        if step % 173 == 0 {
            store.remove(row).unwrap();
            rows[i] = store.create().unwrap();
            entries.clear();
        } else if seed >> 30 == 0 {
            let before = entries.len();
            entries.retain(|&(k, _)| k != key);
            assert_eq!(store.delete(row, key), Ok(before != entries.len()));
        } else {
            let value = match (seed >> 18) & 3 {
                0 => Scalar::Undefined,
                1 => key.as_scalar(),
                2 => Scalar::Object(row),
                _ => Scalar::Number(f64::from(step)),
            };
            store.set(row, key, value).unwrap();
            if let Some((_, old)) = entries.iter_mut().find(|(k, _)| *k == key) {
                *old = value;
            } else {
                entries.push((key, value));
            }
        }
        assert_eq!(
            store.property_count(),
            model.iter().map(Vec::len).sum::<usize>()
        );
        if maintain && step % 16 == 0 {
            let before = store.retained_bytes();
            store.compact();
            assert_eq!(store.compact(), 0);
            assert_eq!(store.retained_bytes(), before);
            if step % 64 == 0 {
                store.trim().unwrap();
                assert!(store.retained_bytes() <= before);
            }
        }
        if step % 32 != 0 {
            continue;
        }
        if maintain {
            let plan = store.linearize();
            for (row, expected) in rows.into_iter().zip(&model) {
                let mut seen = Vec::new();
                plan.try_for_each(row, |key, value| {
                    seen.push((key, value));
                    Ok(())
                })
                .unwrap();
                assert_eq!(&seen, expected);
            }
        }
        let mut roots = Vec::new();
        for (row, expected) in rows.into_iter().zip(&model) {
            let fields = store.fields(row).unwrap();
            let mut entries = fields.entries();
            assert_eq!(store.keys(row).unwrap().len(), expected.len());
            assert!(store.keys(row).unwrap().eq(expected.iter().map(|e| e.0)));
            let mut ordered: Vec<_> = expected.iter().map(|e| e.0).collect();
            ordered.sort_by_key(|k| k.is_symbol());
            assert!(store.own_keys(row).unwrap().eq(ordered));
            for &(k, v) in expected {
                assert_eq!(entries.next(), Some(Ok((k, v))));
                roots.push(Root::Key(k));
                if v.reference().is_some() {
                    roots.push(Root::Value(v));
                }
            }
            assert_eq!(entries.len(), 0);
            assert_eq!(entries.next(), None);
            for &k in &keys {
                let value = expected.iter().find(|e| e.0 == k).map(|e| e.1);
                assert_eq!(fields.get(k), Ok(value));
                let borrowed = fields.get_ref(k).unwrap().map(|field| {
                    assert_eq!(field.key(), k);
                    field.value().unwrap()
                });
                assert_eq!(borrowed, value);
                assert_eq!(store.get(row, k), Ok(value));
            }
        }
        let count = roots.len();
        let seen = store.visit_roots(|root| {
            let pos = roots
                .iter()
                .position(|r| *r == root)
                .expect("unexpected root");
            roots.swap_remove(pos);
        });
        assert_eq!(seen, Ok(count));
        assert!(roots.is_empty());
    }
}

#[test]
fn mutation_across_reused_rows_matches_an_independent_ordered_list() {
    with_domain(NonZeroU64::MIN, |d| {
        churn::<Wide>(d, false);
        churn::<Packed>(d, false);
        churn::<Mixed>(d, false);
    });
}

#[test]
fn held_edits_shrink_spilled_buckets_and_reuse_the_budget() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(514).unwrap();
        let keys: Vec<_> = (0..514)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        let mut store = Dictionary::<Mixed>::new(d, limits(2, 513)).unwrap();
        let row = store.create().unwrap();
        let other = store.create().unwrap();
        let full = {
            let mut writer = store.edit(row).unwrap();
            for &key in &keys[..513] {
                writer.set(key, key.as_scalar()).unwrap();
            }
            assert_eq!(writer.set(keys[513], Scalar::Null), Err(Error::Limit));
            writer.set(keys[0], Scalar::Object(other)).unwrap();
            store.retained_bytes()
        };
        {
            let mut writer = store.edit(row).unwrap();
            for &key in &keys[32..513] {
                assert_eq!(writer.delete(key), Ok(true));
            }
            assert_eq!(writer.delete(keys[513]), Ok(false));
        }
        assert!(store.retained_bytes() < full);
        assert_eq!(store.keys(row).unwrap().collect::<Vec<_>>(), &keys[..32]);
        assert_eq!(store.get(row, keys[0]), Ok(Some(Scalar::Object(other))));
        for &key in &keys[1..32] {
            assert_eq!(store.get(row, key), Ok(Some(key.as_scalar())));
        }
        let mut writer = store.edit(other).unwrap();
        for &key in &keys[32..513] {
            writer.set(key, Scalar::Null).unwrap();
        }
        assert_eq!(store.property_count(), 513);
        assert_eq!(store.visit_roots(|_| {}), Ok(513 + 32));
        store.remove(row).unwrap();
        assert!(matches!(store.edit(row), Err(Error::Invalid)));
        assert_eq!(store.visit_roots(|_| {}), Ok(481));
        assert_eq!(
            store.keys(other).unwrap().collect::<Vec<_>>(),
            &keys[32..513]
        );
    });
}

#[test]
fn direct_atom_resolution_uses_family_owner_and_generation() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(1).unwrap();
        let mut other = d.heap(1).unwrap();
        let id = atoms.insert(11).unwrap();
        let alternate = other.insert(12).unwrap();
        let atom = Key::atom(id);
        assert_eq!(atom.atom_value(&atoms), Some(&11));
        assert_eq!(Key::symbol(id).atom_value(&atoms), None);
        assert_eq!(atom.atom_value(&other), None);
        assert_eq!(Key::atom(alternate).atom_value(&atoms), None);
        atoms.remove(id);
        let replacement = atoms.insert(13).unwrap();
        assert_eq!(atom.atom_value(&atoms), None);
        assert_eq!(Key::atom(replacement).atom_value(&atoms), Some(&13));
    });
}

#[test]
fn batch_growth_replacement_and_failure_preserve_order_without_replay() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(100).unwrap();
        let keys: Vec<_> = (0..100)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        let mut store = Dictionary::<Packed>::new(d, limits(1, 98)).unwrap();
        let row = store.create().unwrap();
        let mut editor = store.edit(row).unwrap();
        editor.set_many([]).unwrap();
        let mut input = (0..100usize).flat_map(|i| {
            [
                (keys[i], Scalar::Number(i as f64)),
                (keys[0], Scalar::Bool(i % 2 == 0)),
            ]
        });
        assert_eq!(editor.set_many(&mut input), Err(Error::Limit));
        assert_eq!(input.next(), Some((keys[0], Scalar::Bool(true))));
        assert_eq!(store.keys(row).unwrap().collect::<Vec<_>>(), &keys[..98]);
        assert_eq!(store.get(row, keys[0]), Ok(Some(Scalar::Bool(false))));
        assert_eq!(store.get(row, keys[97]), Ok(Some(Scalar::Number(97.0))));
        assert_eq!(store.get(row, keys[98]), Ok(None));
        let mut editor = store.edit(row).unwrap();
        assert_eq!(editor.delete(keys[3]), Ok(true));
        let conflict = Scalar::Number(f64::from_bits(u64::MAX));
        assert_eq!(
            editor.set_many([
                (keys[3], conflict),
                (keys[1], conflict),
                (keys[0], Scalar::Null)
            ]),
            Err(Error::Limit)
        );
        assert_eq!(store.keys(row).unwrap().last(), Some(keys[3]));
        assert_eq!(store.get(row, keys[1]), Ok(Some(Scalar::Number(1.0))));
        assert_eq!(store.get(row, keys[0]), Ok(Some(Scalar::Bool(false))));
        assert_eq!(store.escapes(), 1);
    });
}

#[test]
fn maintenance_keeps_random_edits_and_root_visits_equivalent() {
    with_domain(NonZeroU64::MIN, |d| {
        churn::<Wide>(d, true);
        churn::<Packed>(d, true);
        churn::<Mixed>(d, true);
    });
}

fn holes<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(257).unwrap();
    let keys: Vec<_> = (0..257)
        .map(|i| Key::atom(names.insert(i).unwrap()))
        .collect();
    let mut store = Dictionary::<L>::new(d, limits(4, 257)).unwrap();
    let rows = [(); 4].map(|_| store.create().unwrap());
    let nan = f64::from_bits(u64::MAX);
    for (i, &key) in keys.iter().enumerate() {
        let value = if i == 256 {
            Scalar::Number(nan)
        } else {
            Scalar::Object(rows[1])
        };
        store.set(rows[i % 4], key, value).unwrap();
    }
    // Exercise the first, last and adjacent moved links, with both live
    // and vacant slots in the suffix and a removed receiver between them.
    store.remove(rows[2]).unwrap();
    for (i, &key) in keys.iter().enumerate() {
        if i % 4 != 2 && (i < 231 || i == 255) {
            assert!(store.delete(rows[i % 4], key).unwrap());
        }
    }
    let n = store.property_count();
    let before = store.retained_bytes();
    for pass in 0..3 {
        if pass == 1 {
            assert_eq!(store.compact(), 257 - n);
            assert_eq!(store.retained_bytes(), before);
        } else if pass == 2 {
            store.trim().unwrap();
            assert!(store.retained_bytes() < before);
        }
        assert_eq!(store.property_count(), n);
        assert_eq!(store.visit_roots(|_| {}), Ok(2 * n - 1));
        assert!(matches!(store.fields(rows[2]), Err(Error::Invalid)));
        for r in [0, 1, 3] {
            let expected = (231..=256).filter(|i| i % 4 == r && *i != 255);
            assert!(
                store
                    .keys(rows[r])
                    .unwrap()
                    .eq(expected.clone().map(|i| keys[i]))
            );
            for i in expected {
                let value = store.get(rows[r], keys[i]).unwrap().unwrap();
                if i == 256 {
                    assert!(matches!(value, Scalar::Number(v) if v.to_bits() == nan.to_bits()));
                } else {
                    assert_eq!(value, Scalar::Object(rows[1]));
                }
            }
        }
    }
    for r in [1, 3, 0] {
        store.remove(rows[r]).unwrap();
    }
    assert_eq!(store.compact(), n);
    assert_eq!(store.escapes(), 0);
    assert_eq!(store.visit_roots(|_| panic!("unexpected root")), Ok(0));
    store.trim().unwrap();
    let row = store.create().unwrap();
    store
        .edit(row)
        .unwrap()
        .set_many(keys.iter().copied().map(|k| (k, Scalar::Null)))
        .unwrap();
    assert!(store.keys(row).unwrap().eq(keys));
    assert_eq!(store.visit_roots(|_| {}), Ok(257));
}

#[test]
fn compaction_preserves_escaped_payloads_and_allows_regrowth() {
    with_domain(NonZeroU64::MIN, |d| {
        holes::<Wide>(d);
        holes::<Packed>(d);
        holes::<Mixed>(d);
    });
}

fn direct_trim<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
    let mut names = d.heap(8).unwrap();
    let keys: Vec<_> = (0..8)
        .map(|i| {
            let id = names.insert(i).unwrap();
            if i == 5 {
                Key::symbol(id)
            } else {
                Key::atom(id)
            }
        })
        .collect();
    let mut store = Dictionary::<L>::new(d, limits(2, 8)).unwrap();
    let a = store.create().unwrap();
    let b = store.create().unwrap();
    let conflict = Scalar::Number(f64::from_bits(u64::MAX));
    for (i, &key) in keys.iter().enumerate() {
        let value = match i {
            0 => Scalar::Undefined,
            7 => conflict,
            _ => Scalar::Object(b),
        };
        store.set(a, key, value).unwrap();
    }
    for i in [2, 6, 3, 1, 4] {
        assert!(store.delete(a, keys[i]).unwrap());
    }

    // Trim directly, with live references and a conflicting payload past the holes.
    let before = store.retained_bytes();
    store.trim().unwrap();
    assert!(store.retained_bytes() < before);
    assert_eq!(store.compact(), 0);
    assert_eq!(store.property_count(), 3);
    assert_eq!(store.escapes(), usize::from(packed));
    assert!(store.keys(a).unwrap().eq([keys[0], keys[5], keys[7]]));
    assert!(store.own_keys(a).unwrap().eq([keys[0], keys[7], keys[5]]));
    assert_eq!(store.get(a, keys[0]), Ok(Some(Scalar::Undefined)));
    assert_eq!(store.get(a, keys[5]), Ok(Some(Scalar::Object(b))));
    assert!(matches!(
        store.get(a, keys[7]),
        Ok(Some(Scalar::Number(n))) if n.to_bits() == u64::MAX
    ));
    assert_eq!(store.visit_roots(|_| {}), Ok(4));
    if packed {
        assert_eq!(store.set(b, keys[4], conflict), Err(Error::Limit));
        assert_eq!(store.keys(b).unwrap().len(), 0);
        assert_eq!(store.escapes(), 1);
    }

    // The fifth insertion fills the store. The replacement must still succeed.
    let mut input = [
        (keys[6], Scalar::Null),
        (keys[1], Scalar::Object(a)),
        (keys[2], Scalar::Undefined),
        (keys[0], Scalar::Number(1.0)),
        (keys[3], Scalar::Bool(false)),
        (keys[1], Scalar::Bool(true)),
        (keys[4], Scalar::Object(b)),
        (keys[5], Scalar::Null),
    ]
    .into_iter();
    assert_eq!(
        store.edit(b).unwrap().set_many(&mut input),
        Err(Error::Limit)
    );
    assert_eq!(input.next(), Some((keys[5], Scalar::Null)));
    assert!(store.keys(b).unwrap().eq([6, 1, 2, 0, 3].map(|i| keys[i])));
    assert_eq!(store.get(b, keys[1]), Ok(Some(Scalar::Bool(true))));
    assert_eq!(store.get(b, keys[4]), Ok(None));
    assert_eq!(store.property_count(), 8);
    assert_eq!(store.visit_roots(|_| {}), Ok(9));

    assert!(store.delete(a, keys[7]).unwrap());
    assert_eq!(store.escapes(), 0);
    store.set(b, keys[4], conflict).unwrap();
    assert!(
        store
            .keys(b)
            .unwrap()
            .eq([6, 1, 2, 0, 3, 4].map(|i| keys[i]))
    );
    assert!(matches!(
        store.get(b, keys[4]),
        Ok(Some(Scalar::Number(n))) if n.to_bits() == u64::MAX
    ));
    assert_eq!(store.escapes(), usize::from(packed));
    store.remove(b).unwrap();
    assert_eq!(store.escapes(), 0);
    assert!(store.keys(a).unwrap().eq([keys[0], keys[5]]));
}

#[test]
fn direct_trim_preserves_order_and_reuses_space_after_quota_failures() {
    with_domain(NonZeroU64::MIN, |d| {
        direct_trim::<Wide>(d, false);
        direct_trim::<Packed>(d, true);
        direct_trim::<Mixed>(d, true);
    });
}

#[test]
fn shared_reservation_is_bounded_and_does_not_publish_or_reorder() {
    fn exercise<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
        let mut store = Dictionary::<L>::new(domain, limits(2, 9)).unwrap();
        let mut atoms = domain.heap(3).unwrap();
        let [a, b, c] = core::array::from_fn(|_| Key::atom(atoms.insert(()).unwrap()));
        let first = store.create().unwrap();
        let second = store.create().unwrap();
        store.set(first, a, Scalar::Null).unwrap();
        store.set(first, b, Scalar::Number(-0.0)).unwrap();
        store.delete(first, a).unwrap();
        let before = store.retained_bytes();
        assert_eq!(store.reserve_properties(10), Err(Error::Limit));
        assert_eq!(store.retained_bytes(), before);
        store.reserve_properties(9).unwrap();
        let after = store.retained_bytes();
        assert!(after > before);
        store.reserve_properties(0).unwrap();
        store.set(second, c, Scalar::Bool(true)).unwrap();
        store.set(first, a, Scalar::Null).unwrap();
        assert_eq!(store.retained_bytes(), after);
        assert_eq!(store.property_count(), 3);
        assert_eq!(store.keys(first).unwrap().collect::<Vec<_>>(), [b, a]);
        store.trim().unwrap();
        assert!(store.retained_bytes() < after);
        assert_eq!(store.get(second, c), Ok(Some(Scalar::Bool(true))));
        let Some(Scalar::Number(n)) = store.get(first, b).unwrap() else {
            panic!()
        };
        assert_eq!(n.to_bits(), (-0.0f64).to_bits());
        store.set(first, c, Scalar::Undefined).unwrap();
        assert_eq!(store.property_count(), 4);
    }
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Wide>(d);
        exercise::<Packed>(d);
        exercise::<Mixed>(d);
    });
}

#[test]
fn high_slots_survive_deletion_compaction_and_reinsertion() {
    with_domain(NonZeroU64::MIN, |d| {
        let boundary = u16::MAX as u32;
        let mut store = Dictionary::<Wide>::new(d, limits(2, boundary + 16)).unwrap();
        let mut names = d.heap(boundary + 16).unwrap();
        let holder = store.create().unwrap();
        let row = store.create().unwrap();
        for i in 0..boundary - 1 {
            let key = Key::atom(names.insert(i).unwrap());
            store.set(holder, key, Scalar::Null).unwrap();
        }
        let mut keys = Vec::new();
        for i in 0..12 {
            let key = Key::atom(names.insert(i).unwrap());
            store.set(row, key, Scalar::Number(i as f64)).unwrap();
            keys.push(key);
            for (j, &name) in keys.iter().enumerate() {
                assert_eq!(store.get(row, name), Ok(Some(Scalar::Number(j as f64))));
            }
        }
        for &k in &keys[1..11] {
            assert_eq!(store.delete(row, k), Ok(true));
        }
        store.remove(holder).unwrap();
        store.compact();
        store.trim().unwrap();
        assert_eq!(
            store.keys(row).unwrap().collect::<Vec<_>>(),
            [keys[0], keys[11]]
        );
        assert_eq!(store.get(row, keys[11]), Ok(Some(Scalar::Number(11.0))));
        for &k in &keys[1..11] {
            store.set(row, k, Scalar::Undefined).unwrap();
        }
        assert_eq!(store.property_count(), 12);
    });
}

#[test]
fn independent_folds_check_all_rows_and_preserve_each_order() {
    fn exercise<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut store = Dictionary::<L>::new(d, limits(5, 32)).unwrap();
        let mut names = d.heap(11).unwrap();
        let keys: Vec<_> = (0..11)
            .map(|i| Key::atom(names.insert(i).unwrap()))
            .collect();
        let [a, b, c, empty, stale] = core::array::from_fn(|_| store.create().unwrap());
        for (row, len) in [(a, 11), (b, 2), (c, 7)] {
            for (i, &key) in keys[..len].iter().enumerate() {
                store.set(row, key, Scalar::Number(i as f64)).unwrap();
            }
        }
        store.delete(a, keys[2]).unwrap();
        store.set(a, keys[2], Scalar::Number(-0.0)).unwrap();
        store.remove(stale).unwrap();
        let _replacement = store.create().unwrap();
        assert_eq!(
            store.reduce_rows([a, b, c, stale], 0, |_, _, _| panic!()),
            Err(Error::Invalid)
        );
        assert_eq!(store.reduce_rows([], 0u32, |_, _, _| panic!()), Ok([]));
        let step = |acc: u64, key: Key<'d>, v: Scalar<'d>| {
            let Scalar::Number(n) = v else { panic!() };
            acc.rotate_left(7) ^ n.to_bits() ^ *key.atom_value(&names).unwrap() as u64
        };
        for rows in [[a, b, c, a], [empty, b, c, a], [empty; 4], [a; 4]] {
            let expected = rows.map(|id| {
                store.fields(id).unwrap().entries().fold(17, |s, e| {
                    let (k, v) = e.unwrap();
                    step(s, k, v)
                })
            });
            assert_eq!(store.reduce_rows(rows, 17, step), Ok(expected));
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Wide>(d);
        exercise::<Packed>(d);
        exercise::<Mixed>(d);
    });
}

#[test]
fn prepared_order_reads_current_values_and_rejects_invalid_inputs() {
    fn run<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
        let mut store = Dictionary::<L>::new(domain, limits(3, 3)).unwrap();
        let mut names = domain.heap(3).unwrap();
        let [a, b, c] = [4, 5, 6].map(|n| Key::atom(names.insert(n).unwrap()));
        let [x, y, z] = core::array::from_fn(|_| store.create().unwrap());
        store.remove(z).unwrap();
        store.set(x, a, Scalar::Null).unwrap();
        store.set(x, b, Scalar::Bool(false)).unwrap();
        store.delete(x, a).unwrap();
        store.set(x, a, Scalar::Number(1.0)).unwrap();
        assert!(matches!(
            store.prepare_scan(&[x, z], 2, Ok),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            store.prepare_scan(&[x, y, x], 3, Ok),
            Err(Error::Limit)
        ));
        assert!(matches!(
            store.prepare_scan(&[x], 2, |_| Err::<(), _>(Error::Invalid)),
            Err(Error::Invalid)
        ));
        let mut plan = store
            .prepare_scan(&[x, y, x], 4, |key| Ok(*key.atom_value(&names).unwrap()))
            .unwrap();
        assert_eq!(plan.replace(x, c, Scalar::Null), Ok(false));
        assert_eq!(plan.replace(z, a, Scalar::Null), Err(Error::Invalid));
        for bits in [
            1.0_f64.to_bits(),
            (-0.0_f64).to_bits(),
            0xffff_ffff_ffff_ffff,
        ] {
            assert_eq!(
                plan.replace(x, a, Scalar::Number(f64::from_bits(bits))),
                Ok(true)
            );
            let mut lengths = Vec::new();
            plan.for_each_row(|r| {
                let mut it = r.entries();
                lengths.push(it.len());
                if it.len() != 0 {
                    assert_eq!(it.next(), Some((&5, Ok(Scalar::Bool(false)))));
                    let (&token, Ok(Scalar::Number(n))) = it.next().unwrap() else {
                        panic!()
                    };
                    assert_eq!((token, n.to_bits()), (4, bits));
                }
            });
            assert_eq!(lengths, [2, 0, 2]);
        }
        drop(plan);
        store.delete(x, a).unwrap();
        store.compact();
        assert_eq!(store.get(x, b), Ok(Some(Scalar::Bool(false))));
    }
    with_domain(NonZeroU64::MIN, |d| {
        run::<Wide>(d);
        run::<Packed>(d);
        run::<Mixed>(d);
    });
}

#[test]
fn scan_recycling_forgets_tokens_and_rechecks_topology_and_limits() {
    use core::cell::Cell;
    struct Token<'a>(u32, &'a Cell<usize>);
    impl Drop for Token<'_> {
        fn drop(&mut self) {
            self.1.set(self.1.get() + 1);
        }
    }
    fn run<'d>(d: &mut Domain<'d>) {
        let mut store = Dictionary::<Packed>::new(d, limits(3, 4)).unwrap();
        let mut names = d.heap(3).unwrap();
        let [a, b, c] = [1, 2, 3].map(|n| Key::atom(names.insert(n).unwrap()));
        let [x, y] = core::array::from_fn(|_| store.create().unwrap());
        store.set(x, a, Scalar::Null).unwrap();
        store.set(x, b, Scalar::Undefined).unwrap();
        let drops = Cell::new(0);
        let token = |k: Key<'d>| Ok(Token(*k.atom_value(&names).unwrap(), &drops));
        let plan = store.prepare_scan(&[x, y], 2, token).unwrap();
        let size = plan.retained_bytes();
        let spare = plan.recycle(size).unwrap();
        assert_eq!(drops.get(), 2);
        store.delete(x, a).unwrap();
        store.set(y, c, Scalar::Bool(true)).unwrap();
        store.compact();
        let plan = spare.prepare(&mut store, &[y, x], token).unwrap();
        let mut ids = Vec::new();
        plan.for_each_row(|row| ids.extend(row.entries().map(|(t, v)| (t.0, v.unwrap()))));
        assert_eq!(ids, [(3, Scalar::Bool(true)), (2, Scalar::Undefined)]);
        assert_eq!(plan.retained_bytes(), size);
        let spare = plan.recycle(size).unwrap();
        assert_eq!(drops.get(), 4);
        store.set(x, a, Scalar::Null).unwrap();
        assert!(matches!(
            spare.prepare(&mut store, &[y, x], token),
            Err(Error::Limit)
        ));
        assert_eq!(drops.get(), 5);
        let spare = store
            .prepare_scan(&[x], 3, Ok)
            .unwrap()
            .recycle(usize::MAX)
            .unwrap();
        assert!(matches!(
            spare.prepare(&mut store, &[x, y], Ok),
            Err(Error::Limit)
        ));
        let spare = store
            .prepare_scan(&[y], 1, Ok)
            .unwrap()
            .recycle(usize::MAX)
            .unwrap();
        store.remove(y).unwrap();
        assert!(matches!(
            spare.prepare(&mut store, &[y], Ok),
            Err(Error::Invalid)
        ));
        assert!(
            store
                .prepare_scan(&[x], 2, Ok)
                .unwrap()
                .recycle(0)
                .is_none()
        );
    }
    with_domain(NonZeroU64::MIN, run);
}

#[test]
fn append_after_compaction_reuses_cells_before_extending_the_column() {
    fn check<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
        let mut atoms = domain.heap(6).unwrap();
        let keys: [_; 6] = core::array::from_fn(|_| Key::atom(atoms.insert(()).unwrap()));
        let mut store = Dictionary::<L>::new(domain, limits(1, 5)).unwrap();
        let row = store.create().unwrap();
        for &k in &keys[..4] {
            store.set(row, k, Scalar::Null).unwrap();
        }
        store.delete(row, keys[1]).unwrap();
        store.compact();
        for &k in &keys[1..5] {
            store.set(row, k, Scalar::Bool(true)).unwrap();
        }
        assert_eq!(store.set(row, keys[5], Scalar::Null), Err(Error::Limit));
        store.trim().unwrap();
        assert_eq!(store.get(row, keys[0]), Ok(Some(Scalar::Null)));
        for &k in &keys[1..5] {
            assert_eq!(store.get(row, k), Ok(Some(Scalar::Bool(true))));
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Packed>(d);
        check::<Mixed>(d);
    });
}

#[test]
fn linear_scan_preserves_payloads_order_and_subsequent_edits() {
    fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut names = d.heap(10).unwrap();
        let keys: [_; 10] = core::array::from_fn(|_| Key::atom(names.insert(()).unwrap()));
        let mut store = Dictionary::<L>::new(d, limits(3, 12)).unwrap();
        let row = store.create().unwrap();
        let other = store.create().unwrap();
        let stale = store.create().unwrap();
        store.remove(stale).unwrap();
        let empty = store.create().unwrap();
        for (i, &k) in keys.iter().enumerate() {
            store.set(row, k, Scalar::Number(i as f64)).unwrap();
        }
        for i in [1, 5, 3, 9, 0] {
            store.delete(row, keys[i]).unwrap();
        }
        for i in [9, 0, 3, 1, 5] {
            store.set(row, keys[i], Scalar::Number(i as f64)).unwrap();
        }
        let raw = 0xfffa_0000_0000_1234;
        store
            .set(row, keys[5], Scalar::Number(f64::from_bits(raw)))
            .unwrap();
        let before = store.retained_bytes();
        for _ in 0..2 {
            let plan = store.linearize();
            assert_eq!(
                plan.try_for_each(stale, |_, _| panic!()),
                Err(Error::Invalid)
            );
            plan.try_for_each(empty, |_, _| panic!()).unwrap();
            plan.try_for_each_key(empty, |_| panic!()).unwrap();
            assert_eq!(
                plan.try_for_each_key(stale, |_| panic!()),
                Err(Error::Invalid)
            );
            let mut names = Vec::new();
            plan.try_for_each_key(row, |k| {
                names.push(k);
                Ok(())
            })
            .unwrap();
            assert_eq!(names, [2, 4, 6, 7, 8, 9, 0, 3, 1, 5].map(|i| keys[i]));
            let mut visited = 0;
            assert_eq!(
                plan.try_for_each_key(row, |_| {
                    visited += 1;
                    Err(Error::Limit)
                }),
                Err(Error::Limit)
            );
            assert_eq!(visited, 1);
            let mut seen = Vec::new();
            plan.try_for_each(row, |k, v| {
                let Scalar::Number(n) = v else { panic!() };
                seen.push((k, n.to_bits()));
                Ok(())
            })
            .unwrap();
            assert_eq!(
                seen,
                [2, 4, 6, 7, 8, 9, 0, 3, 1, 5]
                    .map(|i| (keys[i], if i == 5 { raw } else { (i as f64).to_bits() }))
            );
            assert_eq!(
                plan.try_for_each(row, |_, _| Err(Error::Limit)),
                Err(Error::Limit)
            );
            assert_eq!(store.retained_bytes(), before);
        }
        for (i, &k) in keys.iter().enumerate() {
            let Some(Scalar::Number(n)) = store.get(row, k).unwrap() else {
                panic!()
            };
            assert_eq!(n.to_bits(), if i == 5 { raw } else { (i as f64).to_bits() });
        }
        store.delete(row, keys[5]).unwrap();
        store.set(other, keys[2], Scalar::Null).unwrap();
        store.delete(row, keys[4]).unwrap();
        store.set(other, keys[4], Scalar::Bool(true)).unwrap();
        let mut seen = Vec::new();
        store
            .linearize()
            .try_for_each(other, |k, v| {
                seen.push((k, v));
                Ok(())
            })
            .unwrap();
        assert_eq!(
            seen,
            [(keys[2], Scalar::Null), (keys[4], Scalar::Bool(true))]
        );
        store.remove(row).unwrap();
        store.trim().unwrap();
        assert_eq!(store.get(other, keys[4]), Ok(Some(Scalar::Bool(true))));
    }
    with_domain(NonZeroU64::MIN, |d| {
        run::<Wide>(d);
        run::<Packed>(d);
        run::<Mixed>(d);
    });
}

#[test]
fn reserving_a_live_index_preserves_order_and_charges_only_capacity() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(33).unwrap();
        let keys: [_; 33] = core::array::from_fn(|_| Key::atom(names.insert(()).unwrap()));
        let mut dict = Dictionary::<Packed>::new(d, limits(2, 33)).unwrap();
        let a = dict.create().unwrap();
        let b = dict.create().unwrap();
        dict.reserve_properties(33).unwrap();
        dict.set(a, keys[0], Scalar::Bool(true)).unwrap();
        dict.set(a, keys[1], Scalar::Null).unwrap();
        dict.set(b, keys[0], Scalar::Undefined).unwrap();
        let before = dict.retained_bytes();
        assert_eq!(dict.edit(a).unwrap().reserve_index(33), Err(Error::Limit));
        assert_eq!(dict.retained_bytes(), before);
        dict.edit(a).unwrap().reserve_index(32).unwrap();
        let after = dict.retained_bytes();
        assert!(after > before);
        assert_eq!(dict.property_count(), 3);
        assert_eq!(dict.get(a, keys[0]), Ok(Some(Scalar::Bool(true))));
        assert_eq!(dict.get(a, keys[1]), Ok(Some(Scalar::Null)));
        dict.edit(a).unwrap().reserve_index(0).unwrap();
        for &k in &keys[2..32] {
            dict.set(a, k, Scalar::Null).unwrap();
        }
        assert_eq!(dict.retained_bytes(), after);
        assert_eq!(dict.keys(a).unwrap().collect::<Vec<_>>(), keys[..32]);
        assert_eq!(dict.set(a, keys[32], Scalar::Null), Err(Error::Limit));
        for &k in &keys[..31] {
            assert!(dict.delete(a, k).unwrap());
        }
        assert!(dict.retained_bytes() < after);
        assert_eq!(dict.get(a, keys[31]), Ok(Some(Scalar::Null)));
    });
}

#[test]
fn growth_allowance_is_bounded_and_does_not_change_live_limits() {
    fn exercise<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut names = d.heap(2101).unwrap();
        let keys: Vec<_> = (0..2101)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        let mut control = Dictionary::<L>::new(d, limits(1, 2100)).unwrap();
        let mut burst = Dictionary::<L>::new(d, limits(1, 2100)).unwrap();
        let a = control.create().unwrap();
        let b = burst.create().unwrap();
        let allowance = 32768;
        burst.set_growth_allowance(allowance);
        let mut grew = false;
        for (i, &key) in keys.iter().take(2100).enumerate() {
            let v = Scalar::Number(i as f64);
            control.set(a, key, v).unwrap();
            burst.set(b, key, v).unwrap();
            let extra = burst
                .retained_bytes()
                .saturating_sub(control.retained_bytes());
            assert!(extra <= allowance);
            grew |= extra > 0;
        }
        assert!(grew);
        assert_eq!(burst.set(b, keys[2100], Scalar::Null), Err(Error::Limit));
        assert_eq!(burst.property_count(), 2100);
        burst.set_growth_allowance(0);
        for &k in &keys[10..2100] {
            burst.delete(b, k).unwrap();
        }
        burst.trim().unwrap();
        for &k in &keys[..10] {
            assert_eq!(burst.get(b, k), control.get(a, k));
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Wide>(d);
        exercise::<Packed>(d);
        exercise::<Mixed>(d);
    });
}

#[test]
fn matching_endpoints_do_not_prove_order_or_contiguity() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(5).unwrap();
        let keys: [_; 5] = core::array::from_fn(|i| {
            let id = names.insert(()).unwrap();
            if i == 2 {
                Key::symbol(id)
            } else {
                Key::atom(id)
            }
        });
        for displaced in [false, true] {
            let mut store = Dictionary::<Packed>::new(d, limits(2, 5)).unwrap();
            let row = store.create().unwrap();
            let other = store.create().unwrap();
            for (i, &k) in keys.iter().enumerate() {
                let owner = if i == (if displaced { 1 } else { 4 }) {
                    other
                } else {
                    row
                };
                store.set(owner, k, Scalar::Number(i as f64)).unwrap();
            }
            let middle = if displaced { 4 } else { 1 };
            for i in [middle, 3] {
                assert!(store.delete(row, keys[i]).unwrap());
                store.set(row, keys[i], Scalar::Number(i as f64)).unwrap();
            }
            for _ in 0..2 {
                let mut expected = [0, 2, middle, 3].into_iter();
                let plan = store.linearize();
                let mut seen = Vec::new();
                plan.try_for_each_key(row, |k| {
                    seen.push(k);
                    Ok(())
                })
                .unwrap();
                assert_eq!(seen, [0, 2, middle, 3].map(|i| keys[i]));
                plan.try_for_each(row, |k, v| {
                    let i = expected.next().unwrap();
                    assert_eq!((k, v), (keys[i], Scalar::Number(i as f64)));
                    Ok(())
                })
                .unwrap();
                assert!(expected.next().is_none());
            }
            let foreign = if displaced { 1 } else { 4 };
            assert!(store.delete(other, keys[foreign]).unwrap());
            for i in [middle, 0, 3, 2] {
                assert!(store.delete(row, keys[i]).unwrap());
            }
        }
    });
}

#[test]
fn own_names_defer_symbols_across_reuse_and_compaction() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(3).unwrap();
        let ids = [0, 1, 2].map(|n| names.insert(n).unwrap());
        let mut store = Dictionary::<Packed>::new(d, limits(2, 6)).unwrap();
        let empty = store.create().unwrap();
        let row = store.create().unwrap();
        assert_eq!(store.own_keys(row).unwrap().next(), None);
        for mask in 0..8 {
            let keys = core::array::from_fn::<_, 3, _>(|i| {
                if mask & (1 << i) == 0 {
                    Key::atom(ids[i])
                } else {
                    Key::symbol(ids[i])
                }
            });
            store.set(empty, keys[0], Scalar::Null).unwrap();
            for key in keys {
                store.set(row, key, Scalar::Undefined).unwrap();
            }
            store.delete(empty, keys[0]).unwrap();
            store.compact();
            for rotated in 0..3 {
                let mut expected = keys;
                expected.rotate_left(rotated);
                expected.sort_by_key(|k| k.is_symbol());
                {
                    let mut iter = store.own_keys(row).unwrap();
                    assert_eq!(iter.next(), Some(expected[0]));
                    assert_eq!(iter.next(), Some(expected[1]));
                    assert_eq!(iter.next(), Some(expected[2]));
                    assert_eq!(iter.next(), None);
                    assert_eq!(iter.next(), None);
                }
                let key = keys[rotated];
                assert!(store.delete(row, key).unwrap());
                store.set(row, key, Scalar::Bool(true)).unwrap();
            }
            for key in keys {
                assert!(store.delete(row, key).unwrap());
            }
        }
    });
}

#[test]
fn own_names_survive_symbol_count_wrap_and_shrink() {
    with_domain(NonZeroU64::MIN, |d| {
        let boundary = u32::from(u16::MAX) + 1;
        let mut names = d.heap(boundary).unwrap();
        let mut store = Dictionary::<Wide>::new(d, limits(1, boundary + 1)).unwrap();
        let row = store.create().unwrap();
        let ids: Vec<_> = (0..boundary).map(|i| names.insert(i).unwrap()).collect();
        let symbols = || ids.iter().copied().map(Key::symbol);
        for key in symbols() {
            store.set(row, key, Scalar::Null).unwrap();
        }
        assert!(store.own_keys(row).unwrap().eq(symbols()));
        let atom = Key::atom(ids[0]);
        store.set(row, atom, Scalar::Undefined).unwrap();
        assert!(
            store
                .own_keys(row)
                .unwrap()
                .eq(core::iter::once(atom).chain(symbols()))
        );
        assert!(store.delete(row, Key::symbol(ids[0])).unwrap());
        assert!(store.delete(row, atom).unwrap());
        assert!(store.own_keys(row).unwrap().eq(symbols().skip(1)));
        for key in symbols().skip(1) {
            assert!(store.delete(row, key).unwrap());
        }
        store.set(row, atom, Scalar::Null).unwrap();
        assert!(store.own_keys(row).unwrap().eq([atom]));
    });
}

#[test]
fn insertion_position_survives_fragmentation_and_maintenance() {
    fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut names = d.heap(64).unwrap();
        let keys: Vec<_> = (0..64)
            .map(|i| {
                let id = names.insert(i).unwrap();
                if i % 3 == 0 {
                    Key::symbol(id)
                } else {
                    Key::atom(id)
                }
            })
            .collect();
        let mut store = Dictionary::<L>::new(d, limits(2, 128)).unwrap();
        let x = store.create().unwrap();
        let y = store.create().unwrap();
        let mut order = Vec::new();
        let verify = |store: &Dictionary<'d, L>, expected: &[Key<'d>]| {
            let fields = store.fields(x).unwrap();
            for (i, &key) in expected.iter().enumerate() {
                let (actual, value) = fields.entry_at(i).unwrap().unwrap();
                assert_eq!(actual, key);
                let Scalar::Number(a) = value else { panic!() };
                let Some(Scalar::Number(b)) = fields.get(key).unwrap() else {
                    panic!()
                };
                assert_eq!(a.to_bits(), b.to_bits());
            }
            assert_eq!(fields.entry_at(expected.len()), Ok(None));
            assert_eq!(fields.entry_at(usize::MAX), Ok(None));
        };
        verify(&store, &order);
        for (i, &key) in keys.iter().enumerate() {
            store.set(y, key, Scalar::Undefined).unwrap();
            store.set(x, key, Scalar::Number(i as f64)).unwrap();
            order.push(key);
            verify(&store, &order);
        }
        for &key in keys.iter().step_by(3) {
            store.delete(x, key).unwrap();
            order.retain(|k| *k != key);
            verify(&store, &order);
        }
        store.remove(y).unwrap();
        store.compact();
        verify(&store, &order);
        for &key in keys.iter().step_by(3).rev() {
            store.set(x, key, Scalar::Number(-0.0)).unwrap();
            order.push(key);
        }
        store
            .set(x, keys[0], Scalar::Number(f64::from_bits(u64::MAX)))
            .unwrap();
        store.trim().unwrap();
        verify(&store, &order);
        let _ = store.linearize();
        verify(&store, &order);
    }
    with_domain(NonZeroU64::MIN, |d| {
        run::<Wide>(d);
        run::<Mixed>(d);
        run::<Packed>(d);
    });
}

#[test]
fn linear_visits_restart_after_errors_and_keep_fragmented_order() {
    fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut keys = d.heap(6).unwrap();
        let names: [_; 6] = core::array::from_fn(|i| {
            let id = keys.insert(i).unwrap();
            if i % 2 == 0 {
                Key::symbol(id)
            } else {
                Key::atom(id)
            }
        });
        let mut store = Dictionary::<L>::new(d, limits(5, 18)).unwrap();
        let [x, y, z, empty, stale] = core::array::from_fn(|_| store.create().unwrap());
        store.remove(stale).unwrap();
        for (i, &k) in names.iter().enumerate() {
            store.set(x, k, Scalar::Number(i as f64)).unwrap();
            store.set(y, k, Scalar::Null).unwrap();
        }
        for (i, &k) in names.iter().enumerate() {
            store.set(z, k, Scalar::Number(i as f64)).unwrap();
        }
        for row in [x, z] {
            store.delete(row, names[2]).unwrap();
            store.set(row, names[2], Scalar::Number(2.0)).unwrap();
        }
        let before = store.retained_bytes();
        {
            let scan = store.linearize();
            assert!(matches!(
                scan.try_for_each(stale, |_, _| panic!()),
                Err(Error::Invalid)
            ));
            scan.try_for_each(empty, |_, _| panic!()).unwrap();
            for row in [z, x, x] {
                let mut count = 0;
                assert_eq!(
                    scan.try_for_each(row, |_, _| {
                        count += 1;
                        if count == 3 {
                            Err(Error::Limit)
                        } else {
                            Ok(())
                        }
                    }),
                    Err(Error::Limit)
                );
                assert_eq!(count, 3);
                for _ in 0..2 {
                    let mut seen = Vec::new();
                    scan.try_for_each(row, |k, v| {
                        seen.push((k, v));
                        Ok(())
                    })
                    .unwrap();
                    assert_eq!(
                        seen,
                        [0, 1, 3, 4, 5, 2].map(|i| (names[i], Scalar::Number(i as f64)))
                    );
                }
            }
        }
        assert_eq!(store.retained_bytes(), before);
        assert!(store.delete(x, names[2]).unwrap());
        assert!(store.delete(z, names[2]).unwrap());
    }
    with_domain(NonZeroU64::MIN, |d| {
        run::<Wide>(d);
        run::<Packed>(d);
        run::<Mixed>(d);
    });
}
