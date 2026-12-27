//! First and subsequent passes over the same indexed storage. Keep the
//! lookup count constant across working-set sizes, with distinct values
//! per receiver. The initial pass follows the last insertion immediately.
//! The timed walk does not collect telemetry or generate permutations.
use ruvex_kernel::{
    array::{Array, Limits},
    identity::{Domain, with_domain},
    value::{Layout, Mixed, Packed, Scalar::Number, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const ELEMENTS: u32 = 131_072;
const WIDTHS: [u32; 8] = [1, 3, 4, 9, 17, 63, 257, 1024];
const REDUCTION: u32 = 32;

fn dimensions(width: u32, small: bool) -> (usize, u32) {
    let scale = if small { REDUCTION } else { 1 };
    let rows = ELEMENTS / width / REDUCTION * REDUCTION;
    ((rows / scale) as usize, 4 * scale)
}

fn keys(mut seed: u32, width: u32) -> Vec<u32> {
    let mut result: Vec<_> = (0..width).collect();
    for j in (1..width).rev() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let k = (u64::from(seed) * u64::from(j + 1)) >> 32;
        result.swap(j as usize, k as usize);
    }
    result
}

#[inline(never)]
fn walk<'d, L: Layout<'d>>(
    group: &[Array<'d, L>],
    rows: &[u32],
    order: &[u32],
    mut sum: u64,
) -> u64 {
    for &row in rows {
        let array = &group[row as usize];
        for &key in order {
            let Some(Number(x)) = array.get(key).unwrap() else {
                panic!("expected a present numeric element");
            };
            sum = sum.wrapping_mul(31).wrapping_add(x.to_bits() >> 24);
        }
    }
    sum
}
fn measure<'d, L: Layout<'d>>(domain: &mut Domain<'d>, seed: u32, width: u32, mode: u32) {
    let (count, passes) = dimensions(width, mode & 2 != 0);
    let mut rows = if mode & 1 == 1 {
        keys(seed ^ 0xbadc0ffe, count as u32)
    } else {
        (0..count as u32).collect()
    };
    rows.extend_from_within(..);
    let all: Vec<u32> = (0..passes)
        .flat_map(|p| keys(seed.wrapping_add(977 * p), width))
        .collect();
    let w = width as usize;
    let order = &all[..w];
    let limits = Limits {
        dense: ELEMENTS,
        sparse: 0,
        escapes: 0,
    };
    let mut group = Vec::new();
    group.try_reserve_exact(count).unwrap();
    for _ in 0..count {
        group.push(Array::<L>::new(domain, limits).unwrap());
    }

    for (t, array) in black_box(&mut group).iter_mut().enumerate() {
        for i in 0..width {
            array
                .push(Number(f64::from(t as u32 * width + i) + 0.5))
                .unwrap();
        }
    }

    let borrowed = black_box(&group);
    let start = Instant::now();
    let first = walk(borrowed, &rows[..count], order, u64::from(seed));
    let first_ns = start.elapsed().as_nanos();
    let mut sum = first;
    let start = Instant::now();
    for j in 1..passes as usize {
        let r = j % count;
        sum = walk(
            borrowed,
            &rows[r..r + count],
            &all[j * w..(j + 1) * w],
            sum ^ j as u64,
        );
    }
    let rest_ns = start.elapsed().as_nanos();
    for array in black_box(&mut group) {
        for (j, &key) in order.iter().enumerate() {
            array.set(key, Number(j as f64 + 1.5)).unwrap();
        }
    }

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

    println!("{width} {count} {passes} {first_ns} {rest_ns} {first} {sum} {digest}");
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "array_stream SEED MODE [wide|packed|mixed] (MODE 0..3)";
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
    if mode > 3 || args.next().is_some() {
        return Err(USAGE);
    }
    for width in WIDTHS {
        with_domain(NonZeroU64::MIN, |domain| {
            match layout.as_deref() {
                None | Some("wide") => measure::<Wide>(domain, seed, width, mode),
                Some("packed") => measure::<Packed>(domain, seed, width, mode),
                Some("mixed") => measure::<Mixed>(domain, seed, width, mode),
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
    fn matched_counts_and_permutations() {
        for width in WIDTHS {
            let (large, a) = dimensions(width, false);
            let (small, b) = dimensions(width, true);
            assert!(small > 0);
            assert_eq!(large * a as usize, small * b as usize);
            for seed in [0, 1, u32::MAX] {
                let mut permutation = keys(seed, width);
                permutation.sort_unstable();
                assert!(permutation.into_iter().eq(0..width));
            }
        }
    }

    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut group = Vec::new();
        for row in 0..3 {
            let mut a = Array::<L>::new(
                d,
                Limits {
                    dense: 4,
                    sparse: 0,
                    escapes: 0,
                },
            )
            .unwrap();
            for i in 0..3 {
                a.push(Number(f64::from(row * 3 + i) + 0.5)).unwrap();
            }
            group.push(a);
        }
        let mut digest = u64::MAX;
        for x in [7.5_f64, 8.5, 6.5, 1.5, 2.5, 0.5, 4.5, 5.5, 3.5] {
            digest = digest.wrapping_mul(31).wrapping_add(x.to_bits() >> 24);
        }
        assert_eq!(walk(&group, &[2, 0, 1], &[1, 2, 0], u64::MAX), digest);
    }

    #[test]
    fn digest_depends_on_both_orders() {
        with_domain(NonZeroU64::MIN, |d| {
            check::<Wide>(d);
            check::<Mixed>(d);
            check::<Packed>(d);
        });
    }
}
