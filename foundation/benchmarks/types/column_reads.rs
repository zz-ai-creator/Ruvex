//! Checked column reads. Each workload has the same slot order and access count.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const SIZE: usize = 4096;
const PASSES: usize = 64;

// Consume each decoded tag. Identity equality is checked separately before timing.
#[inline]
fn token(value: Scalar<'_>) -> u64 {
    use Scalar::*;
    match value {
        Number(n) => n.to_bits(),
        Undefined => 1,
        Null => 2,
        Bool(b) => 3 + u64::from(b),
        String(_) => 5,
        Symbol(_) => 6,
        Object(_) => 7,
        BigInt { negative, .. } => 8 + u64::from(negative),
    }
}

fn run<'d, L: Layout<'d>>(domain: &mut Domain<'d>, name: &str, seed: u32) {
    use Scalar::*;
    let mut roots = domain.heap(1).unwrap();
    let id = roots.insert(1).unwrap();
    let mut state = seed;
    let mut order: Vec<_> = (0..SIZE).collect();
    for i in (1..SIZE).rev() {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        order.swap(i, state as usize % (i + 1));
    }
    let refs = [
        Object(id),
        String(id),
        Symbol(id),
        BigInt {
            words: id,
            negative: true,
        },
        BigInt {
            words: id,
            negative: false,
        },
    ];
    let simple = [Undefined, Null, Bool(false), Bool(true)];
    for family in ["numbers", "singleton", "references", "escaped", "mixed"] {
        let mut column = Column::<L>::new(domain, SIZE, 0, SIZE as u32).unwrap();
        let mut expected = Vec::with_capacity(SIZE);
        for i in 0..SIZE {
            let n = Number(i as f64 - 123.5);
            let raw = Number(f64::from_bits(0xffff_0000_0000_0000 | i as u64));
            let v = match family {
                "numbers" => n,
                "singleton" => simple[i % 4],
                "references" => refs[i % 5],
                "escaped" => raw,
                _ => match i % 11 {
                    0..=3 => simple[i % 4],
                    4..=8 => refs[i % 5],
                    9 => raw,
                    _ => n,
                },
            };
            column.set(i, v).unwrap();
            expected.push(v);
        }
        for &i in &order {
            let actual = column.get(i).unwrap();
            match (expected[i], actual) {
                (Number(a), Number(b)) => assert_eq!(a.to_bits(), b.to_bits()),
                (a, b) => assert_eq!(a, b),
            }
        }
        let start = Instant::now();
        for _ in 0..PASSES {
            for &idx in black_box(&order) {
                black_box(column.get(idx).unwrap());
            }
        }
        let elapsed = start.elapsed().as_nanos();
        println!("{name} {family} materialize {} {elapsed}", SIZE * PASSES);
        let reduce = |sum: u64, v| sum.rotate_left(7).wrapping_add(token(v));
        let reference = order.iter().fold(0, |sum, &i| reduce(sum, expected[i]));
        let mut digest = 0u64;
        let start = Instant::now();
        for _ in 0..PASSES {
            let mut sum = 0;
            for &idx in black_box(&order) {
                sum = reduce(sum, column.get(idx).unwrap());
            }
            digest = digest.wrapping_add(black_box(sum));
        }
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(digest, reference.wrapping_mul(PASSES as u64));
        println!("{name} {family} consume {} {elapsed}", SIZE * PASSES);
    }
}

// Holdout: consume the referenced contents, including generation checks.
fn resolve<'d, L: Layout<'d>>(d: &mut Domain<'d>, name: &str, seed: u32) {
    use Scalar::*;
    let mut heap = d.heap(SIZE as u32).unwrap();
    let mut order: Vec<_> = (0..SIZE).collect();
    let mut state = seed;
    for i in (1..SIZE).rev() {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        order.swap(i, state as usize % (i + 1));
    }
    let mut column = Column::<L>::new(d, SIZE, 0, 0).unwrap();
    let mut source = Vec::with_capacity(SIZE);
    for i in 0..SIZE {
        let payload = (i as u64).wrapping_mul(0x9e3779b97f4a7c15);
        let mut id = heap.insert(payload).unwrap();
        if i % 3 == 0 {
            id = heap.renew(id, payload).unwrap();
        }
        let v = match i % 5 {
            0 => Object(id),
            1 => String(id),
            2 => Symbol(id),
            _ => BigInt {
                negative: i % 5 == 3,
                words: id,
            },
        };
        column.set(i, v).unwrap();
        source.push((v, payload));
    }
    let expected = order.iter().fold(0u64, |sum, &i| {
        let (v, n) = source[i];
        assert_eq!(column.get(i).unwrap(), v);
        sum.rotate_left(7).wrapping_add(n ^ token(v))
    });
    let mut actual = 0u64;
    let start = Instant::now();
    for _ in 0..PASSES {
        let mut sum = 0u64;
        for &i in black_box(&order) {
            let v = column.get(i).unwrap();
            let payload = *heap.get(v.reference().unwrap()).unwrap();
            sum = sum.rotate_left(7).wrapping_add(payload ^ token(v));
        }
        actual = actual.wrapping_add(black_box(sum));
    }
    let elapsed = start.elapsed().as_nanos();
    assert_eq!(actual, expected.wrapping_mul(PASSES as u64));
    println!("{name} references resolve {} {elapsed}", SIZE * PASSES);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().expect("seed").parse().expect("u32 seed");
    let mut resolve_only = false;
    let mut order = "wmp".to_owned();
    let mut specified = false;
    for arg in args {
        match arg.as_str() {
            "--resolve" if !resolve_only => resolve_only = true,
            "wmp" | "wpm" | "mpw" | "mwp" | "pwm" | "pmw" if !specified => {
                order = arg;
                specified = true;
            }
            _ => panic!("column_reads SEED [--resolve] [wmp|wpm|mpw|mwp|pwm|pmw]"),
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        for layout in order.bytes() {
            match (layout, resolve_only) {
                (b'w', false) => run::<Wide>(d, "wide", seed),
                (b'm', false) => run::<Mixed>(d, "mixed", seed),
                (b'p', false) => run::<Packed>(d, "packed", seed),
                (b'w', true) => resolve::<Wide>(d, "wide", seed),
                (b'm', true) => resolve::<Mixed>(d, "mixed", seed),
                (b'p', true) => resolve::<Packed>(d, "packed", seed),
                _ => unreachable!(),
            }
        }
    });
}
