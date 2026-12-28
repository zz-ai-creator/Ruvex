//! Dense element groups matching the QuickJS-NG private fast-array driver.
//! The seed restarts at every width. Inputs are finite fractional numbers.
//! Arrays grow normally under a single fixed ceiling, without pre-sizing
//! their element storage or reserving sparse entries or NaN escape owners.
//!
//! Default bytes describe one array's dynamic storage. Lifetime and boundary
//! rows include the entire group and the array owners. QuickJS-NG uses a distinct object, shape, property and root layout.
//! Both exclude the permutation, allocator metadata and runtime setup.
#[path = "../runtime/profile.rs"]
mod profile;
type Array<'d, L> = ruvex_kernel::array::Array<'d, L, profile::Selected>;

use ruvex_kernel::{
    array::Limits,
    identity::{Domain, with_domain},
    value::{Layout, Mixed, Packed, Scalar::Number, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const ELEMENTS: u32 = 131_072;
const WIDTHS: &[u32] = &[4, 16, 63, 128, 257, 1024, 4096, 16385];
const EDGES: &[u32] = &[1, 3, 5, 7, 8, 9, 15, 17, 31, 32, 33, 64, 65, 97, 513, 5003];

fn keys(mut seed: u32, width: u32) -> Vec<u32> {
    let mut result: Vec<_> = (0..width).collect();
    for j in (1..width).rev() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let k = (u64::from(seed) * u64::from(j + 1)) >> 32;
        result.swap(j as usize, k as usize);
    }
    result
}

fn measure<'d, L: Layout<'d>>(domain: &mut Domain<'d>, seed: u32, width: u32, lifetime: bool) {
    let count = (ELEMENTS / width) as usize;
    let order = keys(seed, width);
    let limits = Limits {
        dense: ELEMENTS,
        sparse: 0,
        escapes: 0,
    };
    let start = Instant::now();
    let mut group = Vec::new();
    group.try_reserve_exact(count).unwrap();
    for _ in 0..count {
        group.push(Array::<L>::new(domain, limits).unwrap());
    }
    let create = start.elapsed().as_nanos();

    let start = Instant::now();
    for array in black_box(&mut group) {
        for i in 0..width {
            array.push(Number(f64::from(i) + 0.5)).unwrap();
        }
    }
    let append = start.elapsed().as_nanos();

    let mut sum = 0u64;
    let start = Instant::now();
    for array in black_box(&group) {
        for &key in &order {
            let Some(Number(x)) = array.get(key).unwrap() else {
                panic!("expected a present numeric element");
            };
            sum = sum.wrapping_mul(31).wrapping_add(x.to_bits() >> 24);
        }
    }
    let read = start.elapsed().as_nanos();

    let start = Instant::now();
    for array in black_box(&mut group) {
        for (j, &key) in order.iter().enumerate() {
            array.set(key, Number(j as f64 + 1.5)).unwrap();
        }
    }
    let write = start.elapsed().as_nanos();

    // Verify every overwritten value and the complete layout outside the timers.
    let mut digest = 0u64;
    let elements = group[0].retained_bytes();
    for array in black_box(&group) {
        assert_eq!(array.len(), width);
        assert_eq!(array.populated(), width as usize);
        assert_eq!(array.sparse_len(), 0);
        assert_eq!(array.retained_bytes(), elements);
        for (j, &key) in order.iter().enumerate() {
            assert_eq!(array.get(key).unwrap(), Some(Number(j as f64 + 1.5)));
            digest = digest
                .wrapping_mul(31)
                .wrapping_add(u64::from(key) + j as u64);
        }
    }
    let bytes = group.capacity() * size_of::<Array<'d, L>>() + count * elements;
    let start = Instant::now();
    drop(group);
    let release = start.elapsed().as_nanos();
    if lifetime {
        println!(
            "{width} {count} {create} {append} {read} {write} {release} {bytes} {sum} {digest}"
        );
    } else {
        println!("{width} {count} {append} {read} {write} {elements} {sum} {digest}");
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "array_group SEED [--lifetime|--boundary] [wide|packed|mixed]";
    let mut args = std::env::args().skip(1);
    let seed = args
        .next()
        .ok_or(USAGE)?
        .parse::<u32>()
        .map_err(|_| USAGE)?;
    let mut layout = None;
    let mut mode = None;
    for arg in args {
        match arg.as_str() {
            "--lifetime" | "--boundary" if mode.is_none() => mode = Some(arg),
            "wide" | "packed" | "mixed" if layout.is_none() => layout = Some(arg),
            _ => return Err(USAGE),
        }
    }
    let widths = if mode.as_deref() == Some("--boundary") {
        EDGES
    } else {
        WIDTHS
    };
    let lifetime = mode.is_some();
    for &width in widths {
        with_domain(NonZeroU64::MIN, |domain| match layout.as_deref() {
            None | Some("wide") => measure::<Wide>(domain, seed, width, lifetime),
            Some("packed") => measure::<Packed>(domain, seed, width, lifetime),
            Some("mixed") => measure::<Mixed>(domain, seed, width, lifetime),
            _ => unreachable!(),
        });
    }
    Ok(())
}
