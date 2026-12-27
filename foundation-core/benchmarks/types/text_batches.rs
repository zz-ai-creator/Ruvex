//! Flat text comparison with the standalone QuickJS-NG text batch driver.
//! Usage: text_batches SEED UNITS MODE [flat|exact|managed|pooled|pooled-exact]
//!
//! Each row reports a wrapping u64 checksum, total nanoseconds for creation,
//! reading, comparison and release, then peak live bytes, peak idle bytes
//! and bytes after dropping the root vector. Byte counts cover retained
//! owner and payload storage, excluding inputs, temporary copies, allocator
//! metadata and stack space. The C driver supplies no memory measurements.
//!
//! Flat owns each text directly. Managed publishes the same kind of text in
//! a generational store and sweeps unreachable nodes on release. Both can
//! narrow UTF-16 in mixed mode. Exact copies into an allocation of the input
//! width before adoption, including a temporary allocation for tiny values.
//! Pooled starts empty and recycles direct overflow blocks on release, with
//! room for one batch per width. Pooled-exact keeps the input width. Its idle storage includes spare handles.
//! The C driver keeps all requested widths and uses reference-counted values.
use ruvex_kernel::identity::{Local, with_domain};
use ruvex_text::{
    Flat, Limits, View, pooled,
    store::{Budget, Store},
};
use std::{cmp::Ordering, hint::black_box, num::NonZeroU64, time::Instant};

const COUNT: usize = 128;

fn generate(mut seed: u32, n: usize, mode: u8) -> (Vec<u8>, Vec<u16>) {
    let mut bytes = vec![0; COUNT * n];
    let mut words = vec![0; COUNT * n];
    for pair in 0..COUNT / 2 {
        for i in 0..n {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let base = match (mode, i % 16) {
                (1, 0) => 0xd835,
                (1, 1) => 0xdc01,
                (1, _) => (seed >> 16) as u16,
                _ => (seed >> 24) as u16,
            };
            let different = pair % 4 == 0 && i == 0 || pair % 4 == 1 && i + 1 == n;
            let mask = if mode == 0 { 0xff } else { 0x100 };
            let offset = 2 * pair * n + i;
            words[offset] = base;
            words[offset + n] = if different { base ^ mask } else { base };
            bytes[offset] = words[offset] as u8;
            bytes[offset + n] = words[offset + n] as u8;
        }
    }
    (bytes, words)
}

fn inputs<'a>(n: usize, mode: u8, bytes: &'a [u8], words: &'a [u16]) -> [View<'a>; COUNT] {
    std::array::from_fn(|k| {
        let range = k * n..(k + 1) * n - usize::from(k % 8 == 5);
        if mode == 1 || mode == 2 && k % 2 == 1 {
            View::Utf16(&words[range])
        } else {
            View::Latin1(&bytes[range])
        }
    })
}

trait Batch {
    type Root;
    const KEEP_WIDTH: bool;
    fn create(&mut self, input: View<'_>) -> Self::Root;
    fn view<'a>(&'a self, root: &'a Self::Root) -> View<'a>;
    fn read(&self, root: &Self::Root, pos: usize) -> u16;
    fn release(&mut self, roots: &mut Vec<Self::Root>);
    fn owned_bytes(&self, roots: &[Self::Root]) -> usize;
    fn store_bytes(&self) -> usize;
}

struct Direct<const KEEP: bool>(Limits);

fn copied<T: Copy>(input: &[T]) -> Box<[T]> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(input.len()).unwrap();
    assert_eq!(buffer.capacity(), input.len());
    buffer.extend_from_slice(input);
    buffer.into_boxed_slice()
}

impl<const KEEP: bool> Batch for Direct<KEEP> {
    type Root = Flat;
    const KEEP_WIDTH: bool = KEEP;

    fn create(&mut self, input: View<'_>) -> Flat {
        if KEEP {
            match input {
                View::Latin1(v) => Flat::adopt_latin1(copied(v), self.0).unwrap(),
                View::Utf16(v) => Flat::adopt_utf16(copied(v), self.0).unwrap(),
            }
        } else {
            Flat::new(input, self.0).unwrap()
        }
    }

    fn view<'a>(&'a self, root: &'a Flat) -> View<'a> {
        root.view()
    }

    fn read(&self, root: &Flat, pos: usize) -> u16 {
        root.get(pos).unwrap()
    }

    fn release(&mut self, roots: &mut Vec<Flat>) {
        roots.clear();
    }

    fn owned_bytes(&self, roots: &[Flat]) -> usize {
        roots.iter().map(Flat::retained_bytes).sum()
    }

    fn store_bytes(&self) -> usize {
        0
    }
}

impl<'d> Batch for Store<'d> {
    type Root = Local<'d>;
    const KEEP_WIDTH: bool = false;

    fn create(&mut self, input: View<'_>) -> Self::Root {
        self.insert(input).unwrap()
    }

    fn view<'a>(&'a self, root: &'a Self::Root) -> View<'a> {
        Store::view(self, *root).unwrap().unwrap()
    }

    fn read(&self, root: &Self::Root, pos: usize) -> u16 {
        self.get(*root, pos).unwrap().unwrap()
    }

    fn release(&mut self, roots: &mut Vec<Self::Root>) {
        roots.clear();
        assert_eq!(self.collect(&[]).unwrap(), COUNT);
    }

    fn owned_bytes(&self, _: &[Self::Root]) -> usize {
        // The store already counts the node bodies and their payloads.
        0
    }

    fn store_bytes(&self) -> usize {
        self.retained_bytes()
    }
}

struct Recycled<'p, 'latin, 'wide, const KEEP: bool>(pooled::Pool<'p, 'latin, 'wide>);

impl<'latin, 'wide, const KEEP: bool> Batch for Recycled<'_, 'latin, 'wide, KEEP> {
    type Root = pooled::Pooled<'latin, 'wide>;
    const KEEP_WIDTH: bool = KEEP;

    fn create(&mut self, input: View<'_>) -> Self::Root {
        if KEEP {
            self.0.copy_preserving_width(input)
        } else {
            self.0.copy(input)
        }
        .unwrap()
    }

    fn view<'a>(&'a self, root: &'a Self::Root) -> View<'a> {
        root.view()
    }

    fn read(&self, root: &Self::Root, pos: usize) -> u16 {
        root.get(pos).unwrap()
    }

    fn release(&mut self, roots: &mut Vec<Self::Root>) {
        for root in roots.drain(..) {
            self.0.recycle(root);
        }
    }

    fn owned_bytes(&self, _: &[Self::Root]) -> usize {
        // Live capacities can change between rounds. Both pools include
        // them in store_bytes at each sample, together with idle blocks.
        0
    }

    fn store_bytes(&self) -> usize {
        self.0.retained_bytes()
    }
}

fn pool_budget(n: usize) -> pooled::Budget {
    pooled::Budget {
        max_len: n,
        latin1_bytes: n * COUNT,
        utf16_bytes: 2 * n * COUNT,
        live_per_width: COUNT,
        idle_per_width: COUNT,
    }
}

fn mix(hash: u64, value: u64) -> u64 {
    hash.wrapping_mul(31).wrapping_add(value)
}

fn run<B: Batch>(mut batch: B, data: &[View<'_>; COUNT], n: usize) {
    let mut roots = Vec::with_capacity(COUNT);
    let root_bytes = roots.capacity() * size_of::<B::Root>();
    let mut hash = 0u64;
    let mut total = [0u128; 4];
    let (mut owned, mut live, mut idle) = (0, 0, 0);
    for round in 0..=16 + 16_384 / n {
        let start = Instant::now();
        for &input in black_box(data) {
            roots.push(batch.create(input));
        }
        let create = start.elapsed().as_nanos();
        if round == 0 {
            // Direct owners repeat identical exact payloads on every round.
            // Inspect them only during warmup, outside the timed phases.
            owned = batch.owned_bytes(&roots);
            for (root, &input) in roots.iter().zip(data) {
                let view = batch.view(root);
                let latin = if B::KEEP_WIDTH {
                    input.is_latin1()
                } else {
                    input.fits_latin1()
                };
                assert_eq!(view.is_latin1(), latin);
                assert_eq!(view, input);
                for unit in view.units() {
                    hash = mix(hash, u64::from(unit));
                }
            }
        }
        live = live.max(root_bytes + owned + batch.store_bytes());
        let pos = (round as u32).wrapping_mul(2_654_435_761) as usize % (n - 1);
        let start = Instant::now();
        for root in black_box(roots.as_slice()) {
            hash = mix(hash, u64::from(batch.read(root, pos)));
        }
        let read = start.elapsed().as_nanos();

        let start = Instant::now();
        let values = black_box(roots.as_slice());
        for k in 0..COUNT {
            let a = batch.view(&values[k]);
            let b = batch.view(&values[k ^ 1]);
            let code = match a.cmp(&b) {
                Ordering::Less => 0,
                Ordering::Equal => 1,
                Ordering::Greater => 2,
            };
            hash = mix(hash, code);
        }
        let compare = start.elapsed().as_nanos();
        let start = Instant::now();
        batch.release(&mut roots);
        let release = start.elapsed().as_nanos();
        idle = idle.max(root_bytes + batch.store_bytes());
        if round != 0 {
            for (sum, elapsed) in total.iter_mut().zip([create, read, compare, release]) {
                *sum += elapsed;
            }
        }
    }
    drop(roots);
    let [create, read, compare, release] = total;
    let retained = batch.store_bytes();
    println!("{hash} {create} {read} {compare} {release} {live} {idle} {retained}");
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "text_batches SEED UNITS MODE [flat|exact|managed|pooled|pooled-exact]";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, n, mode, rest @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u32>().map_err(|_| USAGE)?;
    let n = n.parse::<usize>().map_err(|_| USAGE)?;
    let mode = mode.parse::<u8>().map_err(|_| USAGE)?;
    if !(4..=8192).contains(&n) || mode > 2 || rest.len() > 1 {
        return Err(USAGE);
    }
    let limits = Limits {
        max_len: n,
        payload_bytes: 2 * n,
    };
    let (bytes, words) = generate(seed, n, mode);
    let data = inputs(n, mode, &bytes, &words);
    match rest.first().map_or("flat", String::as_str) {
        "flat" => run(Direct::<false>(limits), &data, n),
        "exact" => run(Direct::<true>(limits), &data, n),
        "pooled-exact" => {
            pooled::with_pool(pool_budget(n), |pool| run(Recycled::<true>(pool), &data, n))
                .map_err(|_| "invalid pool budget")?
        }
        "pooled" => pooled::with_pool(pool_budget(n), |pool| {
            run(Recycled::<false>(pool), &data, n)
        })
        .map_err(|_| "invalid pool budget")?,
        "managed" => with_domain(NonZeroU64::MIN, |d| {
            let budget = Budget {
                nodes: COUNT as u32,
                units_per_string: n,
                payload_bytes: 2 * n * COUNT,
                atoms: 0,
            };
            run(Store::new(d, budget, u64::from(seed)).unwrap(), &data, n);
        }),
        _ => return Err(USAGE),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pooled_rounds_preserve_input_width_policy_and_count_idle_blocks() {
        for n in [4, 11, 12, 22, 23, 64, 257] {
            for mode in 0..=2 {
                let (bytes, words) = generate(0, n, mode);
                let data = inputs(n, mode, &bytes, &words);
                pooled::with_pool(pool_budget(n), |pool| {
                    let mut pool = Recycled::<false>(pool);
                    assert_eq!(pool.store_bytes(), 0);
                    let mut roots = Vec::with_capacity(COUNT);
                    for _ in 0..3 {
                        for &input in &data {
                            roots.push(pool.create(input));
                        }
                        for (value, input) in roots.iter().zip(data) {
                            assert_eq!(pool.view(value), input);
                            assert_eq!(pool.view(value).is_latin1(), input.fits_latin1());
                            assert_eq!(pool.read(value, n - 2), input.get(n - 2).unwrap());
                        }
                        assert!(pool.store_bytes() >= pool.0.live_bytes() + pool.0.idle_bytes());
                        let spilled = pool.0.active() != 0;
                        pool.release(&mut roots);
                        assert!(roots.is_empty());
                        assert_eq!(pool.0.active(), 0);
                        assert_eq!(pool.0.live_bytes(), 0);
                        assert_eq!(pool.0.idle_bytes() > 0, spilled);
                        assert!(pool.store_bytes() >= pool.0.idle_bytes());
                    }
                })
                .unwrap();
            }
        }
    }

    #[test]
    fn matching_inputs_and_width_policies() {
        for mode in 0..=2 {
            let (bytes, words) = generate(0, 17, mode);
            let data = inputs(17, mode, &bytes, &words);
            assert_eq!(data[5].len(), 16);
            assert_eq!(data[0].get(0), Some(if mode == 1 { 0xd835 } else { 0x3c }));
            assert_ne!(data[0].get(0), data[1].get(0));
            assert_ne!(data[2].get(16), data[3].get(16));
            assert_eq!(data[6], data[7]);
            let limits = Limits {
                max_len: 17,
                payload_bytes: 34,
            };
            for input in data {
                let flat = Direct::<false>(limits).create(input);
                let exact = Direct::<true>(limits).create(input);
                assert_eq!(flat.view(), input);
                assert_eq!(exact.view(), input);
                assert_eq!(flat.is_latin1(), input.fits_latin1());
                assert_eq!(exact.is_latin1(), input.is_latin1());
            }
        }
    }
}
