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
    first.entries[c.index as usize].generation = u32::MAX;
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
