use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Local, with_domain},
    object::{Key, Limits, Objects, Shape},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};

fn walk<'d, L: Layout<'d>>(
    store: &mut Objects<'d, L>,
    row: Local<'d>,
    all: &[Key<'d>],
    path: &mut Vec<Key<'d>>,
    known: &mut Vec<(Vec<Key<'d>>, Shape<'d>)>,
) {
    assert_eq!(store.keys(row).unwrap(), path.as_slice());
    let current = store.shape(row).unwrap();
    assert!(!known.iter().any(|(_, shape)| *shape == current));
    known.push((path.clone(), current));
    for &key in all {
        if path.contains(&key) {
            continue;
        }
        let value = Scalar::Number(path.len() as f64);
        store.set(row, key, value).unwrap();
        path.push(key);
        walk(store, row, all, path, known);
        assert_eq!(store.get(row, key), Ok(Some(value)));
        assert_eq!(store.delete(row, key), Ok(true));
        path.pop();
        assert_eq!(store.shape(row).unwrap(), current);
    }
}

fn check<'d, L: Layout<'d>>(domain: &mut ruvex_kernel::identity::Domain<'d>) {
    let mut heap = domain.heap(3).unwrap();
    let a = heap.insert(()).unwrap();
    let b = heap.insert(()).unwrap();
    let c = heap.insert(()).unwrap();
    let names = [
        Key::symbol(a),
        Key::atom(b),
        Key::atom(c),
        Key::atom(a),
        Key::symbol(b),
    ];
    // The exact budget for every ordered subset of five distinct names.
    let limits = Limits {
        objects: 1,
        shapes: 326,
        shape_keys: 1305,
        properties: 5,
        escapes: 0,
    };
    let mut store = Objects::<L>::new(domain, limits).unwrap();
    let row = store.create().unwrap();
    let mut known = Vec::new();
    walk(&mut store, row, &names, &mut Vec::new(), &mut known);
    assert_eq!(store.shape_count(), limits.shapes as usize);
    assert_eq!(store.shape_key_count(), limits.shape_keys as usize);
    for (keys, shape) in &known {
        for &removed in keys {
            for &key in keys {
                store.set(row, key, Scalar::Bool(false)).unwrap();
            }
            assert_eq!(store.shape(row).unwrap(), *shape);
            assert_eq!(store.delete(row, removed), Ok(true));
            let remaining: Vec<_> = keys.iter().copied().filter(|&k| k != removed).collect();
            let expected = known.iter().find(|(keys, _)| *keys == remaining).unwrap().1;
            assert_eq!(store.shape(row).unwrap(), expected);
            assert_eq!(store.keys(row).unwrap(), remaining.as_slice());
            for &key in &remaining {
                assert!(store.delete(row, key).unwrap());
            }
        }
    }
    assert_eq!(store.property_count(), 0);
}

#[test]
fn different_removal_histories_preserve_the_complete_order_and_key_family() {
    with_domain(NonZeroU64::MIN, |domain| {
        check::<Wide>(domain);
        check::<Packed>(domain);
        check::<Mixed>(domain);
    });
}
