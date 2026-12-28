//! Independent own-property mutation diagnostic for field_mutation.c.
//! Run the C reference with `SEED [MODE]` first. Pass its first output line
//! as `ATOM_BASE` in `<binary> SEED ATOM_BASE [MODE] [wide|packed|mixed]`.
//! The base affects checksums only. Storage uses domain-local handles.
//!
//! The binary selects a store at compile time. Buffer columns charge the
//! store's dynamic capacities, including any retained layout history
//! and unused column capacity. Per-table columns
//! use the rounded-up batch average, mixed rows give the batch total.
//! FIELD_LAYOUT reports the rounded-up share of the one store header.
//! Both exclude the input, atom registry and outer receiver vector.
//! FIELD_GLOBAL_LIMITS uses one fixed ceiling for all cases, including
//! unknown-width construction. Otherwise quotas are tight per case.
//! Rust scans use ordered entries and atom resolution. FIELD_LOOKUP_SCAN
//! repeats name lookup for each key as a secondary comparison.
//! Flexible uses the read-only visitor by default. FIELD_ITER_SCAN keeps
//! the external iterator control and FIELD_LINEAR_SCAN includes compaction.
//! FIELD_PREPARE_SCAN=fields holds keys and borrowed cells for repeated reads.
//! FIELD_PREPARE_SCAN=rows, atoms or tokens borrows receivers, binds
//! references or stores checked payloads with their cells for repeated scans.
//! The C scan accesses the stored atom and property pair directly.
use super::{Objects, limits};
use ruvex_kernel::{
    identity::{Domain, Local, with_domain},
    object::Key,
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{borrow::Borrow, hint::black_box, num::NonZeroU64, time::Instant};

#[cfg(feature = "table-atoms")]
pub(super) type Atoms<'d> = ruvex_kernel::identity::Table<'d, u32>;
#[cfg(not(feature = "table-atoms"))]
pub(super) type Atoms<'d> = ruvex_kernel::identity::Heap<'d, u32>;

fn registry<'d>(
    d: &mut Domain<'d>,
    limit: u32,
) -> Result<Atoms<'d>, ruvex_kernel::identity::Error> {
    #[cfg(feature = "table-atoms")]
    return d.table(limit);
    #[cfg(not(feature = "table-atoms"))]
    d.heap(limit)
}

#[inline]
pub(super) fn resolve_atom<'s, 'd>(key: Key<'d>, atoms: &'s Atoms<'d>) -> Option<&'s u32> {
    #[cfg(feature = "table-atoms")]
    return key.table_value(atoms);
    #[cfg(not(feature = "table-atoms"))]
    key.atom_value(atoms)
}

const NAMES: usize = 16_384;
const QUERIES: usize = 131_072;
const EDITS: usize = 512;
const TABLES: usize = 2048;
const SIZES: [usize; 17] = [
    8, 64, 512, 4096, 13, 257, 3001, 1, 2, 3, 4, 5, 6, 7, 9, 17, 33,
];
const STRIDES: [usize; 2] = [1, 7919];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Default,
    Growth(usize),
    Sharing,
    Mixed { holdout: bool },
    Split,
    Independent,
    Varied,
    Scatter,
    Miss,
}

impl Mode {
    fn parse(flag: &str) -> Option<Self> {
        Some(match flag {
            "--sharing" => Self::Sharing,
            "--growth" => Self::Growth(33),
            "--extended-growth" => Self::Growth(96),
            "--mixed-growth" => Self::Mixed { holdout: false },
            "--mixed-holdout" => Self::Mixed { holdout: true },
            "--split-delete" => Self::Split,
            "--independent-read" => Self::Independent,
            "--varied-read" => Self::Varied,
            "--scatter-read" => Self::Scatter,
            "--scatter-miss" => Self::Miss,
            _ => return None,
        })
    }

    fn atom_count(self) -> usize {
        if self == Self::Miss {
            NAMES + 4096
        } else {
            NAMES
        }
    }

    fn offset(self, row: usize) -> usize {
        match self {
            Self::Split => 0,
            Self::Independent => EDITS,
            Self::Varied | Self::Scatter | Self::Miss => (row + 1) * EDITS,
            _ => unreachable!("query offset outside the split matrix"),
        }
    }
}

fn draw(seed: &mut u32) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as usize
}

fn select<T: Copy>(atoms: &[T], n: usize, stride: usize, mut seed: u32) -> Vec<T> {
    if stride != 0 {
        return (0..n).map(|i| atoms[i * stride % NAMES]).collect();
    }
    let mut order = atoms[..NAMES].to_vec();
    for i in 0..n {
        let j = i + draw(&mut seed) % (NAMES - i);
        order.swap(i, j);
    }
    order.truncate(n);
    order
}

fn queries<T: Copy>(mode: Mode, mut seed: u32, atoms: &[T], keys: &[T]) -> Vec<T> {
    let mut work: Vec<_> = (0..QUERIES)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            keys[((u64::from(seed) * keys.len() as u64) >> 32) as usize]
        })
        .collect();
    if mode == Mode::Miss {
        for (i, query) in work[EDITS..].iter_mut().step_by(4).enumerate() {
            *query = atoms[NAMES + i % 4096];
        }
    }
    work
}

pub(super) fn fold(sum: u64, part: u64) -> u64 {
    sum.wrapping_mul(31).wrapping_add(part)
}

pub(super) fn bits(value: Scalar<'_>) -> u64 {
    let Scalar::Number(n) = value else {
        panic!("expected a numeric field")
    };
    n.to_bits() >> 24
}

pub(super) fn replace_checked<'d, L: Layout<'d>>(
    store: &mut Objects<'d, L>,
    row: Local<'d>,
    work: &[Key<'d>],
) -> u128 {
    let start = Instant::now();
    for (i, &key) in work.iter().enumerate() {
        store.set(row, key, Scalar::Number(i as f64)).unwrap();
    }
    start.elapsed().as_nanos()
}

struct Batch<'d, L: Layout<'d>> {
    lookup_scan: bool,
    store: Objects<'d, L>,
    rows: Vec<Local<'d>>,
}

impl<'d, L: Layout<'d>> Batch<'d, L> {
    fn new(domain: &mut Domain<'d>, count: usize, width: usize, edits: usize) -> (Self, u128) {
        // Every object follows the same key order or a prefix of that
        // order. Each delete/reinsert can materialize at most two extra
        // layouts. These are quotas, not eager reservations.
        let limits = if std::env::var_os("FIELD_GLOBAL_LIMITS").is_some() {
            // Independent of this case's final size. No capacity is prefetched.
            limits(32_768, 393_216, 5_123, 12_593_152)
        } else {
            limits(
                count as u32,
                (count * width) as u32,
                (1 + width + edits * 2) as u32,
                (width * (width + 1) / 2 + edits * 2 * width) as u32,
            )
        };
        let allowance = std::env::var("FIELD_GROWTH_BYTES")
            .ok()
            .map(|v| v.parse::<usize>().expect("validated allowance"));
        let mut rows = Vec::with_capacity(count);
        let start = Instant::now();
        let mut store = Objects::new(domain, limits).unwrap();
        if let Some(bytes) = allowance {
            super::configure_growth(&mut store, bytes);
        }
        for _ in 0..count {
            rows.push(store.create().unwrap());
        }
        let elapsed = start.elapsed().as_nanos();
        (
            Self {
                store,
                rows,
                lookup_scan: std::env::var_os("FIELD_LOOKUP_SCAN").is_some(),
            },
            elapsed,
        )
    }

    fn build(&mut self, keys: &[Key<'d>], lengths: &[usize]) -> u128 {
        assert_eq!(lengths.len(), self.rows.len());
        let reserve = std::env::var_os("FIELD_RESERVE_PROPERTIES").is_some();
        let indices = std::env::var_os("FIELD_RESERVE_INDICES").is_some();
        let start = Instant::now();
        if reserve {
            super::reserve_properties(&mut self.store, lengths.iter().sum());
        }
        if indices {
            super::reserve_indices(&mut self.store, &self.rows, lengths);
        }
        for (&row, &len) in self.rows.iter().zip(lengths) {
            for (i, &key) in keys[..len].iter().enumerate() {
                self.store
                    .set(row, key, Scalar::Number(i as f64 + 0.5))
                    .unwrap();
            }
        }
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(self.store.property_count(), lengths.iter().sum::<usize>());
        elapsed
    }

    fn digest(&self, row: Local<'d>, atoms: &Atoms<'d>) -> u64 {
        let fields = self.store.fields(row).unwrap();
        let mut sum = 0;
        if !self.lookup_scan {
            for entry in fields.entries() {
                let (key, v) = entry.unwrap();
                let atom = resolve_atom(key, atoms).expect("live atom");
                sum = fold(sum, bits(v) + u64::from(*atom));
            }
            return sum;
        }
        for name in self.store.keys(row).unwrap() {
            // Shared layouts yield borrowed names and private rows yield copies.
            let key = *Borrow::<Key<'d>>::borrow(&name);
            let atom = *resolve_atom(key, atoms).expect("live atom");
            let v = fields.get(key).unwrap().unwrap();
            sum = fold(sum, bits(v) + u64::from(atom));
        }
        sum
    }

    fn interleaved<const N: usize>(&self, atoms: &Atoms<'d>) -> u64 {
        let mut scanned = 0;
        for _ in 0..32 {
            let this = black_box(self);
            let (blocks, tail) = this.rows.as_chunks::<N>();
            let mut total = 0;
            for block in blocks {
                let results = super::scan_rows(&this.store, *block, atoms);
                for part in results {
                    total = fold(total, part);
                }
            }
            for &row in tail {
                total = fold(total, this.digest(row, atoms));
            }
            scanned = fold(scanned, total);
        }
        scanned
    }

    // All passes preserve insertion order. The polynomial checksum is
    // additive modulo 2^64, including the outer fold over receivers.
    fn scan_parts(&self, atoms: &Atoms<'d>, rotation: usize, expected: u64) {
        let names = |this: &Self, row| {
            let mut sum = 0;
            for name in this.store.keys(row).unwrap() {
                let key = *Borrow::<Key<'d>>::borrow(&name);
                sum = fold(sum, u64::from(*resolve_atom(key, atoms).unwrap()));
            }
            sum
        };
        let values = |this: &Self, row| {
            this.store
                .fields(row)
                .unwrap()
                .entries()
                .fold(0, |sum, entry| fold(sum, bits(entry.unwrap().1)))
        };
        let order = |this: &Self, row| {
            let mut sum = 0;
            for name in this.store.keys(row).unwrap() {
                let key = *Borrow::<Key<'d>>::borrow(&name);
                sum = fold(sum, 1 + u64::from(key.is_symbol()));
            }
            sum
        };
        for &row in &self.rows {
            assert_eq!(
                names(self, row).wrapping_add(values(self, row)),
                self.digest(row, atoms)
            );
        }
        // The count-only control consumes a checked view without walking
        // the fields. It includes the fold and is not an additive intercept.
        let count = |this: &Self, row| this.store.fields(row).unwrap().entries().len() as u64;
        let mut elapsed = [0; 5];
        let mut results = [0u64; 5];
        macro_rules! time_scan {
            ($i:expr, $part:expr) => {{
                let start = Instant::now();
                let mut total = 0;
                for _ in 0..32 {
                    let this = black_box(self);
                    let sum = this
                        .rows
                        .iter()
                        .fold(0, |sum, &row| fold(sum, ($part)(this, row)));
                    total = fold(total, sum);
                }
                elapsed[$i] = start.elapsed().as_nanos();
                results[$i] = total;
            }};
        }
        for offset in 0..5 {
            match (rotation % 5 + offset) % 5 {
                0 => time_scan!(0, order),
                1 => time_scan!(1, names),
                2 => time_scan!(2, values),
                3 => time_scan!(3, |this: &Self, row| this.digest(row, atoms)),
                _ => time_scan!(4, count),
            }
        }
        assert_eq!(results[1].wrapping_add(results[2]), expected);
        assert_eq!(results[3], expected);
        eprintln!("parts {:?} {:?}", &elapsed[..4], &results[..4]);
        eprintln!("count {} {}", elapsed[4], results[4]);
    }

    fn checksum(&self, atoms: &Atoms<'d>) -> u64 {
        self.rows
            .iter()
            .fold(0, |sum, &row| fold(sum, self.digest(row, atoms)))
    }

    fn bytes(&self) -> usize {
        self.store.retained_bytes().div_ceil(self.rows.len())
    }

    fn reinsert(&mut self, row: Local<'d>, key: Key<'d>, number: f64) {
        assert!(self.store.delete(row, key).unwrap());
        self.store.set(row, key, Scalar::Number(number)).unwrap();
    }

    fn update(&mut self, work: &[Key<'d>], atoms: &Atoms<'d>, build: u128) {
        let row = self.rows[0];
        let first = self.digest(row, atoms);
        let update = super::replace(&mut self.store, row, work);
        let updated = self.digest(row, atoms);
        let start = Instant::now();
        for (i, &key) in work[..EDITS].iter().enumerate() {
            self.reinsert(row, key, i as f64 + 0.5);
        }
        let churn = start.elapsed().as_nanos();
        let last = self.digest(row, atoms);
        println!(
            "{} {build} {update} {churn} {first} {updated} {last}",
            self.bytes()
        );
    }

    fn split(
        &mut self,
        mode: Mode,
        first: Key<'d>,
        work: &[Key<'d>],
        atoms: &Atoms<'d>,
        build: u128,
    ) {
        let mut sums = [0; 4];
        let mut times = [0; 3];
        for phase in 0..3 {
            sums[phase] = self.checksum(atoms);
            let start = Instant::now();
            for i in 0..self.rows.len() {
                let row = self.rows[i];
                match phase {
                    0 => self.reinsert(row, first, -0.5),
                    1 => self.reinsert(row, work[0], 0.5),
                    _ => {
                        for (j, &key) in work[..EDITS].iter().enumerate().skip(1) {
                            self.reinsert(row, key, j as f64 + 0.5);
                        }
                    }
                }
            }
            times[phase] = start.elapsed().as_nanos();
        }
        sums[3] = self.checksum(atoms);
        let mut scanned = 0;
        let prepared = std::env::var_os("FIELD_PREPARE_SCAN").is_some();
        let rebuild = std::env::var("FIELD_SCAN_REBUILD").ok();
        let passes = scan_passes().unwrap_or(if rebuild.is_some() { 4 } else { 32 });
        let linear = std::env::var_os("FIELD_LINEAR_SCAN").is_some();
        let direct = matches!(
            env!("CARGO_BIN_NAME"),
            "flexible" | "direct" | "sequence_object"
        ) && !self.lookup_scan
            && std::env::var_os("FIELD_ITER_SCAN").is_none();
        let group = std::env::var("FIELD_SCAN_GROUP").ok();
        let interleave = std::env::var_os("FIELD_INTERLEAVE_SCAN").is_some();
        let project = std::env::var_os("FIELD_PROJECT_SCAN").is_some();
        assert!(!project || !self.lookup_scan, "choose one scan mode");
        let mut extra = 0;
        let start = Instant::now();
        if project {
            let mut snapshot = ruvex_kernel::object::projection::Projection::new(
                self.rows.len(),
                self.store.property_count(),
            )
            .unwrap();
            for &row in &self.rows {
                snapshot
                    .append(self.store.fields(row).unwrap().entries().map(|entry| {
                        let (key, value) = entry?;
                        let atom = *resolve_atom(key, atoms).expect("live atom");
                        let Scalar::Number(n) = value else {
                            panic!("expected a numeric field")
                        };
                        Ok((atom, n.to_ne_bytes()))
                    }))
                    .unwrap();
            }
            extra = snapshot.retained_bytes();
            for _ in 0..32 {
                let mut total = 0;
                black_box(&snapshot).for_each_row(|row| {
                    let mut part = 0;
                    for &(atom, n) in row {
                        part = fold(
                            part,
                            bits(Scalar::Number(f64::from_ne_bytes(n))) + u64::from(atom),
                        );
                    }
                    total = fold(total, part);
                });
                scanned = fold(scanned, total);
            }
        } else if prepared {
            (scanned, extra) = super::prepared_scan(
                &mut self.store,
                &self.rows,
                atoms,
                rebuild.as_deref(),
                passes,
            );
        } else if linear || direct {
            scanned = super::visit_scan(&mut self.store, &self.rows, atoms, linear);
        } else if interleave {
            scanned = match group.as_deref() {
                Some("2") => self.interleaved::<2>(atoms),
                Some("8") => self.interleaved::<8>(atoms),
                _ => self.interleaved::<4>(atoms),
            };
        } else {
            for _ in 0..32 {
                scanned = fold(scanned, black_box(&*self).checksum(atoms));
            }
        }
        let scan = start.elapsed().as_nanos();
        if (project || prepared) && std::env::var_os("FIELD_PROJECT_BYTES").is_some() {
            eprintln!("projection_bytes={extra}");
        }
        let mut hits = 0;
        let mut misses = 0;
        let start = Instant::now();
        for (i, &row) in self.rows.iter().enumerate() {
            let fields = self.store.fields(row).unwrap();
            let offset = mode.offset(i);
            for &key in &work[offset..offset + EDITS] {
                let part = match fields.get(key).unwrap() {
                    Some(value) => bits(value),
                    None => {
                        misses += 1;
                        u64::MAX
                    }
                };
                hits = fold(hits, part);
            }
        }
        let reads = start.elapsed().as_nanos();
        assert_eq!(
            misses,
            if mode == Mode::Miss {
                self.rows.len() * EDITS / 4
            } else {
                0
            }
        );
        if let Ok(rotation) = std::env::var("FIELD_SCAN_PARTS") {
            assert!(!self.lookup_scan && !linear && !prepared && !project && !interleave);
            self.scan_parts(atoms, rotation.parse().expect("unsigned rotation"), scanned);
        }
        let [one, two, rest] = times;
        let [a, b, c, d] = sums;
        println!(
            "{} {build} {one} {two} {rest} {scan} {reads} {a} {b} {c} {d} {scanned} {hits}",
            self.bytes()
        );
    }
}

/// Vary sharing independently of width and churn. The fixture includes
/// replacements outside the original name set. Validate every phase.
fn sharing<'d, L: Layout<'d>>(domain: &mut Domain<'d>, atoms: &Atoms<'d>, keys: &[Key<'d>]) {
    const ROWS: usize = 256;
    for width in [2, 4, 16, 64] {
        for groups in [1, 2, 4, ROWS] {
            for edits in [0, 1, 16] {
                let plans: Vec<_> = (0..ROWS)
                    .map(|i| {
                        let mut plan = keys[..width + edits].to_vec();
                        plan[width / 2] = keys[width + edits + i % groups];
                        plan
                    })
                    .collect();
                let rows = Vec::with_capacity(ROWS);
                let start = Instant::now();
                let store = Objects::new(
                    domain,
                    limits(ROWS as u32, (ROWS * width) as u32, 65536, 4194304),
                )
                .unwrap();
                let mut batch = Batch::<L> {
                    store,
                    rows,
                    lookup_scan: false,
                };
                for _ in 0..ROWS {
                    batch.rows.push(batch.store.create().unwrap());
                }
                let setup = start.elapsed().as_nanos();
                let mut write = |range: std::ops::Range<usize>, offset: f64| {
                    let start = Instant::now();
                    for (&row, plan) in batch.rows.iter().zip(&plans) {
                        for (i, &key) in plan[range.clone()].iter().enumerate() {
                            batch
                                .store
                                .set(row, key, Scalar::Number(i as f64 + offset))
                                .unwrap();
                        }
                    }
                    start.elapsed().as_nanos()
                };
                let first = write(0..1, 0.5);
                let rest = write(1..width, 1.5);
                let built = batch.checksum(atoms);
                let before = batch.bytes();
                let start = Instant::now();
                for (&row, plan) in batch.rows.iter().zip(&plans) {
                    for (i, &key) in plan[..width].iter().enumerate() {
                        batch
                            .store
                            .set(row, key, Scalar::Number(-0.5 - i as f64))
                            .unwrap();
                    }
                }
                let overwrite = start.elapsed().as_nanos();
                let updated = batch.checksum(atoms);
                let start = Instant::now();
                for (&row, plan) in batch.rows.iter().zip(&plans) {
                    for j in 0..edits {
                        assert!(batch.store.delete(row, plan[j]).unwrap());
                        batch
                            .store
                            .set(row, plan[width + j], Scalar::Number(j as f64 + 0.5))
                            .unwrap();
                    }
                }
                let churn = start.elapsed().as_nanos();
                let last = batch.checksum(atoms);
                for (&row, plan) in batch.rows.iter().zip(&plans) {
                    let fields = batch.store.fields(row).unwrap();
                    assert_eq!(fields.entries().len(), width);
                    for (i, entry) in fields.entries().enumerate() {
                        let (key, v) = entry.unwrap();
                        let j = i + edits;
                        assert_eq!(key, plan[j]);
                        let expected = if j < width {
                            -0.5 - j as f64
                        } else {
                            (j - width) as f64 + 0.5
                        };
                        assert!(matches!(v, Scalar::Number(x) if x==expected));
                        assert!(
                            matches!(fields.get(key).unwrap(),Some(Scalar::Number(x)) if x==expected)
                        );
                    }
                }
                println!(
                    "{width} {groups} {edits} {setup} {first} {rest} {overwrite} {churn} {before} {} {built} {updated} {last}",
                    batch.bytes()
                );
            }
        }
    }
}

fn matrix<'d, L: Layout<'d>>(domain: &mut Domain<'d>, seed: u32, base: u32, mode: Mode) {
    let mut atoms = registry(domain, mode.atom_count() as u32).unwrap();
    let ids: Vec<_> = (0..mode.atom_count())
        .map(|i| Key::atom(atoms.insert(base + i as u32).unwrap()))
        .collect();
    if std::env::var_os("FIELD_ATOM_BYTES").is_some() {
        eprintln!("atom_bytes={}", atoms.retained_bytes());
    }
    println!("{base}");
    match mode {
        Mode::Sharing => sharing::<L>(
            domain,
            &atoms,
            &select(&ids, 336, (seed as usize & (NAMES - 1)) | 1, seed),
        ),
        Mode::Mixed { holdout } => {
            if std::env::var_os("FIELD_LAYOUT").is_some() {
                eprintln!("header {}", size_of::<Objects<L>>().div_ceil(TABLES));
            }
            let mut state = seed;
            for width in [2, 8, 32, 128] {
                for stride in if holdout { [64, 0] } else { STRIDES } {
                    let keys = select(&ids, width, stride, seed ^ 0x456789ab);
                    let mut lengths: Vec<_> = (0..TABLES).map(|i| 1 + i % width).collect();
                    for i in (1..TABLES).rev() {
                        lengths.swap(i, draw(&mut state) % (i + 1));
                    }
                    let (mut batch, setup) = Batch::<L>::new(domain, TABLES, width, 0);
                    let build = batch.build(&keys, &lengths);
                    let checksum = batch.checksum(&atoms);
                    println!(
                        "{width} {stride} {setup} {build} {} {checksum}",
                        batch.store.retained_bytes()
                    );
                }
            }
        }
        Mode::Growth(steps) => {
            for stride in STRIDES {
                let keys = select(&ids, steps, stride, seed);
                let (mut batch, setup) = Batch::<L>::new(domain, 4096, steps, 0);
                println!("0 {stride} {setup} 0 0");
                for (j, &key) in keys.iter().enumerate() {
                    let start = Instant::now();
                    for &row in &batch.rows {
                        batch
                            .store
                            .set(row, key, Scalar::Number(j as f64 + 0.5))
                            .unwrap();
                    }
                    let elapsed = start.elapsed().as_nanos();
                    let checksum = batch.checksum(&atoms);
                    println!("{} {stride} {elapsed} {} {checksum}", j + 1, batch.bytes());
                }
            }
        }
        _ => {
            let split = mode != Mode::Default;
            let strides = if matches!(mode, Mode::Scatter | Mode::Miss) {
                [4, 0]
            } else {
                STRIDES
            };
            let mut sizes = SIZES;
            let mut strides = strides;
            if std::env::var_os("FIELD_REVERSE_WIDTHS").is_some() {
                sizes.reverse();
            }
            if std::env::var_os("FIELD_REVERSE_STRIDES").is_some() {
                strides.reverse();
            }
            for n in sizes {
                let count = 32_768 / n;
                let count = if split { count.clamp(32, 128) } else { count };
                for stride in strides {
                    let keys = select(&ids, n, stride, seed);
                    let work = queries(mode, seed, &ids, &keys);
                    let edits = EDITS + usize::from(split);
                    let (mut batch, _) = Batch::<L>::new(domain, count, n, edits);
                    let build = batch.build(&keys, &vec![n; count]);
                    print!("{n} {stride} {} ", batch.bytes());
                    if split {
                        batch.split(mode, keys[0], &work, &atoms, build);
                    } else {
                        batch.update(&work, &atoms, build);
                    }
                }
            }
        }
    }
}

fn scan_passes() -> Option<usize> {
    let n = std::env::var("FIELD_SCAN_PASSES")
        .ok()?
        .parse::<usize>()
        .ok()?;
    (n <= 32 && n.is_power_of_two()).then_some(n)
}

pub(super) fn run() -> Result<(), &'static str> {
    const USAGE: &str = concat!(
        env!("CARGO_BIN_NAME"),
        " SEED ATOM_BASE [--sharing|--growth|--extended-growth|--mixed-growth|--mixed-holdout|--split-delete|--independent-read|--varied-read|--scatter-read|--scatter-miss] [wide|packed|mixed]"
    );
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, base, tail @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u32>().map_err(|_| USAGE)?;
    let base = base.parse::<u32>().map_err(|_| USAGE)?;
    let (mode, layout) = match tail {
        [flag, rest @ ..] if flag.starts_with("--") => (Mode::parse(flag).ok_or(USAGE)?, rest),
        _ => (Mode::Default, tail),
    };
    if let Some(v) = std::env::var_os("FIELD_GROWTH_BYTES")
        && (mode == Mode::Sharing
            || env!("CARGO_BIN_NAME") != "dictionary"
            || v.to_str().and_then(|s| s.parse::<usize>().ok()).is_none()
            || std::env::var_os("FIELD_RESERVE_PROPERTIES").is_some()
            || std::env::var_os("FIELD_RESERVE_INDICES").is_some())
    {
        return Err(
            "growth allowance requires an unsigned byte count and no explicit reservations",
        );
    }
    if (std::env::var_os("FIELD_RESERVE_PROPERTIES").is_some()
        || std::env::var_os("FIELD_RESERVE_INDICES").is_some())
        && (matches!(mode, Mode::Growth(_) | Mode::Sharing)
            || env!("CARGO_BIN_NAME") != "dictionary")
    {
        return Err("property reservation requires a known-length dictionary build");
    }
    let prepared = std::env::var_os("FIELD_PREPARE_SCAN").is_some();
    if let Some(mode) = std::env::var_os("FIELD_SCAN_REBUILD")
        && (!prepared || (mode != "fresh" && mode != "reuse"))
    {
        return Err("choose fresh or reuse with a prepared scan");
    }
    if std::env::var_os("FIELD_SCAN_PASSES").is_some()
        && (std::env::var_os("FIELD_SCAN_REBUILD").is_none() || scan_passes().is_none())
    {
        return Err("choose a power of two from 1 to 32 with fresh or reuse");
    }
    let borrowed = prepared && env!("CARGO_BIN_NAME") == "flexible";
    if borrowed
        && (!matches!(
            std::env::var("FIELD_PREPARE_SCAN").as_deref(),
            Ok("rows" | "fields" | "atoms" | "tokens")
        ) || std::env::var_os("FIELD_ITER_SCAN").is_some()
            || std::env::var_os("FIELD_SCAN_PARTS").is_some()
            || std::env::var("FIELD_SCAN_REBUILD").as_deref() == Ok("reuse"))
    {
        return Err("borrowed scans require rows, fields, atoms or tokens and fresh views");
    }
    let interleaved = std::env::var_os("FIELD_INTERLEAVE_SCAN").is_some();
    let linear = std::env::var_os("FIELD_LINEAR_SCAN").is_some();
    if std::env::var_os("FIELD_SCAN_GROUP").is_some()
        && (!interleaved
            || !matches!(
                std::env::var("FIELD_SCAN_GROUP").as_deref(),
                Ok("2" | "4" | "8")
            ))
    {
        return Err("choose 2, 4 or 8 for an interleaved scan");
    }
    if (prepared || interleaved || linear)
        && (matches!(
            mode,
            Mode::Default | Mode::Growth(_) | Mode::Mixed { .. } | Mode::Sharing
        ) || !(env!("CARGO_BIN_NAME") == "dictionary"
            || borrowed
            || (linear && env!("CARGO_BIN_NAME") == "flexible"))
            || [prepared, interleaved, linear]
                .into_iter()
                .filter(|v| *v)
                .count()
                > 1
            || std::env::var_os("FIELD_PROJECT_SCAN").is_some()
            || std::env::var_os("FIELD_LOOKUP_SCAN").is_some())
    {
        return Err("choose a supported scan option in a split mode");
    }
    if layout.len() > 1 || base == 0 || base.checked_add(mode.atom_count() as u32 - 1).is_none() {
        return Err(USAGE);
    }
    with_domain(NonZeroU64::MIN, |d| {
        match layout.first().map_or("wide", String::as_str) {
            "wide" => matrix::<Wide>(d, seed, base, mode),
            "packed" => matrix::<Packed>(d, seed, base, mode),
            "mixed" => matrix::<Mixed>(d, seed, base, mode),
            _ => return Err(USAGE),
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_and_scattered_query_sequences_match_the_reference() {
        // Pinned n=8 query digests from the independent field oracle.
        for (mode, expected) in [
            (Mode::Varied, 6377158841960759296),
            (Mode::Scatter, 6377158841960759296),
            (Mode::Miss, 6988184965182144512),
        ] {
            let atoms: Vec<_> = (0..mode.atom_count()).collect();
            let keys = select(&atoms, 8, 0, 19582);
            let work = queries(mode, 19582, &atoms, &keys);
            let mut values = vec![u64::MAX; atoms.len()];
            for (i, &id) in keys.iter().enumerate() {
                values[id] = bits(Scalar::Number(i as f64 + 0.5));
            }
            values[keys[0]] = bits(Scalar::Number(-0.5));
            for (j, &id) in work[..EDITS].iter().enumerate() {
                values[id] = bits(Scalar::Number(j as f64 + 0.5));
            }
            let mut sum = 0;
            for i in 0..128 {
                let first = mode.offset(i);
                for &id in &work[first..first + EDITS] {
                    sum = fold(sum, values[id]);
                }
            }
            assert_eq!(sum, expected);
        }
        assert_eq!(Mode::Split.offset(5), 0);
        assert_eq!(Mode::Independent.offset(5), EDITS);
        assert_eq!(Mode::Varied.offset(5), 6 * EDITS);
    }

    #[test]
    fn ordered_digest_tracks_logical_atom_numbers_after_reinsertion() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut atoms = registry(d, 2).unwrap();
            let first = Key::atom(atoms.insert(89).unwrap());
            let second = Key::atom(atoms.insert(53).unwrap());
            let mut store = Objects::<Mixed>::new(d, limits(1, 2, 5, 6)).unwrap();
            let row = store.create().unwrap();
            store.set(row, first, Scalar::Number(0.5)).unwrap();
            store.set(row, second, Scalar::Number(1.5)).unwrap();
            let mut batch = Batch {
                lookup_scan: false,
                store,
                rows: vec![row],
            };
            batch.reinsert(row, first, -0.5);
            let expected = ((1.5f64.to_bits() >> 24) + 53) * 31 + ((-0.5f64).to_bits() >> 24) + 89;
            assert_eq!(batch.checksum(&atoms), expected);
        });
    }
}
