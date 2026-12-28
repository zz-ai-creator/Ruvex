use super::*;
use crate::Attributes;
use EnumerationStep::{Done, Key, Pending, ProxyField, ProxyNames, ProxyParent};
use alloc::vec;

fn put(h: &mut Heap, object: Handle, name: &[u16]) {
    assert!(
        h.create_data_property(object, name.to_vec(), Value::Undefined)
            .unwrap()
    );
}

fn next(h: &mut Heap, cursor: Handle) -> Option<Vec<u16>> {
    for _ in 0..512 {
        h.collect(&[cursor]).unwrap();
        match h.advance_enumeration(cursor).unwrap() {
            Pending => continue,
            Done => return None,
            Key(PayloadKey::Empty) => return Some(Vec::new()),
            Key(key) if key.dynamic().is_some() => {
                return Some(h.get(key.dynamic().unwrap()).unwrap().to_vec());
            }
            Key(_) | ProxyNames(_) | ProxyParent(_) | ProxyField(..) => unreachable!(),
        }
    }
    panic!("no progress")
}

#[test]
fn snapshots_are_per_level_and_live_descriptors_control_shadowing() {
    let h = &mut Heap::new(32768);
    let parent = h.object().unwrap();
    let child = h.object().unwrap();
    assert!(h.set_prototype(child, Prototype::Link(parent)).unwrap());
    for object in [parent, child] {
        for id in 1..=3 {
            put(h, object, &[id]);
        }
    }
    put(h, parent, &[4]);
    let mut hidden = Attributes::ORDINARY;
    hidden.enumerable = false;
    assert!(
        h.define(
            child,
            vec![3],
            Data {
                attributes: hidden,
                value: Value::Null
            },
            |_, _| false
        )
        .unwrap()
    );
    let c = h.start_enumeration(child).unwrap();
    assert_eq!(next(h, c), Some(vec![1]));
    assert!(h.delete(child, &[2]).unwrap());
    put(h, child, &[5]);
    put(h, parent, &[6]);
    // The deleted own name is no longer visited, and can appear on the parent.
    assert_eq!(next(h, c), Some(vec![2]));
    assert_eq!(next(h, c), Some(vec![4]));
    assert_eq!(next(h, c), Some(vec![6]));
    assert_eq!(next(h, c), None);
    assert_eq!(h.collect(&[c]).unwrap().live_entries, 2);
    assert_eq!(next(h, c), None);
    assert_eq!(h.collect(&[]).unwrap().live_bytes, 0);
}

#[test]
fn index_order_empty_string_accessor_and_surrogate_are_distinct() {
    let h = &mut Heap::new(32768);
    let list = h.array().unwrap();
    put(h, list, &[]);
    put(h, list, &[57]);
    put(h, list, &[48]);
    assert!(
        h.define_accessor(list, vec![0xd800], None, None, Attributes::FROZEN)
            .unwrap()
    );
    let c = h.start_enumeration(list).unwrap();
    for key in [vec![48], vec![57], vec![], vec![0xd800]] {
        assert_eq!(next(h, c), Some(key));
    }
    assert_eq!(next(h, c), None);
    assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
}

#[test]
fn virtual_indices_and_length_shadow_prototype_across_probe_chunks() {
    let h = &mut Heap::new(32768);
    let parent = h.object().unwrap();
    put(h, parent, LENGTH);
    put(h, parent, &[49, 54]);
    put(h, parent, &[95]);
    let text = h.insert(vec![0xdfff; 37]).unwrap();
    let s = h.string_object(Some(text), parent).unwrap();
    let c = h.start_enumeration(s).unwrap();
    for i in 0..37 {
        assert_eq!(next(h, c).unwrap().as_slice(), &*FieldName::index(i));
    }
    assert_eq!(next(h, c), Some(vec![95]));
    assert_eq!(next(h, c), None);
    assert_eq!(h.collect(&[]).unwrap().live_bytes, 0);
}

#[test]
fn failed_growth_and_result_publication_do_not_advance() {
    let h = &mut Heap::new(4096);
    let o = h.object().unwrap();
    put(h, o, &[8]);
    assert_eq!(h.advance_enumeration(o), Err(StorageError::Kind));
    let before = h.used();
    h.fail_at = Some(2);
    assert_eq!(h.start_enumeration(o), Err(StorageError::Allocation));
    assert_eq!(h.used(), before);
    h.fail_at = None;
    let c = h.start_enumeration(o).unwrap();
    let before = h.used();
    h.limit = before;
    assert_eq!(h.advance_enumeration(c), Err(StorageError::Limit));
    h.limit = 4096;
    h.fail_at = Some(0);
    assert_eq!(h.advance_enumeration(c), Err(StorageError::Allocation));
    assert_eq!(h.used(), before);
    h.fail_at = None;
    assert_eq!(h.advance_enumeration(c), Ok(Pending));
    assert_eq!(h.advance_enumeration(c), Ok(Pending));
    h.limit = h.used();
    assert_eq!(h.advance_enumeration(c), Err(StorageError::Limit));
    h.limit = 4096;
    assert_eq!(next(h, c), Some(vec![8]));
    assert_eq!(next(h, c), None);
    assert_eq!(h.collect(&[]).unwrap().live_bytes, 0);
    assert_eq!(h.advance_enumeration(c), Err(StorageError::InvalidHandle));
}

#[test]
fn compact_names_compare_by_content_across_storage_forms() {
    assert_eq!(size_of::<Spelling>(), size_of::<Vec<u16>>());
    for n in [0, 1, INLINE, INLINE + 1, 32] {
        let units = vec![0xd800; n];
        let name = Spelling::snapshot(&units).unwrap();
        assert_eq!(name.name().as_ref(), units.as_slice());
        assert!(matches!(name, Spelling::Inline(..)) == (n <= INLINE));
        assert!(Spelling::Owned(units).matches(&name.name()));
    }
    assert!(!Spelling::Index(1).matches(&[48, 49]));
    assert!(Spelling::Index(1).matches(&[49]));
}

#[test]
fn numeric_snapshot_survives_deletion_promotion_and_inherited_names() {
    let h = &mut Heap::new(65536);
    let parent = h.object().unwrap();
    let a = h.array().unwrap();
    assert!(h.set_prototype(a, Prototype::Link(parent)).unwrap());
    for obj in [a, parent] {
        for i in [1, 10, 10000] {
            put(h, obj, &FieldName::index(i));
        }
    }
    put(h, parent, &[48, 49]);
    let c = h.start_enumeration(a).unwrap();
    assert_eq!(next(h, c), Some(vec![49]));
    assert!(h.delete(a, &FieldName::index(10)).unwrap());
    put(h, a, &[120]);
    assert_eq!(next(h, c), Some(FieldName::index(10000).to_vec()));
    assert_eq!(next(h, c), Some(FieldName::index(10).to_vec()));
    assert_eq!(next(h, c), Some(vec![48, 49]));
    assert_eq!(next(h, c), None);
}
