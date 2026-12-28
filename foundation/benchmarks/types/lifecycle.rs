//! Independent lifecycle probe. Timed and address-audit builds use the same plan.
//! The checksum consumes all live keys and values before each release.
#[path = "../runtime/profile.rs"]
mod profile;
use profile::Selected;
use ruvex_kernel::{
    array::{self, Array},
    identity::{Domain, Local, with_domain},
    object::{self, Key, adaptive::Objects},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{num::NonZeroU64, time::Instant};

const OWNERS: usize = 4096;
const WIDTH: usize = 96;
const EDITS: usize = 4;

#[derive(Default)]
struct Frame {
    start: Vec<usize>,
    append: Vec<(usize, usize)>,
    exchange: Vec<(usize, usize, usize)>,
    finish: Vec<usize>,
}
fn plan(mut seed: u32, stagger: bool, objects: bool) -> Vec<Frame> {
    let mut draw = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) as usize
    };
    let mut frames: Vec<Frame> = (0..32 + WIDTH + EDITS).map(|_| Frame::default()).collect();
    for i in 0..OWNERS {
        let start = if stagger { draw() % 32 } else { 0 };
        let n = if stagger { 1 + draw() % WIDTH } else { WIDTH };
        frames[start].start.push(i);
        for j in 0..n {
            frames[start + j].append.push((i, j));
        }
        let edits = if objects { EDITS.min(n) } else { 0 };
        for j in 0..edits {
            frames[start + n + j].exchange.push((i, j, n + j));
        }
        frames[start + n + edits].finish.push(i);
    }
    frames
}

trait Group {
    fn create(&mut self, i: usize);
    fn append(&mut self, i: usize, j: usize);
    fn exchange(&mut self, i: usize, old: usize, new: usize);
    fn digest(&self, i: usize) -> u64;
    fn release(&mut self, i: usize);
    #[cfg(feature = "storage-audit")]
    fn buffer(&self, i: usize) -> (usize, usize, usize);
}
fn fold(acc: u64, key: usize, value: Scalar<'_>) -> u64 {
    let Scalar::Number(n) = value else {
        panic!("expected numeric value")
    };
    acc.wrapping_mul(31)
        .wrapping_add((n.to_bits() >> 24) + key as u64)
}
type Dense<'d, L> = Array<'d, L, Selected>;
struct Arrays<'a, 'd, L: Layout<'d>> {
    domain: &'a mut Domain<'d>,
    rows: Vec<Option<Dense<'d, L>>>,
}
impl<'d, L: Layout<'d>> Group for Arrays<'_, 'd, L> {
    fn create(&mut self, i: usize) {
        self.rows[i] = Some(
            Dense::new(
                self.domain,
                array::Limits {
                    dense: WIDTH as u32,
                    sparse: 0,
                    escapes: 0,
                },
            )
            .unwrap(),
        );
    }
    fn append(&mut self, i: usize, j: usize) {
        self.rows[i]
            .as_mut()
            .unwrap()
            .push(Scalar::Number(j as f64 + 0.5))
            .unwrap();
    }
    fn exchange(&mut self, _: usize, _: usize, _: usize) {
        unreachable!()
    }
    fn digest(&self, i: usize) -> u64 {
        let a = self.rows[i].as_ref().unwrap();
        (0..a.len()).fold(0, |s, k| fold(s, k as usize, a.get(k).unwrap().unwrap()))
    }
    fn release(&mut self, i: usize) {
        self.rows[i] = None;
    }
    #[cfg(feature = "storage-audit")]
    fn buffer(&self, i: usize) -> (usize, usize, usize) {
        self.rows[i].as_ref().unwrap().storage_observation()
    }
}
struct Fields<'d, L: Layout<'d>> {
    keys: Vec<Key<'d>>,
    atoms: ruvex_kernel::identity::Table<'d, usize>,
    rows: Vec<Option<Local<'d>>>,
    store: Objects<'d, L, 4, 4, Selected>,
}
impl<'d, L: Layout<'d>> Group for Fields<'d, L> {
    fn create(&mut self, i: usize) {
        self.rows[i] = Some(self.store.create().unwrap());
    }
    fn append(&mut self, i: usize, j: usize) {
        self.store
            .set(
                self.rows[i].unwrap(),
                self.keys[j],
                Scalar::Number(j as f64 + 0.5),
            )
            .unwrap();
    }
    fn exchange(&mut self, i: usize, old: usize, new: usize) {
        assert!(
            self.store
                .delete(self.rows[i].unwrap(), self.keys[old])
                .unwrap()
        );
        self.append(i, new);
    }
    fn digest(&self, i: usize) -> u64 {
        let mut sum = 0;
        self.store
            .try_for_each_field(self.rows[i].unwrap(), |k, v| {
                sum = fold(sum, *k.table_value(&self.atoms).unwrap(), v);
                Ok(())
            })
            .unwrap();
        sum
    }
    fn release(&mut self, i: usize) {
        self.store.remove(self.rows[i].take().unwrap()).unwrap();
    }
    #[cfg(feature = "storage-audit")]
    fn buffer(&self, i: usize) -> (usize, usize, usize) {
        self.store
            .storage_observation(self.rows[i].unwrap())
            .unwrap()
    }
}

#[derive(Default)]
struct Moves {
    growth: usize,
    relocated: usize,
    bytes: usize,
}
fn measure(mut group: impl Group, frames: &[Frame]) {
    let mut checksum = 0u64;
    let mut results = Vec::with_capacity(frames.len());
    for (t, f) in frames.iter().enumerate() {
        if f.start.is_empty() && f.append.is_empty() && f.exchange.is_empty() && f.finish.is_empty()
        {
            continue;
        }
        #[allow(unused_mut)]
        let mut moves = Moves::default();
        let now = Instant::now();
        for &i in &f.start {
            group.create(i);
        }
        let create = now.elapsed().as_nanos();
        let now = Instant::now();
        for &(i, j) in &f.append {
            #[cfg(feature = "storage-audit")]
            let (ptr, cap, bytes) = group.buffer(i);
            group.append(i, j);
            #[cfg(feature = "storage-audit")]
            {
                let (after, next, _) = group.buffer(i);
                moves.growth += usize::from(next > cap);
                if ptr != after && bytes != 0 {
                    moves.relocated += 1;
                    moves.bytes += bytes;
                }
            }
        }
        let append = now.elapsed().as_nanos();
        let now = Instant::now();
        for &(i, old, new) in &f.exchange {
            group.exchange(i, old, new);
        }
        let exchange = now.elapsed().as_nanos();
        for &i in &f.finish {
            checksum = checksum.wrapping_mul(31).wrapping_add(group.digest(i));
        }
        let now = Instant::now();
        for &i in &f.finish {
            group.release(i);
        }
        let release = now.elapsed().as_nanos();
        results.push((t, create, append, exchange, release, moves, checksum));
    }
    for (t, c, a, e, d, m, h) in results {
        let f = &frames[t];
        let counts = [
            f.start.len(),
            f.append.len(),
            f.exchange.len(),
            f.finish.len(),
        ];
        let [x, y, z, w] = counts;
        let [c, a, e, d] =
            std::array::from_fn(|i| if counts[i] == 0 { 0 } else { [c, a, e, d][i] });
        println!(
            "{t} {x} {y} {z} {w} {c} {a} {e} {d} {} {} {} {h}",
            m.growth, m.relocated, m.bytes
        );
    }
}
fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>, frames: &[Frame], objects: bool) {
    if objects {
        // Every key lives until the last frame. Range-checked table
        // identities need no reusable slots or per-entry generation.
        let mut atoms = d.table((WIDTH + EDITS) as u32).unwrap();
        let keys = (0..WIDTH + EDITS)
            .map(|j| Key::atom(atoms.insert(j).unwrap()))
            .collect();
        let store = Objects::new(
            d,
            object::Limits {
                objects: OWNERS as u32,
                properties: (OWNERS * WIDTH) as u32,
                shapes: 65536,
                shape_keys: 4194304,
                escapes: 0,
            },
        )
        .unwrap();
        measure(
            Fields::<L> {
                keys,
                atoms,
                rows: vec![None; OWNERS],
                store,
            },
            frames,
        );
    } else {
        measure(
            Arrays::<L> {
                domain: d,
                rows: std::iter::repeat_with(|| None).take(OWNERS).collect(),
            },
            frames,
        );
    }
}
fn main() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "SEED array|object sync|stagger wide|packed|mixed";
    let [seed, kind, schedule, layout] = args.as_slice() else {
        return Err(usage);
    };
    let objects = match kind.as_str() {
        "object" => true,
        "array" => false,
        _ => return Err(usage),
    };
    let stagger = match schedule.as_str() {
        "stagger" => true,
        "sync" => false,
        _ => return Err(usage),
    };
    let frames = plan(seed.parse().map_err(|_| usage)?, stagger, objects);
    with_domain(NonZeroU64::MIN, |d| {
        match layout.as_str() {
            "wide" => run::<Wide>(d, &frames, objects),
            "packed" => run::<Packed>(d, &frames, objects),
            "mixed" => run::<Mixed>(d, &frames, objects),
            _ => return Err(usage),
        }
        Ok(())
    })
}
