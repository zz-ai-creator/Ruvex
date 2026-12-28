//! Read-only controls. Hold the actual domain, numeric payload, metadata
//! lookup and digest constant while varying the backing sequence.
use super::{Case, Instant, Key, ROWS, Scalar, Step, black_box, number};
use ruvex_kernel::{
    identity::Domain,
    value::{Boxed, Escapes, Slot},
};
use ruvex_sequence::{Contiguous, Growable, InlineVec, Sequence, StdVec};
use ruvex_table::positions::Index;

#[derive(Clone, Copy)]
#[repr(transparent)]
struct Word<'d>(Boxed<'d>);
impl Default for Word<'_> {
    fn default() -> Self {
        Self(Boxed::EMPTY)
    }
}

#[derive(Default)]
struct Names<'d> {
    keys: StdVec<Key<'d>>,
    index: Index,
}
struct Row<'a, 'd, S> {
    names: &'a Names<'d>,
    values: S,
}

fn measure<'d, S, const INDEX: bool, const CACHE: bool>(
    d: &mut Domain<'d>,
    keys: &[Key<'d>],
    case: &Case,
    steps: &[Step],
    shared: bool,
    make: impl Fn() -> S,
    heap_bytes: impl Fn(&S) -> usize,
) where
    S: Growable<Word<'d>> + Contiguous<Word<'d>>,
{
    let mut heap = d.heap(ROWS as u32).unwrap();
    let mut escapes = Escapes::empty();
    let count = if shared { case.layouts } else { ROWS };
    let mut layouts = StdVec::new();
    let mut bytes = 0;
    for i in 0..count {
        let mut names = Names::default();
        names.keys.try_reserve_exact(keys.len()).unwrap();
        names.keys.copy_reserved(keys);
        names.keys.rotate_left(i % case.layouts);
        if INDEX {
            names.index = Index::new(&names.keys).unwrap();
        }
        bytes += names.keys.retained_bytes() + names.index.retained_bytes();
        layouts.try_push(names).unwrap();
    }
    bytes += layouts.retained_bytes();
    let ids: [_; ROWS] = std::array::from_fn(|row| {
        let mut values = make();
        for j in 0..case.width {
            let k = (j + row % case.layouts) % case.width;
            let mut v = Boxed::EMPTY;
            v.put(
                Scalar::Number((row * case.width + k) as f64 + 0.5),
                &mut escapes,
            )
            .unwrap();
            values.try_push(Word(v)).unwrap();
        }
        bytes += heap_bytes(&values);
        heap.insert(Row {
            names: &layouts[row % count],
            values,
        })
        .unwrap()
    });
    bytes += heap.retained_bytes();
    let run = |count: bool| {
        let mut last = usize::MAX;
        let mut hits = 0;
        let mut h = 0u64;
        let start = Instant::now();
        for step in black_box(steps) {
            let row = heap.get(ids[step.row]).unwrap();
            let name = keys[step.key];
            let names = row.names;
            if step.clear {
                last = usize::MAX;
            }
            let hit = CACHE && names.keys.get(last) == Some(&name);
            if !hit {
                last = if INDEX {
                    names.index.find(&names.keys, name)
                } else {
                    names.keys.iter().position(|k| *k == name)
                }
                .unwrap();
            }
            let v = row.values.as_slice()[last].0.read(&escapes).unwrap();
            h = h.wrapping_mul(31).wrapping_add(number(v));
            if count {
                hits += usize::from(hit);
            }
        }
        (start.elapsed().as_nanos(), h, hits)
    };
    let (_, check, hits) = run(true);
    let (ns, mut h, _) = run(false);
    assert_eq!(check, h);
    for id in ids {
        let row = heap.get(id).unwrap();
        for key in keys {
            let i = row.names.keys.iter().position(|k| k == key).unwrap();
            h = h
                .wrapping_mul(31)
                .wrapping_add(number(row.values.as_slice()[i].0.read(&escapes).unwrap()));
        }
    }
    let site = if CACHE { size_of::<usize>() } else { 0 };
    println!("{ns} {hits} {bytes} {site} {h}");
}

pub(super) fn probe<'d>(d: &mut Domain<'d>, keys: &[Key<'d>], c: &Case, steps: &[Step], arm: &str) {
    assert!(!c.write && c.edit == 0);
    macro_rules! seq {
        ($indexed:literal,$shared:literal,$make:expr,$bytes:expr) => {
            if arm.ends_with("-ic") {
                measure::<_, $indexed, true>(d, keys, c, steps, $shared, $make, $bytes)
            } else {
                measure::<_, $indexed, false>(d, keys, c, steps, $shared, $make, $bytes)
            }
        };
    }
    macro_rules! inline {
        ($n:literal) => {
            seq!(
                false,
                false,
                || InlineVec::<_, $n>::new(usize::MAX),
                |s| if s.is_inline() {
                    0
                } else {
                    s.capacity() * size_of::<Boxed>()
                }
            )
        };
    }
    match arm.trim_end_matches("-ic") {
        "std" => seq!(false, false, StdVec::new, StdVec::retained_bytes),
        "two" => inline!(2),
        "four" => inline!(4),
        "shared" => seq!(false, true, StdVec::new, StdVec::retained_bytes),
        "indexed" => seq!(true, true, StdVec::new, StdVec::retained_bytes),
        _ => panic!("invalid storage control"),
    }
}
