//! Ordered traversal of private own fields and the cost of resolving names.
//! `traversal SEED [wide|packed|mixed|all] [forward|reverse] [PASSES]`
//!
//! Each paired identity test produces the same digest. The public key has no
//! exposed numeric ID, so both paths compare against one selected key per row.
//! The full fold uses the same numeric and atom contributions as field_mutation.
//! The flat controls read already decoded data and exclude receiver validation.
//! Construction, model maintenance and exact validation are outside the clock.

use foundation_probe::{next, shuffle};
use ruvex_kernel::{
    identity::{Domain, Heap, Local, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const TOTAL: usize = 16_384;
const WIDTHS: [usize; 3] = [8, 128, 2048];
const CASES: [&str; 4] = ["sequential", "shuffled", "churn", "interleaved"];
const OPS: [&str; 8] = [
    "keys",
    "keys-atom",
    "entries-key",
    "entries-atom",
    "entries-values",
    "entries-full",
    "flat-values",
    "flat-full",
];

#[derive(Clone, Copy)]
struct Record {
    atom: u32,
    number: f64,
}

struct Row<'d> {
    id: Local<'d>,
    target: Key<'d>,
    token: u32,
}

struct Data<'d, L: Layout<'d>> {
    store: Dictionary<'d, L>,
    atoms: Heap<'d, u32>,
    keys: Vec<Key<'d>>,
    rows: Vec<Row<'d>>,
    flat: Vec<Record>,
    width: usize,
}

fn bits(value: f64) -> u64 {
    value.to_bits() >> 24
}

fn number(value: Scalar<'_>) -> f64 {
    let Scalar::Number(x) = value else {
        panic!("expected a number");
    };
    x
}

fn fold(sum: u64, value: u64) -> u64 {
    sum.wrapping_mul(31).wrapping_add(value)
}

impl<'d, L: Layout<'d>> Data<'d, L> {
    fn new(domain: &mut Domain<'d>, seed: u64, width: usize, case: &str) -> Self {
        let count = TOTAL / width;
        assert_eq!(count * width, TOTAL);
        let mut state = seed;
        let mut atoms = domain.heap(TOTAL as u32).unwrap();
        let keys: Vec<_> = (0..TOTAL as u32)
            .map(|token| Key::atom(atoms.insert(token).unwrap()))
            .collect();
        let mut store = Dictionary::new(
            domain,
            Limits {
                objects: count as u32,
                properties: TOTAL as u32,
                escapes: 0,
            },
        )
        .unwrap();
        let ids: Vec<_> = (0..count).map(|_| store.create().unwrap()).collect();
        let mut names: Vec<_> = (0..TOTAL as u32).collect();
        if case != "sequential" {
            shuffle(&mut names, &mut state);
        }
        // The shuffled and interleaved inputs differ only in physical order.
        let mut model: Vec<_> = names
            .chunks_exact(width)
            .enumerate()
            .map(|(r, chunk)| {
                chunk
                    .iter()
                    .enumerate()
                    .map(|(i, &atom)| Record {
                        atom,
                        number: (r * width + i) as f64 + 0.5,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for i in 0..TOTAL {
            let (r, pos) = if case == "interleaved" {
                (i % count, i / count)
            } else {
                (i / width, i % width)
            };
            let item = model[r][pos];
            store
                .set(
                    ids[r],
                    keys[item.atom as usize],
                    Scalar::Number(item.number),
                )
                .unwrap();
        }
        if case == "churn" {
            for pass in 0..2 * width {
                for (row, &id) in model.iter_mut().zip(&ids) {
                    let mut item = row.remove(next(&mut state) as usize % width);
                    let key = keys[item.atom as usize];
                    assert!(store.delete(id, key).unwrap());
                    item.number = -((pass * count + item.atom as usize) as f64 + 0.5);
                    store.set(id, key, Scalar::Number(item.number)).unwrap();
                    row.push(item);
                }
            }
        }
        let rows = ids
            .into_iter()
            .zip(&model)
            .map(|(id, row)| {
                let token = row[next(&mut state) as usize % width].atom;
                Row {
                    id,
                    target: keys[token as usize],
                    token,
                }
            })
            .collect();
        Self {
            store,
            atoms,
            keys,
            rows,
            flat: model.into_iter().flatten().collect(),
            width,
        }
    }

    // Exact checks do not depend on digest uniqueness. Each receiver owns
    // its independent insertion order, even when the physical slots are mixed.
    fn verify(&self) -> [u64; 8] {
        assert_eq!(self.store.property_count(), TOTAL);
        assert_eq!(self.store.len(), self.rows.len());
        assert_eq!(self.flat.len(), TOTAL);
        let mut expected = [0u64; 8];
        for (row, model) in self.rows.iter().zip(self.flat.chunks_exact(self.width)) {
            let fields = self.store.fields(row.id).unwrap();
            let mut keys = self.store.keys(row.id).unwrap();
            let mut entries = fields.entries();
            let mut sums = [0u64; 8];
            for item in model {
                let (key, value) = entries.next().unwrap().unwrap();
                assert_eq!(keys.next(), Some(key));
                assert_eq!(key, self.keys[item.atom as usize]);
                assert_eq!(key.atom_value(&self.atoms), Some(&item.atom));
                assert_eq!(number(value).to_bits(), item.number.to_bits());
                let hit = u64::from(item.atom == row.token);
                let value = bits(item.number);
                let full = value + u64::from(item.atom);
                let parts = [hit, hit, value + hit, value + hit, value, full, value, full];
                for (sum, part) in sums.iter_mut().zip(parts) {
                    *sum = fold(*sum, part);
                }
            }
            assert_eq!(keys.next(), None);
            assert_eq!(entries.next(), None);
            for (total, sum) in expected.iter_mut().zip(sums) {
                *total = fold(*total, sum);
            }
        }
        expected
    }

    fn keys_digest(&self, part: impl Fn(&Row<'d>, Key<'d>) -> u64) -> u64 {
        let mut total = 0;
        for row in &self.rows {
            let mut sum = 0;
            for key in self.store.keys(row.id).unwrap() {
                sum = fold(sum, part(row, key));
            }
            total = fold(total, sum);
        }
        total
    }

    fn entries_digest(&self, part: impl Fn(&Row<'d>, Key<'d>, u64) -> u64) -> u64 {
        let mut total = 0;
        for row in &self.rows {
            let mut sum = 0;
            for entry in self.store.fields(row.id).unwrap().entries() {
                let (key, value) = entry.unwrap();
                sum = fold(sum, part(row, key, bits(number(value))));
            }
            total = fold(total, sum);
        }
        total
    }

    fn flat_digest(&self, part: impl Fn(&Record) -> u64) -> u64 {
        let mut total = 0;
        for row in self.flat.chunks_exact(self.width) {
            let mut sum = 0;
            for item in row {
                sum = fold(sum, part(item));
            }
            total = fold(total, sum);
        }
        total
    }

    fn token(&self, key: Key<'d>) -> u32 {
        *key.atom_value(&self.atoms).unwrap()
    }

    fn measure(&self, op: &str, reps: usize, expected: u64) -> u128 {
        // Dispatch outside the repetition loop. Hide the entire store once
        // per traversal so the clock excludes per-key optimizer barriers.
        let run = |f: fn(&Self) -> u64| {
            assert_eq!(black_box(f(self)), expected);
            let mut mismatch = 0;
            let start = Instant::now();
            for _ in 0..reps {
                mismatch |= black_box(f(black_box(self))) ^ expected;
            }
            let elapsed = start.elapsed().as_nanos();
            assert_eq!(mismatch, 0);
            elapsed
        };
        match op {
            "keys" => run(|d| d.keys_digest(|r, k| u64::from(k == r.target))),
            "keys-atom" => run(|d| d.keys_digest(|r, k| u64::from(d.token(k) == r.token))),
            "entries-key" => run(|d| d.entries_digest(|r, k, v| v + u64::from(k == r.target))),
            "entries-atom" => {
                run(|d| d.entries_digest(|r, k, v| v + u64::from(d.token(k) == r.token)))
            }
            "entries-values" => run(|d| d.entries_digest(|_, _, v| v)),
            "entries-full" => run(|d| d.entries_digest(|_, k, v| v + u64::from(d.token(k)))),
            "flat-values" => run(|d| d.flat_digest(|item| bits(item.number))),
            "flat-full" => run(|d| d.flat_digest(|item| bits(item.number) + u64::from(item.atom))),
            _ => unreachable!(),
        }
    }
}

fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>, seed: u64, layout: &str, reverse: bool, reps: usize) {
    let mut widths = WIDTHS;
    let mut cases = CASES;
    let mut ops = std::array::from_fn::<_, 8, _>(|i| i);
    if reverse {
        widths.reverse();
        cases.reverse();
        ops.reverse();
    }
    for width in widths {
        for case in cases {
            let data = Data::<L>::new(d, seed, width, case);
            let expected = data.verify();
            let count = data.rows.len();
            let store = data.store.retained_bytes();
            let atoms = data.atoms.retained_bytes();
            for i in ops {
                let op = OPS[i];
                let digest = expected[i];
                let ns = data.measure(op, reps, digest);
                println!(
                    "{seed},{layout},{width},{case},{op},{count},{TOTAL},{reps},{store},{atoms},{digest},{ns}"
                );
            }
            assert_eq!(data.verify(), expected);
        }
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "traversal SEED [wide|packed|mixed|all] [forward|reverse] [PASSES]";
    let mut args = std::env::args().skip(1);
    let seed = args
        .next()
        .ok_or(USAGE)?
        .parse::<u64>()
        .map_err(|_| USAGE)?;
    let layout = args.next().unwrap_or_else(|| "all".into());
    let order = args.next().unwrap_or_else(|| "forward".into());
    let reps = args
        .next()
        .map_or(Ok(16), |s| s.parse::<usize>())
        .map_err(|_| USAGE)?;
    let mut layouts = ["wide", "packed", "mixed"];
    if args.next().is_some()
        || !(1..=256).contains(&reps)
        || (layout != "all" && !layouts.contains(&layout.as_str()))
    {
        return Err(USAGE);
    }
    let reverse = match order.as_str() {
        "forward" => false,
        "reverse" => true,
        _ => return Err(USAGE),
    };
    if reverse {
        layouts.reverse();
    }
    println!("seed,layout,width,case,operation,rows,keys,reps,store_bytes,atom_bytes,checksum,ns");
    for arm in layouts {
        if layout == "all" || layout == arm {
            with_domain(NonZeroU64::MIN, |d| match arm {
                "wide" => run::<Wide>(d, seed, arm, reverse, reps),
                "packed" => run::<Packed>(d, seed, arm, reverse, reps),
                "mixed" => run::<Mixed>(d, seed, arm, reverse, reps),
                _ => unreachable!(),
            });
        }
    }
    Ok(())
}
