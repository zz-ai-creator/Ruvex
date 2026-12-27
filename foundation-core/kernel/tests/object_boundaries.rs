use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Domain, Error, with_domain},
    object::{Key, Limits, Objects, Root},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};

fn prefix_charge(n: usize) -> u32 {
    let n = n as u64;
    u32::try_from(n * (n + 1) / 2).unwrap()
}

fn rebuild<'d, L: Layout<'d>>(d: &mut Domain<'d>, width: usize) {
    let mut atoms = d.heap(width as u32 + 1).unwrap();
    let rejected = Key::atom(atoms.insert(()).unwrap());
    let keys: Vec<_> = (0..width)
        .map(|_| Key::atom(atoms.insert(()).unwrap()))
        .collect();
    let limits = Limits {
        objects: 3,
        shapes: width as u32 + 1,
        shape_keys: prefix_charge(width),
        properties: width as u32 + 2,
        escapes: 0,
    };
    let mut store = Objects::<L>::new(d, limits).unwrap();
    let tip = store.create().unwrap();
    let short = store.create().unwrap();
    let empty = store.create().unwrap();
    for (i, &key) in keys.iter().enumerate() {
        // Widths before a load-factor rebuild or an index position widening.
        if matches!(i, 5 | 10 | 21 | 42 | 85 | 170 | 255 | 341 | 65_535) {
            let shape = store.shape(tip).unwrap();
            let bad = Scalar::Number(f64::from_bits(u64::MAX));
            assert_eq!(store.set(tip, rejected, bad), Err(Error::Limit));
            assert_eq!(store.shape(tip), Ok(shape));
            assert_eq!(store.shape_count(), i + 1);
            assert_eq!(store.shape_key_count(), prefix_charge(i) as usize);
            assert_eq!(store.property_count(), i + 2);
            assert_eq!(store.keys(tip).unwrap(), &keys[..i]);
            assert_eq!(store.get(tip, rejected), Ok(None));
            assert_eq!(store.get(tip, key), Ok(None));
            assert_eq!(store.get(short, keys[i - 1]), Ok(None));
            assert_eq!(store.get(empty, keys[0]), Ok(None));
            let mut seen = 0;
            let count = store.visit_storage_roots(|root| {
                assert_eq!(root, Root::Key(keys[seen]));
                seen += 1;
            });
            assert_eq!((count, seen), (Ok(i), i));
            // The full logical traversal is quadratic along a single path.
            if i <= 341 {
                assert_eq!(store.visit_roots(|_| {}), Ok(prefix_charge(i) as usize));
            }
        }
        store.set(tip, key, Scalar::Number(i as f64)).unwrap();
        if i < 2 {
            store.set(short, key, Scalar::Bool(true)).unwrap();
        }
    }
    assert_eq!(store.shape_key_count(), limits.shape_keys as usize);
    assert_eq!(store.visit_storage_roots(|_| {}), Ok(width));
    assert_eq!(store.keys(short).unwrap(), &keys[..2]);
    assert_eq!(store.fields(empty).unwrap().entries().len(), 0);
    for (i, &key) in keys.iter().enumerate() {
        assert_eq!(store.get(tip, key), Ok(Some(Scalar::Number(i as f64))));
        assert_eq!(
            store.get(short, key),
            Ok((i < 2).then_some(Scalar::Bool(true)))
        );
        assert_eq!(store.get(empty, key), Ok(None));
    }
}

#[test]
fn rejected_index_rebuilds_do_not_publish_keys_or_consume_shape_budget() {
    with_domain(NonZeroU64::MIN, |d| {
        rebuild::<Mixed>(d, 342);
        rebuild::<Packed>(d, 65_536);
    });
}

fn slot_reuse<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let inline = if usize::BITS == 64 { 4 } else { 2 };
    // Grow past the first spill so a later contraction returns to inline slots.
    let width = 2 * inline + 1;
    let mut atoms = d.heap(width as u32 + 1).unwrap();
    let keys: Vec<_> = (0..=width)
        .map(|_| Key::atom(atoms.insert(()).unwrap()))
        .collect();
    let limits = Limits {
        objects: 3,
        shapes: width as u32 + 1,
        shape_keys: prefix_charge(width),
        properties: width as u32 + 1,
        escapes: 1,
    };
    let mut store = Objects::<L>::new(d, limits).unwrap();
    let x = store.create().unwrap();
    let y = store.create().unwrap();
    let nan = Scalar::Number(f64::from_bits(u64::MAX));
    store.set(x, keys[0], Scalar::Null).unwrap();
    store.set(x, keys[1], Scalar::Null).unwrap();
    assert_eq!(store.delete(x, keys[1]), Ok(true));
    store.set(y, keys[0], nan).unwrap();
    store.remove(x).unwrap();
    assert_eq!((store.property_count(), store.escapes()), (1, 1));

    let x = store.create().unwrap();
    for &key in &keys[..inline] {
        store.set(x, key, Scalar::Null).unwrap();
    }
    let old = store.shape(x).unwrap();
    let conflicting = Scalar::Number(f64::from_bits(u64::MAX - 1));
    assert_eq!(store.set(x, keys[inline], conflicting), Err(Error::Limit));
    assert_eq!(store.shape(x), Ok(old));
    assert_eq!(store.property_count(), inline + 1);
    assert_eq!(store.fields(x).unwrap().entries().len(), inline);
    for &key in &keys[inline..width] {
        store.set(x, key, Scalar::Null).unwrap();
    }
    for &key in keys[1..width].iter().rev() {
        assert_eq!(store.delete(x, key), Ok(true));
    }
    store.set(x, keys[1], Scalar::Undefined).unwrap();
    assert_eq!(store.delete(x, keys[1]), Ok(true));
    let z = store.create().unwrap();
    store.set(z, keys[0], Scalar::Object(y)).unwrap();
    store.remove(x).unwrap();
    assert_eq!(store.get(z, keys[0]), Ok(Some(Scalar::Object(y))));
    for (i, &key) in keys[1..width].iter().enumerate() {
        store.set(z, key, Scalar::Number(i as f64)).unwrap();
    }
    assert_eq!(store.property_count(), width + 1);
    assert_eq!(store.set(z, keys[width], Scalar::Null), Err(Error::Limit));
    assert_eq!(store.get(z, keys[0]), Ok(Some(Scalar::Object(y))));
    assert_eq!(store.escapes(), 1);
    let Some(Scalar::Number(n)) = store.get(y, keys[0]).unwrap() else {
        panic!("removed a reused slot");
    };
    assert_eq!(n.to_bits(), u64::MAX);
}

#[test]
fn removing_a_short_receiver_never_releases_reused_tail_slots() {
    with_domain(NonZeroU64::MIN, |d| {
        slot_reuse::<Packed>(d);
        slot_reuse::<Mixed>(d);
    });
}

fn shared_roots<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut atoms = d.heap(2).unwrap();
    let mut symbols = d.heap(2).unwrap();
    let text = atoms.insert(()).unwrap();
    let inactive = symbols.insert(()).unwrap();
    let live = symbols.insert(()).unwrap();
    let keys = [
        Key::atom(text),
        Key::symbol(inactive),
        Key::atom(atoms.insert(()).unwrap()),
        Key::symbol(live),
    ];
    let limits = Limits {
        objects: 3,
        shapes: 7,
        shape_keys: 15,
        properties: 11,
        escapes: 0,
    };
    let mut store = Objects::<L>::new(d, limits).unwrap();
    let tip = store.create().unwrap();
    let fork = store.create().unwrap();
    let peer = store.create().unwrap();
    for &key in &keys {
        store.set(tip, key, Scalar::Symbol(inactive)).unwrap();
    }
    let string = Scalar::String(text);
    let symbol = Scalar::Symbol(live);
    let object = Scalar::Object(fork);
    for (i, value) in [(0, string), (2, Scalar::Null), (3, symbol)] {
        store.set(fork, keys[i], value).unwrap();
    }
    let values = [string, Scalar::Symbol(inactive), string, object];
    for (&key, value) in keys.iter().zip(values) {
        store.set(peer, key, value).unwrap();
    }
    assert_eq!(store.shape_count(), 7);
    assert_eq!(store.shape_key_count(), 15);
    assert_eq!(store.delete(peer, keys[1]), Ok(true));
    assert_eq!(store.shape(peer), store.shape(fork));
    store.remove(tip).unwrap();

    // The removed symbol key is still retained by the inactive path.
    // Value roots keep duplicate handles, independent of path sharing.
    let mut logical = Vec::new();
    let mut physical = Vec::new();
    assert_eq!(store.visit_roots(|r| logical.push(r)), Ok(15 + 5));
    assert_eq!(store.visit_storage_roots(|r| physical.push(r)), Ok(7 + 5));
    for roots in [&logical, &physical] {
        assert!(roots.iter().all(|root| match root {
            Root::Key(key) => keys.contains(key),
            Root::Value(value) => [string, symbol, object].contains(value),
        }));
        for key in keys {
            assert!(roots.contains(&Root::Key(key)));
        }
        for (value, expected) in [(string, 3), (symbol, 1), (object, 1)] {
            assert_eq!(
                roots.iter().filter(|&&r| r == Root::Value(value)).count(),
                expected
            );
        }
    }
    store.remove(peer).unwrap();
    store.remove(fork).unwrap();
    assert_eq!(store.visit_roots(|_| {}), Ok(15));
    assert_eq!(store.visit_storage_roots(|_| {}), Ok(7));
}

#[test]
fn logical_and_physical_traces_cover_inactive_forks_and_duplicate_values() {
    with_domain(NonZeroU64::MIN, |d| {
        shared_roots::<Wide>(d);
        shared_roots::<Packed>(d);
        shared_roots::<Mixed>(d);
    });
}
