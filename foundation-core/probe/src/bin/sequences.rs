//! Stream shuffled rows one element at a time without a length hint. Each
//! group keeps 64 completed rows live until one indexed read per row, then
//! recycles in construction order. Both depths replay the same groups.
//!
//! Timing builds take `SEED REPS [ORDER]`. The telemetry feature instead
//! takes `SEED telemetry [ORDER]` and reports two untimed passes, cold then
//! warm. With the telemetry feature, `SEED steady [ORDER]` reports cumulative
//! snapshots from the second through the twelfth pass. The first four passes
//! precede the equivalent timing window. No instrumented pass is timed.
//! Sampled retained bytes include the live row vector and all dynamic
//! storage at the end of each warm group before recycling. Recycled bytes
//! include only the pool. Neither estimate includes allocator rounding,
//! stack headers, query inputs or process memory.
use foundation_probe::next;
#[cfg(feature = "telemetry")]
use inline_storage::PoolStats;
use inline_storage::{
    Builder, Compact, Direct, Inline, Limits, Pool, ReusePolicy, Storage, with_pool_policy,
};
use std::{fmt::Debug, hint::black_box};

const LIVE: usize = 64;
const JOBS: usize = 1024;
const ARMS: [&str; 5] = [
    "vec",
    "direct-stack",
    "direct-classes",
    "compact-stack",
    "compact-classes",
];

struct Config {
    seed: u64,
    order: usize,
    #[cfg(not(feature = "telemetry"))]
    reps: usize,
    #[cfg(feature = "telemetry")]
    steady: bool,
}

impl Config {
    fn parse(args: &[String]) -> Option<Self> {
        let [seed, mode, rest @ ..] = args else {
            return None;
        };
        let seed = seed.parse::<u64>().ok()?;
        let order = match rest {
            [] => (seed % 10) as usize,
            [n] => n.parse().ok().filter(|&n| n < 10)?,
            _ => return None,
        };
        #[cfg(feature = "telemetry")]
        if mode != "telemetry" && mode != "steady" {
            return None;
        }
        Some(Self {
            seed,
            order,
            #[cfg(feature = "telemetry")]
            steady: mode == "steady",
            #[cfg(not(feature = "telemetry"))]
            reps: mode.parse().ok().filter(|n| (1..=512).contains(n))?,
        })
    }

    // Five cyclic orders and their reversals balance position and the
    // immediately preceding arm across a complete ten-invocation block.
    fn arms(&self) -> [usize; 5] {
        let mut order = [0, 1, 4, 2, 3].map(|i| (i + self.order) % ARMS.len());
        if self.order >= ARMS.len() {
            order.reverse();
        }
        order
    }
}

#[derive(Clone, Copy)]
struct Job {
    start: usize,
    len: usize,
    index: usize,
}

impl Job {
    fn input<T>(self, data: &[T]) -> &[T] {
        &data[self.start..self.start + self.len]
    }
}

struct Input<T> {
    data: Vec<T>,
    jobs: Vec<Job>,
    digest: u64,
    checksum: u64,
}

fn bounded(seed: &mut u64, size: usize) -> usize {
    (next(seed) % size as u64) as usize
}

fn digest<T: Copy + Into<u64>>(state: u64, row: &[T], index: usize) -> u64 {
    let start = state.rotate_left(7) ^ ((row.len() as u64) << 32) ^ index as u64;
    row.iter().fold(start, |s, &v| {
        (s ^ Into::<u64>::into(v))
            .rotate_left(11)
            .wrapping_mul(0x9e3779b97f4a7c15)
    })
}

#[inline(always)]
fn indexed<T: Copy + Into<u64>>(state: u64, row: &[T], index: usize) -> u64 {
    state.rotate_left(9) ^ ((row.len() as u64) << 32) ^ Into::<u64>::into(row[index])
}

impl<T: Copy + Into<u64>> Input<T> {
    fn new(seed: &mut u64, lengths: &[usize], sample: impl Fn(u64) -> T) -> Self {
        let data: Vec<_> = (0..4096).map(|_| sample(next(seed))).collect();
        let mut jobs: Vec<_> = (0..JOBS)
            .map(|i| {
                let len = lengths[i % lengths.len()];
                Job {
                    start: bounded(seed, data.len() + 1 - len),
                    len,
                    index: bounded(seed, len),
                }
            })
            .collect();
        for i in (1..jobs.len()).rev() {
            jobs.swap(i, bounded(seed, i + 1));
        }
        let mut hash = 0;
        let mut checksum = 0;
        for job in &jobs {
            let input = job.input(&data);
            hash = digest(hash, input, job.index);
            checksum = indexed(checksum, input, job.index);
        }
        Self {
            data,
            jobs,
            digest: hash,
            checksum,
        }
    }
}

trait Store<T> {
    type Row;
    fn stream(&mut self, input: &[T]) -> Self::Row;
    fn view(row: &Self::Row) -> &[T];
    fn recycle(&mut self, row: Self::Row);
    fn retained(&self, live: &[Self::Row]) -> usize;
    fn check(&self, depth: usize);
    #[cfg(feature = "telemetry")]
    fn snapshot(&self) -> Snapshot;
}

struct Rows<'p, 'id, T, B: Storage<T>, const N: usize>(&'p mut Pool<'id, T, B>);

impl<'id, T: Copy + Default, B: Storage<T>, const N: usize> Store<T> for Rows<'_, 'id, T, B, N> {
    type Row = Inline<'id, T, N, B>;

    #[inline(always)]
    fn stream(&mut self, input: &[T]) -> Self::Row {
        let mut builder = Builder::<T, N, B>::new(self.0);
        for &x in input {
            builder.push(x).unwrap();
        }
        builder.finish()
    }

    #[inline(always)]
    fn view(row: &Self::Row) -> &[T] {
        row.as_slice()
    }

    #[inline]
    fn recycle(&mut self, row: Self::Row) {
        row.recycle(self.0);
    }

    fn retained(&self, _: &[Self::Row]) -> usize {
        self.0.retained_bytes()
    }

    fn check(&self, depth: usize) {
        assert_eq!((self.0.active(), self.0.live_bytes()), (0, 0));
        assert!(self.0.idle_slots() <= depth);
    }

    #[cfg(feature = "telemetry")]
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            idle: self.0.idle_bytes(),
            slots: self.0.idle_slots(),
            descriptors: self.0.empty_descriptors(),
            stats: self.0.stats(),
        }
    }
}

struct Buffers<T> {
    spare: Vec<Vec<T>>,
    depth: usize,
    #[cfg(feature = "telemetry")]
    stats: PoolStats,
}

impl<T> Buffers<T> {
    fn new(depth: usize) -> Self {
        let spare = Vec::with_capacity(depth);
        Self {
            #[cfg(feature = "telemetry")]
            stats: PoolStats {
                metadata_allocations: 1,
                metadata_allocated_bytes: spare.capacity() * size_of::<Vec<T>>(),
                ..PoolStats::default()
            },
            spare,
            depth,
        }
    }
}

impl<T: Copy> Store<T> for Buffers<T> {
    type Row = Vec<T>;

    #[inline(always)]
    fn stream(&mut self, input: &[T]) -> Vec<T> {
        let mut row = self.spare.pop().unwrap_or_default();
        #[cfg(feature = "telemetry")]
        if row.capacity() != 0 {
            self.stats.payload_hits += 1;
        }
        for &x in input {
            #[cfg(feature = "telemetry")]
            let old = row.capacity();
            row.push(x);
            #[cfg(feature = "telemetry")]
            if row.capacity() != old {
                self.stats.payload_allocations += 1;
                self.stats.payload_allocated_bytes += row.capacity() * size_of::<T>();
                if old != 0 {
                    self.stats.evictions += 1;
                    self.stats.evicted_bytes += old * size_of::<T>();
                }
            }
        }
        #[cfg(feature = "telemetry")]
        {
            // Capacity only grows until the group is recycled. Include
            // every unused buffer as well as outstanding rows.
            let bytes = self.stats.payload_allocated_bytes - self.stats.evicted_bytes;
            self.stats.peak_payload_bytes = self.stats.peak_payload_bytes.max(bytes);
            self.stats.peak_retained_bytes =
                self.stats.peak_payload_bytes + self.stats.metadata_allocated_bytes;
        }
        row
    }

    #[inline(always)]
    fn view(row: &Self::Row) -> &[T] {
        row
    }

    #[inline]
    fn recycle(&mut self, mut row: Vec<T>) {
        if self.spare.len() < self.depth {
            row.clear();
            self.spare.push(row);
        } else {
            #[cfg(feature = "telemetry")]
            {
                self.stats.evictions += 1;
                self.stats.evicted_bytes += row.capacity() * size_of::<T>();
            }
        }
    }

    fn retained(&self, live: &[Vec<T>]) -> usize {
        self.spare.capacity() * size_of::<Vec<T>>()
            + self
                .spare
                .iter()
                .chain(live)
                .map(Vec::capacity)
                .sum::<usize>()
                * size_of::<T>()
    }

    fn check(&self, depth: usize) {
        assert_eq!(self.spare.len(), depth);
    }

    #[cfg(feature = "telemetry")]
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            idle: self.spare.iter().map(Vec::capacity).sum::<usize>() * size_of::<T>(),
            slots: self.spare.len(),
            descriptors: 0,
            stats: self.stats,
        }
    }
}

#[cfg(feature = "telemetry")]
struct Snapshot {
    idle: usize,
    slots: usize,
    descriptors: usize,
    stats: PoolStats,
}

#[cfg(feature = "telemetry")]
impl Snapshot {
    fn report(
        &self,
        name: &str,
        arm: &str,
        audit: &Pass,
        cell_bytes: usize,
        recycled: usize,
        passes: usize,
    ) {
        let s = self.stats;
        assert_eq!(s.payload_allocated_bytes - s.evicted_bytes, self.idle);
        assert!(s.peak_retained_bytes >= recycled);
        // A Vec capacity change records the new reservation and release of
        // its old size. Its allocator may grow in place, so actual copy and
        // overlap bytes are deliberately left empty.
        let growth = if arm == "vec" {
            String::from(",")
        } else {
            format!(
                "{},{}",
                s.growth_copied_bytes, s.peak_transient_payload_bytes
            )
        };
        let traffic = [
            cell_bytes,
            recycled,
            self.idle,
            self.slots,
            self.descriptors,
            s.payload_allocations,
            s.payload_allocated_bytes,
            s.descriptor_allocations,
            s.descriptor_allocated_bytes,
            s.metadata_allocations,
            s.metadata_allocated_bytes,
            s.payload_hits,
            s.descriptor_hits,
            s.evictions,
            s.evicted_bytes,
            s.peak_payload_bytes,
            s.peak_retained_bytes,
        ]
        .map(|n| n.to_string())
        .join(",");
        println!(
            "{name},{arm},{JOBS},{passes},{},{},{},{traffic},{growth}",
            audit.retained, audit.checksum, audit.digest
        );
    }
}

trait Unit: Copy + Default + Eq + Debug + Into<u64> {}
impl Unit for u8 {}
impl Unit for u16 {}

#[derive(Default)]
struct Pass {
    retained: usize,
    checksum: u64,
    digest: u64,
}

#[inline(never)]
fn pass<T: Unit, S: Store<T>, const AUDIT: bool>(
    input: &Input<T>,
    store: &mut S,
    slots: &mut Vec<S::Row>,
) -> Pass {
    let mut result = Pass::default();
    let data = black_box(input.data.as_slice());
    for group in black_box(input.jobs.as_slice()).chunks_exact(LIVE) {
        for job in group {
            slots.push(store.stream(job.input(data)));
        }
        if AUDIT {
            let bytes = store.retained(slots) + slots.capacity() * size_of::<S::Row>();
            result.retained = result.retained.max(bytes);
        }
        for (cell, job) in black_box(slots.as_slice()).iter().zip(group) {
            let view = S::view(cell);
            if AUDIT {
                assert_eq!(view, job.input(data));
                result.digest = digest(result.digest, view, job.index);
            }
            result.checksum = indexed(result.checksum, view, job.index);
        }
        for row in slots.drain(..) {
            store.recycle(row);
        }
    }
    result
}

fn trial<T: Unit, S: Store<T>>(
    config: &Config,
    name: &str,
    arm: &str,
    depth: usize,
    input: &Input<T>,
    mut store: S,
) {
    let mut slots = Vec::with_capacity(LIVE);
    let cold = pass::<_, _, false>(input, &mut store, &mut slots);
    assert_eq!(cold.checksum, input.checksum, "{name}/{arm}");
    let audit = pass::<_, _, true>(input, &mut store, &mut slots);
    assert_eq!(audit.digest, input.digest, "{name}/{arm}");
    assert_eq!(audit.checksum, input.checksum, "{name}/{arm}");
    store.check(depth);
    #[cfg(feature = "telemetry")]
    {
        let report = |store: &S, audit: &Pass, passes| {
            store.snapshot().report(
                name,
                arm,
                audit,
                size_of::<S::Row>(),
                store.retained(&[]),
                passes,
            );
        };
        report(&store, &audit, 2);
        if config.steady {
            for passes in 3..=12 {
                let sample = pass::<_, _, true>(input, &mut store, &mut slots);
                assert_eq!(sample.digest, input.digest, "{name}/{arm}");
                assert_eq!(sample.checksum, input.checksum, "{name}/{arm}");
                store.check(depth);
                report(&store, &sample, passes);
            }
        }
    }
    #[cfg(not(feature = "telemetry"))]
    {
        foundation_probe::measure(name, arm, JOBS, audit.retained, config.reps, || {
            let sum = pass::<_, _, false>(input, &mut store, &mut slots).checksum;
            assert_eq!(sum, input.checksum);
            sum
        });
        store.check(depth);
    }
}

fn series<T: Unit, const DIRECT: usize, const COMPACT: usize>(
    config: &Config,
    unit: &str,
    mixed: &[usize],
    spill: &[usize],
    sample: fn(u64) -> T,
) {
    let mut seed = config.seed;
    for (kind, lengths) in [("mixed", mixed), ("spill", spill)] {
        let input = Input::new(&mut seed, lengths, sample);
        for depth in [16, 64] {
            let name = format!("{unit}/{kind}/live{LIVE}/idle{depth}");
            let limits = Limits {
                live_spills: LIVE,
                max_len: 2048,
                payload_bytes: 4 << 20,
                idle_slots: depth,
                empty_descriptors: 128,
            };
            for index in config.arms() {
                let arm = ARMS[index];
                let policy = match index {
                    1 | 3 => ReusePolicy::Stack,
                    2 | 4 => ReusePolicy::SizeClasses,
                    _ => {
                        trial(config, &name, arm, depth, &input, Buffers::new(depth));
                        continue;
                    }
                };
                if index <= 2 {
                    with_pool_policy::<T, Direct<T>, _>(limits, policy, |p| {
                        trial(config, &name, arm, depth, &input, Rows::<_, _, DIRECT>(p));
                    })
                    .unwrap();
                } else {
                    with_pool_policy::<T, Compact<T>, _>(limits, policy, |p| {
                        trial(config, &name, arm, depth, &input, Rows::<_, _, COMPACT>(p));
                    })
                    .unwrap();
                }
            }
        }
    }
}

fn main() -> Result<(), &'static str> {
    #[cfg(not(feature = "telemetry"))]
    const USAGE: &str = "sequences SEED REPS [ORDER] (REPS 1..512, ORDER 0..9)";
    #[cfg(feature = "telemetry")]
    const USAGE: &str = "sequences SEED telemetry|steady [ORDER] (ORDER 0..9)";
    let config = Config::parse(&std::env::args().skip(1).collect::<Vec<_>>()).ok_or(USAGE)?;
    series::<u8, 16, 14>(
        &config,
        "u8",
        &[4, 8, 12, 16, 17, 32, 128, 1024],
        &[17, 23, 32, 64, 128, 256],
        |v| v as u8,
    );
    series::<u16, 8, 7>(
        &config,
        "u16",
        &[2, 4, 6, 8, 9, 16, 64, 512],
        &[9, 13, 16, 32, 64, 128],
        |v| v as u16 | 0x400,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(seed: &str, order: &str) -> Option<Config> {
        let mode = if cfg!(feature = "telemetry") {
            "telemetry"
        } else {
            "1"
        };
        Config::parse(&[seed.into(), mode.into(), order.into()])
    }

    #[test]
    fn every_position_and_ordered_neighbor_pair_is_balanced() {
        let mut positions = [[0; 5]; 5];
        let mut pairs = [[0; 5]; 5];
        for i in 0..10 {
            let arms = config("7", &i.to_string()).unwrap().arms();
            for (position, arm) in arms.into_iter().enumerate() {
                positions[arm][position] += 1;
            }
            for pair in arms.windows(2) {
                pairs[pair[0]][pair[1]] += 1;
            }
        }
        assert_eq!(positions, [[2; 5]; 5]);
        for (i, row) in pairs.iter().enumerate() {
            for (j, &hits) in row.iter().enumerate() {
                assert_eq!(hits, if i == j { 0 } else { 2 });
            }
        }
        assert!(config("7", "10").is_none());
        assert!(config("-1", "0").is_none());
    }

    #[test]
    fn the_full_digest_detects_an_unqueried_change() {
        let mut seed = 42;
        let input = Input::new(&mut seed, &[3, 9, 43, 101], |v| v as u16);
        let mut slots = Vec::with_capacity(LIVE);
        for depth in [16, 64] {
            let mut store = Buffers::new(depth);
            let actual = pass::<_, _, true>(&input, &mut store, &mut slots);
            assert_eq!(
                (actual.digest, actual.checksum),
                (input.digest, input.checksum)
            );
            store.check(depth);
        }
        let job = input.jobs[0];
        let row = job.input(&input.data);
        let mut changed = row.to_vec();
        changed[(job.index + 1) % job.len] ^= 1;
        assert_eq!(indexed(0, row, job.index), indexed(0, &changed, job.index));
        assert_ne!(digest(0, row, job.index), digest(0, &changed, job.index));
    }
}
