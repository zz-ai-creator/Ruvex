//! Compare held single writes and streamed writes on private receivers.
//! Both arms acquire one edit per row. The clock excludes input generation,
//! preloading, validation and reporting. Bytes cover the entire store.
use foundation_probe::shuffle;
use ruvex_kernel::{
    identity::{Domain, Local, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Edit, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

type Pair<'d> = (Key<'d>, Scalar<'d>);

struct Case<'d> {
    keys: Vec<Key<'d>>,
    preload: usize,
    writes: Vec<Pair<'d>>,
    expected: Vec<Pair<'d>>,
}

impl<'d> Case<'d> {
    fn new(keys: &[Key<'d>], mode: &str, mut seed: u64) -> Self {
        let n = keys.len();
        let preload = match mode {
            "new" => 0,
            "replace" => n,
            _ => n.div_ceil(2),
        };
        let rows = 65_536 / n;
        let mut writes = Vec::with_capacity(rows * n);
        let mut expected = Vec::with_capacity(rows * n);
        for row in 0..rows {
            let mut order: Vec<_> = (0..n).collect();
            if mode == "alternate" {
                for (i, id) in order.iter_mut().enumerate() {
                    *id = i / 2 + (i % 2) * preload;
                }
            } else {
                shuffle(&mut order, &mut seed);
            }
            let pair = |id: usize| (keys[id], Scalar::Number((row * n + id) as f64 + 0.5));
            writes.extend(order.iter().copied().map(pair));
            // Replacements keep their initial position. New keys follow in input order.
            expected.extend((0..preload).map(pair));
            expected.extend(order.into_iter().filter(|&id| id >= preload).map(pair));
        }
        Self {
            keys: keys.to_vec(),
            preload,
            writes,
            expected,
        }
    }

    fn verify<L: Layout<'d>>(&self, store: &Dictionary<'d, L>, rows: &[Local<'d>]) -> u64 {
        assert_eq!(store.len(), rows.len());
        assert_eq!(store.property_count(), self.expected.len());
        let mut sum = 0u64;
        for (&row, wanted) in rows.iter().zip(self.expected.chunks_exact(self.keys.len())) {
            let fields = store.fields(row).unwrap();
            let entries = fields.entries();
            assert_eq!(entries.len(), wanted.len());
            for (got, &pair) in entries.zip(wanted) {
                let (key, value) = got.unwrap();
                assert_eq!((key, value), pair);
                assert_eq!(fields.get(key).unwrap(), Some(value));
                let Scalar::Number(x) = value else {
                    unreachable!()
                };
                sum = sum
                    .wrapping_mul(31)
                    .wrapping_add(x.to_bits().rotate_right(24));
            }
        }
        sum
    }

    fn sample<L: Layout<'d>, const MANY: bool, const EXACT: bool>(
        &self,
        domain: &mut Domain<'d>,
    ) -> (u128, usize, usize, u64) {
        let width = self.keys.len();
        let count = self.writes.len() / width;
        // The store sees the same ceilings at every width and for both hints.
        let limits = Limits {
            objects: 65_536,
            properties: 65_536,
            escapes: 0,
        };
        let mut store = Dictionary::<L>::new(domain, limits).unwrap();
        let mut rows = Vec::with_capacity(count);
        for _ in 0..count {
            let row = store.create().unwrap();
            for &key in &self.keys[..self.preload] {
                store.set(row, key, Scalar::Number(-0.5)).unwrap();
            }
            rows.push(row);
        }
        assert_eq!(store.property_count(), count * self.preload);
        let before = store.retained_bytes();
        let writes = black_box(self.writes.as_slice());
        let start = Instant::now();
        for (&row, chunk) in rows.iter().zip(writes.chunks_exact(width)) {
            let edit = store.edit(row).unwrap();
            let mut items = chunk.iter().copied();
            if EXACT {
                apply::<L, MANY>(edit, items);
            } else {
                apply::<L, MANY>(edit, std::iter::from_fn(|| items.next()));
            }
        }
        let ns = start.elapsed().as_nanos();
        let digest = self.verify(&store, &rows);
        (ns, before, store.retained_bytes(), digest)
    }
}

fn apply<'d, L: Layout<'d>, const MANY: bool>(
    mut edit: Edit<'_, 'd, L>,
    items: impl Iterator<Item = Pair<'d>>,
) {
    if MANY {
        edit.set_many(items).unwrap();
    } else {
        for (key, value) in items {
            edit.set(key, value).unwrap();
        }
    }
}

fn matrix<'d, L: Layout<'d>>(d: &mut Domain<'d>, seed: u64, layout: &str, first: bool) {
    println!(
        "seed,layout,width,mode,hint,order,arm,rows,inserts,replacements,bytes_before,bytes_after,checksum,ns"
    );
    for width in [5, 61, 509, 3001] {
        let mut atoms = d.heap(width as u32).unwrap();
        let mut keys: Vec<_> = (0..width)
            .map(|_| Key::atom(atoms.insert(()).unwrap()))
            .collect();
        let mut state = seed;
        shuffle(&mut keys, &mut state);
        for mode in ["new", "replace", "alternate", "mixed"] {
            let case = Case::new(&keys, mode, state);
            let rows = case.writes.len() / width;
            let replacements = rows * case.preload;
            let inserts = case.writes.len() - replacements;
            for hint in ["unknown", "exact"] {
                for (order, many) in [first, !first].into_iter().enumerate() {
                    let (ns, before, after, checksum) = match (many, hint == "exact") {
                        (false, false) => case.sample::<L, false, false>(d),
                        (false, true) => case.sample::<L, false, true>(d),
                        (true, false) => case.sample::<L, true, false>(d),
                        (true, true) => case.sample::<L, true, true>(d),
                    };
                    let arm = if many { "set_many" } else { "set" };
                    println!(
                        "{seed},{layout},{width},{mode},{hint},{order},{arm},{rows},{inserts},{replacements},{before},{after},{checksum},{ns}"
                    );
                }
            }
        }
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "property_stream SEED wide|packed|mixed set-first|many-first";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, layout, order] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse().map_err(|_| USAGE)?;
    let first = match order.as_str() {
        "set-first" => false,
        "many-first" => true,
        _ => return Err(USAGE),
    };
    with_domain(NonZeroU64::MIN, |d| {
        match layout.as_str() {
            "wide" => matrix::<Wide>(d, seed, layout, first),
            "packed" => matrix::<Packed>(d, seed, layout, first),
            "mixed" => matrix::<Mixed>(d, seed, layout, first),
            _ => return Err(USAGE),
        }
        Ok(())
    })
}
