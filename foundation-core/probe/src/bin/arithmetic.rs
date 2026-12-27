//! Four arithmetic rows from the QuickJS-NG primitive reference driver.
//! Each output line contains the operation, wrapping checksum and elapsed ns.
//! Only reads are timed for columns. Register conversion and writeback are
//! separate operations. --reader borrows once outside the timed loops and
//! keeps the point reduction and nullish paths, including fallback on escapes.
//! The primitive control uses precomputed projections.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    numeric::{add_projected, nullish, number},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const PASSES: usize = 128;
const ROWS: [&str; 4] = ["nullish", "add", "pair", "chain"];
type Measurements = [(u64, u128); 4];

fn inputs<'d>(mut seed: u32, count: usize) -> Vec<Scalar<'d>> {
    (0..count)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            match (seed >> 16) & 7 {
                0 => Scalar::Null,
                1 => Scalar::Undefined,
                2 => Scalar::Bool(false),
                3 => Scalar::Bool(true),
                _ => Scalar::Number(f64::from(seed >> 8) + 0.5),
            }
        })
        .collect()
}

fn time<T: ?Sized>(data: &T, pass: impl Fn(&T, u64) -> u64) -> (u64, u128) {
    let mut sum = 0;
    let start = Instant::now();
    for _ in 0..PASSES {
        sum = pass(black_box(data), sum);
    }
    (sum, start.elapsed().as_nanos())
}

fn scan<const FOLD: bool, F: ?Sized, T: ?Sized>(
    count: usize,
    flags: &F,
    count_missing: impl Fn(&F) -> Option<usize>,
    is_nullish: impl Fn(&F, usize) -> bool,
    data: &T,
    read: impl Fn(&T, usize) -> Option<f64>,
    reduce: impl Fn(&T) -> Option<f64>,
) -> Measurements {
    let missing = time(flags, |items, sum| {
        if let Some(n) = count_missing(items) {
            return sum.wrapping_add(n as u64);
        }
        let mut part = 0u64;
        for i in 0..count {
            part += u64::from(is_nullish(items, i));
        }
        sum.wrapping_add(part)
    });
    let single = time(data, |items, sum| {
        let mut part = 0u64;
        for i in 0..count {
            let value = add_projected(read(items, i), Some(1.5));
            part = part.wrapping_add(value.map_or(0, f64::to_bits));
        }
        sum.wrapping_add(part)
    });
    let pair = time(data, |items, mut sum| {
        for i in 1..count {
            let value = add_projected(read(items, i), read(items, i - 1));
            sum = sum.wrapping_add(value.map_or(0, f64::to_bits));
        }
        sum
    });
    // The reference starts at index one even in the dependent scan.
    let chain = time(data, |items, sum| {
        if let Some(acc) = reduce(items) {
            return sum.wrapping_add(acc.to_bits());
        }
        if FOLD {
            let acc =
                ruvex_kernel::numeric::sum_projected(0.25, (1..count).map(|i| read(items, i)));
            return sum.wrapping_add(acc.to_bits());
        }
        let mut acc = 0.25;
        for i in 1..count {
            if let Some(next) = add_projected(Some(acc), read(items, i)) {
                acc = next;
            }
        }
        sum.wrapping_add(acc.to_bits())
    });
    [missing, single, pair, chain]
}

fn columns<
    'd,
    const FOLD: bool,
    const BULK: bool,
    const READER: bool,
    const INDEXED: bool,
    L: Layout<'d>,
>(
    domain: &mut Domain<'d>,
    values: &[Scalar<'d>],
) -> Measurements {
    let n = values.len();
    let mut column = Column::<L>::new(domain, n, 0, n as u32).unwrap();
    for (i, &value) in values.iter().enumerate() {
        column.set(i, value).unwrap();
    }
    if (BULK || READER || INDEXED)
        && let Some(reader) = column.direct_numbers()
    {
        return scan::<FOLD, _, _>(
            n,
            &column,
            |data| BULK.then(|| data.count_nullish(0..n).unwrap()),
            |data, i| data.nullish_at(i).unwrap(),
            &reader,
            |read, i| read(i).unwrap(),
            |read| {
                if INDEXED {
                    Some(ruvex_kernel::numeric::sum_indexed(0.25, 1..n, |i| {
                        read(i).unwrap()
                    }))
                } else {
                    BULK.then(|| black_box(&column).sum_numbers(1..n, 0.25).unwrap())
                }
            },
        );
    }
    scan::<FOLD, _, _>(
        n,
        &column,
        |data| BULK.then(|| data.count_nullish(0..n).unwrap()),
        |data, i| data.nullish_at(i).unwrap(),
        &column,
        |data, i| data.number_at(i).unwrap(),
        |data| {
            if INDEXED {
                Some(ruvex_kernel::numeric::sum_indexed(0.25, 1..n, |i| {
                    data.number_at(i).unwrap()
                }))
            } else {
                BULK.then(|| data.sum_numbers(1..n, 0.25).unwrap())
            }
        },
    )
}

fn measure<'d, const FOLD: bool>(
    domain: &mut Domain<'d>,
    values: &[Scalar<'d>],
    layout: &str,
) -> Measurements {
    let n = values.len();
    match layout {
        "scalar" => scan::<FOLD, _, _>(
            n,
            values,
            |_| None,
            |v, i| nullish(v[i]),
            values,
            |v, i| number(v[i]),
            |_| None,
        ),
        "wide" => columns::<FOLD, false, false, false, Wide>(domain, values),
        "packed" => columns::<FOLD, false, false, false, Packed>(domain, values),
        "mixed" => columns::<FOLD, false, false, false, Mixed>(domain, values),
        "primitive" => {
            let flags: Vec<_> = values.iter().copied().map(nullish).collect();
            let numbers: Vec<_> = values.iter().copied().map(number).collect();
            scan::<FOLD, _, _>(
                n,
                flags.as_slice(),
                |_| None,
                |v, i| v[i],
                numbers.as_slice(),
                |v, i| v[i],
                |_| None,
            )
        }
        _ => unreachable!(),
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "arithmetic SEED COUNT MODE [scalar|primitive|wide|packed|mixed] [--fold|--column|--reader|--indexed]";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, count, mode, rest @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u32>().map_err(|_| USAGE)?;
    let count = count.parse::<usize>().map_err(|_| USAGE)?;
    // Mode changes only the non-arithmetic rows in the reference program.
    let mode = mode.parse::<u8>().map_err(|_| USAGE)?;
    let bulk = rest.last().is_some_and(|x| x == "--column");
    let indexed = rest.last().is_some_and(|x| x == "--indexed");
    let reader = rest.last().is_some_and(|x| x == "--reader");
    let (rest, fold) = if bulk || indexed || reader || rest.last().is_some_and(|x| x == "--fold") {
        (&rest[..rest.len() - 1], true)
    } else {
        (rest, false)
    };
    let layout = rest.first().map_or("scalar", String::as_str);
    if (bulk || indexed || reader) && !matches!(layout, "wide" | "mixed" | "packed") {
        return Err(USAGE);
    }
    if !(1..=1_000_000).contains(&count)
        || mode > 6
        || rest.len() > 1
        || !matches!(layout, "scalar" | "primitive" | "wide" | "packed" | "mixed")
    {
        return Err(USAGE);
    }
    let rows = with_domain(NonZeroU64::MIN, |domain| {
        if bulk {
            let values = inputs(seed, count);
            match layout {
                "wide" => columns::<false, true, false, false, Wide>(domain, &values),
                "packed" => columns::<false, true, false, false, Packed>(domain, &values),
                "mixed" => columns::<false, true, false, false, Mixed>(domain, &values),
                _ => unreachable!(),
            }
        } else if reader {
            let values = inputs(seed, count);
            match layout {
                "wide" => columns::<false, false, true, false, Wide>(domain, &values),
                "packed" => columns::<false, false, true, false, Packed>(domain, &values),
                "mixed" => columns::<false, false, true, false, Mixed>(domain, &values),
                _ => unreachable!(),
            }
        } else if indexed {
            let values = inputs(seed, count);
            match layout {
                "wide" => columns::<false, false, false, true, Wide>(domain, &values),
                "packed" => columns::<false, false, false, true, Packed>(domain, &values),
                "mixed" => columns::<false, false, false, true, Mixed>(domain, &values),
                _ => unreachable!(),
            }
        } else if fold {
            measure::<true>(domain, &inputs(seed, count), layout)
        } else {
            measure::<false>(domain, &inputs(seed, count), layout)
        }
    });
    for (name, (sum, ns)) in ROWS.into_iter().zip(rows) {
        println!("{name} {sum} {ns}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Scalar::*;

    fn checksum(numbers: &[f64]) -> u64 {
        numbers
            .iter()
            .fold(0u64, |sum, x| sum.wrapping_add(x.to_bits()))
            .wrapping_mul(128)
    }

    #[test]
    fn reference_order_and_misses() {
        with_domain(NonZeroU64::MIN, |domain| {
            let values = [
                Number(1.0),
                Number(2.0),
                Number(4.0),
                Null,
                Undefined,
                Bool(false),
                Bool(true),
                Number(8.0),
            ];
            let expected = [
                2 * 128,
                checksum(&[2.5, 3.5, 5.5, 9.5]),
                checksum(&[3.0, 6.0]),
                checksum(&[14.25]),
            ];
            for layout in ["scalar", "primitive", "wide", "packed", "mixed"] {
                let rows = measure::<false>(domain, &values, layout);
                assert_eq!(rows.map(|x| x.0), expected, "{layout}");
                assert_eq!(
                    measure::<true>(domain, &values, layout).map(|x| x.0),
                    expected
                );
            }
        });
    }

    #[test]
    fn bulk_matches_point_access_at_block_boundaries() {
        with_domain(NonZeroU64::MIN, |domain| {
            for n in [1, 2, 15, 16, 17, 31, 32, 33, 34, 65] {
                for fill in [
                    Null,
                    Number(-0.0),
                    Number(1.0e100),
                    Bool(true),
                    Number(f64::from_bits(0xfffa000000000001)),
                ] {
                    let mut values = inputs(193, n);
                    for i in (0..n).step_by(3) {
                        values[i] = fill;
                    }
                    let expected = measure::<false>(domain, &values, "scalar").map(|r| r.0);
                    for actual in [
                        columns::<false, true, false, false, Wide>(domain, &values),
                        columns::<false, true, false, false, Packed>(domain, &values),
                        columns::<false, true, false, false, Mixed>(domain, &values),
                        columns::<false, false, true, false, Wide>(domain, &values),
                        columns::<false, false, true, false, Packed>(domain, &values),
                        columns::<false, false, true, false, Mixed>(domain, &values),
                        columns::<false, false, false, true, Wide>(domain, &values),
                        columns::<false, false, false, true, Packed>(domain, &values),
                        columns::<false, false, false, true, Mixed>(domain, &values),
                    ] {
                        assert_eq!(actual.map(|r| r.0), expected, "length {n}, fill {fill:?}");
                    }
                }
            }
        });
    }

    #[test]
    fn singleton_skips_both_neighbor_scans() {
        with_domain(NonZeroU64::MIN, |domain| {
            let values = inputs(0, 1);
            assert_eq!(values, [Number(f64::from(1013904223u32 >> 8) + 0.5)]);
            let rows = measure::<false>(domain, &values, "scalar");
            assert_eq!(rows[2].0, 0);
            assert_eq!(rows[3].0, checksum(&[0.25]));
        });
    }
}
