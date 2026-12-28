//! Ordered primitive collection operations. Each width fills a fresh group
//! of receivers. The mode bits select Set, mixed primitive keys and a tight
//! entry budget, respectively. Group sizes, keys and expected insertion
//! orders are computed before the clocks. Verification and live storage
//! accounting run outside the clocks.
use Scalar::{Bool, Null, Number, Undefined};
#[path = "../runtime/profile.rs"]
mod profile;
type Map<'d, L> = ruvex_kernel::collection::Map<'d, L, profile::Selected>;
type Set<'d, L> = ruvex_kernel::collection::Set<'d, L, profile::Selected>;
type Ordered<'d, L, const PAIRS: bool> =
    ruvex_kernel::collection::Ordered<'d, L, PAIRS, profile::Selected>;

use ruvex_kernel::{
    collection::{Limits, Primitives},
    identity::{Domain, with_domain},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const WIDTHS: [usize; 13] = [1, 3, 4, 7, 8, 9, 17, 31, 64, 127, 257, 1024, 4093];
const ELEMENTS: usize = 16_384;

fn order(n: usize, mut state: u32) -> Vec<usize> {
    let mut ids: Vec<_> = (0..n).collect();
    for j in (1..n).rev() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let k = (u64::from(state) * (j as u64 + 1)) >> 32;
        ids.swap(j, k as usize);
    }
    ids
}

// Query and overwrite use alternate encodings of the same zero and NaN.
// The remaining numeric keys and absent probes are disjoint.
fn key<'d>(i: usize, seed: u32, mixed: bool, probe: bool) -> Scalar<'d> {
    if mixed && i < 8 {
        return match (i + (seed & 7) as usize) & 7 {
            0 => Undefined,
            1 => Null,
            2 => Bool(false),
            3 => Bool(true),
            4 => Number(if probe { 0.0 } else { -0.0 }),
            5 => Number(f64::from_bits(if probe {
                0xfff9_0000_0000_0123
            } else {
                0x7ff8_0000_0000_0001
            })),
            6 => Number(f64::INFINITY),
            _ => Number(f64::NEG_INFINITY),
        };
    }
    Number(f64::from(seed & 65_535) * 8192.0 + i as f64 + 0.375)
}

fn fold(number: f64) -> u64 {
    let bits = number.to_bits();
    bits ^ (bits >> 32)
}

fn code(key: Scalar<'_>) -> u64 {
    match key {
        Undefined => 1,
        Null => 2,
        Bool(b) => 3 + u64::from(b),
        Number(n) if n.is_nan() => fold(f64::from_bits(0x7ff8_0000_0000_0000)),
        Number(n) => fold(n),
        _ => panic!("expected a primitive key"),
    }
}

fn value(number: Scalar<'_>) -> u64 {
    let Number(n) = number else {
        panic!("expected a numeric map value");
    };
    fold(n)
}

fn mix(state: u64, term: u64) -> u64 {
    state.wrapping_mul(31).wrapping_add(term)
}

// Keep the workload shared while calling the native API of each collection.
// Only Map reads the payload vector. Set membership contributes the ordinal.
trait Access<'d> {
    fn put(&mut self, key: Scalar<'d>, values: &[Scalar<'d>], i: usize);
    fn hit(&self, key: Scalar<'d>, i: usize) -> u64;
    fn missing(&self, key: Scalar<'d>) -> bool;
    fn records(&self) -> impl Iterator<Item = (Scalar<'d>, Option<Scalar<'d>>)> + '_;
}

impl<'d, L: Layout<'d>> Access<'d> for Map<'d, L> {
    fn put(&mut self, key: Scalar<'d>, values: &[Scalar<'d>], i: usize) {
        self.set(&Primitives, key, values[i]).unwrap();
    }

    fn hit(&self, key: Scalar<'d>, _: usize) -> u64 {
        value(self.get(&Primitives, key).unwrap().unwrap())
    }

    fn missing(&self, key: Scalar<'d>) -> bool {
        self.get(&Primitives, key).unwrap().is_none()
    }

    fn records(&self) -> impl Iterator<Item = (Scalar<'d>, Option<Scalar<'d>>)> + '_ {
        self.entries(&Primitives).map(|entry| {
            let (k, v) = entry.unwrap();
            (k, Some(v))
        })
    }
}

impl<'d, L: Layout<'d>> Access<'d> for Set<'d, L> {
    fn put(&mut self, key: Scalar<'d>, _: &[Scalar<'d>], _: usize) {
        self.add(&Primitives, key).unwrap();
    }

    fn hit(&self, key: Scalar<'d>, i: usize) -> u64 {
        assert!(self.has(&Primitives, key).unwrap());
        i as u64 + 1
    }

    fn missing(&self, key: Scalar<'d>) -> bool {
        !self.has(&Primitives, key).unwrap()
    }

    fn records(&self) -> impl Iterator<Item = (Scalar<'d>, Option<Scalar<'d>>)> + '_ {
        self.keys(&Primitives).map(|key| (key.unwrap(), None))
    }
}

fn scan<'d>(group: &[impl Access<'d>], mut digest: u64) -> u64 {
    for owner in group {
        for (k, v) in owner.records() {
            digest = mix(digest, code(k));
            if let Some(number) = v {
                digest = mix(digest, value(number));
            }
        }
    }
    digest
}

fn validate<'d, L: Layout<'d>, const PAIRS: bool>(
    group: &[Ordered<'d, L, PAIRS>],
    ids: &[usize],
    keys: &[Scalar<'d>],
    values: &[Scalar<'d>],
) where
    Ordered<'d, L, PAIRS>: Access<'d>,
{
    for owner in group {
        assert_eq!(owner.len(), ids.len());
        let mut records = owner.records();
        for &idx in ids {
            let (k, v) = records.next().unwrap();
            assert_eq!(code(k), code(keys[idx]));
            assert_eq!(v, PAIRS.then(|| values[idx]));
        }
        assert!(records.next().is_none());
    }
}

fn measure<'d, L: Layout<'d>, const PAIRS: bool>(
    domain: &mut Domain<'d>,
    seed: u32,
    n: usize,
    mode: u32,
) where
    Ordered<'d, L, PAIRS>: Access<'d>,
{
    let mixed = mode & 2 != 0;
    let count = ELEMENTS / n;
    let edits = n.div_ceil(2);
    let limit = if mode & 4 != 0 { n as u32 } else { 131_072 };
    let addition = order(n, seed);
    let queries = order(n, seed ^ 0x361c_83f5);
    let updates = order(n, seed ^ 0x7d4b_e90b);
    let changes = order(n, seed ^ 0x21ca_9bf3);
    let mut changed = vec![false; n];
    for &i in &changes[..edits] {
        changed[i] = true;
    }
    let mut final_order: Vec<_> = addition.iter().copied().filter(|&i| !changed[i]).collect();
    final_order.extend_from_slice(&changes[..edits]);
    assert_eq!(final_order.len(), n);
    let keys: Vec<_> = (0..n).map(|i| key(i, seed, mixed, false)).collect();
    let probes: Vec<_> = (0..n).map(|i| key(i, seed, mixed, true)).collect();
    let absent: Vec<_> = (0..n)
        .map(|i| Number(-0.5 - f64::from(seed & 65_535) * 8192.0 - i as f64))
        .collect();
    let initial: Vec<_> = (0..n).map(|i| Number(i as f64 + 0.5)).collect();
    let update: Vec<_> = (0..n).map(|i| Number(i as f64 + 1.25)).collect();
    let replacement: Vec<_> = (0..n).map(|i| Number(i as f64 + 2.75)).collect();
    let final_values: Vec<_> = (0..n)
        .map(|i| {
            if changed[i] {
                replacement[i]
            } else {
                update[i]
            }
        })
        .collect();

    let start = Instant::now();
    let mut group = Vec::new();
    group.try_reserve_exact(count).unwrap();
    let limits = Limits {
        entries: limit,
        escapes: 0,
    };
    for _ in 0..count {
        group.push(Ordered::<L, PAIRS>::new(domain, limits).unwrap());
    }
    let create = start.elapsed().as_nanos();

    let start = Instant::now();
    for owner in black_box(&mut group) {
        for &i in &addition {
            owner.put(keys[i], &initial, i);
        }
    }
    let add = start.elapsed().as_nanos();

    let mut hit = u64::from(seed);
    let start = Instant::now();
    for owner in black_box(&group) {
        for &i in &queries {
            hit = mix(hit, owner.hit(probes[i], i));
        }
    }
    let hits = start.elapsed().as_nanos();

    let mut miss = u64::from(seed);
    let start = Instant::now();
    for owner in black_box(&group) {
        for &i in &queries {
            assert!(owner.missing(absent[i]));
            miss = mix(miss, i as u64 + 1);
        }
    }
    let misses = start.elapsed().as_nanos();

    let start = Instant::now();
    for owner in black_box(&mut group) {
        for &i in &updates {
            owner.put(probes[i], &update, i);
        }
    }
    let overwrite = start.elapsed().as_nanos();

    let start = Instant::now();
    let before = scan(black_box(&group), u64::from(seed));
    let scan_before = start.elapsed().as_nanos();
    validate(&group, &addition, &probes, &update);

    let start = Instant::now();
    for owner in black_box(&mut group) {
        for &i in &changes[..edits] {
            assert!(owner.delete(&Primitives, probes[i]).unwrap());
            owner.put(keys[i], &replacement, i);
        }
    }
    let churn = start.elapsed().as_nanos();

    let start = Instant::now();
    let after = scan(black_box(&group), u64::from(seed));
    let scan_after = start.elapsed().as_nanos();
    validate(&group, &final_order, &probes, &final_values);
    let bytes = group.capacity() * size_of::<Ordered<'d, L, PAIRS>>()
        + group
            .iter()
            .map(|owner| owner.retained_bytes())
            .sum::<usize>();

    let start = Instant::now();
    drop(group);
    let release = start.elapsed().as_nanos();
    println!(
        "{n} {count} {limit} {edits} {create} {add} {hits} {misses} {overwrite} \
         {scan_before} {churn} {scan_after} {release} {bytes} {hit} {miss} {before} {after}"
    );
}

fn run<'d, L: Layout<'d>>(domain: &mut Domain<'d>, seed: u32, n: usize, mode: u32) {
    if mode & 1 == 0 {
        measure::<L, true>(domain, seed, n, mode);
    } else {
        measure::<L, false>(domain, seed, n, mode);
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = concat!(
        env!("CARGO_BIN_NAME"),
        " SEED MODE [wide|packed|mixed] (MODE 0..7)"
    );
    let mut args = std::env::args().skip(1);
    let seed = args
        .next()
        .ok_or(USAGE)?
        .parse::<u32>()
        .map_err(|_| USAGE)?;
    let mode = args
        .next()
        .ok_or(USAGE)?
        .parse::<u32>()
        .map_err(|_| USAGE)?;
    let layout = args.next();
    if mode > 7 || args.next().is_some() {
        return Err(USAGE);
    }
    for width in WIDTHS {
        with_domain(NonZeroU64::MIN, |domain| {
            match layout.as_deref() {
                None | Some("wide") => run::<Wide>(domain, seed, width, mode),
                Some("packed") => run::<Packed>(domain, seed, width, mode),
                Some("mixed") => run::<Mixed>(domain, seed, width, mode),
                _ => return Err(USAGE),
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_cover_each_index_once() {
        assert_eq!(order(3, 0), [1, 2, 0]);
        for n in WIDTHS {
            for seed in [0, 1, u32::MAX] {
                let mut indices = order(n, seed);
                indices.sort_unstable();
                assert!(indices.into_iter().eq(0..n));
            }
        }
    }

    #[test]
    fn set_readd_preserves_position_and_reinsertion_moves_to_tail() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut set = Set::<Wide>::new(
                d,
                Limits {
                    entries: 3,
                    escapes: 0,
                },
            )
            .unwrap();
            for k in [Undefined, Bool(false), Null, Bool(false)] {
                set.put(k, &[], 0);
            }
            // Keys contribute 1, 3, 2 before deletion and 1, 2, 3 after reinsertion.
            assert_eq!(scan(std::slice::from_ref(&set), 0), 1056);
            assert!(set.delete(&Primitives, Bool(false)).unwrap());
            set.put(Bool(false), &[], 0);
            assert_eq!(scan(&[set], 0), 1026);
        });
    }

    fn aliases<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut map = Map::<L>::new(
            d,
            Limits {
                entries: 2,
                escapes: 0,
            },
        )
        .unwrap();
        let values = [Number(1.25), Number(2.75), Number(3.5)];
        map.put(key(4, 0, true, false), &values, 0);
        map.put(key(5, 0, true, false), &values, 1);
        map.put(key(4, 0, true, true), &values, 2);
        assert_eq!(map.len(), 2);
        assert_eq!(map.hit(key(5, 0, true, true), 1), fold(2.75));
        let mut pairs = map.records();
        let (Number(zero), Some(Number(first))) = pairs.next().unwrap() else {
            panic!("missing zero key");
        };
        assert_eq!((zero.to_bits(), first), (0, 3.5));
        let (Number(nan), Some(Number(second))) = pairs.next().unwrap() else {
            panic!("missing NaN key");
        };
        assert!(nan.is_nan());
        assert_eq!(second, 2.75);
        assert!(pairs.next().is_none());
    }

    #[test]
    fn mixed_key_aliases_keep_order_in_all_layouts() {
        with_domain(NonZeroU64::MIN, |d| {
            aliases::<Wide>(d);
            aliases::<Mixed>(d);
            aliases::<Packed>(d);
        });
    }
}
