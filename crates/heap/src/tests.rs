use super::*;
use StorageError::*;
use alloc::vec;

fn new_heap() -> Heap {
    Heap::new(1 << 20)
}
fn text_key(h: &mut Heap, n: u16) -> Handle {
    h.insert(vec![n]).unwrap()
}

#[test]
#[cfg(target_pointer_width = "64")]
fn environment_hints_fit_the_existing_binding_and_entry_budget() {
    assert!(size_of::<crate::environment::Binding>() <= 24);
    assert!(size_of::<crate::arena::Entry>() <= 64);
}

#[test]
fn assignment_target_preserves_integer_indexed_conversion() {
    use AssignmentTarget::*;
    let mut heap = new_heap();
    let plain = heap.object().unwrap();
    let array = heap.array().unwrap();
    let buffer = heap.byte_buffer(plain, 4, None).unwrap();
    let typed = heap.indexed_bytes(plain, buffer, 0, None).unwrap();
    let view = heap.data_view(plain, buffer, 0, None).unwrap();
    let check = |heap: &Heap| {
        for (name, expected) in [
            ("0", Indexed(Some(0))),
            ("4", Indexed(Some(4))),
            ("-0", Indexed(None)),
            ("NaN", Indexed(None)),
            ("1.5", Indexed(None)),
            ("4294967295", Indexed(None)),
            ("01", Ordinary),
            ("length", Ordinary),
        ] {
            let key: vec::Vec<u16> = name.encode_utf16().collect();
            assert_eq!(heap.assignment_target(typed, &key).unwrap(), expected);
            for h in [plain, buffer, view] {
                assert_eq!(heap.assignment_target(h, &key).unwrap(), Ordinary);
            }
            let kind = if name == "length" {
                ArrayLength
            } else {
                Ordinary
            };
            assert_eq!(heap.assignment_target(array, &key).unwrap(), kind);
        }
    };
    check(&heap);
    heap.detach_buffer(buffer).unwrap();
    check(&heap);
}

#[test]
fn receiver_assignment_preserves_conversion_boundaries() {
    let mut heap = new_heap();
    let parent = heap.object().unwrap();
    let array = heap.array().unwrap();
    let buffer = heap.byte_buffer(parent, 4, None).unwrap();
    let typed = heap.indexed_bytes(parent, buffer, 0, None).unwrap();
    let input = PropertyValue::Object(parent);
    for detached in [false, true] {
        if detached {
            heap.detach_buffer(buffer).unwrap();
        }
        for (name, expected) in [("0", Some(0)), ("4", Some(4)), ("-0", None), ("NaN", None)] {
            let key: vec::Vec<_> = name.encode_utf16().collect();
            assert!(matches!(
                heap.assign_receiver(typed, &key, input).unwrap(),
                OwnAssignment::Indexed(i) if i == expected
            ));
        }
        let key: vec::Vec<_> = "01".encode_utf16().collect();
        assert!(matches!(
            heap.assign_receiver(typed, &key, input).unwrap(),
            OwnAssignment::Inherited(_)
        ));
    }
    assert!(matches!(
        heap.assign_receiver(array, LENGTH, input).unwrap(),
        OwnAssignment::ArrayLength
    ));
}

#[test]
fn binding_reads_match_own_after_reordering_and_deletion() {
    let mut heap = new_heap();
    let table = heap.object().unwrap();
    let mut hint = 0;
    for k in [97, 98] {
        heap.define_initial(
            table,
            vec![k],
            Data::ordinary(PropertyValue::Number(f64::from(k))),
        )
        .unwrap();
    }
    assert_eq!(
        heap.own_hint(table, &[98], &mut hint),
        heap.own(table, &[98])
    );
    assert_eq!(
        hint,
        if cfg!(feature = "disable-binding-read") {
            0
        } else {
            1
        }
    );
    assert!(heap.delete(table, &[97]).unwrap());
    assert_eq!(
        heap.own_hint(table, &[98], &mut hint),
        heap.own(table, &[98])
    );
    assert_eq!(heap.own_hint(table, &[97], &mut hint).unwrap(), None);
    heap.collect(&[]).unwrap();
    assert_eq!(
        heap.own_hint(table, &[98], &mut hint),
        Err(StorageError::InvalidHandle)
    );
}

#[test]
fn observation_distinguishes_absence_from_terminal_indices_and_undefined() {
    let mut heap = new_heap();
    let parent = heap.object().unwrap();
    let buffer = heap.byte_buffer(parent, 2, None).unwrap();
    let typed = heap.indexed_bytes(parent, buffer, 0, None).unwrap();
    let key = &[48];
    let name = &[120];
    assert_eq!(
        heap.observed_step(typed, key).unwrap(),
        MemberStep::Own(Data::ordinary(Member::Value(PropertyValue::Number(0.0))))
    );
    let own = Data::ordinary(PropertyValue::Undefined);
    heap.define_initial(typed, name.to_vec(), own).unwrap();
    assert_eq!(
        heap.observed_step(typed, name).unwrap(),
        MemberStep::Own(Data::ordinary(Member::Value(PropertyValue::Undefined)))
    );
    assert!(heap.delete(typed, name).unwrap());
    assert_eq!(
        heap.observed_step(typed, name).unwrap(),
        MemberStep::Inherited(Prototype::Link(parent))
    );
    heap.detach_buffer(buffer).unwrap();
    assert_eq!(
        heap.observed_step(typed, key).unwrap(),
        MemberStep::InvalidIndex
    );
    assert_eq!(heap.observed_member(typed, key).unwrap(), None);
    heap.collect(&[]).unwrap();
    assert_eq!(
        heap.observed_step(typed, name),
        Err(StorageError::InvalidHandle)
    );
}

#[test]
fn property_misses_follow_only_permitted_prototypes() {
    let mut heap = new_heap();
    let parent = heap.object().unwrap();
    let buffer = heap.byte_buffer(parent, 4, None).unwrap();
    let view = heap.data_view(parent, buffer, 0, None).unwrap();
    let typed = heap.indexed_bytes(parent, buffer, 0, None).unwrap();
    let plain = heap.object().unwrap();
    let check = |heap: &mut Heap| {
        for spelling in [
            "4",
            "-0",
            "-1",
            "1.5",
            "4294967295",
            "NaN",
            "Infinity",
            "04",
            "x",
            "",
        ] {
            let key: vec::Vec<u16> = spelling.encode_utf16().collect();
            for object in [plain, buffer, view, typed] {
                let expected = if object == typed && !matches!(spelling, "04" | "x" | "") {
                    MemberStep::InvalidIndex
                } else {
                    MemberStep::Inherited(heap.prototype(object).unwrap())
                };
                assert_eq!(
                    heap.observed_step(object, &key).unwrap(),
                    expected,
                    "{spelling}"
                );
            }
        }
    };
    check(&mut heap);
    heap.detach_buffer(buffer).unwrap();
    assert!(heap.set_prototype(plain, Prototype::Null).unwrap());
    check(&mut heap);
}

#[test]
fn arena_and_generation_both_matter() {
    let mut first = new_heap();
    let mut second = new_heap();
    let a = text_key(&mut first, 65);
    let b = text_key(&mut second, 65);
    assert_eq!((a.index, a.generation), (b.index, b.generation));
    assert_ne!(a.owner, b.owner);
    assert!(first.get(b).is_none());
    assert_eq!(first.collect(&[a, b]), Err(InvalidHandle));
    assert_eq!(first.stats().collections, 0);
    assert_eq!(first.get(a), Some([65].as_slice()));
    first.collect(&[]).unwrap();
    let c = text_key(&mut first, 67);
    assert_eq!(c.index, a.index);
    assert_ne!(c.generation, a.generation);
    assert!(first.get(a).is_none());
    assert_eq!(first.collect(&[a]), Err(InvalidHandle));
    assert_eq!(first.get(c), Some([67].as_slice()));
    first.entries[c.index as usize].generation = core::num::NonZeroU32::MAX;
    first.collect(&[]).unwrap();
    assert_ne!(text_key(&mut first, 68).index, c.index);
}

#[test]
fn rooted_graphs_and_unreachable_cycles() {
    let mut h = new_heap();
    let mut other = new_heap();
    let mut a = h.record().unwrap();
    let mut b = h.record().unwrap();
    h.link(&a, &b).unwrap();
    h.link(&b, &a).unwrap();
    assert_eq!(other.release(&mut a), Err(InvalidHandle));
    h.release(&mut b).unwrap();
    assert_eq!(h.release(&mut b), Err(InvalidHandle));
    assert_eq!(h.collect(&[]).unwrap().live_entries, 2);
    let mut keep = h.child(&a, 0).unwrap().unwrap();
    h.release(&mut a).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 2);
    h.release(&mut keep).unwrap();
    let end = h.collect(&[]).unwrap();
    assert_eq!(end.live_entries, 0);
    assert_eq!(end.live_bytes, 0);
    assert_eq!(end.reclaimed, 2);
    assert_eq!(end.reclaimed_bytes, end.peak_bytes as u64);
    let mut pinned = h
        .with_record(|scope| {
            assert_eq!(scope.collect().unwrap().live_entries, 1);
            scope.retain().unwrap()
        })
        .unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 1);
    h.release(&mut pinned).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn local_roots_drop_on_unwind() {
    extern crate std;
    let mut h = new_heap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        h.with_record(|_| panic!("leave local scope")).unwrap()
    }));
    assert!(outcome.is_err());
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn atom_index_does_not_pin_text_and_symbols_are_distinct() {
    let mut h = new_heap();
    let mut b = h.atom(&[98]).unwrap();
    let mut a = h.atom(&[97, 0xd800]).unwrap();
    let mut empty = h.atom(&[]).unwrap();
    let mut duplicate = h.atom(&[97, 0xd800]).unwrap();
    assert!(a.same(&duplicate));
    assert_eq!(h.atom_count(), 3);
    let mut s = h.symbol(Some(&a)).unwrap();
    let mut other = h.symbol(Some(&duplicate)).unwrap();
    assert!(!s.same(&other));
    for root in [&mut b, &mut empty, &mut duplicate, &mut a, &mut other] {
        h.release(root).unwrap()
    }
    assert_eq!(h.collect(&[]).unwrap().live_entries, 2);
    assert_eq!(h.atom_count(), 1);
    let mut description = h.description(&s).unwrap().unwrap();
    assert_eq!(h.atom_units(&description).unwrap(), [97, 0xd800]);
    let mut again = h.atom(&[97, 0xd800]).unwrap();
    assert!(description.same(&again));
    for root in [&mut again, &mut description, &mut s] {
        h.release(root).unwrap()
    }
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
    assert_eq!(h.atom_count(), 0);
}

#[test]
fn ephemerons_reach_a_joint_fixpoint() {
    let mut h = new_heap();
    let mut table = h.weak_table().unwrap();
    let mut a = h.record().unwrap();
    let mut b = h.record().unwrap();
    let mut v = h.record().unwrap();
    let mut next = h.record().unwrap();
    let mut tail = h.atom(&[65]).unwrap();
    h.link(&v, &next).unwrap();
    // Deliberately opposite traversal order. v must be scanned before next
    // unlocks tail. Weak-only cycles cannot keep a or b reachable.
    h.associate(&table, &next, &tail).unwrap();
    h.associate(&table, &b, &v).unwrap();
    h.associate(&table, &a, &b).unwrap();
    h.associate(&table, &b, &a).unwrap();
    h.associate(&table, &b, &v).unwrap();
    h.link(&next, &a).unwrap();
    assert_eq!(h.associate(&table, &tail, &v), Err(Kind));
    for root in [&mut b, &mut v, &mut next, &mut tail] {
        h.release(root).unwrap()
    }
    let live = h.collect(&[]).unwrap();
    assert_eq!(live.live_entries, 6);
    assert!(live.weak_passes >= 3);
    let mut promoted = h.associated(&table, &a).unwrap().unwrap();
    h.release(&mut a).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 6);
    h.release(&mut promoted).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 1);
    assert_eq!(h.atom_count(), 0);
    h.release(&mut table).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_bytes, 0);
}

#[test]
fn inaccessible_table_cannot_unlock_value() {
    let mut h = new_heap();
    let mut table = h.weak_table().unwrap();
    let mut key = h.symbol(None).unwrap();
    let mut value = h.record().unwrap();
    h.associate(&table, &key, &value).unwrap();
    h.release(&mut table).unwrap();
    h.release(&mut value).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 1);
    h.release(&mut key).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn marking_failure_cannot_publish_partial_sweep() {
    let mut h = new_heap();
    let mut table = h.weak_table().unwrap();
    let mut key = h.record().unwrap();
    let mut value = h.record().unwrap();
    h.associate(&table, &key, &value).unwrap();
    h.release(&mut value).unwrap();
    let garbage = text_key(&mut h, 42);
    let before = h.stats();
    for work in [0, 4, 16, 19, 22, 24] {
        assert_eq!(h.collect_with_work(&[], work), Err(Work));
        assert!(h.entries.iter().all(|slot| !slot.marked));
        assert_eq!(h.stats(), before);
        assert!(h.get(garbage).is_some());
        let mut kept = h.associated(&table, &key).unwrap().unwrap();
        h.release(&mut kept).unwrap();
    }
    assert_eq!(h.collect(&[]).unwrap().live_entries, 3);
    h.release(&mut table).unwrap();
    h.release(&mut key).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn inject_every_graph_reservation() {
    for fault in 0..3 {
        let mut h = new_heap();
        h.fail_at = Some(fault);
        assert_eq!(h.atom(&[1, 2]).unwrap_err(), Allocation);
        assert_eq!(h.atom_count(), 0);
        assert_eq!(h.used(), 0);
        assert_eq!(h.allocated_slots(), 0);
        h.fail_at = None;
        let mut a = h.atom(&[1, 2]).unwrap();
        h.release(&mut a).unwrap();
        h.collect(&[]).unwrap();
    }
    let mut h = new_heap();
    let mut a = h.record().unwrap();
    let mut table = h.weak_table().unwrap();
    let before = h.used();
    h.fail_at = Some(0);
    assert_eq!(h.link(&a, &table), Err(Allocation));
    assert_eq!(h.associate(&table, &a, &a), Err(Allocation));
    assert_eq!(h.insert(vec![1]), Err(Allocation));
    assert_eq!(h.used(), before);
    assert!(h.child(&a, 0).unwrap().is_none());
    assert!(h.associated(&table, &a).unwrap().is_none());
    h.release(&mut a).unwrap();
    h.release(&mut table).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn deep_chain_needs_no_native_recursion() {
    let mut h = Heap::new(4 << 20);
    let mut head = h.record().unwrap();
    let mut tail = h.retain(&head).unwrap();
    for _ in 0..20_000 {
        let next = h.record().unwrap();
        h.link(&tail, &next).unwrap();
        h.release(&mut tail).unwrap();
        tail = next;
    }
    h.release(&mut tail).unwrap();
    h.fail_at = Some(0);
    assert_eq!(h.collect(&[]).unwrap().live_entries, 20_001);
    h.release(&mut head).unwrap();
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn integers_use_the_same_generation_checks_and_budget() {
    let mut heap = new_heap();
    assert_eq!(heap.insert_integer(vec![1, 0]), Err(Kind));
    let id = heap.insert_integer(vec![3, 4]).unwrap();
    assert_eq!(heap.collect(&[id]).unwrap().live_entries, 1);
    assert_eq!(heap.integer(id), Some([3, 4].as_slice()));
    assert!(heap.get(id).is_none());
    assert!(heap.take_overwritten(id).is_none());
    assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    assert!(heap.integer(id).is_none());
    assert_eq!(heap.collect(&[id]), Err(InvalidHandle));
}

#[test]
fn call_target_checks_identity_and_retains_the_captured_environment() {
    let mut heap = new_heap();
    let object = heap.object().unwrap();
    let code = core::num::NonZeroU16::new(17).unwrap();
    let native = heap.builtin(code).unwrap();
    let environment = heap.environment(None, 1).unwrap();
    let f = Callable {
        index: 9,
        environment: Some(environment),
    };
    let closure = heap.closure(f).unwrap();
    assert_eq!(heap.call_target(object), Ok(CallTarget::Absent));
    assert_eq!(heap.call_target(native), Ok(CallTarget::Native(code)));
    assert_eq!(heap.call_target(closure), Ok(CallTarget::Guest(f)));
    assert_eq!(heap.native(closure), Ok(None));
    assert_eq!(heap.callable(native), Ok(None));
    assert_eq!(new_heap().call_target(closure), Err(InvalidHandle));
    heap.collect(&[closure]).unwrap();
    assert_eq!(heap.cell(environment, 0, 0), Ok(None));
    assert_eq!(heap.call_target(native), Err(InvalidHandle));
    heap.collect(&[]).unwrap();
    assert_eq!(heap.call_target(closure), Err(InvalidHandle));
    assert_eq!(heap.cell(environment, 0, 0), Err(InvalidHandle));
}

#[test]
fn initial_fields_are_checked_and_cannot_overwrite_an_existing_value() {
    let mut heap = new_heap();
    let a = heap.object().unwrap();
    let other = new_heap().object().unwrap();
    let d = Data::ordinary(ruvex_value::Value::Number(3.0));
    heap.define_initial(a, vec![97], d).unwrap();
    let charged = heap.used();
    let replacement = Data::ordinary(ruvex_value::Value::Boolean(true));
    assert_eq!(heap.define_initial(a, vec![97], replacement), Err(Kind));
    let invalid = Data::ordinary(ruvex_value::Value::Object(other));
    assert_eq!(
        heap.define_initial(a, vec![98], invalid),
        Err(InvalidHandle)
    );
    assert_eq!(heap.own(a, &[97]), Ok(Some(d)));
    assert_eq!(heap.own(a, &[98]), Ok(None));
    assert_eq!(heap.used(), charged);
}

#[test]
fn initial_admission_preserves_array_length_and_budget_on_failure() {
    use alloc::borrow::Cow;
    let mut heap = new_heap();
    let array = heap.array().unwrap();
    let item = Data::ordinary(PropertyValue::Number(7.0));
    let key = |n| Cow::Owned(vec![n]);
    let empty = heap.stats();
    heap.define_initial_key(array, key(49), item).unwrap();
    let mut expected = heap.stats();
    heap.fail_at = Some(0);
    assert_eq!(heap.define_initial_key(array, key(49), item), Err(Kind));
    assert_eq!(
        heap.define_initial_key(array, Cow::Borrowed(LENGTH), item),
        Err(Kind)
    );
    assert_eq!(heap.stats(), expected);
    assert_eq!(
        heap.define_initial_key(array, key(53), item),
        Err(Allocation)
    );
    // A rejected reservation counts the request, but publishes no live bytes.
    expected.requested_bytes += (expected.live_bytes - empty.live_bytes) as u64;
    heap.fail_at = None;
    assert_eq!(heap.own(array, &[49]).unwrap(), Some(item));
    assert_eq!(heap.own(array, &[53]).unwrap(), None);
    assert_eq!(
        heap.own(array, LENGTH).unwrap().unwrap().value,
        PropertyValue::Number(2.0)
    );
    assert_eq!(heap.stats(), expected);
    heap.prevent_extensions(array).unwrap();
    assert_eq!(heap.define_initial_key(array, key(48), item), Err(Kind));
    assert_eq!(heap.stats(), expected);
}

#[test]
fn private_tables_trace_keys_and_values_only_while_reachable() {
    let mut h = new_heap();
    let receiver = h.object().unwrap();
    let key = h.new_symbol(None).unwrap();
    let other = new_heap().new_symbol(None).unwrap();
    let child = h.object().unwrap();
    let field = PrivateElement::Field(PropertyValue::Object(child));
    assert_eq!(h.add_private(receiver, other, field), Err(InvalidHandle));
    assert!(h.add_private(receiver, key, field).unwrap());
    assert!(!h.add_private(receiver, key, field).unwrap());
    h.collect(&[receiver]).unwrap();
    assert_eq!(h.private_element(receiver, key), Ok(Some(field)));
    assert!(
        h.write_private(receiver, key, PropertyValue::Object(receiver))
            .unwrap()
    );
    h.collect(&[receiver]).unwrap();
    assert_eq!(h.private_element(child, key), Err(InvalidHandle));
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn private_addition_retries_without_installing_a_partial_brand() {
    let mut h = new_heap();
    let receiver = h.object().unwrap();
    let field = PrivateElement::Field(PropertyValue::Object(receiver));
    let limit = h.limit;
    for _ in 0..2 {
        let key = h.new_symbol(None).unwrap();
        let charge = h.stats().live_bytes;
        h.limit = charge;
        assert_eq!(h.add_private(receiver, key, field), Err(Limit));
        assert_eq!(h.private_element(receiver, key), Ok(None));
        assert_eq!(h.stats().live_bytes, charge);
        h.limit = limit;
        assert!(h.add_private(receiver, key, field).unwrap());
    }
}

#[test]
fn ordered_collections_trace_live_pairs_only() {
    use ruvex_value::Value;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let map = h.collection(CollectionKind::Map, proto).unwrap();
    let key = text_key(&mut h, 65);
    let value = text_key(&mut h, 66);
    let k = Value::String(PayloadKey::Dynamic(key));
    let v = Value::String(PayloadKey::Dynamic(value));
    h.collection_put(map, 1, k, v, |_, _| false).unwrap();
    h.collect(&[map]).unwrap();
    assert!(h.get(key).is_some() && h.get(value).is_some());
    assert!(
        !h.collection_put(map, 1, k, Value::Object(map), |_, x| x == k)
            .unwrap()
    );
    h.collect(&[map]).unwrap();
    assert!(h.get(key).is_some() && h.get(value).is_none());
    assert!(h.collection_delete(map, 1, |_, x| x == k).unwrap());
    h.collect(&[map]).unwrap();
    assert!(h.get(key).is_none());
    h.collect(&[]).unwrap();
    assert_eq!(h.stats().live_bytes, 0);
}

#[test]
fn ordered_collisions_and_compaction_preserve_live_cursors() {
    use ruvex_value::Value::Number;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let set = h.collection(CollectionKind::Set, proto).unwrap();
    for n in 0..8 {
        let k = Number(n as f64);
        assert!(
            h.collection_put(set, 3, k, Number(99.), |_, x| x == k)
                .unwrap()
        );
    }
    let (cursor, k, v) = h.collection_next(set, 0).unwrap().unwrap();
    assert_eq!((k, v), (Number(0.), Number(0.)));
    let before = h.stats().live_bytes;
    for n in [0, 4, 7, 1, 5, 6] {
        assert!(
            h.collection_delete(set, 3, |_, x| x == Number(n as f64))
                .unwrap()
        );
    }
    for n in [0, 8, 9] {
        h.collection_put(set, 3, Number(n as f64), Number(0.), |_, _| false)
            .unwrap();
    }
    assert_eq!(h.stats().live_bytes, before);
    let mut pos = cursor;
    for n in [2, 3, 0, 8, 9] {
        let (next, key, _) = h.collection_next(set, pos).unwrap().unwrap();
        assert_eq!(key, Number(n as f64));
        assert_eq!(
            h.collection_get(set, 3, |_, x| x == key).unwrap(),
            Some(key)
        );
        pos = next;
    }
    assert!(h.collection_next(set, pos).unwrap().is_none());
    h.collection_clear(set).unwrap();
    h.collection_put(set, 3, Number(42.), Number(0.), |_, _| false)
        .unwrap();
    assert_eq!(h.collection_next(set, pos).unwrap().unwrap().1, Number(42.));
}

#[test]
fn failed_collection_growth_does_not_publish_entries() {
    use ruvex_value::Value::Number;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let set = h.collection(CollectionKind::Set, proto).unwrap();
    for n in 0..4 {
        h.collection_put(set, n, Number(n as f64), Number(0.), |_, _| false)
            .unwrap();
    }
    let before = h.stats();
    h.fail_at = Some(0);
    assert_eq!(
        h.collection_put(set, 4, Number(4.), Number(0.), |_, _| false),
        Err(Allocation)
    );
    assert_eq!(h.stats().live_bytes, before.live_bytes);
    assert!(h.stats().requested_bytes > before.requested_bytes);
    assert_eq!(
        h.collection_info(set).unwrap(),
        Some((CollectionKind::Set, 4))
    );
    assert_eq!(
        h.collection_get(set, 1, |_, _| true).unwrap(),
        Some(Number(1.))
    );
}

#[test]
fn weak_collections_reach_a_fixpoint_without_rooting_cycles() {
    use ruvex_value::Value::Object;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let tail = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let head = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let a = h.object().unwrap();
    let b = h.object().unwrap();
    let c = h.object().unwrap();
    h.collection_put(tail, 0, Object(b), Object(c), |_, _| false)
        .unwrap();
    h.collection_put(head, 0, Object(a), Object(b), |_, _| false)
        .unwrap();
    h.collection_put(tail, 0, Object(c), Object(a), |_, _| false)
        .unwrap();
    h.collect(&[tail, head, a]).unwrap();
    assert!(h.check(c).is_ok());
    assert_eq!(
        h.collection_get(tail, 0, |_, k| k == Object(b)).unwrap(),
        Some(Object(c))
    );
    h.collect(&[tail, head]).unwrap();
    for key in [a, b, c] {
        assert_eq!(h.check(key), Err(InvalidHandle));
    }
    assert_eq!(
        h.collection_info(tail).unwrap(),
        Some((CollectionKind::WeakMap, 0))
    );
    h.collect(&[]).unwrap();
    assert_eq!(h.stats().live_bytes, 0);
}

#[test]
fn weak_sweep_preserves_collisions_symbols_and_primitive_values() {
    use ruvex_value::Value;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let map = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let key = h.new_symbol(None).unwrap();
    let dead = h.object().unwrap();
    let text = text_key(&mut h, 42);
    let value = Value::String(PayloadKey::Dynamic(text));
    for (k, v) in [
        (Value::Object(dead), Value::Object(dead)),
        (Value::Symbol(key), value),
        (Value::Object(proto), Value::Boolean(false)),
    ] {
        h.collection_put(map, 3, k, v, |_, _| false).unwrap();
    }
    assert_eq!(h.collect_with_work(&[map], 0), Err(Work));
    assert_eq!(
        h.collection_info(map).unwrap(),
        Some((CollectionKind::WeakMap, 3))
    );
    h.collect(&[map, key.into()]).unwrap();
    assert!(h.check(dead).is_err());
    assert_eq!(
        h.collection_get(map, 3, |_, k| k == Value::Symbol(key))
            .unwrap(),
        Some(value)
    );
    assert_eq!(h.get(text), Some([42].as_slice()));
    h.collect(&[map]).unwrap();
    assert!(h.get(text).is_none());
    assert_eq!(
        h.collection_get(map, 3, |_, k| k == Value::Object(proto))
            .unwrap(),
        Some(Value::Boolean(false))
    );
    assert_eq!(h.collection_next(map, 0), Err(Kind));
}

#[test]
fn keyed_storage_plateaus_under_repeated_mutation_and_weak_sweeps() {
    use ruvex_value::Value::{Number, Object};
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let map = h.collection(CollectionKind::Map, proto).unwrap();
    let weak = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let mut steady = None;
    let mut cursor = 0;
    for round in 0..512 {
        for i in 0..64 {
            let key = h.object().unwrap();
            let hash = i % 8;
            h.collection_put(map, hash, Number(i as f64), Object(key), |_, k| {
                k == Number(i as f64)
            })
            .unwrap();
            h.collection_put(weak, hash, Object(key), Number(round as f64), |_, k| {
                k == Object(key)
            })
            .unwrap();
        }
        h.collect(&[map, weak]).unwrap();
        assert_eq!(
            h.collection_info(weak).unwrap(),
            Some((CollectionKind::WeakMap, 64))
        );
        for i in 0..64 {
            let (next, key, value) = h.collection_next(map, cursor).unwrap().unwrap();
            assert_eq!(key, Number(i as f64));
            assert_eq!(
                h.collection_get(weak, i % 8, |_, k| k == value).unwrap(),
                Some(Number(round as f64))
            );
            assert!(h.collection_delete(map, i % 8, |_, k| k == key).unwrap());
            cursor = next;
        }
        h.collect(&[map, weak]).unwrap();
        assert_eq!(
            h.collection_info(weak).unwrap(),
            Some((CollectionKind::WeakMap, 0))
        );
        let state = (
            h.stats().live_bytes,
            h.stats().peak_bytes,
            h.allocated_slots(),
        );
        assert_eq!(*steady.get_or_insert(state), state);
    }
}

#[test]
fn interrupted_ephemeron_pass_never_discards_reachable_values() {
    use ruvex_value::Value::Object;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let weak = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let key = h.object().unwrap();
    let value = h.object().unwrap();
    h.collection_put(weak, 1, Object(key), Object(value), |_, _| false)
        .unwrap();
    let mut failures = 0;
    for budget in 0..512 {
        match h.collect_with_work(&[weak, key], budget) {
            Err(Work) => {
                failures += 1;
                assert_eq!(
                    h.collection_get(weak, 1, |_, _| true).unwrap(),
                    Some(Object(value))
                );
                assert!(h.check(value).is_ok());
            }
            Ok(stats) => {
                assert!(stats.weak_passes >= 2 && failures > 0);
                h.collect(&[weak]).unwrap();
                assert!(h.check(value).is_err());
                return;
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    panic!("weak trace never completed")
}

#[test]
fn reverse_weak_chain_marks_in_linear_work() {
    use ruvex_value::Value::Object;
    let mut h = Heap::new(32 << 20);
    let proto = h.object().unwrap();
    let map = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let keys: alloc::vec::Vec<_> = (0..4097).map(|_| h.object().unwrap()).collect();
    for i in (1..keys.len()).rev() {
        h.collection_put(
            map,
            i as u64,
            Object(keys[i - 1]),
            Object(keys[i]),
            |_, _| false,
        )
        .unwrap();
    }
    let stats = h
        .collect_with_work(&[map, keys[0]], keys.len() * 32)
        .unwrap();
    assert_eq!(stats.weak_passes, 2);
    assert!(keys.iter().all(|&k| h.check(k).is_ok()));
    h.collect(&[map]).unwrap();
    assert!(keys.iter().all(|&k| h.check(k).is_err()));
}

#[test]
fn cancelled_weak_trace_leaves_no_pending_links() {
    use ruvex_value::Value::Object;
    for budget in 0..512 {
        let mut h = new_heap();
        let proto = h.object().unwrap();
        let map = h.collection(CollectionKind::WeakMap, proto).unwrap();
        let key = h.object().unwrap();
        let value = h.object().unwrap();
        let trigger = h.object().unwrap();
        let tail = h.object().unwrap();
        h.collection_put(map, 1, Object(key), Object(value), |_, _| false)
            .unwrap();
        h.collection_put(map, 2, Object(trigger), Object(tail), |_, _| false)
            .unwrap();
        match h.collect_with_work(&[map, trigger], budget) {
            Ok(_) => {
                assert!(h.check(value).is_err());
                assert!(h.check(tail).is_ok());
                return;
            }
            Err(Work) => {
                assert!(h.collection_delete(map, 1, |_, _| true).unwrap());
                h.collect(&[map, key]).unwrap();
                assert!(h.check(value).is_err());
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    panic!("trace never completed");
}

#[test]
fn shared_weak_keys_unlock_all_values_and_cycles() {
    use ruvex_value::Value::Object;
    let mut h = new_heap();
    let proto = h.object().unwrap();
    let a = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let b = h.collection(CollectionKind::WeakMap, proto).unwrap();
    let seed = h.object().unwrap();
    let key = h.object().unwrap();
    let left = h.object().unwrap();
    let right = h.object().unwrap();
    for (map, hash, k, v) in [
        (a, 1, key, left),
        (b, 1, key, right),
        (a, 2, left, key),
        (b, 2, seed, key),
    ] {
        h.collection_put(map, hash, Object(k), Object(v), |_, _| false)
            .unwrap();
    }
    h.collect(&[a, b, seed]).unwrap();
    assert!([key, left, right].iter().all(|&k| h.check(k).is_ok()));
    h.collect(&[a, b]).unwrap();
    assert!([key, left, right].iter().all(|&k| h.check(k).is_err()));
}

#[test]
fn byte_growth_rebases_on_live_roots_and_preserves_entry_trigger() {
    let mut h = Heap::new(1 << 20);
    h.set_collection_growth(core::num::NonZeroUsize::new(1024));
    let retained = h.insert(alloc::vec![0;1024]).unwrap();
    assert!(h.collection_due());
    h.collect(&[retained]).unwrap();
    assert!(!h.collection_due());
    h.insert(alloc::vec![1;1024]).unwrap();
    assert!(h.collection_due());
    h.collect(&[retained]).unwrap();
    assert!(!h.collection_due());
    assert_eq!(h.get(retained).unwrap().len(), 1024);
    h.set_collection_interval(core::num::NonZeroU32::new(1));
    h.set_collection_growth(None);
    h.insert(alloc::vec![1]).unwrap();
    assert!(h.collection_due());
}

#[test]
fn recycled_string_slot_rechecks_spelling_and_generation() {
    use ruvex_value::Value::Number;
    let mut heap = new_heap();
    let obj = heap.object().unwrap();
    for unit in [97, 98] {
        heap.define_initial(obj, vec![unit], Data::ordinary(Number(0.)))
            .unwrap();
    }
    let a = text_key(&mut heap, 97);
    let mut hint = 1;
    assert!(
        heap.replace_dynamic(obj, a, Number(12.), &mut hint)
            .unwrap()
    );
    heap.collect(&[obj]).unwrap();
    let b = text_key(&mut heap, 98);
    assert_eq!(a.cache_hint(), b.cache_hint());
    assert_eq!(
        heap.replace_dynamic(obj, a, Number(99.), &mut hint),
        Err(InvalidHandle)
    );
    assert!(
        heap.replace_dynamic(obj, b, Number(30.), &mut hint)
            .unwrap()
    );
    assert_eq!(
        heap.load_literal(obj, &[97], &mut hint, None),
        Ok(Some(Number(12.)))
    );
    assert_eq!(
        heap.load_literal(obj, &[98], &mut hint, None),
        Ok(Some(Number(30.)))
    );
}

#[test]
fn accessors_share_only_the_owner_and_trace_both_methods() {
    let mut heap = new_heap();
    let obj = heap.object().unwrap();
    let code = core::num::NonZeroU16::MIN;
    let get = heap.builtin(code).unwrap();
    let set = heap.builtin(code).unwrap();
    let foreign = new_heap().builtin(code).unwrap();
    assert_eq!(
        Member::accessor(Some(get), Some(foreign)),
        Err(InvalidHandle)
    );
    for g in [None, Some(get)] {
        for s in [None, Some(set)] {
            let Member::Accessor(pair) = Member::accessor(g, s).unwrap() else {
                panic!()
            };
            assert_eq!(pair.methods(), (g, s));
        }
    }
    let attrs = Attributes {
        writable: false,
        enumerable: true,
        configurable: true,
    };
    assert!(
        heap.define_accessor(obj, vec![97], Some(get), Some(set), attrs)
            .unwrap()
    );
    heap.collect(&[obj]).unwrap();
    assert!(heap.is_callable(get).unwrap());
    assert!(heap.is_callable(set).unwrap());
    assert!(
        heap.define_accessor(obj, vec![97], None, Some(set), attrs)
            .unwrap()
    );
    heap.collect(&[obj]).unwrap();
    assert_eq!(heap.is_callable(get), Err(InvalidHandle));
    assert!(heap.is_callable(set).unwrap());
}

#[test]
#[cfg(target_pointer_width = "64")]
fn accessor_storage_preserves_compact_data_fields() {
    assert!(size_of::<Member>() <= 24);
    assert!(ruvex_object::Properties::<Member>::field_cost(&[]).unwrap() <= 56);
}
