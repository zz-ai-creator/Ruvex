use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, Local, SLOTS, with_domain};
use ruvex_object::{Key, Limits, Root, flexible::Objects};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

type Model<'d> = Vec<(Key<'d>, Scalar<'d>)>;

fn edit<'d, L: Layout<'d>, const N: usize>(
    store: &mut Objects<'d, L, N>,
    row: Local<'d>,
    model: &mut Model<'d>,
    key: Key<'d>,
    value: Option<Scalar<'d>>,
) {
    let position = model.iter().position(|&(name, _)| name == key);
    if let Some(value) = value {
        store.set(row, key, value).unwrap();
        if let Some(i) = position {
            model[i].1 = value;
        } else {
            model.push((key, value));
        }
    } else {
        assert_eq!(store.delete(row, key), Ok(position.is_some()));
        if let Some(i) = position {
            model.remove(i);
        }
    }
    assert_eq!(store.get(row, key), Ok(value));
}

fn verify<'d, L: Layout<'d>, const N: usize>(
    store: &Objects<'d, L, N>,
    rows: [Local<'d>; 2],
    models: &[Model<'d>; 2],
    keys: &[Key<'d>],
) {
    assert_eq!(store.len(), rows.len());
    let count = models.iter().map(Vec::len).sum::<usize>();
    assert_eq!(store.property_count(), count);
    assert_eq!(store.escapes(), 0);
    for (row, model) in rows.into_iter().zip(models) {
        let fields = store.fields(row).unwrap();
        let mut expected = model.iter();
        let before = store.retained_bytes();
        store
            .try_for_each_field(row, |key, value| {
                assert_eq!(expected.next(), Some(&(key, value)));
                Ok(())
            })
            .unwrap();
        assert_eq!(expected.next(), None);
        let mut positions = model.iter();
        let receiver = store.scan(row).unwrap();
        let checked = receiver.fields();
        assert_eq!(checked.entries().len(), model.len());
        receiver
            .try_for_each_ref(|field| {
                let &(key, value) = positions.next().unwrap();
                assert_eq!(field.key(), key);
                let point = fields.get_ref(key).unwrap();
                assert_eq!(checked.get_ref(key).unwrap().value()?, value);
                assert_eq!(point.key(), key);
                assert_eq!(field.value()?, value);
                assert_eq!(point.value()?, value);
                let number = match value {
                    Scalar::Number(n) => Some(n.to_bits()),
                    _ => None,
                };
                assert_eq!(field.number()?.map(f64::to_bits), number);
                assert_eq!(point.number()?.map(f64::to_bits), number);
                assert_eq!(
                    field.nullish(),
                    matches!(value, Scalar::Null | Scalar::Undefined)
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(positions.len(), 0);
        let batch = store.borrow_fields(&[row], model.len()).unwrap();
        let resolved = batch.rows().next().unwrap();
        for _ in 0..2 {
            let mut expected = model.iter();
            resolved
                .try_for_each(|key, value| {
                    assert_eq!(expected.next(), Some(&(key, value)));
                    Ok(())
                })
                .unwrap();
            assert_eq!(expected.next(), None);
        }
        assert_eq!(store.retained_bytes(), before);
        let mut entries = fields.entries();
        for (i, &pair) in model.iter().enumerate() {
            assert_eq!(entries.len(), model.len() - i);
            assert_eq!(entries.next(), Some(Ok(pair)));
        }
        assert_eq!(entries.len(), 0);
        assert_eq!(entries.next(), None);
        let names = model.iter().map(|&(key, _)| key);
        assert!(store.keys(row).unwrap().eq(names.clone()));
        let atoms = names.clone().filter(|k| !k.is_symbol());
        let symbols = names.filter(|k| k.is_symbol());
        assert!(store.own_keys(row).unwrap().eq(atoms.chain(symbols)));
        for &key in keys {
            let expected = model.iter().find(|p| p.0 == key).map(|p| p.1);
            assert_eq!(store.get(row, key), Ok(expected), "N={N}, {row:?}, {key:?}");
        }
    }
}

fn exercise<'d, L: Layout<'d>, const N: usize>(
    domain: &mut Domain<'d>,
    limits: Limits,
    keys: &[Key<'d>],
) {
    let mut store = Objects::<L, N>::new(domain, limits).unwrap();
    let mut rows = [(); 2].map(|_| store.create().unwrap());
    let mut models = [(); 2].map(|_| Vec::new());
    verify(&store, rows, &models, keys);

    // Identical prefixes must retain different values even when one row
    // replaces a field, deletes an interior key and appends it at the end.
    for (i, &key) in keys.iter().enumerate() {
        let values = [key.as_scalar(), Scalar::Number(i as f64)];
        for (j, value) in values.into_iter().enumerate() {
            edit(&mut store, rows[j], &mut models[j], key, Some(value));
        }
        verify(&store, rows, &models, keys);
    }
    let key = keys[keys.len() / 2];
    for change in [Some(Scalar::Null), None, None, Some(Scalar::Undefined)] {
        edit(&mut store, rows[0], &mut models[0], key, change);
        verify(&store, rows, &models, keys);
    }

    // Shrink from both ends and the middle, then grow into recycled slots.
    while !models[0].is_empty() {
        let n = models[0].len();
        let at = [0, n - 1, n / 2][n % 3];
        let key = models[0][at].0;
        edit(&mut store, rows[0], &mut models[0], key, None);
        verify(&store, rows, &models, keys);
    }

    let mut seed = 0x8945_e6d3u32;
    for step in 1..=512 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let i = (seed & 1) as usize;
        let key = keys[(seed >> 8) as usize % keys.len()];
        let row = rows[i];
        if step % 101 == 0 {
            store.remove(row).unwrap();
            models[i].clear();
            rows[i] = store.create().unwrap();
            assert_ne!(row, rows[i]);
            assert_eq!(store.get(row, key), Err(Error::Invalid));
            assert_eq!(store.set(row, key, Scalar::Null), Err(Error::Invalid));
            assert_eq!(store.delete(row, key), Err(Error::Invalid));
            assert_eq!(store.remove(row), Err(Error::Invalid));
            assert!(matches!(store.fields(row), Err(Error::Invalid)));
            assert!(matches!(store.keys(row), Err(Error::Invalid)));
            assert!(matches!(store.own_keys(row), Err(Error::Invalid)));
        } else {
            let value = match seed >> 29 {
                0..=2 => None,
                3 => Some(Scalar::Undefined),
                4 => Some(Scalar::Bool(seed & 2 != 0)),
                5 => Some(Scalar::Object(row)),
                6 => Some(key.as_scalar()),
                _ => Some(Scalar::Number(f64::from(step) + 0.5)),
            };
            edit(&mut store, row, &mut models[i], key, value);
        }
        verify(&store, rows, &models, keys);
    }
    for row in rows {
        store.remove(row).unwrap();
    }
    assert!(store.is_empty());
    assert_eq!(store.property_count(), 0);
    assert_eq!(store.escapes(), 0);
}

fn layouts<'d, const N: usize>(d: &mut Domain<'d>, limits: Limits, keys: &[Key<'d>]) {
    exercise::<Wide, N>(d, limits, keys);
    exercise::<Packed, N>(d, limits, keys);
    exercise::<Mixed, N>(d, limits, keys);
}

fn compare(shapes: u32, shape_keys: u32) {
    with_domain(NonZeroU64::MIN, |domain| {
        // Allocate the intervening identities too, so selected positions
        // are genuinely strided. Both families share each low payload.
        let mut names = domain.heap(16 * 29).unwrap();
        let mut keys = Vec::new();
        for i in 0..16 * 29 {
            let id = names.insert(i).unwrap();
            if i % 29 == 0 {
                keys.extend([Key::symbol(id), Key::atom(id)]);
            }
        }
        let limits = Limits {
            objects: 2,
            properties: 2 * keys.len() as u32,
            shapes,
            shape_keys,
            escapes: 0,
        };
        layouts::<0>(domain, limits, &keys);
        layouts::<1>(domain, limits, &keys);
        layouts::<2>(domain, limits, &keys);
        layouts::<4>(domain, limits, &keys);
    });
}

#[test]
fn independent_edits_preserve_order_and_identity() {
    compare(1024, 32768);
}

#[test]
fn exhausted_prefix_budgets_preserve_the_same_edits() {
    compare(8, 32768);
    compare(1024, 15);
}

fn trace<'d, L: Layout<'d>, const N: usize>(
    store: &Objects<'d, L, N>,
    mut expected: Vec<Root<'d>>,
) {
    let count = expected.len();
    let visited = store.visit_storage_roots(|root| {
        let i = expected
            .iter()
            .position(|&r| r == root)
            .expect("extra root");
        expected.swap_remove(i);
    });
    assert_eq!(visited, Ok(count));
    assert!(expected.is_empty(), "missing roots {expected:?}");
}

fn nan<'d>(payload: u16) -> Scalar<'d> {
    Scalar::Number(f64::from_bits(0xffff_0000_0000_0000 | u64::from(payload)))
}

fn bits(value: Option<Scalar<'_>>) -> u64 {
    let Some(Scalar::Number(n)) = value else {
        panic!("missing numeric value");
    };
    n.to_bits()
}

fn compact<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
    let mut names = d.heap(129).unwrap();
    let keys: Vec<_> = (0..129)
        .map(|_| Key::atom(names.insert(()).unwrap()))
        .collect();
    let limits = Limits {
        objects: 2,
        shapes: 129,
        shape_keys: 128 * 129 / 2,
        properties: 129,
        escapes: 2,
    };
    let mut store = Objects::<L, 2>::new(d, limits).unwrap();
    let row = store.create().unwrap();
    let peer = store.create().unwrap();
    let object = Scalar::Object(peer);
    let text = keys[64].as_scalar();
    for (i, &key) in keys[..128].iter().enumerate() {
        let value = match i {
            0 => nan(1),
            1 => object,
            63 => nan(2),
            64 => keys[63].as_scalar(),
            _ => Scalar::Null,
        };
        store.set(row, key, value).unwrap();
    }
    store.set(peer, keys[0], object).unwrap();
    let shared: Vec<_> = keys[..128].iter().copied().map(Root::Key).collect();
    // Reordering an existing name keeps its one shared key root. Only the
    // new name needs a private root. The old reference value must be gone.
    for i in [63, 64] {
        assert_eq!(store.delete(row, keys[i]), Ok(true));
        assert_eq!(store.get(row, keys[i]), Ok(None));
    }
    assert_eq!(store.escapes(), usize::from(packed));
    store.set(row, keys[64], text).unwrap();
    store.set(row, keys[128], nan(3)).unwrap();
    let mut payloads = Vec::new();
    store
        .try_for_each_field(row, |key, value| {
            if let Scalar::Number(n) = value
                && n.is_nan()
            {
                payloads.push((key, n.to_bits()));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        payloads,
        [
            (keys[0], bits(Some(nan(1)))),
            (keys[128], bits(Some(nan(3))))
        ]
    );
    let mut expected = shared.clone();
    expected.push(Root::Key(keys[128]));
    expected.extend([Root::Value(object), Root::Value(object), Root::Value(text)]);
    trace(&store, expected);

    // Both the old prefix and the private suffix contribute survivors.
    // Compact through successive quarter-full boundaries into inline cells.
    let before = store.retained_bytes();
    for &key in keys[2..63].iter().chain(&keys[65..128]) {
        assert_eq!(store.delete(row, key), Ok(true));
    }
    let remaining = [keys[0], keys[1], keys[64], keys[128]];
    assert!(store.keys(row).unwrap().eq(remaining));
    assert_eq!(store.get(row, keys[1]), Ok(Some(object)));
    assert_eq!(store.get(row, keys[64]), Ok(Some(text)));
    assert_eq!(store.delete(row, keys[1]), Ok(true));
    assert_eq!(store.delete(row, keys[64]), Ok(true));
    assert!(store.retained_bytes() < before);
    assert_eq!(store.property_count(), 3);
    assert_eq!(store.escapes(), 2 * usize::from(packed));
    assert_eq!(bits(store.get(row, keys[0]).unwrap()), bits(Some(nan(1))));
    assert_eq!(bits(store.get(row, keys[128]).unwrap()), bits(Some(nan(3))));
    let mut expected = shared.clone();
    expected.extend([
        Root::Key(keys[0]),
        Root::Key(keys[128]),
        Root::Value(object),
    ]);
    trace(&store, expected);
    store.remove(row).unwrap();
    assert_eq!(store.escapes(), 0);
    store.remove(peer).unwrap();
    trace(&store, shared);
}

#[test]
fn compaction_transfers_live_words_and_traces_physical_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        compact::<Wide>(d, false);
        compact::<Packed>(d, true);
        compact::<Mixed>(d, true);
    });
}

fn failed_writes<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(4).unwrap();
    let [a, b, c, e] = [(); 4].map(|_| Key::atom(names.insert(()).unwrap()));
    let limits = Limits {
        objects: 2,
        shapes: 4,
        shape_keys: 6,
        properties: 4,
        escapes: 1,
    };
    let mut store = Objects::<L, 2>::new(d, limits).unwrap();
    let x = store.create().unwrap();
    let y = store.create().unwrap();
    store.set(y, a, nan(7)).unwrap();
    store.set(x, a, Scalar::Undefined).unwrap();
    store.set(x, b, Scalar::Object(y)).unwrap();
    // Failure after preparing the third shared transition must not publish it.
    assert_eq!(store.set(x, c, nan(8)), Err(Error::Limit));
    assert_eq!((store.shape_count(), store.shape_key_count()), (3, 3));
    assert_eq!(store.set(x, b, nan(8)), Err(Error::Limit));
    assert_eq!(store.get(x, b), Ok(Some(Scalar::Object(y))));
    assert!(store.keys(x).unwrap().eq([a, b]));
    assert_eq!(store.delete(x, a), Ok(true));
    // Failed reuse, replacement and append must preserve the private index.
    assert_eq!(store.set(x, c, nan(8)), Err(Error::Limit));
    store.set(x, c, Scalar::Null).unwrap();
    assert_eq!(store.set(x, c, nan(8)), Err(Error::Limit));
    assert_eq!(store.set(x, e, nan(8)), Err(Error::Limit));
    assert_eq!(store.get(x, c), Ok(Some(Scalar::Null)));
    assert_eq!(store.get(x, e), Ok(None));
    assert_eq!(bits(store.get(y, a).unwrap()), bits(Some(nan(7))));
    assert_eq!((store.property_count(), store.escapes()), (3, 1));
    assert!(store.keys(x).unwrap().eq([b, c]));
    store.remove(y).unwrap();
    store.set(x, e, nan(8)).unwrap();
    assert_eq!(store.delete(x, e), Ok(true));
    store.set(x, c, nan(9)).unwrap();
    assert_eq!(bits(store.get(x, c).unwrap()), bits(Some(nan(9))));
    store.remove(x).unwrap();
    assert_eq!((store.property_count(), store.escapes()), (0, 0));
}

#[test]
fn full_escape_heap_rejects_edits_without_consuming_names_or_slots() {
    with_domain(NonZeroU64::MIN, |d| {
        failed_writes::<Packed>(d);
        failed_writes::<Mixed>(d);
    });
}

#[test]
fn retired_escape_refresh_remaps_both_shared_and_private_values() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(3).unwrap();
        let [a, b, c] = [(); 3].map(|_| Key::atom(names.insert(()).unwrap()));
        let limits = Limits {
            objects: 1,
            shapes: 2,
            shape_keys: 1,
            properties: 3,
            escapes: 3,
        };
        let mut store = Objects::<Mixed, 2>::new(d, limits).unwrap();
        let row = store.create().unwrap();
        store.set(row, a, nan(7)).unwrap();
        store.set(row, b, nan(9)).unwrap();
        assert_eq!(store.refresh_escapes(d), Ok(false));
        for i in 1..=u16::MAX {
            store.set(row, c, nan(i)).unwrap();
        }
        assert_eq!(store.set(row, c, nan(0)), Err(Error::Limit));
        let last = bits(Some(nan(u16::MAX)));
        assert_eq!(bits(store.get(row, c).unwrap()), last);
        assert_eq!(store.delete(row, c), Ok(true));
        assert_eq!(store.set(row, c, nan(0)), Err(Error::Limit));
        assert_eq!(store.reclaim_escapes(d), Err(Error::Invalid));
        assert_eq!(store.refresh_escapes(d), Ok(true));
        assert_eq!(store.reclaim_escapes(d), Ok(0));
        assert_eq!(bits(store.get(row, a).unwrap()), bits(Some(nan(7))));
        assert_eq!(bits(store.get(row, b).unwrap()), bits(Some(nan(9))));
        store.set(row, c, nan(0)).unwrap();
        assert!(store.keys(row).unwrap().eq([a, b, c]));
        assert_eq!(store.escapes(), 3);
    });
}

#[test]
fn capacity_and_identity_checks_precede_publication_and_slot_reuse() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = Limits {
            objects: 2,
            shapes: 2,
            shape_keys: 1,
            properties: 2,
            escapes: 1,
        };
        let owners = d.remaining_owners();
        for bad in [
            Limits {
                shapes: 0,
                ..limits
            },
            Limits {
                objects: SLOTS + 1,
                ..limits
            },
            Limits {
                escapes: SLOTS + 1,
                ..limits
            },
        ] {
            assert!(matches!(Objects::<Packed>::new(d, bad), Err(Error::Limit)));
            assert_eq!(d.remaining_owners(), owners);
        }
        let mut store = Objects::<Packed>::new(d, limits).unwrap();
        let mut foreign = Objects::<Packed>::new(d, limits).unwrap();
        let mut names = d.heap(2).unwrap();
        let a = Key::atom(names.insert(()).unwrap());
        let b = Key::symbol(names.insert(()).unwrap());
        let old = store.create().unwrap();
        let peer = store.create().unwrap();
        assert_eq!(store.create(), Err(Error::Limit));
        store.set(old, a, Scalar::Null).unwrap();
        store.set(old, b, nan(1)).unwrap();
        assert_eq!(store.set(peer, a, Scalar::Undefined), Err(Error::Limit));
        store.set(old, b, nan(2)).unwrap();
        assert_eq!(bits(store.get(old, b).unwrap()), bits(Some(nan(2))));
        store.remove(old).unwrap();
        let fresh = store.create().unwrap();
        assert_ne!(old, fresh);
        assert_eq!(store.get(fresh, b), Ok(None));
        store.set(fresh, a, Scalar::Undefined).unwrap();
        store.set(peer, a, Scalar::Bool(true)).unwrap();
        assert_eq!(store.set(fresh, b, nan(3)), Err(Error::Limit));
        for bad in [old, foreign.create().unwrap(), a.handle()] {
            assert_eq!(store.get(bad, a), Err(Error::Invalid));
            assert_eq!(store.set(bad, b, nan(3)), Err(Error::Invalid));
            assert_eq!(store.delete(bad, a), Err(Error::Invalid));
            assert_eq!(store.remove(bad), Err(Error::Invalid));
        }
        assert_eq!((store.property_count(), store.escapes()), (2, 0));
        assert_eq!(store.get(fresh, a), Ok(Some(Scalar::Undefined)));
        assert_eq!(store.get(peer, a), Ok(Some(Scalar::Bool(true))));
        assert_eq!(store.delete(peer, a), Ok(true));
        store.set(fresh, b, nan(3)).unwrap();
        assert_eq!(bits(store.get(fresh, b).unwrap()), bits(Some(nan(3))));
    });
}

fn scan_edits<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>) {
    let mut names = d.heap(9).unwrap();
    let mut keys = Vec::new();
    for _ in 0..9 {
        let id = names.insert(()).unwrap();
        keys.extend([Key::atom(id), Key::symbol(id)]);
    }
    let limits = Limits {
        objects: 2,
        shapes: 17,
        shape_keys: 16 * 17 / 2,
        properties: 18,
        escapes: 0,
    };
    let mut store = Objects::<L, N>::new(d, limits).unwrap();
    let stale = store.create().unwrap();
    store.remove(stale).unwrap();
    let rows = [(); 2].map(|_| store.create().unwrap());
    let mut models = [(); 2].map(|_| Vec::new());
    let mut change = |i: usize, value, scan_now: bool| {
        edit(&mut store, rows[0], &mut models[0], keys[i], value);
        verify(&store, rows, &models, &keys);
        if !scan_now {
            return;
        }
        assert_eq!(
            store.try_for_each_field(stale, |_, _| panic!("visited stale row")),
            Err(Error::Invalid)
        );
        for stop in 1..=models[0].len() {
            let mut calls = 0;
            let result = store.try_for_each_field(rows[0], |key, value| {
                assert_eq!(models[0][calls], (key, value));
                calls += 1;
                if calls == stop {
                    Err(Error::Limit)
                } else {
                    Ok(())
                }
            });
            assert_eq!((result, calls), (Err(Error::Limit), stop));
        }
        let scan = store.linearize();
        assert_eq!(
            scan.try_for_each(stale, |_, _| panic!("visited stale row")),
            Err(Error::Invalid)
        );
        for (row, model) in rows.into_iter().zip(&models) {
            // Stop at every possible entry, then repeat two complete passes
            // on the same borrow. The second receiver remains empty.
            for stop in (1..=model.len()).chain([0, 0]) {
                let mut n = 0;
                let result = scan.try_for_each(row, |key, value| {
                    assert_eq!(model[n], (key, value));
                    n += 1;
                    if n == stop {
                        return Err(Error::Allocation);
                    }
                    Ok(())
                });
                if stop == 0 {
                    assert_eq!((result, n), (Ok(()), model.len()));
                } else {
                    assert_eq!((result, n), (Err(Error::Allocation), stop));
                }
            }
        }
        verify(&store, rows, &models, &keys);
    };
    for (i, &key) in keys[..16].iter().enumerate() {
        change(i, Some(key.as_scalar()), true);
    }
    // Leave the first rotation unprepared until the fifth restore has
    // filled and packed the promoted order log. Then scan between edits.
    for round in 0..3 {
        for i in 0..6 {
            change(i, None, round != 0);
            let value = Scalar::Number((round * 6 + i) as f64);
            change(i, Some(value), round != 0 || i == 5);
        }
    }
    for i in [1, 3, 5] {
        change(i, None, true);
    }
    change(16, Some(Scalar::Object(rows[1])), true);
    change(5, Some(Scalar::Undefined), true);
    change(16, None, true);
    change(17, Some(keys[17].as_scalar()), true);
    // Keep two original names and two suffix entries through contraction.
    for i in (6..16).chain([0]) {
        change(i, None, true);
    }
    change(5, Some(Scalar::Bool(true)), true);
    change(3, Some(Scalar::Null), true);
    change(4, None, true);
    change(16, Some(Scalar::Object(rows[0])), true);
    assert!(
        models[0]
            .iter()
            .map(|p| p.0)
            .eq([2, 5, 17, 3, 16].map(|i| keys[i]))
    );
}

#[test]
fn repeated_scans_preserve_order_and_stop_at_the_first_error() {
    with_domain(NonZeroU64::MIN, |d| {
        scan_edits::<Wide, 0>(d);
        scan_edits::<Packed, 2>(d);
        scan_edits::<Mixed, 4>(d);
    });
}

fn shared_capacity<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>) {
    const WIDTH: u32 = 256;
    const ROWS: usize = 12;
    let mut names = d.heap(WIDTH).unwrap();
    let keys: Vec<_> = (0..WIDTH)
        .map(|_| Key::atom(names.insert(()).unwrap()))
        .collect();
    let limits = Limits {
        objects: ROWS as u32,
        shapes: WIDTH + 1,
        shape_keys: WIDTH * (WIDTH + 1) / 2,
        properties: WIDTH + ROWS as u32 - 1,
        escapes: 0,
    };
    let mut store = Objects::<L, N>::new(d, limits).unwrap();
    // Build the shared path once and include every receiver header in
    // the baseline. Only each receiver's value capacity should now vary.
    let first = store.create().unwrap();
    for &key in &keys {
        store.set(first, key, Scalar::Null).unwrap();
    }
    store.remove(first).unwrap();
    let rows = [(); ROWS].map(|_| store.create().unwrap());
    let base = store.retained_bytes();
    for (i, &row) in rows.iter().enumerate() {
        for &key in &keys {
            store.set(row, key, Scalar::Object(row)).unwrap();
        }
        assert_eq!(store.property_count(), keys.len() + i);
        assert!(store.retained_bytes() >= base + keys.len() * size_of::<L::Cell>());
        for &key in keys[1..].iter().rev() {
            assert_eq!(store.delete(row, key), Ok(true));
        }
        // A single live cell may retain at most four cells of capacity.
        let bound = base + (i + 1) * 4 * size_of::<L::Cell>();
        assert!(store.retained_bytes() <= bound, "N={N}, row {i}");
        assert_eq!(store.shape_count(), limits.shapes as usize);
        assert_eq!(store.shape_key_count(), limits.shape_keys as usize);
        assert_eq!(store.property_count(), i + 1);
        for &prior in &rows[..=i] {
            assert!(store.keys(prior).unwrap().eq([keys[0]]));
            assert_eq!(store.get(prior, keys[0]), Ok(Some(Scalar::Object(prior))));
        }
    }
}

#[test]
fn reverse_deletion_releases_capacity_across_a_shared_path() {
    with_domain(NonZeroU64::MIN, |d| {
        shared_capacity::<Wide, 0>(d);
        shared_capacity::<Packed, 0>(d);
        shared_capacity::<Mixed, 1>(d);
        shared_capacity::<Wide, 2>(d);
        shared_capacity::<Packed, 4>(d);
    });
}

fn private_cluster<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>, keys: &[Key<'d>]) {
    let (prefix, cluster) = keys.split_at(12);
    let limits = Limits {
        objects: 2,
        shapes: 13,
        shape_keys: 12 * 13 / 2,
        properties: 24,
        escapes: 0,
    };
    let mut store = Objects::<L, N>::new(d, limits).unwrap();
    let rows = [(); 2].map(|_| store.create().unwrap());
    let mut models = [(); 2].map(|_| Vec::new());
    for &key in prefix {
        edit(
            &mut store,
            rows[0],
            &mut models[0],
            key,
            Some(key.as_scalar()),
        );
    }
    edit(
        &mut store,
        rows[1],
        &mut models[1],
        prefix[0],
        Some(Scalar::Null),
    );
    // Promote the prefix order before the first private insertion. Keep
    // enough shared fields live to drain the suffix without shrinking.
    for &key in &prefix[..5] {
        edit(&mut store, rows[0], &mut models[0], key, None);
    }
    let shared = models[0].len();
    let prefix_roots: Vec<_> = prefix.iter().copied().map(Root::Key).collect();
    let mut change = |key, value| {
        edit(&mut store, rows[0], &mut models[0], key, value);
        verify(&store, rows, &models, keys);
        let mut roots = prefix_roots.clone();
        roots.extend(models[0][shared..].iter().map(|&(k, _)| Root::Key(k)));
        roots.extend(models[0].iter().map(|&(_, v)| Root::Value(v)));
        trace(&store, roots);
    };
    for &key in cluster {
        change(key, Some(key.as_scalar()));
    }
    for i in 0..cluster.len() {
        change(cluster[i * 7 % cluster.len()], None);
    }
    // Restored prefix names now have a private key root as well as the
    // shared one. Their old value slots have already been reused.
    for &key in cluster[..11].iter().chain(&prefix[..5]) {
        change(key, Some(Scalar::Object(rows[1])));
    }
    store.remove(rows[0]).unwrap();
    trace(&store, prefix_roots);
    assert_eq!(store.property_count(), 1);
}

#[test]
fn wrapped_private_clusters_can_be_drained_and_refilled_after_prefix_promotion() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(945).unwrap();
        let ids: Vec<_> = (0..945).map(|_| names.insert(()).unwrap()).collect();
        let mut keys: Vec<_> = ids[..12].iter().copied().map(Key::symbol).collect();
        // These first-generation atoms of owner one hash to the last
        // bucket at every power-of-two capacity through 64.
        keys.extend(
            [
                46, 101, 135, 190, 279, 334, 368, 423, 512, 567, 656, 711, 745, 800, 889, 944,
            ]
            .map(|i| Key::atom(ids[i])),
        );
        private_cluster::<Wide, 0>(d, &keys);
        private_cluster::<Packed, 2>(d, &keys);
        private_cluster::<Mixed, 4>(d, &keys);
    });
}

fn private_failures<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut names = d.heap(25).unwrap();
    let keys: Vec<_> = (0..25)
        .map(|_| Key::atom(names.insert(()).unwrap()))
        .collect();
    let limits = Limits {
        objects: 1,
        shapes: 1,
        shape_keys: 0,
        properties: 17,
        escapes: 1,
    };
    let mut store = Objects::<L, 4>::new(d, limits).unwrap();
    let row = store.create().unwrap();
    store.set(row, keys[0], nan(1)).unwrap();
    let mut order = vec![keys[0]];
    // Fail at every growth boundary, then repeat with gaps in the order
    // log and free value slots. A failed attempt cannot publish a root.
    for (i, &key) in keys.iter().enumerate().skip(1) {
        if i == 17 {
            for &removed in keys[1..17].iter().step_by(2) {
                assert_eq!(store.delete(row, removed), Ok(true));
                order.retain(|&k| k != removed);
            }
        }
        assert_eq!(store.set(row, key, nan(2)), Err(Error::Limit));
        assert_eq!(store.get(row, key), Ok(None));
        assert_eq!(store.property_count(), order.len());
        assert!(store.keys(row).unwrap().eq(order.iter().copied()));
        assert_eq!(bits(store.get(row, keys[0]).unwrap()), bits(Some(nan(1))));
        let mut roots = vec![Root::Key(keys[0])];
        for &live in &order[1..] {
            assert_eq!(store.get(row, live), Ok(Some(live.as_scalar())));
            roots.extend([Root::Key(live), Root::Value(live.as_scalar())]);
        }
        trace(&store, roots);
        store.set(row, key, key.as_scalar()).unwrap();
        order.push(key);
    }
    assert_eq!(store.delete(row, keys[0]), Ok(true));
    store.set(row, keys[1], nan(3)).unwrap();
    assert_eq!(bits(store.get(row, keys[1]).unwrap()), bits(Some(nan(3))));
    assert!(
        store
            .keys(row)
            .unwrap()
            .eq(order[1..].iter().copied().chain([keys[1]]))
    );
    store.remove(row).unwrap();
    assert_eq!((store.property_count(), store.escapes()), (0, 0));
    trace(&store, Vec::new());
}

#[test]
fn failed_private_growth_and_slot_reuse_keep_the_previous_index_and_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        private_failures::<Packed>(d);
        private_failures::<Mixed>(d);
    });
}

#[test]
fn visit_checks_atom_liveness_at_use_and_preserves_name_families() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut heap = d.heap(1).unwrap();
        let old = heap.insert(89_u32).unwrap();
        let mut table = d.table(1).unwrap();
        let stable = table.insert(53_u32).unwrap();
        let mut store = Objects::<Mixed, 2>::new(
            d,
            Limits {
                objects: 1,
                shapes: 4,
                shape_keys: 8,
                properties: 3,
                escapes: 0,
            },
        )
        .unwrap();
        let row = store.create().unwrap();
        for key in [Key::atom(stable), Key::atom(old), Key::symbol(stable)] {
            store.set(row, key, Scalar::Null).unwrap();
        }
        heap.remove(old);
        let new = heap.insert(42).unwrap();
        assert_eq!(Key::atom(new).atom_value(&heap), Some(&42));
        let mut results = Vec::new();
        store
            .try_for_each_field(row, |key, _| {
                results.push((
                    key.table_value(&table).copied(),
                    key.atom_value(&heap).copied(),
                ));
                Ok(())
            })
            .unwrap();
        assert_eq!(results, [(Some(53), None), (None, None), (None, None)]);
    });
}

#[test]
fn bound_names_reject_stale_foreign_and_symbol_keys() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(4).unwrap();
        let mut table = d.table(4).unwrap();
        let id = names.insert(5).unwrap();
        let atom = Key::atom(id);
        let foreign = table.insert(9).unwrap();
        let limits = Limits {
            objects: 3,
            properties: 8,
            shapes: 4,
            shape_keys: 6,
            escapes: 1,
        };
        let mut store = Objects::<Mixed, 4>::new(d, limits).unwrap();
        let a = store.create().unwrap();
        let b = store.create().unwrap();
        store.set(a, atom, nan(5)).unwrap();
        assert!(matches!(
            store.bind_atoms(&[a], &names, 0),
            Err(Error::Limit)
        ));
        assert!(matches!(
            store.bind_table(&[a], &table, 4),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            store.bind_atoms(&[a, b, b, b], &names, 8),
            Err(Error::Limit)
        ));
        let plan = store.bind_atoms(&[b, a, a], &names, 2).unwrap();
        for _ in 0..2 {
            let mut rows = plan.rows();
            assert_eq!(rows.len(), 3);
            rows.next()
                .unwrap()
                .try_for_each(|_, _| panic!("empty row"))
                .unwrap();
            for row in rows {
                row.try_for_each_ref(|&name, cell| {
                    assert_eq!(name, 5);
                    assert_eq!(cell.number()?.unwrap().to_bits(), bits(Some(nan(5))));
                    assert!(!cell.nullish());
                    Ok(())
                })
                .unwrap();
                row.try_for_each(|&name, v| {
                    assert_eq!(name, 5);
                    assert_eq!(bits(Some(v)), bits(Some(nan(5))));
                    Ok(())
                })
                .unwrap();
            }
        }
        drop(plan);
        store.set(b, Key::symbol(id), Scalar::Null).unwrap();
        assert!(matches!(
            store.bind_atoms(&[a, b], &names, 4),
            Err(Error::Invalid)
        ));
        store.remove(b).unwrap();
        assert!(matches!(store.scan(b), Err(Error::Invalid)));
        assert!(matches!(store.edit(b), Err(Error::Invalid)));
        assert!(matches!(
            store.bind_atoms(&[b], &names, 4),
            Err(Error::Invalid)
        ));
        names.remove(id).unwrap();
        names.insert(5).unwrap();
        assert!(matches!(
            store.bind_atoms(&[a], &names, 4),
            Err(Error::Invalid)
        ));
        store.delete(a, atom).unwrap();
        store.set(a, Key::atom(foreign), Scalar::Null).unwrap();
        let plan = store.bind_table(&[a], &table, 1).unwrap();
        plan.rows()
            .next()
            .unwrap()
            .try_for_each(|&key, v| {
                assert_eq!((key, v), (9, Scalar::Null));
                Ok(())
            })
            .unwrap();
    });
}

#[test]
fn hidden_indexed_prefix_reused_by_private_names() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(32).unwrap();
        let keys: Vec<_> = (0..32)
            .map(|i| Key::atom(names.insert(i).unwrap()))
            .collect();
        let limits = Limits {
            objects: 2,
            properties: 32,
            shapes: 20,
            shape_keys: 200,
            escapes: 1,
        };
        let mut store = Objects::<Packed, 4>::new(d, limits).unwrap();
        let id = store.create().unwrap();
        for &k in &keys[..16] {
            store.set(id, k, Scalar::Null).unwrap();
        }
        {
            let mut edit = store.edit(id).unwrap();
            assert_eq!(edit.replace(keys[1], nan(7)), Ok(true));
            assert_eq!(edit.replace(keys[2], nan(8)), Err(Error::Limit));
            assert_eq!(edit.replace(keys[17], Scalar::Null), Ok(false));
        }
        assert_eq!(bits(store.get(id, keys[1]).unwrap()), bits(Some(nan(7))));
        assert_eq!(store.get(id, keys[2]), Ok(Some(Scalar::Null)));
        for i in 0..16 {
            assert_eq!(store.delete(id, keys[i]), Ok(true));
            store.set(id, keys[i + 16], Scalar::Bool(false)).unwrap();
        }
        for i in 0..16 {
            let mut edit = store.edit(id).unwrap();
            assert_eq!(edit.replace(keys[i], Scalar::Null), Ok(false));
            assert_eq!(
                edit.replace(keys[i + 16], Scalar::Number(i as f64)),
                Ok(true)
            );
        }
        assert_eq!(store.escapes(), 0);
        let view = store.scan(id).unwrap();
        let batch = store.bind_atoms(&[id], &names, 16).unwrap();
        for _ in 0..2 {
            let mut next = 16;
            view.try_for_each(|k, v| {
                assert_eq!((k, v), (keys[next], Scalar::Number((next - 16) as f64)));
                next += 1;
                Ok(())
            })
            .unwrap();
            assert_eq!(next, 32);
            let mut visited = 0;
            let stop = batch.rows().next().unwrap().try_for_each(|&k, v| {
                assert_eq!((k, v), (16 + visited, Scalar::Number(visited as f64)));
                visited += 1;
                if visited == 3 {
                    Err(Error::Limit)
                } else {
                    Ok(())
                }
            });
            assert_eq!(stop, Err(Error::Limit));
            assert_eq!(visited, 3);
        }
    });
}

#[test]
fn tokens_keep_order_without_conflating_equal_payloads() {
    fn check<L: for<'d> Layout<'d>>() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(8).unwrap();
            let mut foreign = d.table(1).unwrap();
            let other = Key::atom(foreign.insert(9u32).unwrap());
            let keys = [9u32, 9, 7, 2, 1, 3].map(|v| Key::atom(names.insert(v).unwrap()));
            let mut store = Objects::<L, 2, 1>::new(
                d,
                Limits {
                    objects: 4,
                    properties: 16,
                    shapes: 5,
                    shape_keys: 10,
                    escapes: 2,
                },
            )
            .unwrap();
            let id = store.create().unwrap();
            let empty = store.create().unwrap();
            let branch = store.create().unwrap();
            for receiver in [id, branch] {
                for &key in &keys[..2] {
                    store.set(receiver, key, Scalar::Null).unwrap();
                }
            }
            for &key in &keys[2..] {
                store.set(id, key, Scalar::Undefined).unwrap();
            }
            store.set(id, keys[0], nan(6)).unwrap();
            store.set(id, keys[1], Scalar::Bool(false)).unwrap();
            store.delete(id, keys[2]).unwrap();
            store.set(id, keys[2], Scalar::Null).unwrap();
            store.set(branch, other, Scalar::Bool(true)).unwrap();
            assert!(matches!(
                store.token_fields(&[id, branch], &names, 9),
                Err(Error::Invalid)
            ));
            assert!(matches!(
                store.token_fields(&[id, id], &names, 11),
                Err(Error::Limit)
            ));
            assert!(matches!(
                store.table_token_fields(&[id], &foreign, 6),
                Err(Error::Invalid)
            ));
            let plan = store
                .token_fields(&[id, empty, id], &names, usize::MAX)
                .unwrap();
            let mut seen = Vec::new();
            for row in plan.rows() {
                let mut projected = Vec::new();
                row.try_for_each_ref(|key, slot| {
                    let v = slot.value()?;
                    assert_eq!(
                        slot.nullish(),
                        matches!(v, Scalar::Null | Scalar::Undefined)
                    );
                    let expected = match v {
                        Scalar::Number(n) => Some(n.to_bits()),
                        _ => None,
                    };
                    assert_eq!(slot.number()?.map(f64::to_bits), expected);
                    projected.push(key);
                    Ok(())
                })
                .unwrap();
                let mut current = Vec::new();
                row.try_for_each(|k, v| {
                    match current.len() {
                        0 => assert_eq!(bits(Some(v)), bits(Some(nan(6)))),
                        1 => assert_eq!(v, Scalar::Bool(false)),
                        5 => assert_eq!(v, Scalar::Null),
                        _ => assert_eq!(v, Scalar::Undefined),
                    }
                    current.push(k);
                    Ok(())
                })
                .unwrap();
                assert_eq!(current, projected);
                seen.push(current);
            }
            let mut visited = Vec::new();
            plan.for_each_row(|row| {
                let mut tokens = Vec::new();
                row.try_for_each(|k, _| {
                    tokens.push(k);
                    Ok(())
                })
                .unwrap();
                visited.push(tokens);
            });
            assert_eq!(visited, seen);
            assert_eq!(seen[0], seen[2]);
            assert!(seen[1].is_empty());
            assert_eq!(seen[0], [9, 9, 2, 1, 3, 7]);
            let mut count = 0;
            assert_eq!(
                plan.rows().next().unwrap().try_for_each(|_, _| {
                    count += 1;
                    Err(Error::Invalid)
                }),
                Err(Error::Invalid)
            );
            assert_eq!(count, 1);
            drop(plan);
            store
                .set(empty, Key::symbol(keys[0].handle()), Scalar::Null)
                .unwrap();
            assert!(matches!(
                store.token_fields(&[empty], &names, 1),
                Err(Error::Invalid)
            ));
            names.remove(keys[0].handle()).unwrap();
            names.insert(9).unwrap();
            assert!(matches!(
                store.token_fields(&[id], &names, 6),
                Err(Error::Invalid)
            ));
            store.remove(id).unwrap();
            assert_eq!(store.escapes(), 0);
            assert!(matches!(
                store.token_fields(&[id], &names, 6),
                Err(Error::Invalid)
            ));
        });
    }
    check::<Wide>();
    check::<Mixed>();
    check::<Packed>();
}

#[test]
fn table_tokens_respect_empty_rows_and_receiver_limits() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.table(1).unwrap();
        let k = Key::atom(names.insert(42u32).unwrap());
        let mut store = Objects::<Mixed, 0>::new(
            d,
            Limits {
                objects: 2,
                properties: 4,
                shapes: 4,
                shape_keys: 4,
                escapes: 0,
            },
        )
        .unwrap();
        let id = store.create().unwrap();
        let empty = store.table_token_fields(&[id, id], &names, 0).unwrap();
        assert_eq!(empty.rows().len(), 2);
        let mut count = 0;
        empty.for_each_row(|row| {
            row.try_for_each(|_, _| panic!("empty receiver")).unwrap();
            count += 1;
        });
        assert_eq!(count, 2);
        assert_eq!(empty.retained_bytes(), 0);
        assert!(matches!(
            store.table_token_fields(&[id, id, id], &names, 4),
            Err(Error::Limit)
        ));
        store.set(id, k, Scalar::Number(-0.0)).unwrap();
        let batch = store.table_token_fields(&[id, id], &names, 2).unwrap();
        for row in batch.rows() {
            row.try_for_each(|token, v| {
                assert_eq!(token, 42);
                assert_eq!(bits(Some(v)), bits(Some(Scalar::Number(-0.0))));
                Ok(())
            })
            .unwrap();
        }
    });
}

#[test]
fn last_delete_releases_roots_and_restores_shared_append_order() {
    fn exercise<'d, const N: usize>(d: &mut Domain<'d>) {
        let mut names = d.heap(3).unwrap();
        let [a, b, c] = [1u32, 2, 3].map(|n| Key::atom(names.insert(n).unwrap()));
        let mut store = Objects::<Mixed, N, 1>::new(
            d,
            Limits {
                objects: 6,
                properties: 16,
                shapes: 8,
                shape_keys: 16,
                escapes: 1,
            },
        )
        .unwrap();
        let row = store.create().unwrap();
        for order in [&[a][..], &[a, b], &[b, c], &[c]] {
            for &key in order {
                store.set(row, key, Scalar::Null).unwrap();
            }
            for &key in &order[..order.len() - 1] {
                assert!(store.delete(row, key).unwrap());
            }
            let last = *order.last().unwrap();
            store.set(row, last, nan(5)).unwrap();
            assert_eq!(store.escapes(), 1);
            assert!(store.delete(row, last).unwrap());
            assert!(!store.delete(row, last).unwrap());
            assert_eq!(store.escapes(), 0);
            assert_eq!(store.property_count(), 0);
            assert_eq!(store.fields(row).unwrap().entries().len(), 0);
        }
        store.set(row, a, nan(7)).unwrap();
        let plan = store.bind_atoms(&[row; 5], &names, 5).unwrap();
        let mut seen = Vec::new();
        plan.for_each_row(|row| {
            row.try_for_each(|&token, value| {
                seen.push((token, bits(Some(value))));
                Ok(())
            })
            .unwrap();
        });
        assert_eq!(seen, [(1, bits(Some(nan(7)))); 5]);
    }
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<0>(d);
        exercise::<4>(d);
    });
}

#[test]
fn direct_scan_tracks_reused_slots_and_moved_private_rows() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(5).unwrap();
        let [a, b, c, x, y] = [1u32, 2, 3, 4, 5].map(|n| Key::atom(names.insert(n).unwrap()));
        let mut store = Objects::<Wide, 4, 1>::new(
            d,
            Limits {
                objects: 2,
                properties: 10,
                shapes: 8,
                shape_keys: 16,
                escapes: 0,
            },
        )
        .unwrap();
        let left = store.create().unwrap();
        let right = store.create().unwrap();
        for id in [left, right] {
            for key in [a, b, c] {
                store.set(id, key, Scalar::Number(2.5)).unwrap();
            }
            assert!(store.delete(id, b).unwrap());
            store.set(id, x, Scalar::Number(4.5)).unwrap();
            store.set(id, y, Scalar::Number(5.5)).unwrap();
        }
        for key in [x, a, c, y] {
            assert!(store.delete(left, key).unwrap());
        }
        let mut seen = Vec::new();
        store
            .scan(right)
            .unwrap()
            .try_for_each(|k, v| {
                seen.push((*k.atom_value(&names).unwrap(), bits(Some(v))));
                Ok(())
            })
            .unwrap();
        assert_eq!(
            seen,
            [
                (1, bits(Some(Scalar::Number(2.5)))),
                (3, bits(Some(Scalar::Number(2.5)))),
                (4, bits(Some(Scalar::Number(4.5)))),
                (5, bits(Some(Scalar::Number(5.5)))),
            ]
        );
        assert!(store.delete(right, a).unwrap());
        assert!(store.delete(right, c).unwrap());
        assert_eq!(store.keys(right).unwrap().collect::<Vec<_>>(), [x, y]);
        let mut rest = Vec::new();
        store
            .try_for_each_field(right, |key, _| {
                rest.push(key);
                Ok(())
            })
            .unwrap();
        assert_eq!(rest, [x, y]);
    });
}

#[test]
fn borrowed_scans_replay_after_early_exit_without_copying_receiver_state() {
    use ruvex_object::flexible::{Compact, Scan};
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(6).unwrap();
        let [a, b, c, x, y, z] = [1, 2, 3, 4, 5, 6].map(|n| Key::atom(atoms.insert(n).unwrap()));
        let mut store = Objects::<Mixed, 2, 1, Compact>::new(
            d,
            Limits {
                objects: 3,
                properties: 16,
                shapes: 8,
                shape_keys: 16,
                escapes: 1,
            },
        )
        .unwrap();
        let left = store.create().unwrap();
        let right = store.create().unwrap();
        let empty = store.create().unwrap();
        for key in [a, b, c] {
            store.set(left, key, Scalar::Number(2.0)).unwrap();
        }
        store.set(right, a, Scalar::Number(-0.0)).unwrap();
        assert!(store.delete(left, b).unwrap());
        store.set(left, x, nan(6)).unwrap();
        for key in [y, z] {
            store.set(left, key, Scalar::Number(3.0)).unwrap();
        }
        let views: [Scan<'_, '_, Mixed, 2, 1, Compact>; 4] =
            [left, empty, right, left].map(|id| store.scan(id).unwrap());
        assert_eq!(size_of_val(&views[0]), 2 * size_of::<usize>());
        let mut count = 0;
        assert_eq!(
            views[0].try_for_each(|k, _| {
                count += 1;
                if k == x { Err(Error::Limit) } else { Ok(()) }
            }),
            Err(Error::Limit)
        );
        assert_eq!(count, 3);
        let batch = store.borrow_fields(&[left, empty, right], 6).unwrap();
        let resolved: Vec<_> = batch.rows().collect();
        assert_eq!(resolved.len(), 3);
        assert!(matches!(
            store.borrow_fields(&[left, right], 5),
            Err(Error::Limit)
        ));
        assert!(matches!(
            store.borrow_fields(&[right, right], 1),
            Err(Error::Limit)
        ));
        let duplicate = store.borrow_fields(&[right, right], 2).unwrap();
        assert_eq!(duplicate.rows().count(), 2);
        let mut visited = 0;
        assert_eq!(
            resolved[0].try_for_each(|k, _| {
                visited += 1;
                if k == x { Err(Error::Limit) } else { Ok(()) }
            }),
            Err(Error::Limit)
        );
        assert_eq!(visited, 3);
        macro_rules! check_replay {
            ($views:expr, $ids:expr) => {
                for (view, id) in $views.iter().zip($ids) {
                    let mut expected = store.fields(id).unwrap().entries();
                    view.try_for_each(|k, v| {
                        let (name, value) = expected.next().unwrap()?;
                        assert_eq!(k, name);
                        assert_eq!(bits(Some(v)), bits(Some(value)));
                        Ok(())
                    })
                    .unwrap();
                    assert_eq!(expected.len(), 0);
                }
            };
        }
        check_replay!(views, [left, empty, right, left]);
        check_replay!(resolved, [left, empty, right]);
    });
}

#[test]
fn resolved_spans_do_not_pin_an_unrelated_atom_registry() {
    with_domain(NonZeroU64::MIN, |domain| {
        let mut atoms = domain.heap(2).unwrap();
        let key = Key::atom(atoms.insert(7u32).unwrap());
        let mut store = Objects::<Packed, 1>::new(
            domain,
            Limits {
                objects: 1,
                properties: 1,
                shapes: 2,
                shape_keys: 1,
                escapes: 0,
            },
        )
        .unwrap();
        let id = store.create().unwrap();
        store.set(id, key, Scalar::Bool(true)).unwrap();
        let batch = store.borrow_fields(&[id], 1).unwrap();
        let view = batch.rows().next().unwrap();
        let read = || {
            view.try_for_each(|k, v| {
                assert_eq!(k, key);
                assert_eq!(v, Scalar::Bool(true));
                Ok(())
            })
        };
        read().unwrap();
        atoms.remove(key.handle()).unwrap();
        let replacement = Key::atom(atoms.insert(8u32).unwrap());
        assert_ne!(key, replacement);
        assert_eq!(
            view.try_for_each(|k, _| { k.atom_value(&atoms).ok_or(Error::Invalid).map(|_| ()) }),
            Err(Error::Invalid)
        );
        read().unwrap();
        store.remove(id).unwrap();
        assert!(matches!(store.scan(id), Err(Error::Invalid)));
        assert!(matches!(store.borrow_fields(&[id], 1), Err(Error::Invalid)));
    });
}

#[test]
fn direct_field_borrows_preserve_identities_and_numeric_bits() {
    fn check<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
        let mut atoms = domain.heap(2).unwrap();
        let mut table = domain.table(2).unwrap();
        let a = Key::atom(atoms.insert(11u32).unwrap());
        let b = Key::atom(table.insert(11u32).unwrap());
        let sym = Key::symbol(a.handle());
        let mut store = Objects::<L, 2>::new(
            domain,
            Limits {
                objects: 1,
                properties: 3,
                shapes: 3,
                shape_keys: 3,
                escapes: 2,
            },
        )
        .unwrap();
        let row = store.create().unwrap();
        store.set(row, a, Scalar::Number(-0.0)).unwrap();
        store.set(row, b, Scalar::Null).unwrap();
        store.set(row, sym, Scalar::Undefined).unwrap();
        store.delete(row, b).unwrap();
        assert!(store.fields(row).unwrap().get_ref(b).is_none());
        store.set(row, b, nan(77)).unwrap();
        let fields = store.fields(row).unwrap();
        let point = fields.get_ref(a).unwrap();
        assert_eq!(point.key().atom_value(&atoms), Some(&11));
        assert_eq!(point.key().table_value(&table), None);
        let (name, cell) = point.atom(&atoms).unwrap();
        assert_eq!(*name, 11);
        assert_eq!(
            cell.number().unwrap().unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert!(point.table_atom(&table).is_err());
        assert!(fields.get_ref(sym).unwrap().atom(&atoms).is_err());
        let (name, cell) = fields.get_ref(b).unwrap().table_atom(&table).unwrap();
        assert_eq!(*name, 11);
        assert_eq!(bits(Some(cell.value().unwrap())), bits(Some(nan(77))));
        assert!(!cell.nullish());
        let before = store.retained_bytes();
        let view = store.scan(row).unwrap();
        let mut seen = 0;
        let error = view.try_for_each_ref(|field| {
            seen += 1;
            assert_eq!(
                field.key().atom_value(&atoms).copied(),
                if seen == 1 { Some(11) } else { None }
            );
            if seen == 2 { Err(Error::Limit) } else { Ok(()) }
        });
        assert_eq!((error, seen), (Err(Error::Limit), 2));
        atoms.remove(a.handle()).unwrap();
        atoms.insert(11u32).unwrap();
        assert!(matches!(point.atom(&atoms), Err(Error::Invalid)));
        assert!(point.key().atom_value(&atoms).is_none());
        let mut expected = [a, sym, b].into_iter();
        view.try_for_each_ref(|field| {
            assert_eq!(Some(field.key()), expected.next());
            assert!(field.key().atom_value(&atoms).is_none());
            if field.key() == sym {
                assert!(field.nullish());
                assert!(field.number()?.is_none());
            } else {
                let raw = if field.key() == a {
                    (-0.0f64).to_bits()
                } else {
                    bits(Some(nan(77)))
                };
                assert_eq!(field.number()?.unwrap().to_bits(), raw);
                assert_eq!(
                    bits(Some(fields.get_ref(field.key()).unwrap().value()?)),
                    raw
                );
            }
            assert_eq!(
                field.key().table_value(&table).copied(),
                (field.key() == b).then_some(11)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(expected.len(), 0);
        assert_eq!(store.retained_bytes(), before);
    }
    with_domain(NonZeroU64::MIN, |domain| {
        check::<Wide>(domain);
        check::<Mixed>(domain);
        check::<Packed>(domain);
    });
}

#[test]
fn physical_scans_skip_retired_rows_and_return_the_current_identity() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(1).unwrap();
        let key = Key::atom(names.insert(7u32).unwrap());
        let mut store = Objects::<Mixed, 2>::new(
            d,
            Limits {
                objects: 3,
                properties: 3,
                shapes: 3,
                shape_keys: 3,
                escapes: 2,
            },
        )
        .unwrap();
        let a = store.create().unwrap();
        let old = store.create().unwrap();
        let b = store.create().unwrap();
        store.set(old, key, nan(13)).unwrap();
        store.remove(old).unwrap();
        assert_eq!(store.scans().map(|(id, _)| id).collect::<Vec<_>>(), [a, b]);
        let current = store.create().unwrap();
        assert_ne!(current, old);
        store.set(current, key, Scalar::Null).unwrap();
        let mut seen = Vec::new();
        for (id, view) in store.scans() {
            assert_ne!(id, old);
            view.try_for_each_ref(|field| {
                let (name, cell) = field.atom(&names)?;
                seen.push((id, *name, cell.nullish()));
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(seen, [(current, 7, true)]);
    });
}
