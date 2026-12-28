use ruvex_table::{edits::Tail, positions::Identity};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
struct Name(u32);
impl Identity for Name {
    fn identity(self) -> u64 {
        u64::from(self.0)
    }
    // Exercise deletion repair across the end of the bucket array.
    fn bucket(self, mask: usize) -> usize {
        mask
    }
}

fn append(t: &mut Tail<Name>, key: Name, slot: u32) {
    let (p, old) = t.probe(key);
    assert_eq!(old, None);
    let p = t.prepare(key, p).unwrap();
    t.publish(key, p, slot);
}

#[test]
fn suffix_reuses_ordinals_without_changing_live_slots() {
    let mut t = Tail::new();
    t.reserve_initial(6).unwrap();
    let bytes = t.retained_bytes();
    for i in 0..10 {
        append(&mut t, Name(i), 100 + i);
    }
    assert_eq!(bytes, t.retained_bytes());
    for i in [7, 8, 9] {
        t.remove(t.probe(Name(i)).0);
    }
    assert_eq!(t.entries().len(), 7);
    for i in 10..1000 {
        append(&mut t, Name(i), 107);
        let (p, slot) = t.probe(Name(i));
        assert_eq!(slot, Some(107));
        t.remove(p);
        assert_eq!(t.entries().len(), 7);
    }
    assert_eq!(t.retained_bytes(), bytes);
    for i in 0..7 {
        assert_eq!(t.probe(Name(i)).1, Some(100 + i));
    }
}

#[test]
fn insertion_order_survives_collisions_recycling_and_reindexing() {
    history::<ruvex_memory::Balanced>();
    history::<ruvex_memory::Throughput>();
    history::<ruvex_memory::Compact>();
}

fn history<P: ruvex_memory::Profile>() {
    let mut t = Tail::new();
    let mut live = Vec::new();
    for i in 0..400 {
        let slot = if i > 0 && i % 4 != 0 {
            let pos = (i as usize * 19) % live.len();
            let (key, slot) = live.remove(pos);
            let (bucket, old) = t.probe(key);
            assert_eq!(old, Some(slot));
            t.remove(bucket);
            assert_eq!(t.probe(key).1, None);
            slot
        } else {
            i
        };
        let (p, old) = t.probe(Name(i));
        assert_eq!(old, None);
        let p = t.prepare_for::<P>(Name(i), p).unwrap();
        t.publish(Name(i), p, slot);
        live.push((Name(i), slot));
        let actual = t
            .entries()
            .iter()
            .filter_map(|e| e.name.map(|k| (k, e.slot)));
        assert!(actual.eq(live.iter().copied()));
        for &(k, s) in &live {
            assert_eq!(t.probe(k).1, Some(s));
        }
    }
}
