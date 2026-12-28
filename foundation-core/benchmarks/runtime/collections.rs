//! Native allocation and retained-access workloads. Compile the same driver
//! against the control, the candidate and the optional scratch API.
#![forbid(unsafe_code)]
use ruvex_identity::with_domain;
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_number::primitive::Binary;
use ruvex_object as object;
use ruvex_ops::{Limits, Values, compare, parse};
#[cfg(scratch)]
use ruvex_sequence::ReusableVec;
use ruvex_text::{View, store::Budget};
use ruvex_value::{Scalar, Wide};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn measure(label: &str, width: usize, reps: usize, mut call: impl FnMut(usize) -> u64) {
    let mut pass = || {
        let mut value = 0u64;
        for i in 0..reps {
            value = value
                .wrapping_mul(16777619)
                .wrapping_add(black_box(call(black_box(i))));
        }
        value
    };
    let expected = pass();
    let start = Instant::now();
    let sum = pass();
    let elapsed = start.elapsed().as_nanos();
    assert_eq!(expected, sum);
    println!("{label} {width} {reps} {sum} {elapsed}");
}

fn main() {
    let mut seed: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize
    };
    let limit = bigint::Limits {
        words: 1024,
        work: 1 << 24,
    };
    let num = BigInt::from_i64(987654321);
    for n in [0usize, 8, 32, 33, 128, 1024] {
        let items: Vec<Vec<u16>> = (0..64)
            .map(|_| {
                let width = if n == 0 {
                    [1, 3, 6, 8, 9, 15, 17, 30, 60, 260][rand() % 10]
                } else {
                    n
                };
                (0..width).map(|_| (48 + rand() % 10) as u16).collect()
            })
            .collect();
        let mut decimal = items.clone();
        for x in &mut decimal {
            if x.len() > 3 {
                x[1] = 46;
            }
        }
        #[cfg(scratch)]
        let mut tmp = ReusableVec::new(2048, 2048);
        measure("parse", n, if n > 128 { 1024 } else { 8192 }, |i| {
            let input = black_box(&decimal[i % 64]).iter().copied();
            #[cfg(scratch)]
            let y = tmp.with_scratch(|v| parse::number_with(input, 2048, v));
            #[cfg(not(scratch))]
            let y = parse::number(input, 2048);
            y.unwrap().to_bits()
        });
        measure("compare", n, if n > 128 { 128 } else { 4096 }, |i| {
            let order = compare::text(&num, black_box(&items[i % 64]).iter().copied(), limit, 2048)
                .unwrap()
                .unwrap();
            (order as i8 + 1) as u64
        });
    }
    with_domain(NonZeroU64::MIN, |d| {
        let mut values = Values::<Wide>::new(
            d,
            Limits {
                strings: Budget {
                    nodes: 256,
                    units_per_string: 4096,
                    payload_bytes: 1 << 20,
                    atoms: 0,
                },
                integers: 8,
                integer: limit,
                symbols: 4,
                objects: object::Limits {
                    objects: 1,
                    shapes: 2,
                    shape_keys: 1,
                    properties: 1,
                    escapes: 1,
                },
            },
            0,
        )
        .unwrap();
        let id = values.text.insert(View::Latin1(b"x")).unwrap();
        let text = Scalar::String(id);
        for n in [1, 2, 4, 16, 64] {
            let b = BigInt::from_words(false, &vec![u32::MAX; n], limit).unwrap();
            let integer = values.integer(b).unwrap();
            measure("format", n, if n < 16 { 8192 } else { 1024 }, |i| {
                if i % 128 == 0 {
                    values.collect_text(&[text]).unwrap();
                }
                let Scalar::String(result) = values
                    .binary(Binary::Add, text, black_box(integer))
                    .unwrap()
                else {
                    panic!()
                };
                values.text.length(result).unwrap() as u64
            });
        }
        values.collect_text(&[text]).unwrap();
        for n in [1, 8, 64, 256] {
            let roots = vec![text; n];
            #[cfg(scratch)]
            let mut keys = ReusableVec::new(512, 4096);
            measure("roots", n, 2048, |_| {
                #[cfg(scratch)]
                let result = keys.with_scratch(|v| values.collect_text_with(black_box(&roots), v));
                #[cfg(not(scratch))]
                let result = values.collect_text(black_box(&roots));
                result.unwrap() as u64
            });
        }
    });

    if std::env::args().nth(2).is_none() {
        return;
    }
    for n in [16, 256, 4096, 65536] {
        let keys: Vec<_> = (0..n).map(|_| rand() & (n - 1)).collect();
        let plain: Vec<_> = (0..n as u64).collect();
        macro_rules! access {
            ($label:literal,$v:expr) => {
                measure($label, n, 262144, |i| {
                    let j = keys[i & (n - 1)];
                    *$v.get(j).unwrap()
                });
            };
        }
        access!("read", plain);
        #[cfg(scratch)]
        {
            use ruvex_sequence::{Growable, InlineVec, PagedVec, Sequence, StdVec};
            let mut pages = PagedVec::<_, 64>::new(n);
            pages.try_append_pages(&plain).unwrap();
            let mut local = InlineVec::<_, 4>::new(n);
            for &x in &plain {
                local.try_push(x).unwrap();
            }
            let owned = StdVec::from_vec(plain.clone());
            access!("wrapped", owned);
            access!("pages", pages);
            access!("spill", local);
        }
    }
}
