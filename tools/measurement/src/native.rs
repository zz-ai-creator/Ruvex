//! Direct heap measurements. Accounting excludes allocator overhead and the root vector.
use ruvex_heap::{Data, Handle, Heap, PropertyValue};
use std::{
    borrow::Cow,
    hint::black_box,
    mem::{align_of, size_of},
    time::Instant,
};

#[derive(Clone, Copy)]
enum Kind<'a> {
    Fields(&'a [Vec<u16>]),
    Object,
    Array,
    Dense,
    ShortText,
    LongText,
    Integer,
    Scope(u16),
}

const CASES: &[(&str, Kind<'static>)] = &[
    ("object", Kind::Object),
    ("array", Kind::Array),
    ("dense16", Kind::Dense),
    ("text4", Kind::ShortText),
    ("text128", Kind::LongText),
    ("integer4", Kind::Integer),
];

const SCOPES: &[(&str, Kind<'static>)] = &[
    ("scope0", Kind::Scope(0)),
    ("scope1", Kind::Scope(1)),
    ("scope8", Kind::Scope(8)),
    ("scope32", Kind::Scope(32)),
];

fn allocate(heap: &mut Heap, kind: Kind<'_>, i: usize) -> Handle {
    match kind {
        Kind::Fields(keys) => {
            let h = heap.object().unwrap();
            for (j, key) in keys.iter().enumerate() {
                heap.define_initial_key(
                    h,
                    Cow::Borrowed(key),
                    Data::ordinary(PropertyValue::Number((i + j) as f64)),
                )
                .unwrap();
            }
            h
        }
        Kind::Scope(count) => heap.environment(None, count).unwrap(),
        Kind::Object => heap.object().unwrap(),
        Kind::Array => heap.array().unwrap(),
        Kind::Dense => {
            let key = heap.dense_buffer().unwrap();
            for j in 0..16 {
                heap.dense_store(key, j, PropertyValue::Number((i + j) as f64))
                    .unwrap();
            }
            key
        }
        Kind::ShortText => heap
            .copied_text(&[i as u16; 4])
            .unwrap()
            .publish(heap)
            .unwrap(),
        Kind::LongText => heap
            .copied_text(&[i as u16; 128])
            .unwrap()
            .publish(heap)
            .unwrap(),
        Kind::Integer => heap.insert_integer(vec![i as u32 + 1; 4]).unwrap(),
    }
}

fn sample<const STRIDED: bool>(kind: Kind<'_>, n: usize) -> String {
    let mut heap = Heap::new(64 << 20);
    let mut roots = Vec::with_capacity(n);
    let start = Instant::now();
    for i in 0..n {
        roots.push(allocate(&mut heap, kind, i));
    }
    let allocation_ns = start.elapsed().as_nanos();
    let full = heap.stats();
    assert_eq!(full.live_entries, n);
    // Scatter survivors across slots outside the timed collection.
    if STRIDED {
        for i in 0..n / 2 {
            roots[i] = roots[2 * i];
        }
    }
    let start = Instant::now();
    let half = heap.collect(black_box(&roots[..n / 2])).unwrap();
    let trace_ns = start.elapsed().as_nanos();
    assert_eq!(half.live_entries, n / 2);
    for (i, &key) in roots[..n / 2].iter().enumerate() {
        let i = if STRIDED { 2 * i } else { i };
        match kind {
            Kind::Scope(count) => {
                if count != 0 {
                    assert_eq!(heap.cell(key, 0, (count - 1) as u8).unwrap(), None);
                }
                assert!(heap.cell(key, 0, count as u8).is_err());
            }
            Kind::Dense => assert_eq!(
                heap.dense_get(key, 15).unwrap(),
                PropertyValue::Number((i + 15) as f64)
            ),
            Kind::ShortText => assert_eq!(heap.get(key).unwrap(), &[i as u16; 4]),
            Kind::LongText => assert_eq!(heap.get(key).unwrap(), &[i as u16; 128]),
            Kind::Integer => assert_eq!(heap.integer(key).unwrap(), &[i as u32 + 1; 4]),
            Kind::Fields(keys) => {
                for (j, name) in keys.iter().enumerate() {
                    assert_eq!(
                        heap.own(key, name).unwrap(),
                        Some(Data::ordinary(PropertyValue::Number((i + j) as f64)))
                    );
                }
            }
            Kind::Object => assert!(heap.extensible(key).unwrap()),
            Kind::Array => assert_eq!(heap.index_count(key).unwrap(), 0),
        }
    }
    let start = Instant::now();
    let empty = heap.collect(&[]).unwrap();
    let release_ns = start.elapsed().as_nanos();
    assert_eq!((empty.live_entries, empty.live_bytes), (0, 0));
    assert_eq!(empty.reclaimed, n as u64);
    assert_eq!(empty.reclaimed_bytes, full.live_bytes as u64);
    let slots = heap.allocated_slots();
    roots.clear();
    let start = Instant::now();
    for i in 0..n {
        roots.push(allocate(&mut heap, kind, i));
    }
    let refill_ns = start.elapsed().as_nanos();
    assert_eq!(heap.allocated_slots(), slots);
    assert_eq!(heap.stats().live_bytes, full.live_bytes);
    assert_eq!(heap.collect(black_box(&roots)).unwrap().live_entries, n);
    format!(
        "{n},{allocation_ns},{trace_ns},{release_ns},{refill_ns},{},{},{},{},{},{},{},{}",
        full.allocations,
        full.live_bytes,
        full.peak_bytes,
        full.requested_bytes,
        half.live_bytes,
        empty.reclaimed_bytes,
        empty.mark_visits,
        heap.allocated_slots()
    )
}

fn field_keys(kind: &str, width: usize, descending: bool) -> Vec<Vec<u16>> {
    let mut keys: Vec<_> = (0..width)
        .map(|i| {
            let spelling = match kind {
                "numeric" => i.to_string(),
                "mixed" if i % 2 == 0 => (i * 3).to_string(),
                "mixed" | "named" => format!("field{i}"),
                _ => unreachable!(),
            };
            spelling.encode_utf16().collect()
        })
        .collect();
    if descending {
        keys.reverse();
    }
    keys
}

pub fn run(reverse: bool, validation: bool, fields: bool, scope: Option<&str>) {
    println!(
        "kind,count,allocation_ns,retain_half_gc_ns,release_gc_ns,refill_ns,allocations,live_bytes,peak_bytes,requested_bytes,half_bytes,reclaimed_bytes,mark_visits,slots_after_gc,handle_bytes,value_bytes,value_alignment"
    );
    // Prepare the UTF-16 inputs outside both timed allocation intervals.
    let mut inputs = Vec::new();
    if fields {
        for kind in ["named", "numeric", "mixed"] {
            for width in [4, 32, 128] {
                inputs.push((
                    format!("{kind}{width}"),
                    field_keys(kind, width, validation),
                ));
            }
        }
    }
    let mut cases = if let Some(name) = scope {
        vec![*SCOPES.iter().find(|(k, _)| *k == name).expect("scope kind")]
    } else if fields {
        inputs
            .iter()
            .map(|(name, keys)| (name.as_str(), Kind::Fields(keys)))
            .collect()
    } else {
        CASES.to_vec()
    };
    let mut sizes: Vec<usize> = if fields {
        vec![if validation { 514 } else { 256 }]
    } else if validation {
        vec![2054]
    } else {
        vec![64, 1024, 16384]
    };
    if reverse {
        cases.reverse();
        sizes.reverse();
    }
    for (name, kind) in cases {
        for &n in &sizes {
            println!(
                "{name},{},{},{},{}",
                if validation {
                    sample::<true>(kind, n)
                } else {
                    sample::<false>(kind, n)
                },
                size_of::<Handle>(),
                size_of::<PropertyValue>(),
                align_of::<PropertyValue>()
            );
        }
    }
}

#[test]
fn all_payloads_survive_and_release() {
    for &(_, kind) in CASES.iter().chain(SCOPES) {
        assert_eq!(sample::<true>(kind, 70).split(',').count(), 13);
        assert_eq!(sample::<false>(kind, 64).split(',').count(), 13);
    }
}

#[test]
fn initial_descriptors_survive_collection_and_refill() {
    for kind in ["named", "numeric", "mixed"] {
        for width in [4, 32, 128] {
            let keys = field_keys(kind, width, false);
            let descending = field_keys(kind, width, true);
            assert!(keys.iter().eq(descending.iter().rev()));
            sample::<false>(Kind::Fields(&keys), 16);
            sample::<true>(Kind::Fields(&descending), 18);
        }
    }
}
