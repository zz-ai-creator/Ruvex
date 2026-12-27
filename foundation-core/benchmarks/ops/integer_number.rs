//! Numeric conversion rows matching the QuickJS-NG private 32-bit limb driver.
//! Widths share one continuous generator. Each batch has 256 entries and
//! one untimed pass before 128 measured passes. Cycle mode observes the
//! native high word and releases results inside the timed region. Only the
//! full, normalized sign-and-magnitude digest is compared between drivers.
//! The last two fields describe Rust's output slot size and retained payload
//! capacities. C reports pointer size and allocator usable bytes instead.
use ruvex_kernel::bigint::{BigInt, Limits};
use ruvex_ops::compare;
use std::{hint::black_box, time::Instant};

const WIDTHS: [usize; 9] = [1, 2, 3, 4, 8, 16, 32, 33, 64];
const BATCH: usize = 256;
const ROUNDS: usize = 128;
const OPERATIONS: usize = BATCH * ROUNDS;
const LIMITS: Limits = Limits {
    words: 64,
    work: 4096,
};

fn advance(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

fn fold(hash: u64, bits: u64) -> u64 {
    (hash ^ bits)
        .rotate_left(17)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn generate(state: &mut u32, width: usize) -> (Vec<BigInt>, [f64; BATCH]) {
    let mut integers = Vec::with_capacity(BATCH);
    let mut inputs = [0.0; BATCH];
    let mut digits = [0u32; 64];
    let words = &mut digits[..width];
    for (i, input) in inputs.iter_mut().enumerate() {
        words.fill_with(|| advance(state));
        let bit = 4 + i % 26;
        let high = 1u32 << bit;
        words[width - 1] = (words[width - 1] & (high - 1)) | high;
        let negative = i % 2 != 0;
        integers.push(BigInt::from_words(negative, words, LIMITS).unwrap());
        if width <= 32 {
            let exponent = (width - 1) * 32 + bit;
            let bits = (u64::from(advance(state)) << 32) | u64::from(advance(state));
            let mask = ((1u64 << 52) - 1) & (u64::MAX << 52usize.saturating_sub(exponent));
            *input = f64::from_bits(
                (u64::from(negative) << 63) | (((exponent + 1023) as u64) << 52) | (bits & mask),
            );
        }
    }
    (integers, inputs)
}

#[inline(never)]
fn to_numbers(src: &[BigInt], dst: &mut [f64; BATCH]) {
    for (v, n) in src.iter().zip(dst) {
        *n = v.to_f64();
    }
}

#[inline(never)]
fn from_numbers(src: &[f64; BATCH], dst: &mut Vec<BigInt>) {
    for &n in src {
        dst.push(BigInt::from_f64(n, LIMITS).unwrap());
    }
}

fn measure_to(width: usize, values: &[BigInt]) {
    let mut out = [0.0; BATCH];
    let (mut ns, mut digest) = (0, 0);
    for round in 0..=ROUNDS {
        let start = Instant::now();
        to_numbers(black_box(values), &mut out);
        let elapsed = start.elapsed().as_nanos();
        let hash = out.iter().fold(0, |h, n| fold(h, n.to_bits()));
        if round == 0 {
            digest = hash;
        } else {
            assert_eq!(hash, digest);
            ns += elapsed;
        }
    }
    println!("to {width} {ns} {OPERATIONS} {digest} 8 0");
}

fn observe(sum: u32, n: &BigInt) -> u32 {
    let high = n.words().last().copied().unwrap_or(0);
    sum.wrapping_mul(31).wrapping_add(high)
}

fn measure_from(width: usize, inputs: &[f64; BATCH], cycle: bool) {
    let mut results = Vec::with_capacity(BATCH);
    let (mut ns, mut digest, mut expected, mut heap) = (0, 0, 0, 0usize);
    for round in 0..=ROUNDS {
        let start = Instant::now();
        from_numbers(black_box(inputs), &mut results);
        let elapsed = start.elapsed().as_nanos();
        let mut hash = 0;
        for (&input, n) in inputs.iter().zip(results.drain(..)) {
            assert_eq!(n.words().len(), width);
            if round == 0 {
                assert!(compare::number(&n, input).unwrap().is_eq());
                assert_eq!(n.to_f64().to_bits(), input.to_bits());
                expected = observe(expected, &n);
                heap += n.retained_bytes();
            }
            hash = fold(hash, u64::from(n.is_negative()));
            for &word in n.words() {
                hash = fold(hash, u64::from(word));
            }
        }
        if round == 0 {
            digest = hash;
        } else {
            assert_eq!(hash, digest);
            ns += elapsed;
        }
    }
    if cycle {
        ns = 0;
        for round in 0..=ROUNDS {
            let start = Instant::now();
            from_numbers(black_box(inputs), &mut results);
            let sum = results.drain(..).fold(0, |h, n| observe(h, &n));
            let elapsed = start.elapsed().as_nanos();
            assert_eq!(sum, expected);
            if round != 0 {
                ns += elapsed;
            }
        }
    }
    let prefix = if cycle { "cycle " } else { "" };
    println!(
        "{prefix}from {width} {ns} {OPERATIONS} {digest} {} {heap}",
        size_of::<BigInt>()
    );
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "integer_number SEED [--cycle]";
    let mut args = std::env::args().skip(1);
    let mut state = args
        .next()
        .ok_or(USAGE)?
        .parse::<u32>()
        .map_err(|_| USAGE)?;
    let cycle = match args.next().as_deref() {
        None => false,
        Some("--cycle") => true,
        _ => return Err(USAGE),
    };
    if args.next().is_some() {
        return Err(USAGE);
    }
    for width in WIDTHS {
        if cycle && width > 32 {
            break;
        }
        let (values, inputs) = generate(&mut state, width);
        if !cycle {
            measure_to(width, &values);
        }
        if width <= 32 {
            measure_from(width, &inputs, cycle);
        }
    }
    Ok(())
}
