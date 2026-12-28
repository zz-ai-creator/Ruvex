use Scalar::*;
use core::num::NonZeroU64;
use ruvex_array::{Array, Limits};
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};
use std::collections::BTreeMap;

const TOP: u32 = u32::MAX - 1;
const PAYLOAD: u64 = 0xfffa_0000_0000_0042;

fn limits(dense: u32, sparse: u32, escapes: u32) -> Limits {
    Limits {
        dense,
        sparse,
        escapes,
    }
}

fn same<'d>(actual: Option<Scalar<'d>>, expected: Option<Scalar<'d>>) {
    match (actual, expected) {
        (Some(Number(x)), Some(Number(y))) => assert_eq!(x.to_bits(), y.to_bits()),
        (a, b) => assert_eq!(a, b),
    }
}

fn holes<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut a = Array::<L>::new(d, limits(130, 4, 0)).unwrap();
    assert!(a.is_empty());
    a.set_len(u32::MAX).unwrap();
    assert_eq!(a.retained_bytes(), 0);
    assert_eq!(a.populated(), 0);
    assert!(!a.is_empty());
    assert_eq!(a.push(Undefined), Err(Error::Limit));
    assert!(matches!(a.get_ref(u32::MAX), Err(Error::Invalid)));
    assert_eq!(a.get(u32::MAX), Err(Error::Invalid));
    assert_eq!(a.has(u32::MAX), Err(Error::Invalid));
    assert_eq!(a.set(u32::MAX, Null), Err(Error::Invalid));
    assert_eq!(a.delete(u32::MAX), Err(Error::Invalid));
    a.set(TOP, Undefined).unwrap();
    assert_eq!(a.sparse_len(), 1);
    assert_eq!(a.get(TOP), Ok(Some(Undefined)));
    assert_eq!(a.get(TOP - 1), Ok(None));
    assert!(a.delete(TOP).unwrap());
    assert!(!a.delete(TOP).unwrap());
    assert_eq!(a.len(), u32::MAX);
    a.set_len(0).unwrap();
    for i in 0..130 {
        assert_eq!(a.push(Number(f64::from(i))), Ok(i + 1));
    }
    assert_eq!(a.dense_len(), 130);
    for i in [0, 63, 64, 127, 128] {
        assert!(a.delete(i).unwrap());
        assert_eq!(a.get(i), Ok(None));
        a.set(i, Undefined).unwrap();
        assert!(a.has(i).unwrap());
        assert_eq!(a.get(i), Ok(Some(Undefined)));
    }
    assert_eq!(a.populated(), 130);
    a.set_len(64).unwrap();
    assert_eq!(a.populated(), 64);
    a.set_len(131).unwrap();
    assert_eq!(a.get(63), Ok(Some(Undefined)));
    for i in 64..131 {
        assert_eq!(a.get(i), Ok(None));
    }
}

#[test]
fn length_is_independent_of_holes_and_explicit_undefined() {
    with_domain(NonZeroU64::MIN, |d| {
        holes::<Wide>(d);
        holes::<Packed>(d);
        holes::<Mixed>(d);
    });
}

fn promote<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
    let mut a = Array::<L>::new(d, limits(16, 3, 1)).unwrap();
    let payload = Number(f64::from_bits(PAYLOAD));
    a.set(TOP, Undefined).unwrap();
    a.set(5, Number(-0.0)).unwrap();
    a.set(3, payload).unwrap();
    assert_eq!((a.dense_len(), a.sparse_len()), (0, 3));
    for i in [0, 1, 2, 4] {
        a.set(i, Number(f64::from(i))).unwrap();
        same(a.get(3).unwrap(), Some(payload));
        same(a.get(5).unwrap(), Some(Number(-0.0)));
        assert_eq!(a.escapes(), usize::from(packed));
    }
    assert_eq!((a.dense_len(), a.sparse_len()), (8, 1));
    assert_eq!(a.get(6), Ok(None));
    assert_eq!(a.get(TOP), Ok(Some(Undefined)));
    assert_eq!(a.populated(), 7);
    a.set_len(3).unwrap();
    assert_eq!(a.escapes(), 0);
    assert_eq!(a.sparse_len(), 0);
    assert_eq!(a.populated(), 3);
    a.set(3, payload).unwrap();
    a.delete(3).unwrap();
    assert_eq!(a.escapes(), 0);

    // Adding another distant key forces an existing lower sparse key into
    // the dense range, leaving the remaining sparse values in sorted order.
    let mut b = Array::<L>::new(d, limits(12, 2, 1)).unwrap();
    b.set(50, Number(50.0)).unwrap();
    b.set(4, payload).unwrap();
    b.set(40, Number(40.0)).unwrap();
    assert_eq!((b.dense_len(), b.sparse_len()), (5, 2));
    same(b.get(4).unwrap(), Some(payload));
    assert_eq!(b.get(40), Ok(Some(Number(40.0))));
    assert_eq!(b.get(50), Ok(Some(Number(50.0))));
    assert_eq!(b.set(100, Null), Err(Error::Limit));
    assert_eq!((b.len(), b.populated()), (51, 3));
    assert!(b.delete(40).unwrap());
    assert_eq!(b.get(50), Ok(Some(Number(50.0))));
    b.set(100, Bool(true)).unwrap();
    assert_eq!(b.len(), 101);
}

#[test]
fn sparse_promotion_moves_roots_even_with_a_full_escape_table() {
    with_domain(NonZeroU64::MIN, |d| {
        promote::<Wide>(d, false);
        promote::<Packed>(d, true);
        promote::<Mixed>(d, true);
    });
}

fn failure<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut a = Array::<L>::new(d, limits(8, 2, 1)).unwrap();
    let x = Number(f64::from_bits(PAYLOAD));
    let y = Number(f64::from_bits(PAYLOAD + 1));
    a.set(2, x).unwrap();
    a.set(12, Bool(true)).unwrap();
    assert_eq!(a.set(0, y), Err(Error::Limit));
    assert_eq!(a.set(TOP, y), Err(Error::Limit));
    assert_eq!(a.set(12, y), Err(Error::Limit));
    assert_eq!((a.len(), a.populated(), a.escapes()), (13, 2, 1));
    assert_eq!((a.dense_len(), a.sparse_len()), (0, 2));
    assert_eq!(a.get(0), Ok(None));
    assert_eq!(a.get(12), Ok(Some(Bool(true))));
    same(a.get(2).unwrap(), Some(x));
    a.set(2, y).unwrap();
    same(a.get(2).unwrap(), Some(y));
    a.delete(2).unwrap();
    assert_eq!(a.escapes(), 0);
    a.set(0, x).unwrap();
    same(a.get(0).unwrap(), Some(x));
}

#[test]
fn rejected_writes_preserve_keys_values_and_length() {
    with_domain(NonZeroU64::MIN, |d| {
        failure::<Packed>(d);
        failure::<Mixed>(d);
        let mut a = Array::<Wide>::new(d, limits(0, 0, 0)).unwrap();
        assert_eq!(a.push(Null), Err(Error::Limit));
        assert_eq!(a.len(), 0);
        assert_eq!(a.retained_bytes(), 0);
        let mut b = Array::<Packed>::new(d, limits(2, 0, 0)).unwrap();
        assert_eq!(b.push(Number(f64::from_bits(PAYLOAD))), Err(Error::Limit));
        assert_eq!(b.len(), 0);
        b.set(1, Undefined).unwrap();
        assert!(!b.has(0).unwrap());
        assert!(b.has(1).unwrap());
    });
}

fn roots<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut a = Array::<L>::new(d, limits(16, 8, 2)).unwrap();
    let mut objects = d.heap(1).unwrap();
    let mut strings = d.heap(1).unwrap();
    let mut symbols = d.heap(1).unwrap();
    let mut words = d.heap(1).unwrap();
    let key = objects.insert(9).unwrap();
    let object = Object(key);
    let text = String(strings.insert("text").unwrap());
    let symbol = Symbol(symbols.insert(()).unwrap());
    let big = BigInt {
        negative: true,
        words: words.insert([5u32]).unwrap(),
    };
    for (i, v) in [
        (TOP, object),
        (40, big),
        (3, symbol),
        (0, object),
        (1, text),
        (2, Null),
    ] {
        a.set(i, v).unwrap();
    }
    let mut seen = Vec::new();
    assert_eq!(a.visit_roots(|v| seen.push(v)), Ok(5));
    assert_eq!(seen, [object, text, symbol, big, object]);
    let mut traced = Vec::new();
    assert_eq!(
        a.trace_typed(&objects, &strings, &symbols, &words, |v| traced.push(v)),
        Ok(5)
    );
    assert_eq!(traced, seen);
    assert_eq!(
        a.trace_typed(&strings, &objects, &symbols, &words, |_| panic!()),
        Err(Error::Invalid)
    );
    a.delete(1).unwrap();
    a.delete(3).unwrap();
    a.delete(40).unwrap();
    assert_eq!(
        a.trace(&objects, |id, value| assert_eq!((id, *value), (key, 9))),
        Ok(2)
    );
    let fresh = objects.renew(key, 71).unwrap();
    assert_eq!(a.trace(&objects, |_, _| panic!()), Err(Error::Invalid));
    a.set(0, Object(fresh)).unwrap();
    assert_eq!(a.trace(&objects, |_, _| {}), Err(Error::Invalid));
    a.set_len(1).unwrap();
    assert_eq!(a.trace(&objects, |_, value| assert_eq!(*value, 71)), Ok(1));
}

#[test]
fn tracing_checks_kind_generation_and_duplicate_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        roots::<Wide>(d);
        roots::<Packed>(d);
        roots::<Mixed>(d);
    });
}

fn differential<'d, L: Layout<'d>, P: ruvex_memory::Profile>(d: &mut Domain<'d>) {
    let mut a = Array::<L, P>::new(d, limits(137, 256, 256)).unwrap();
    let mut model = BTreeMap::new();
    let mut length = 0;
    let mut seed = 0xd0f2_197bu32;
    for step in 0..4096 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let k = match seed & 7 {
            0 => TOP - seed % 23,
            1 => a.dense_len() as u32,
            _ => (seed >> 3) % 151,
        };
        match (seed >> 12) & 15 {
            0..=2 => assert_eq!(a.delete(k).unwrap(), model.remove(&k).is_some()),
            3 => {
                length = k;
                a.set_len(k).unwrap();
                model.retain(|&i, _| i < length);
            }
            _ => {
                let value = match seed >> 29 {
                    0 => Undefined,
                    1 => Null,
                    2 => Number(-0.0),
                    3 => Number(f64::from_bits(PAYLOAD + u64::from(seed))),
                    _ => Number(f64::from(seed)),
                };
                model.insert(k, value);
                length = length.max(k + 1);
                a.set(k, value).unwrap();
            }
        }
        assert_eq!((a.len(), a.populated()), (length, model.len()));
        same(a.get(k).unwrap(), model.get(&k).copied());
        let slot = a.get_ref(k).unwrap();
        same(slot.map(|v| v.value().unwrap()), model.get(&k).copied());
        if let Some(slot) = slot {
            let expected = model[&k];
            assert_eq!(slot.nullish(), matches!(expected, Null | Undefined));
            assert_eq!(
                slot.number().unwrap().map(f64::to_bits),
                match expected {
                    Number(n) => Some(n.to_bits()),
                    _ => None,
                }
            );
        }
        if step % 32 == 0 || step == 4095 {
            for i in (0..151).chain(TOP - 22..=TOP) {
                assert_eq!(a.has(i).unwrap(), model.contains_key(&i));
                same(a.get(i).unwrap(), model.get(&i).copied());
            }
        }
    }
}

#[test]
fn independent_map_matches_sparse_and_dense_mutations() {
    with_domain(NonZeroU64::MIN, |d| {
        differential::<Wide, ruvex_memory::Balanced>(d);
        differential::<Packed, ruvex_memory::Balanced>(d);
        differential::<Mixed, ruvex_memory::Balanced>(d);
        differential::<Wide, ruvex_memory::Compact>(d);
        differential::<Packed, ruvex_memory::Compact>(d);
        differential::<Mixed, ruvex_memory::Compact>(d);
        differential::<Wide, ruvex_memory::Throughput>(d);
        differential::<Packed, ruvex_memory::Throughput>(d);
        differential::<Mixed, ruvex_memory::Throughput>(d);
    });
}

mod index_history {
    use super::{
        Array, Domain, Error, Layout, Mixed, Packed, Scalar, Wide, limits, same, with_domain,
    };
    use Scalar::{Bool, Null, Number, Object, Undefined};
    use core::num::NonZeroU64;

    // Distinct negative quiet NaNs must round-trip even near reserved tag values.
    const FIRST: u64 = 0xfff9_0000_0000_0004;
    const SECOND: u64 = 0xffff_ffff_ffff_ffff;

    fn verify<'d, L: Layout<'d>>(array: &Array<'d, L>, model: &[Option<Scalar<'d>>]) {
        assert_eq!(array.len() as usize, model.len());
        assert_eq!(array.populated(), model.iter().flatten().count());
        let mut expected = Vec::new();
        for (i, &value) in model.iter().enumerate() {
            assert_eq!(array.has(i as u32), Ok(value.is_some()));
            same(array.get(i as u32).unwrap(), value);
            if let Some(root) = value.filter(|v| v.reference().is_some()) {
                expected.push(root);
            }
        }
        assert_eq!(array.get(array.len()), Ok(None));
        let mut seen = Vec::new();
        assert_eq!(array.visit_roots(|v| seen.push(v)), Ok(expected.len()));
        assert_eq!(seen, expected);
    }

    fn growing<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
        let mut objects = d.heap(2).unwrap();
        let x = Object(objects.insert(0).unwrap());
        let y = Object(objects.insert(1).unwrap());
        let values = [
            Undefined,
            x,
            Number(-0.0),
            Null,
            y,
            Bool(false),
            x,
            Bool(true),
        ];
        let mut group = Vec::new();
        // Keep separate owners live across many short growth histories. Sweep
        // adjacent lengths on both sides of native-word and allocation boundaries.
        for width in (1..=131usize).chain((0..128).map(|i| i % 11 + 1)) {
            let mut array = Array::<L>::new(d, limits(width as u32 + 1, 0, 1)).unwrap();
            let mut model = Vec::new();
            for i in 0..width {
                let value = if i == width / 2 {
                    Number(f64::from_bits(FIRST))
                } else {
                    values[i % values.len()]
                };
                assert_eq!(array.push(value), Ok(i as u32 + 1));
                model.push(Some(value));
            }
            group.push((array, model));
        }
        for (mut array, mut model) in group {
            let width = model.len();
            let middle = width / 2;
            verify(&array, &model);
            let other = Number(f64::from_bits(SECOND));
            if packed {
                assert_eq!(array.push(other), Err(Error::Limit));
                assert_eq!(array.escapes(), 1);
                verify(&array, &model);
            }
            for i in [0, width - 1, middle] {
                assert_eq!(array.delete(i as u32), Ok(model[i].take().is_some()));
                assert_eq!(array.delete(i as u32), Ok(false));
                if packed && model[middle].is_some() {
                    assert_eq!(array.set(i as u32, other), Err(Error::Limit));
                }
                verify(&array, &model);
            }
            assert_eq!(array.escapes(), 0);
            for i in [width - 1, middle, 0] {
                array.set(i as u32, Undefined).unwrap();
                model[i] = Some(Undefined);
            }
            verify(&array, &model);

            array.set_len(middle as u32).unwrap();
            model.truncate(middle);
            array.set_len(width as u32).unwrap();
            model.resize(width, None);
            assert_eq!(array.push(x), Ok(width as u32 + 1));
            model.push(Some(x));
            verify(&array, &model);
            for i in (middle..width).rev() {
                let value = if i == middle { other } else { y };
                array.set(i as u32, value).unwrap();
                model[i] = Some(value);
            }
            verify(&array, &model);
            array.set_len(0).unwrap();
            assert_eq!(array.escapes(), 0);
            assert_eq!(array.push(Undefined), Ok(1));
            verify(&array, &[Some(Undefined)]);
        }
    }

    #[test]
    fn short_arrays_preserve_distinct_holes_roots_and_number_bits() {
        with_domain(NonZeroU64::MIN, |d| {
            growing::<Wide>(d, false);
            growing::<Packed>(d, true);
            growing::<Mixed>(d, true);
        });
    }

    fn moving<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
        let mut objects = d.heap(2).unwrap();
        let x = Object(objects.insert(0).unwrap());
        let y = Object(objects.insert(1).unwrap());
        let mut array = Array::<L>::new(d, limits(129, 4, 1)).unwrap();
        let mut model = vec![None; 201];
        let first = Number(f64::from_bits(FIRST));
        let other = Number(f64::from_bits(SECOND));
        for (i, value) in [(200, x), (5, first), (140, y), (70, Undefined)] {
            array.set(i, value).unwrap();
            model[i as usize] = Some(value);
        }
        verify(&array, &model);
        // Four distant keys must all fit. Earlier keys within the dense
        // budget must survive this pressure, including explicit undefined.
        for (i, value) in [(160, x), (145, Undefined)] {
            if packed {
                assert_eq!(array.set(i, other), Err(Error::Limit));
                verify(&array, &model);
            }
            array.set(i, value).unwrap();
            model[i as usize] = Some(value);
            verify(&array, &model);
        }
        assert_eq!(array.set(150, Null), Err(Error::Limit));
        assert_eq!(array.delete(145), Ok(true));
        model[145] = None;
        if packed {
            assert_eq!(array.set(150, other), Err(Error::Limit));
            assert_eq!(array.set(140, other), Err(Error::Limit));
            assert_eq!(array.set(70, other), Err(Error::Limit));
            verify(&array, &model);
        }
        assert_eq!(array.delete(5), Ok(true));
        model[5] = None;
        array.set(150, other).unwrap();
        model[150] = Some(other);
        for (i, value) in [(5, Undefined), (0, y), (68, x), (69, Null), (128, x)] {
            array.set(i, value).unwrap();
            model[i as usize] = Some(value);
        }
        verify(&array, &model);
        array.set_len(69).unwrap();
        model.truncate(69);
        assert_eq!(array.escapes(), 0);
        verify(&array, &model);
        array.set_len(201).unwrap();
        model.resize(201, None);
        array.set(140, first).unwrap();
        model[140] = Some(first);
        assert_eq!(array.escapes(), usize::from(packed));
        verify(&array, &model);
    }

    #[test]
    fn dense_and_distant_edits_keep_ordered_roots_on_success_and_failure() {
        with_domain(NonZeroU64::MIN, |d| {
            moving::<Wide>(d, false);
            moving::<Packed>(d, true);
            moving::<Mixed>(d, true);
        });
    }
}

#[test]
fn only_packed_cells_with_a_nonzero_quota_require_a_numeric_owner() {
    with_domain(NonZeroU64::MIN, |d| {
        while d.remaining_owners() != 0 {
            d.heap::<()>(0).unwrap();
        }
        let bounded = limits(8, 8, 1);
        assert!(matches!(
            Array::<Packed>::new(d, bounded),
            Err(Error::Limit)
        ));
        assert!(matches!(Array::<Mixed>::new(d, bounded), Err(Error::Limit)));
        let mut wide = Array::<Wide>::new(d, bounded).unwrap();
        let mut inline = Array::<Packed>::new(d, limits(8, 8, 0)).unwrap();
        let value = Number(f64::from_bits(PAYLOAD));
        for key in [0, 7, TOP] {
            wide.set(key, value).unwrap();
            same(wide.get(key).unwrap(), Some(value));
            assert_eq!(inline.set(key, value), Err(Error::Limit));
            assert_eq!(inline.get(key), Ok(None));
            inline.set(key, Undefined).unwrap();
        }
        assert_eq!((wide.len(), wide.populated()), (u32::MAX, 3));
        assert_eq!((inline.len(), inline.populated()), (u32::MAX, 3));
        assert_eq!(d.remaining_owners(), 0);
    });
}

fn promote_many<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut a = Array::<L>::new(d, limits(64, 10, 6)).unwrap();
    let mut heap = d.heap(2).unwrap();
    let x = Object(heap.insert(17).unwrap());
    let y = Object(heap.insert(43).unwrap());
    for i in 0..16 {
        a.push(Number(f64::from(i))).unwrap();
    }
    for (i, v) in [(TOP, y), (24, x), (17, y), (31, x)] {
        a.set(i, v).unwrap();
    }
    for i in [65, 19, 21, 23, 28, 29] {
        a.set(i, Number(f64::from_bits(PAYLOAD + i as u64)))
            .unwrap();
    }
    assert_eq!(a.sparse_len(), 10);
    a.set(16, Undefined).unwrap();
    assert_eq!((a.dense_len(), a.sparse_len(), a.populated()), (32, 2, 27));
    for i in [19, 21, 23, 28, 29, 65] {
        same(
            a.get(i).unwrap(),
            Some(Number(f64::from_bits(PAYLOAD + i as u64))),
        );
    }
    let mut roots = Vec::new();
    assert_eq!(a.visit_roots(|v| roots.push(v)), Ok(4));
    assert_eq!(roots, [y, x, x, y]);
    assert_eq!(a.get(18), Ok(None));
    assert_eq!(a.get(16), Ok(Some(Undefined)));
    a.set_len(19).unwrap();
    assert_eq!((a.populated(), a.escapes(), a.sparse_len()), (18, 0, 0));
    assert_eq!(a.get(17), Ok(Some(y)));
    a.set(TOP, x).unwrap();
    assert_eq!(a.get(TOP), Ok(Some(x)));
}

#[test]
fn growing_dense_extent_promotes_a_sorted_prefix_and_keeps_the_tail() {
    with_domain(NonZeroU64::MIN, |d| {
        promote_many::<Wide>(d);
        promote_many::<Packed>(d);
        promote_many::<Mixed>(d);
    });
}
