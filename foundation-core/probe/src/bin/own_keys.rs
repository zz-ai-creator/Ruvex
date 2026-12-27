//! Enumerate own names in atom-then-symbol order after structural edits.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn measure<'d, L: Layout<'d>>(domain: &mut Domain<'d>, width: u32, mode: &str, mut seed: u32) {
    let count = 16384 / width;
    let mut names = domain.heap(width).unwrap();
    let keys: Vec<_> = (0..width)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let id = names.insert(seed).unwrap();
            match mode {
                "atoms" => Key::atom(id),
                "symbols" => Key::symbol(id),
                "suffix" if i < width / 2 => Key::atom(id),
                "suffix" => Key::symbol(id),
                _ if seed >> 31 == 0 => Key::atom(id),
                _ => Key::symbol(id),
            }
        })
        .collect();
    let mut store = Dictionary::<L>::new(
        domain,
        Limits {
            objects: count,
            properties: count * width,
            escapes: 0,
        },
    )
    .unwrap();
    let rows: Vec<_> = (0..count).map(|_| store.create().unwrap()).collect();
    for &row in &rows {
        for &key in &keys {
            store.set(row, key, Scalar::Null).unwrap();
        }
    }
    for (i, &row) in rows.iter().enumerate() {
        if i % 2 == 1 {
            for &key in keys.iter().step_by(3) {
                assert!(store.delete(row, key).unwrap());
                store.set(row, key, Scalar::Undefined).unwrap();
            }
        }
        let mut expected = keys.clone();
        if i % 2 == 1 {
            expected = keys
                .iter()
                .enumerate()
                .filter(|(j, _)| j % 3 != 0)
                .map(|(_, k)| *k)
                .chain(keys.iter().step_by(3).copied())
                .collect();
        }
        expected.sort_by_key(|k| k.is_symbol());
        assert!(store.own_keys(row).unwrap().eq(expected));
    }
    let mut sum = 0u64;
    let start = Instant::now();
    for _ in 0..16 {
        for &row in black_box(&rows) {
            for key in black_box(&store).own_keys(row).unwrap() {
                let value = *names.get(key.handle()).unwrap();
                sum = sum
                    .wrapping_mul(31)
                    .wrapping_add(u64::from(value) * 2 + u64::from(key.is_symbol()));
            }
        }
    }
    let elapsed = start.elapsed().as_nanos();
    println!(
        "{width} {mode} {count} {elapsed} {} {sum}",
        store.retained_bytes()
    );
}
fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().expect("seed").parse().unwrap();
    let layout = args.next().expect("layout");
    for width in [1, 4, 9, 32, 257, 2048] {
        for mode in ["atoms", "suffix", "mixed", "symbols"] {
            with_domain(NonZeroU64::MIN, |d| match layout.as_str() {
                "packed" => measure::<Packed>(d, width, mode, seed),
                "mixed" => measure::<Mixed>(d, width, mode, seed),
                "wide" => measure::<Wide>(d, width, mode, seed),
                _ => panic!("invalid layout"),
            });
        }
    }
}
