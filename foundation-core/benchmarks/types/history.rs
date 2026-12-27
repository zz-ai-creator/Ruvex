//! Run `history SEED WIDTH wide|packed|mixed` at widths 256..=8192.
//! Each depth counts fresh interior deletion and suffix append pairs, not
//! implementation-specific pointer hops. The only writer leaves the initial
//! shape before a second receiver reactivates it with distinct numeric values.
//! Every depth reads identical keys in identical order. Misses include names
//! added to the writer's suffix. Bytes are retained Objects capacities only.
//! Timings cover checked lookup and an order-sensitive digest. Setup, pinning,
//! validating every query, collecting capacities and reporting are untimed.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    object::{Key, Limits, Objects},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const OPS: usize = 131_072;
const FORKS: usize = 5;

struct Config {
    seed: u32,
    width: usize,
    layout: String,
}

fn parse(mut args: impl Iterator<Item = String>) -> Option<Config> {
    let seed = args.next()?.parse().ok()?;
    let width = args.next()?.parse().ok()?;
    let layout = args.next()?;
    if args.next().is_some()
        || !(256..=8192).contains(&width)
        || !matches!(layout.as_str(), "wide" | "packed" | "mixed")
    {
        return None;
    }
    Some(Config {
        seed,
        width,
        layout,
    })
}

// The second half of the key bank is absent from the reactivated shape.
fn queries(mut seed: u32, width: usize, count: usize, mode: &str) -> Vec<usize> {
    let mut next = |size: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((u64::from(seed) * size as u64) >> 32) as usize
    };
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let id = match mode {
            "hit" => i % width,
            "miss" => width + i % width,
            "mixed" => i % 2 * width + (i / 2) % width,
            _ => unreachable!(),
        };
        ids.push(id);
        ids.swap(i, next(i + 1));
    }
    ids
}

fn expected<'d>(width: usize, id: usize) -> Option<Scalar<'d>> {
    (id < width).then_some(Scalar::Number(id as f64 + 0.5))
}

fn fold(sum: u64, value: Option<Scalar<'_>>) -> u64 {
    let bits = match value {
        Some(Scalar::Number(x)) => x.to_bits().rotate_right(24),
        None => u64::MAX,
        _ => panic!("unexpected value"),
    };
    sum.wrapping_mul(31).wrapping_add(bits)
}

#[inline(never)]
fn timed<'d>(keys: &[Key<'d>], get: impl Fn(Key<'d>) -> Option<Scalar<'d>>, checksum: u64) -> u128 {
    let start = Instant::now();
    let sum = black_box(keys)
        .iter()
        .fold(0, |sum, &key| fold(sum, get(key)));
    let ns = start.elapsed().as_nanos();
    assert_eq!(black_box(sum), checksum);
    ns
}

fn run<'d, L: Layout<'d>>(domain: &mut Domain<'d>, cfg: &Config, count: usize) {
    let Config {
        seed,
        width: n,
        ref layout,
    } = *cfg;
    let mut ids = domain.heap((2 * n) as u32).unwrap();
    let keys: Vec<_> = (0..2 * n)
        .map(|_| Key::atom(ids.insert(()).unwrap()))
        .collect();
    let batches = ["hit", "miss", "mixed"].map(|mode| {
        let ordinals = queries(seed, n, count, mode);
        let batch: Vec<_> = ordinals.iter().map(|&id| keys[id]).collect();
        let hits = ordinals.iter().filter(|&&id| id < n).count();
        let checksum = ordinals
            .iter()
            .fold(0, |sum, &id| fold(sum, expected(n, id)));
        (mode, ordinals, batch, hits, checksum)
    });
    for depth in 0..=FORKS {
        let mut store = Objects::<L>::new(
            domain,
            Limits {
                objects: 2,
                shapes: (1 + n + 2 * FORKS) as u32,
                shape_keys: (n * (n + 1) / 2 + 2 * FORKS * n) as u32,
                properties: (2 * n) as u32,
                escapes: 0,
            },
        )
        .unwrap();
        let writer = store.create().unwrap();
        for &key in &keys[..n] {
            store.set(writer, key, Scalar::Number(-1.)).unwrap();
        }
        let original = store.shape(writer).unwrap();
        for i in 0..depth {
            let removed = keys[(i + 1) * n / (FORKS + 1)];
            assert!(store.delete(writer, removed).unwrap());
            store.set(writer, keys[n + i], Scalar::Number(-2.)).unwrap();
        }
        let shapes = store.shape_count();
        let shape_keys = store.shape_key_count();
        assert_eq!(shapes, 1 + n + depth * 2);
        assert_eq!(shape_keys, n * (n + 1) / 2 + depth * (2 * n - 1));
        let row = store.create().unwrap();
        for (i, &key) in keys[..n].iter().enumerate() {
            store.set(row, key, Scalar::Number(i as f64 + 0.5)).unwrap();
        }
        assert_eq!(store.shape(row).unwrap(), original);
        assert_eq!(store.keys(row).unwrap(), &keys[..n]);
        assert_eq!(store.shape_count(), shapes);
        assert_eq!(store.shape_key_count(), shape_keys);
        let bytes = store.retained_bytes();
        let properties = store.property_count();
        assert_eq!(properties, 2 * n);
        let pinned = store.fields(row).unwrap();
        for (mode, ordinals, batch, hits, checksum) in &batches {
            for (&key, &id) in batch.iter().zip(ordinals) {
                assert_eq!(store.get(row, key).unwrap(), expected(n, id));
                assert_eq!(pinned.get(key).unwrap(), expected(n, id));
            }
            let mut accesses = ["fields", "object"];
            if seed & 1 != 0 {
                accesses.reverse();
            }
            for access in accesses {
                let ns = match access {
                    "fields" => timed(batch, |key| pinned.get(key).unwrap(), *checksum),
                    "object" => timed(batch, |key| store.get(row, key).unwrap(), *checksum),
                    _ => unreachable!(),
                };
                println!(
                    "{seed},{n},{layout},{depth},{mode},{access},{count},{hits},{ns},{checksum},{bytes},{shapes},{shape_keys},{properties}"
                );
            }
        }
        assert_eq!(store.retained_bytes(), bytes);
    }
}

fn main() -> Result<(), &'static str> {
    let cfg = parse(std::env::args().skip(1)).ok_or("history SEED WIDTH wide|packed|mixed")?;
    println!(
        "seed,width,layout,depth,query,access,ops,hits,ns,checksum,bytes,shapes,shape_keys,properties"
    );
    with_domain(NonZeroU64::MIN, |domain| match cfg.layout.as_str() {
        "wide" => run::<Wide>(domain, &cfg, OPS),
        "packed" => run::<Packed>(domain, &cfg, OPS),
        "mixed" => run::<Mixed>(domain, &cfg, OPS),
        _ => unreachable!(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_batches_match_the_declared_hit_rates() {
        for (mode, hits) in [("hit", 1024), ("miss", 0), ("mixed", 512)] {
            let ids = queries(17, 257, 1024, mode);
            assert_eq!(ids.iter().filter(|&&id| id < 257).count(), hits);
            assert!(ids.iter().all(|&id| id < 514));
            assert_eq!(queries(17, 257, 1024, mode), ids);
        }
    }

    #[test]
    fn replay_both_sides_of_the_position_boundary() {
        let config = |args: &str| parse(args.split_whitespace().map(String::from));
        for invalid in [
            "0 255 wide",
            "0 8193 wide",
            "1 256 other",
            "0 256 wide extra",
        ] {
            assert!(config(invalid).is_none());
        }
        with_domain(NonZeroU64::MIN, |domain| {
            run::<Wide>(domain, &config("0 256 wide").unwrap(), 1024);
            run::<Packed>(domain, &config("17 257 packed").unwrap(), 1024);
            run::<Mixed>(domain, &config("18 257 mixed").unwrap(), 1024);
        });
    }
}
