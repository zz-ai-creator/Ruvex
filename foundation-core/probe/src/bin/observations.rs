//! The point and truth rows of the QuickJS-NG 0.18.0 reference driver.
//! Each line reports the operation, unsigned checksum and elapsed nanoseconds.
//! Construction is outside the timers. Flat narrows Latin-1 input, including
//! mode 4, while the reference explicitly allocates a wide string.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    primitive::truth,
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_text::{Flat, Limits};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const PASSES: usize = 128;
type Rows = [(u64, u128); 2];

fn advance(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

fn values<'d>(state: &mut u32, count: usize) -> Vec<Scalar<'d>> {
    (0..count)
        .map(|_| {
            let n = advance(state);
            match (n >> 16) & 7 {
                0 => Scalar::Null,
                1 => Scalar::Undefined,
                2 => Scalar::Bool(false),
                3 => Scalar::Bool(true),
                _ => Scalar::Number(f64::from(n >> 8) + 0.5),
            }
        })
        .collect()
}

fn units(state: &mut u32, count: usize, mode: u8) -> Vec<u16> {
    (0..count)
        .map(|i| {
            let unit = (advance(state) >> 16) as u16;
            match mode {
                4 => unit >> 8,
                5 => 0xd800 + 1024 * (i & 1) as u16 + (unit & 1023),
                6 => 0xd800 + (unit & 1023),
                _ => unit,
            }
        })
        .collect()
}

#[inline(never)]
fn inputs<T: ?Sized>(data: &T) -> &T {
    black_box(data)
}

fn observe<'d, T: ?Sized>(text: Flat, data: &T, read: impl Fn(&T, usize) -> Scalar<'d>) -> Rows {
    let count = text.len();
    let view = text.view();
    let mut points = 0u64;
    let start = Instant::now();
    for _ in 0..PASSES {
        let source = black_box(view);
        // Each index starts a new read, including the low half of a pair.
        for i in 0..count {
            points = points.wrapping_add(u64::from(source.code_point_at(i).unwrap()));
        }
    }
    let point_ns = start.elapsed().as_nanos();
    drop(text);

    let mut total = 0u64;
    let start = Instant::now();
    for _ in 0..PASSES {
        let mut part = 0u64;
        let source = inputs(data);
        for i in 0..count {
            part = part.wrapping_add(u64::from(truth(read(source, i)).unwrap()));
        }
        total = total.wrapping_add(part);
    }
    let truth_ns = start.elapsed().as_nanos();
    [(points, point_ns), (total, truth_ns)]
}

fn column<'d, L: Layout<'d>>(domain: &mut Domain<'d>, text: Flat, data: Vec<Scalar<'d>>) -> Rows {
    let count = data.len();
    let mut column = Column::<L>::new(domain, count, 0, count as u32).unwrap();
    for (i, value) in data.into_iter().enumerate() {
        column.set(i, value).unwrap();
    }
    observe(text, &column, |column, i| column.get(i).unwrap())
}

fn run(mut state: u32, count: usize, mode: u8, layout: &str) -> Rows {
    with_domain(NonZeroU64::MIN, |d| {
        // The second input continues the generator after the scalar sequence.
        let data = values(&mut state, count);
        let raw = units(&mut state, count, mode);
        let limits = Limits {
            max_len: count,
            payload_bytes: count * size_of::<u16>(),
        };
        let text = Flat::from_utf16(&raw, limits).unwrap();
        match layout {
            "scalar" => observe(text, data.as_slice(), |values, i| values[i]),
            "wide" => column::<Wide>(d, text, data),
            "packed" => column::<Packed>(d, text, data),
            "mixed" => column::<Mixed>(d, text, data),
            _ => unreachable!(),
        }
    })
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "observations SEED COUNT MODE [scalar|wide|packed|mixed]";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, count, mode, rest @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u32>().map_err(|_| USAGE)?;
    let count = count.parse::<usize>().map_err(|_| USAGE)?;
    let mode = mode.parse::<u8>().map_err(|_| USAGE)?;
    let layout = rest.first().map_or("scalar", String::as_str);
    if !(1..=1_000_000).contains(&count)
        || mode > 6
        || rest.len() > 1
        || !matches!(layout, "scalar" | "wide" | "packed" | "mixed")
    {
        return Err(USAGE);
    }
    let [(points, point_ns), (total, truth_ns)] = run(seed, count, mode, layout);
    println!("point {points} {point_ns}");
    println!("truth {total} {truth_ns}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_sequence_and_independent_code_unit_positions() {
        // Seed zero starts with a number and null. The next two high words
        // are d1cc and aaf9, forming d9cc def9 in the paired input.
        for layout in ["scalar", "wide", "packed", "mixed"] {
            for (mode, sum) in [
                (0, 0xd1cc + 0xaaf9),
                (4, 0xd1 + 0xaa),
                (5, 0x832f9 + 0xdef9),
                (6, 0xd9cc + 0xdaf9),
            ] {
                let [(points, _), (total, _)] = run(0, 2, mode, layout);
                assert_eq!(points, sum * 128u64);
                assert_eq!(total, 128);
            }
        }
    }
}
