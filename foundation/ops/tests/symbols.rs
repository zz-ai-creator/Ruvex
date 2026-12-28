use ruvex_collection::Context;
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_magnitude as bigint;
use ruvex_number::primitive::Equality;
use ruvex_object::{self as object, Key};
use ruvex_ops::{Limits, Values};
use ruvex_text::{
    Flat,
    View::{Latin1, Utf16},
    store::Budget,
};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};
use std::num::NonZeroU64;

fn limits(symbols: u32) -> Limits {
    Limits {
        strings: Budget {
            nodes: 64,
            units_per_string: 256,
            payload_bytes: 4096,
            atoms: 8,
        },
        integers: 0,
        integer: bigint::Limits { words: 0, work: 0 },
        symbols,
        objects: object::Limits {
            objects: 4,
            shapes: 16,
            shape_keys: 128,
            properties: 16,
            escapes: 0,
        },
    }
}

#[test]
fn absence_empty_fresh_and_registered_are_distinct() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Wide>::new(d, limits(4), 17).unwrap();
        let key = v.text.insert(Latin1(b"")).unwrap();
        let empty = v.text.insert(Utf16(&[])).unwrap();
        let other = v.text.insert(Latin1(b"x")).unwrap();
        let a = v.symbol().unwrap();
        let b = v.fresh_symbol(Some(key)).unwrap();
        let c = v.fresh_symbol(Some(key)).unwrap();
        let shared = v.symbol_for(key).unwrap();
        assert_eq!(v.symbol_description(a), Ok(None));
        assert_eq!(v.symbol_description(b), Ok(Some(key)));
        assert_eq!(v.symbol_key_for(b), Ok(None));
        assert_eq!(v.equals(Equality::Strict, b, c), Ok(false));
        assert_eq!(v.loose_equal(shared, b), Ok(false));
        let bytes = v.retained_bytes();
        assert_eq!(v.symbol(), Err(Error::Limit));
        assert_eq!(v.symbol_for(other), Err(Error::Limit));
        assert_eq!(v.symbol_for(empty), Ok(shared));
        assert_eq!(v.symbol_key_for(shared), Ok(Some(key)));
        assert_eq!(v.symbol_description(shared), Ok(Some(key)));
        assert_eq!(v.retained_bytes(), bytes);
        assert_eq!(v.symbol_count(), 4);
        assert_eq!(v.registered_symbols().len(), 1);
        assert_eq!(v.visit_symbol_roots(|k| assert_eq!(k, key)), Ok(3));
        assert_eq!(v.collect_symbols(&[a, a]), Ok(2));
        assert_eq!(v.collect_text(&[]), Ok(2));
        assert_eq!(v.symbol_for(key), Ok(shared));
        assert_eq!(v.symbol_for(empty), Err(Error::Invalid));
        assert_eq!(v.symbol_key_for(Scalar::String(key)), Err(Error::Invalid));
        assert_eq!(v.symbol_description(Scalar::Undefined), Err(Error::Invalid));
    });
}

#[test]
fn registry_orders_unsigned_units_and_compares_ropes_without_flattening() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Packed>::new(d, limits(8), 7).unwrap();
        let ordered: &[&[u16]] = &[
            &[],
            &[0],
            &[0, 255],
            &[255],
            &[0xd800],
            &[0xd800, 0],
            &[0xdc00],
        ];
        for i in [3, 6, 1, 4, 2, 0, 5] {
            let key = v.text.insert(Utf16(ordered[i])).unwrap();
            v.symbol_for(key).unwrap();
        }
        assert_eq!(v.registered_symbols().len(), ordered.len());
        for (sym, &expected) in v.registered_symbols().zip(ordered) {
            let key = v.symbol_key_for(sym).unwrap().unwrap();
            assert_eq!(v.text.view(key), Ok(Some(Utf16(expected))));
        }
        let wide = Flat::adopt_utf16(
            Box::new([0, 255]),
            ruvex_text::Limits {
                max_len: 2,
                payload_bytes: 0,
            },
        )
        .unwrap();
        let alias = v.text.adopt(wide).unwrap();
        assert!(!v.text.view(alias).unwrap().unwrap().is_latin1());
        let original = v.registered_symbols().nth(2).unwrap();
        assert_eq!(v.symbol_for(alias), Ok(original));
        let left = v.text.insert(Latin1(&[65; 22])).unwrap();
        let right = v.text.insert(Utf16(&[0xd800, 0])).unwrap();
        let pair = v.text.join(left, right).unwrap();
        let flat = v.text.concat(&[left, right]).unwrap();
        let shared = v.symbol_for(pair).unwrap();
        assert_eq!(v.symbol_for(flat), Ok(shared));
        assert_eq!(v.symbol_key_for(shared), Ok(Some(pair)));
        assert_eq!(v.text.view(pair), Ok(None));
        assert_eq!(v.text.atom_count(), 0);
        assert_eq!(v.collect_symbols(&[]), Ok(0));
        assert_eq!(v.collect_text(&[]), Ok(2));
        assert_eq!(v.text.get(pair, 22), Ok(Some(0xd800)));
    });
}

fn object_edges<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut v = Values::<L>::new(d, limits(3), 0).unwrap();
    let name = v.text.insert(Latin1(b"key")).unwrap();
    let label = v.text.insert(Latin1(b"value")).unwrap();
    let key = v.fresh_symbol(Some(name)).unwrap();
    let Scalar::Symbol(id) = key else { panic!() };
    let val = v.fresh_symbol(Some(label)).unwrap();
    let o = v.objects.create().unwrap();
    let atom = v.text.atom(Latin1(b"field")).unwrap();
    let text = v.text.insert(Latin1(b"data")).unwrap();
    v.objects.set(o, Key::symbol(id), val).unwrap();
    v.objects
        .set(o, Key::atom(atom), Scalar::String(text))
        .unwrap();
    assert_eq!(v.collect_symbols(&[]), Ok(0));
    assert_eq!(v.collect_text(&[]), Ok(0));
    assert_eq!(v.symbol_description(val), Ok(Some(label)));
    assert_eq!(v.objects.delete(o, Key::symbol(id)), Ok(true));
    assert_eq!(v.collect_symbols(&[]), Ok(1));
    assert_eq!(v.validate(val), Err(Error::Invalid));
    assert_eq!(v.collect_text(&[]), Ok(1));
    assert_eq!(v.text.length(label), Err(Error::Invalid));
    v.objects.remove(o).unwrap();
    assert_eq!(v.collect_symbols(&[]), Ok(0));
    assert_eq!(v.collect_text(&[]), Ok(1));
    // Interned layouts retain both property keys even with no live instances.
    assert_eq!(v.symbol_description(key), Ok(Some(name)));
    assert_eq!(v.text.length(atom), Ok(5));
    assert_eq!(v.text.length(text), Err(Error::Invalid));
}

#[test]
fn objects_trace_symbols_text_and_inactive_keys_in_all_layouts() {
    with_domain(NonZeroU64::MIN, |d| {
        object_edges::<Wide>(d);
        object_edges::<Packed>(d);
        object_edges::<Mixed>(d);
    });
}

#[test]
fn foreign_and_expired_handles_do_not_consume_slots_or_partially_sweep() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut a = Values::<Wide>::new(d, limits(1), 1).unwrap();
        let mut b = Values::<Wide>::new(d, limits(1), 1).unwrap();
        let name = a.text.insert(Latin1(b"same")).unwrap();
        let alien = b.text.insert(Latin1(b"same")).unwrap();
        let foreign = b.symbol_for(alien).unwrap();
        assert_eq!(a.fresh_symbol(Some(alien)), Err(Error::Invalid));
        assert_eq!(a.symbol_for(alien), Err(Error::Invalid));
        assert_eq!(a.symbol_key_for(foreign), Err(Error::Invalid));
        assert_eq!(a.symbol_count(), 0);
        let stale = a.symbol().unwrap();
        assert_eq!(a.collect_symbols(&[]), Ok(1));
        let live = a.fresh_symbol(Some(name)).unwrap();
        assert_ne!(live, stale);
        assert_eq!(a.collect_symbols(&[live, stale]), Err(Error::Invalid));
        assert_eq!(a.collect_symbols(&[foreign]), Err(Error::Invalid));
        assert_eq!(a.collect_text(&[foreign]), Err(Error::Invalid));
        assert_eq!(a.validate(live), Ok(()));
        assert_eq!(a.collect_symbols(&[]), Ok(1));
        let shared = a.symbol_for(name).unwrap();
        assert_ne!(foreign, shared);
        assert_eq!(a.validate(live), Err(Error::Invalid));
        assert_eq!(a.symbol_for(name), Ok(shared));
        assert_eq!(a.symbol_key_for(foreign), Err(Error::Invalid));
    });
}

#[test]
fn missing_text_edges_are_detected_if_a_low_level_sweep_omits_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Wide>::new(d, limits(1), 1).unwrap();
        let key = v.text.insert(Latin1(b"x")).unwrap();
        let symbol = v.symbol_for(key).unwrap();
        assert_eq!(v.text.collect(&[]), Ok(1));
        let replacement = v.text.insert(Latin1(b"x")).unwrap();
        assert_ne!(key, replacement);
        assert_eq!(v.validate(symbol), Err(Error::Invalid));
        assert_eq!(v.symbol_for(replacement), Err(Error::Invalid));
        assert_eq!(v.symbol_description(symbol), Err(Error::Invalid));
        assert_eq!(v.collect_symbols(&[]), Err(Error::Invalid));
        assert_eq!(v.collect_text(&[]), Err(Error::Invalid));
        assert_eq!(v.text.length(replacement), Ok(1));
    });
}

#[test]
fn checked_field_api_rejects_unowned_keys_before_publication() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut store = Values::<Packed>::new(d, limits(2), 12).unwrap();
        let object = store.objects.create().unwrap();
        let old = store.symbol().unwrap();
        let Scalar::Symbol(stale) = old else { panic!() };
        store.collect_symbols(&[]).unwrap();
        let plain = store.text.insert(Latin1(b"name")).unwrap();
        assert_eq!(
            store.set_field(object, Key::atom(plain), Scalar::Null),
            Err(Error::Invalid)
        );
        assert_eq!(
            store.set_field(object, Key::symbol(stale), Scalar::Null),
            Err(Error::Invalid)
        );
        let atom = store.text.intern(plain).unwrap();
        assert_eq!(
            store.set_field(object, Key::atom(atom), old),
            Err(Error::Invalid)
        );
        assert_eq!(store.objects.shape_count(), 1);
        let registered = store.symbol_for(atom).unwrap();
        store
            .set_field(object, Key::atom(atom), registered)
            .unwrap();
        store.collect_symbols(&[]).unwrap();
        store.collect_text(&[]).unwrap();
        assert_eq!(store.symbol_key_for(registered).unwrap(), Some(atom));
    });
}

#[test]
fn fresh_namespace_recovers_without_reissuing_stale_symbols() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut store = Values::<Wide>::new(d, limits(1), 23).unwrap();
        let first = store.symbol().unwrap();
        store.collect_symbols(&[]).unwrap();
        for _ in 1..65535 {
            store.symbol().unwrap();
            assert_eq!(store.collect_symbols(&[]), Ok(1));
        }
        assert_eq!(store.symbol(), Err(Error::Limit));
        assert_eq!(store.reclaim_symbols(d), Ok(1));
        let fresh = store.symbol().unwrap();
        assert_ne!(fresh, first);
        assert_eq!(store.symbol_description(first), Err(Error::Invalid));
        assert_eq!(store.reclaim_symbols(d), Ok(0));
    });
}

#[test]
fn bounded_root_scratch_failure_does_not_sweep() {
    use ruvex_sequence::{BoundedVec, ReusableVec};
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Wide>::new(d, limits(4), 17).unwrap();
        let id = v.text.insert(Latin1(b"root")).unwrap();
        let spare = v.text.insert(Latin1(b"unreachable")).unwrap();
        let roots = [Scalar::String(id); 2];
        assert_eq!(
            v.collect_text_with(&roots, &mut BoundedVec::new(1)),
            Err(Error::Limit)
        );
        assert_eq!(v.text.length(spare).unwrap(), 11);
        let mut buf = ReusableVec::new(2, 128);
        buf.with_scratch(|keys| v.collect_text_with(&roots, keys))
            .unwrap();
        assert!(buf.is_empty());
        assert_eq!(v.text.length(id).unwrap(), 4);
        assert!(v.text.length(spare).is_err());
        v.collect_text_with(&[], &mut buf).unwrap();
        assert!(v.text.length(id).is_err());
    });
}

#[test]
fn borrowed_registry_keys_survive_capacity_and_match_rope_descriptions() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Wide>::new(d, limits(2), 31).unwrap();
        let latin = v.text.insert(Latin1(b"key")).unwrap();
        let symbol = v.symbol_for(latin).unwrap();
        let prefix = v.text.insert(Latin1(&[97; 36])).unwrap();
        let end = v.text.insert(Utf16(&[0xd800])).unwrap();
        let pair = v.text.join(prefix, end).unwrap();
        let second = v.symbol_for(pair).unwrap();
        let depth = v.text.depth(pair).unwrap();
        let mut units = [97u16; 37];
        units[36] = 0xd800;
        let bytes = v.retained_bytes();
        assert_eq!(v.symbol_for_view(Utf16(&[107, 101, 121])), Ok(symbol));
        assert_eq!(v.symbol_for_view(Utf16(&units)), Ok(second));
        units[36] = 0xdc00;
        assert_eq!(v.symbol_for_view(Utf16(&units)), Err(Error::Limit));
        assert_eq!(v.text.depth(pair).unwrap(), depth);
        assert_eq!(v.retained_bytes(), bytes);
        assert_eq!(v.symbol_count(), 2);
        v.text.collect(&[]).unwrap();
        assert_eq!(v.symbol_for_view(Latin1(b"key")), Err(Error::Invalid));
    });
}

#[test]
fn borrowed_miss_publishes_one_description_and_recovers_from_text_limits() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut bounds = limits(2);
        bounds.strings.units_per_string = 2;
        let mut v = Values::<Wide>::new(d, bounds, 31).unwrap();
        assert_eq!(v.symbol_for_view(Latin1(b"long")), Err(Error::Limit));
        assert_eq!(v.symbol_count(), 0);
        assert_eq!(v.registered_symbols().len(), 0);
        let symbol = v.symbol_for_view(Utf16(&[0xd800])).unwrap();
        let key = v.symbol_key_for(symbol).unwrap().unwrap();
        assert_eq!(v.symbol_for(key), Ok(symbol));
        assert_eq!(v.symbol_count(), 1);
        assert_eq!(v.text.get(key, 0), Ok(Some(0xd800)));
    });
}

#[test]
fn failed_text_publication_restores_the_payload_and_invalidates_the_key() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut v = Values::<Wide>::new(d, limits(2), 31).unwrap();
        let mut key = None;
        let result: Result<(), Error> = v.text.insert_with(Latin1(&[97; 40]), |id| {
            key = Some(id);
            Err(Error::Allocation)
        });
        assert_eq!(result, Err(Error::Allocation));
        assert_eq!(v.text.payload_bytes(), 0);
        assert_eq!(v.text.node_count(), 0);
        let _replacement = v.text.insert(Latin1(&[97; 40])).unwrap();
        assert_eq!(v.text.length(key.unwrap()), Err(Error::Invalid));
    });
}
