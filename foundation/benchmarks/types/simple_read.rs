//! Read-only own properties. Keys are unique and parallel to the values.
//! A site remembers one ordinal, never a receiver or the result of a read.
use super::{Case, Instant, Key, ROWS, Scalar, Step, black_box, number};
use ruvex_kernel::{
    identity::Domain,
    value::{Boxed, Escapes, Slot},
};

struct Object<'a, K, V> {
    keys: &'a [K],
    values: Box<[V]>,
}

impl<K: Eq, V: Copy> Object<'_, K, V> {
    #[inline]
    fn read(&self, key: K, slot: &mut usize) -> Option<(V, bool)> {
        let hit = self.keys.get(*slot) == Some(&key);
        if !hit {
            *slot = self.keys.iter().position(|k| *k == key)?;
        }
        Some((self.values[*slot], hit))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lookup {
    Known,
    Search,
    Cached,
}

fn measure<'d, T: Copy>(
    d: &mut Domain<'d>,
    keys: &[Key<'d>],
    case: &Case,
    steps: &[Step],
    encode: impl Fn(f64) -> T,
    decode: impl Fn(T) -> u64,
    access: (Lookup, bool),
) {
    let (lookup, checked) = access;
    let mut heap = d.heap(ROWS as u32).unwrap();
    let layouts: Vec<_> = (0..case.layouts)
        .map(|shift| {
            let mut names = keys.to_vec();
            names.rotate_left(shift);
            names
        })
        .collect();
    let ids: [_; ROWS] = std::array::from_fn(|row| {
        let shift = row % case.layouts;
        let values = (0..case.width)
            .map(|i| {
                let k = (i + shift) % case.width;
                encode((row * case.width + k) as f64 + 0.5)
            })
            .collect();
        heap.insert(Object {
            keys: &layouts[shift],
            values,
        })
        .unwrap()
    });
    let refs = black_box(ids.map(|id| heap.get(id).unwrap()));
    let known = if lookup == Lookup::Known {
        assert!(case.layouts == 1 && case.key_period == 0 && case.reset == 0);
        black_box(refs[0].keys.iter().position(|&k| k == keys[0]).unwrap())
    } else {
        0
    };
    let bytes = heap.retained_bytes()
        + case.width * (ROWS * size_of::<T>() + case.layouts * size_of::<Key>());
    let run = |count: bool| {
        let mut slot = usize::MAX;
        let mut hits = 0;
        let mut h = 0u64;
        let start = Instant::now();
        for step in black_box(steps) {
            let row = if checked {
                heap.get(ids[step.row]).unwrap()
            } else {
                refs[step.row]
            };
            let (value, hit) = match lookup {
                Lookup::Known => (row.values[known], false),
                Lookup::Search => {
                    let i = row.keys.iter().position(|&k| k == keys[step.key]).unwrap();
                    (row.values[i], false)
                }
                Lookup::Cached => {
                    if step.clear {
                        slot = usize::MAX;
                    }
                    row.read(keys[step.key], &mut slot).unwrap()
                }
            };
            h = h.wrapping_mul(31).wrapping_add(decode(value));
            if count {
                hits += usize::from(hit);
            }
        }
        (start.elapsed().as_nanos(), h, hits)
    };
    let (_, check, hits) = run(true);
    let (ns, mut h, _) = run(false);
    assert_eq!(check, h);
    for row in refs {
        let mut verify = usize::MAX;
        for &k in keys {
            let (v, _) = row.read(k, &mut verify).unwrap();
            h = h.wrapping_mul(31).wrapping_add(decode(v));
        }
    }
    let site = if lookup == Lookup::Cached {
        size_of::<usize>()
    } else {
        0
    };
    println!("{ns} {hits} {bytes} {site} {h}");
}

pub(super) fn probe<'d>(d: &mut Domain<'d>, keys: &[Key<'d>], c: &Case, steps: &[Step], arm: &str) {
    assert!(!c.write && c.edit == 0);
    let escapes = Escapes::empty();
    let pack = |n: f64| {
        let mut v = Boxed::EMPTY;
        v.put(Scalar::Number(n), &mut Escapes::empty()).unwrap();
        v
    };
    let checked = arm.ends_with("-handle");
    let mode = arm.trim_end_matches("-handle");
    let access = (
        match mode {
            "known" => Lookup::Known,
            "search" | "packed-search" => Lookup::Search,
            _ => Lookup::Cached,
        },
        checked,
    );
    match mode {
        "known" | "search" | "raw" => {
            measure(d, keys, c, steps, |v| v, |n| n.to_bits() >> 24, access)
        }
        "scalar" => measure(d, keys, c, steps, Scalar::Number, number, access),
        "packed" | "packed-search" => measure(
            d,
            keys,
            c,
            steps,
            pack,
            |v| number(v.read(&escapes).unwrap()),
            access,
        ),
        "numeric" => measure(
            d,
            keys,
            c,
            steps,
            pack,
            |v| v.number(&escapes).unwrap().unwrap().to_bits() >> 24,
            access,
        ),
        _ => panic!("unknown simple read mode"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn position_only_reuses_the_current_name() {
        let mut a = Object {
            keys: &["x", "y"],
            values: Box::new([1, 2]),
        };
        let b = Object {
            keys: &["y", "x"],
            values: Box::new([3, 4]),
        };
        let mut hint = usize::MAX;
        assert_eq!(a.read("x", &mut hint), Some((1, false)));
        a.values[0] = 9;
        assert_eq!(a.read("x", &mut hint), Some((9, true)));
        assert_eq!(b.read("x", &mut hint), Some((4, false)));
        assert_eq!(b.read("z", &mut hint), None);
        assert_eq!(a.read("y", &mut hint), Some((2, true)));
    }
}
