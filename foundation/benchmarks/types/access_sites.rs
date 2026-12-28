//! Identical ordered receiver traces for ordinary own numeric data properties.
//! The caller supplies width, layout count, run length, key period,
//! explicit invalidation period, mutation period, write flag and step count.
use ruvex_kernel::{
    identity::{Local, with_domain},
    object::{Key, Limits, Objects, Site, direct, plain},
    value::{Mixed, Scalar},
};
use std::{hint::black_box, io, num::NonZeroU64, time::Instant};

mod read_layers;
mod simple_read;

const ROWS: usize = 128;
struct Case {
    width: usize,
    layouts: usize,
    run: usize,
    key_period: usize,
    reset: usize,
    edit: usize,
    write: bool,
    steps: usize,
}

#[derive(Copy, Clone)]
struct Step {
    row: usize,
    key: usize,
    clear: bool,
    edit: bool,
}
fn trace(c: &Case, mut seed: u32) -> Vec<Step> {
    (0..c.steps)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let group = i / c.run % c.layouts;
            let row = ((seed >> 16) as usize % (ROWS / c.layouts)) * c.layouts + group;
            let key = i.checked_div(c.key_period).unwrap_or(0) % c.width;
            Step {
                row,
                key,
                clear: c.reset > 0 && i % c.reset == 0,
                edit: c.edit > 0 && i % c.edit == 0,
            }
        })
        .collect()
}

trait Storage<'d> {
    type Cache: Default;
    fn create(&mut self) -> Local<'d>;
    fn set(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>);
    fn delete(&mut self, id: Local<'d>, k: Key<'d>);
    fn read(&self, id: Local<'d>, k: Key<'d>, cache: &mut Self::Cache) -> (Scalar<'d>, bool);
    fn write(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>, cache: &mut Self::Cache) -> bool;
    fn bytes(&self) -> usize;
}
macro_rules! common {
    () => {
        fn create(&mut self) -> Local<'d> {
            self.0.create().unwrap()
        }
        fn set(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>) {
            self.0.set(id, k, v).unwrap()
        }
        fn delete(&mut self, id: Local<'d>, k: Key<'d>) {
            assert!(self.0.delete(id, k).unwrap())
        }
        fn bytes(&self) -> usize {
            self.0.retained_bytes()
        }
    };
}
struct Shapes<'d, const W: usize, const SITE: bool>(Objects<'d, Mixed>);
impl<'d, const W: usize, const SITE: bool> Storage<'d> for Shapes<'d, W, SITE> {
    type Cache = Site<'d, W>;
    common!();
    #[inline(always)]
    fn read(&self, id: Local<'d>, k: Key<'d>, cache: &mut Self::Cache) -> (Scalar<'d>, bool) {
        if W == 0 && !SITE {
            return (self.0.get(id, k).unwrap().unwrap(), false);
        }
        let a = self.0.read_site(id, k, cache).unwrap();
        (a.value.unwrap(), a.hit)
    }
    #[inline]
    fn write(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>, cache: &mut Self::Cache) -> bool {
        if W == 0 && !SITE {
            self.set(id, k, v);
            false
        } else {
            self.0.write_site(id, k, v, cache).unwrap()
        }
    }
}
struct Rows<'d, const N: usize, const CACHE: bool, const TRAIN: bool>(
    direct::Objects<'d, Mixed, N>,
);
impl<'d, const N: usize, const CACHE: bool, const TRAIN: bool> Storage<'d>
    for Rows<'d, N, CACHE, TRAIN>
{
    type Cache = direct::Position;
    common!();
    #[inline(always)]
    fn read(&self, id: Local<'d>, k: Key<'d>, cache: &mut Self::Cache) -> (Scalar<'d>, bool) {
        let fields = self.0.fields(id).unwrap();
        if !CACHE {
            return (fields.get(k).unwrap().unwrap(), false);
        }
        let mut empty = direct::Position::default();
        let a = fields
            .read_at(k, if TRAIN { cache } else { &mut empty })
            .unwrap();
        (a.value.unwrap(), a.hit)
    }
    #[inline]
    fn write(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>, cache: &mut Self::Cache) -> bool {
        let mut empty = direct::Position::default();
        if CACHE {
            self.0
                .edit(id)
                .unwrap()
                .write_at(k, v, if TRAIN { cache } else { &mut empty })
                .unwrap()
        } else {
            self.set(id, k, v);
            false
        }
    }
}

struct Plain<'d, const CACHE: bool>(plain::Objects<'d, Mixed>);
impl<'d, const CACHE: bool> Storage<'d> for Plain<'d, CACHE> {
    type Cache = plain::Position;
    common!();
    #[inline(always)]
    fn read(&self, id: Local<'d>, k: Key<'d>, pos: &mut Self::Cache) -> (Scalar<'d>, bool) {
        if CACHE {
            let a = self.0.read_at(id, k, pos).unwrap();
            (a.value.unwrap(), a.hit)
        } else {
            (self.0.get(id, k).unwrap().unwrap(), false)
        }
    }
    #[inline]
    fn write(&mut self, id: Local<'d>, k: Key<'d>, v: Scalar<'d>, pos: &mut Self::Cache) -> bool {
        if CACHE {
            self.0.write_at(id, k, v, pos).unwrap()
        } else {
            self.set(id, k, v);
            false
        }
    }
}
fn number(v: Scalar<'_>) -> u64 {
    let Scalar::Number(n) = v else {
        panic!("expected number")
    };
    n.to_bits() >> 24
}
fn execute<'d, S: Storage<'d>, const WRITE: bool, const COUNT: bool>(
    mut store: S,
    keys: &[Key<'d>],
    c: &Case,
    steps: &[Step],
) -> (u128, u64, usize, usize) {
    let ids: [_; ROWS] = std::array::from_fn(|row| {
        let id = store.create();
        for j in 0..c.width {
            let k = (j + row % c.layouts) % c.width;
            store.set(
                id,
                keys[k],
                Scalar::Number((row * c.width + k) as f64 + 0.5),
            );
        }
        id
    });
    let mut site = S::Cache::default();
    let mut digest = 0u64;
    let mut hits = 0;
    let start = Instant::now();
    for (i, step) in black_box(steps).iter().enumerate() {
        let id = ids[step.row];
        let key = keys[step.key];
        if step.clear {
            site = S::Cache::default();
        }
        if step.edit {
            store.delete(id, key);
            store.set(id, key, Scalar::Number(i as f64 + 0.75));
        }
        let hit = if WRITE {
            store.write(id, key, Scalar::Number(i as f64 + 0.25), &mut site)
        } else {
            let (v, hit) = store.read(id, key, &mut site);
            digest = digest.wrapping_mul(31).wrapping_add(number(v));
            hit
        };
        if COUNT {
            hits += usize::from(hit);
        }
    }
    let ns = start.elapsed().as_nanos();
    for id in ids {
        for &k in keys {
            let (v, _) = store.read(id, k, &mut S::Cache::default());
            digest = digest.wrapping_mul(31).wrapping_add(number(v));
        }
    }
    (ns, digest, hits, store.bytes())
}
fn probe<'d, S: Storage<'d>>(
    mut make: impl FnMut() -> S,
    keys: &[Key<'d>],
    c: &Case,
    steps: &[Step],
    enabled: bool,
) {
    let run = |store, count| match (c.write, count) {
        (true, true) => execute::<S, true, true>(store, keys, c, steps),
        (true, false) => execute::<S, true, false>(store, keys, c, steps),
        (false, true) => execute::<S, false, true>(store, keys, c, steps),
        (false, false) => execute::<S, false, false>(store, keys, c, steps),
    };
    let (_, check, hits, _) = run(make(), true);
    let (ns, digest, _, bytes) = run(make(), false);
    assert_eq!(check, digest);
    let site = if enabled { size_of::<S::Cache>() } else { 0 };
    println!("{ns} {hits} {bytes} {site} {digest}");
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let seed = args[2].parse().unwrap();
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let [width, layouts, run, key_period, reset, edit, write, steps]: [usize; 8] = line
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert!(
            (1..=256).contains(&width)
                && layouts > 0
                && layouts <= width
                && ROWS.is_multiple_of(layouts)
                && run > 0
                && steps <= 1 << 22
        );
        let c = Case {
            width,
            layouts,
            run,
            key_period,
            reset,
            edit,
            write: write != 0,
            steps,
        };
        let steps = trace(&c, seed);
        with_domain(NonZeroU64::MIN, |domain| {
            let mut names = domain.heap(width as u32).unwrap();
            let keys: Vec<_> = (0..width)
                .map(|i| Key::atom(names.insert(i).unwrap()))
                .collect();
            let lim = Limits {
                objects: ROWS as u32,
                properties: (width * ROWS) as u32,
                shapes: 65536,
                shape_keys: 4194304,
                escapes: 0,
            };
            macro_rules! shape {
                ($w:literal) => {
                    probe(
                        || Shapes::<$w, false>(Objects::new(domain, lim).unwrap()),
                        &keys,
                        &c,
                        &steps,
                        $w != 0,
                    )
                };
            }
            macro_rules! rows {
                ($n:literal,$ic:literal) => {
                    probe(
                        || Rows::<$n, $ic, true>(direct::Objects::new(domain, lim).unwrap()),
                        &keys,
                        &c,
                        &steps,
                        $ic,
                    )
                };
            }
            match args[1].as_str() {
                "shape" => shape!(0),
                "plain" => probe(
                    || Plain::<false>(plain::Objects::new(domain, lim).unwrap()),
                    &keys,
                    &c,
                    &steps,
                    false,
                ),
                "plain-ic" => probe(
                    || Plain::<true>(plain::Objects::new(domain, lim).unwrap()),
                    &keys,
                    &c,
                    &steps,
                    true,
                ),
                "zero" => probe(
                    || Shapes::<0, true>(Objects::new(domain, lim).unwrap()),
                    &keys,
                    &c,
                    &steps,
                    false,
                ),
                "mono" => shape!(1),
                "poly" => shape!(4),
                "discard" => probe(
                    || Rows::<2, true, false>(direct::Objects::new(domain, lim).unwrap()),
                    &keys,
                    &c,
                    &steps,
                    false,
                ),
                "direct" => rows!(2, false),
                "hint" => rows!(2, true),
                "heap" => rows!(0, false),
                "heap-hint" => rows!(0, true),
                "inline" => rows!(4, false),
                "inline-hint" => rows!(4, true),
                arm if arm.starts_with("simple-") => {
                    simple_read::probe(domain, &keys, &c, &steps, &arm[7..])
                }
                arm if arm.starts_with("layers-") => {
                    read_layers::probe(domain, &keys, &c, &steps, &arm[7..])
                }
                _ => panic!("unknown probe"),
            }
        });
    }
}
