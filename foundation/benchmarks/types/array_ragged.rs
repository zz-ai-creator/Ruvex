//! Vary dense owner lengths without passing a capacity hint to the kernel.
use ruvex_kernel::{
    array::{Array, Limits},
    identity::{Domain, with_domain},
    value::{Layout, Mixed, Packed, Scalar::Number, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn measure<'d, L: Layout<'d>>(domain: &mut Domain<'d>, widths: &[u32], max: u32, grouped: bool) {
    let limits = Limits {
        dense: 131072,
        sparse: 0,
        escapes: 0,
    };
    let start = Instant::now();
    let mut rows: Vec<_> = widths
        .iter()
        .map(|_| Array::<L>::new(domain, limits).unwrap())
        .collect();
    for (array, &n) in black_box(&mut rows).iter_mut().zip(widths) {
        for i in 0..n {
            array.push(Number(f64::from(i) + 0.5)).unwrap();
        }
    }
    let build = start.elapsed().as_nanos();
    let start = Instant::now();
    let mut digest = 0u64;
    for row in black_box(&rows) {
        for i in (0..row.len()).rev() {
            let Some(Number(x)) = row.get(i).unwrap() else {
                panic!("missing element")
            };
            digest = digest.wrapping_mul(31).wrapping_add(x.to_bits() >> 24);
        }
    }
    let read = start.elapsed().as_nanos();
    let mut bytes = rows.capacity() * size_of::<Array<'d, L>>();
    let mut expected = 0u64;
    for (row, &n) in rows.iter().zip(widths) {
        bytes += row.retained_bytes();
        assert_eq!(row.len(), n);
        assert_eq!(row.populated(), n as usize);
        for i in (0..n).rev() {
            expected = expected
                .wrapping_mul(31)
                .wrapping_add((f64::from(i) + 0.5).to_bits() >> 24);
        }
    }
    assert_eq!(digest, expected);
    let start = Instant::now();
    drop(rows);
    let release = start.elapsed().as_nanos();
    println!(
        "{max} {grouped} {} {build} {read} {release} {bytes} {digest}",
        widths.len()
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().expect("seed").parse::<u32>().unwrap();
    let layout = args.next().expect("layout");
    assert!(args.next().is_none());
    for max in [4u32, 8, 16, 64, 256] {
        let count = (262144 / (max + 1) / max) * max;
        let mut widths: Vec<_> = (1..=max).cycle().take(count as usize).collect();
        let mut state = seed;
        for i in (1..count).rev() {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            widths.swap(
                i as usize,
                ((u64::from(state) * u64::from(i + 1)) >> 32) as usize,
            );
        }
        for grouped in [false, true] {
            if grouped {
                widths.sort_unstable();
            }
            with_domain(NonZeroU64::MIN, |domain| match layout.as_str() {
                "wide" => measure::<Wide>(domain, &widths, max, grouped),
                "packed" => measure::<Packed>(domain, &widths, max, grouped),
                "mixed" => measure::<Mixed>(domain, &widths, max, grouped),
                _ => panic!("expected wide, packed or mixed"),
            });
        }
    }
}
