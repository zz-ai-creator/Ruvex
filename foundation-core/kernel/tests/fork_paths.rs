use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Domain, Local, with_domain},
    object::{Key, Limits, Objects},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};

fn verify<'d, L: Layout<'d>>(
    store: &Objects<'d, L>,
    row: Local<'d>,
    expected: &[(Key<'d>, Scalar<'d>)],
    absent: &[Key<'d>],
) {
    let fields = store.fields(row).unwrap();
    assert!(
        fields
            .entries()
            .map(Result::unwrap)
            .eq(expected.iter().copied())
    );
    assert!(
        store
            .keys(row)
            .unwrap()
            .iter()
            .copied()
            .eq(expected.iter().map(|p| p.0))
    );
    for &(key, value) in expected {
        assert_eq!(store.get(row, key), Ok(Some(value)));
        assert_eq!(fields.get(key), Ok(Some(value)));
    }
    for &key in absent {
        assert_eq!(store.get(row, key), Ok(None));
        assert_eq!(fields.get(key), Ok(None));
    }
}

fn check<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
    let mut ids = domain.heap(140).unwrap();
    let mut names = Vec::new();
    for _ in 0..140 {
        let id = ids.insert(()).unwrap();
        names.extend([Key::atom(id), Key::symbol(id)]);
    }
    let mut store = Objects::<L>::new(
        domain,
        Limits {
            objects: 5,
            shapes: 384,
            shape_keys: 64_000,
            properties: 1400,
            escapes: 0,
        },
    )
    .unwrap();
    let tip = store.create().unwrap();
    let prefix = store.create().unwrap();
    let fork = store.create().unwrap();
    let branch = store.create().unwrap();
    let replay = store.create().unwrap();
    let mut base = Vec::new();
    for (i, &key) in names[..252].iter().enumerate() {
        let value = Scalar::Number(i as f64);
        for row in [tip, prefix, fork, branch, replay] {
            store.set(row, key, value).unwrap();
        }
        base.push((key, value));
    }
    let original = store.shape(prefix).unwrap();
    let mut saved = base.clone();
    let (removed, _) = saved.remove(31);
    assert!(store.delete(fork, removed).unwrap());
    let shortened = store.shape(fork).unwrap();

    // Grow the parent past the one-byte position boundary before following
    // the deletion edge again. The fork must not see the new suffix.
    let mut extended = base.clone();
    for &key in &names[252..270] {
        store.set(tip, key, Scalar::Null).unwrap();
        extended.push((key, Scalar::Null));
    }
    // Branch at a different key from the old prefix after the tip grew.
    assert!(store.delete(replay, names[190]).unwrap());
    let mut late = base.clone();
    late.remove(190);
    verify(&store, replay, &late, &[names[190], names[252], names[265]]);
    store.remove(replay).unwrap();
    let replay = store.create().unwrap();
    for &(key, value) in &base {
        store.set(replay, key, value).unwrap();
    }
    assert_eq!(store.shape(replay).unwrap(), original);
    let mut expected = saved.clone();
    for row in [branch, replay] {
        assert!(store.delete(row, removed).unwrap());
        assert_eq!(store.shape(row).unwrap(), shortened);
    }
    for key in [names[265], removed, names[270], names[255]] {
        store.set(branch, key, Scalar::Undefined).unwrap();
        expected.push((key, Scalar::Undefined));
    }
    // A different continuation from the same historical deletion.
    store.set(replay, removed, Scalar::Bool(true)).unwrap();
    assert_ne!(store.shape(replay), store.shape(branch));
    assert!(store.delete(replay, removed).unwrap());
    assert_eq!(store.shape(replay).unwrap(), shortened);
    for &(key, value) in &expected[saved.len()..] {
        store.set(replay, key, value).unwrap();
    }
    assert_eq!(store.shape(replay), store.shape(branch));

    // Delete at different ranks, including freshly appended slots. Replay
    // each operation on a second receiver after the new edge is published.
    for (step, pos) in [0, 128, 254, 1, 252, 47, 248, 250, 15, 229, 8, 192]
        .into_iter()
        .enumerate()
    {
        let (key, _) = expected.remove(pos);
        for row in [branch, replay] {
            assert!(store.delete(row, key).unwrap());
            assert!(!store.delete(row, key).unwrap());
            verify(&store, row, &expected, &[key, names[279]]);
        }
        assert_eq!(store.shape(branch), store.shape(replay));
        let value = Scalar::Number(-(step as f64) - 1.);
        expected.push((key, value));
        for row in [branch, replay] {
            store.set(row, key, Scalar::Null).unwrap();
            let shape = store.shape(row).unwrap();
            store.set(row, key, value).unwrap();
            assert_eq!(store.shape(row).unwrap(), shape);
            verify(&store, row, &expected, &[names[279]]);
        }
        assert_eq!(store.shape(branch), store.shape(replay));
    }
    assert_eq!(store.shape(prefix).unwrap(), original);
    assert_eq!(store.shape(fork).unwrap(), shortened);
    verify(&store, prefix, &base, &names[252..]);
    verify(
        &store,
        fork,
        &saved,
        &[removed, names[255], names[265], names[270]],
    );
    verify(&store, tip, &extended, &names[270..]);
}

#[test]
fn historical_prefixes_and_forks_survive_repeated_edge_reuse() {
    with_domain(NonZeroU64::MIN, |domain| {
        check::<Wide>(domain);
        check::<Packed>(domain);
        check::<Mixed>(domain);
    });
}
