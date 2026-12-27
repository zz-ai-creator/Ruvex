//! Checked register operations on two equally sized, independent input banks.
//! Each repetition visits A then B in the same shuffled order. Each record
//! loads three numbers, runs four dependent binary operations, stores both
//! the untouched raw number and the result, then reads and hashes both.
//! An XOR converts NaNs to zero before arithmetic, so only the raw copy
//! requires NaN payload preservation. Matched inline and conflicting NaNs
//! occupy the same positions and differ only in their high sixteen bits.
//!
//! CSV columns (no header)
//! name,arm,records_per_pair,reps,retained,checksum,elapsed_ns,
//! cell_bytes,register_bytes,spare_bytes,escape_bytes,order_bytes,
//! live_escapes,nans_per_pair,loads_per_pair,ops_per_pair,stores_per_pair,
//! readbacks_per_pair,seed
//!
//! elapsed_ns is wall time for all measured pairs, excluding two warmups,
//! construction and independent verification. Retained dynamic capacity is
//! the sum of the five byte columns. It excludes inline metadata, stack
//! locals, code and allocator overhead. This probe does no VM or root scan
//! work inside the timer. The optional final `decoded` argument selects
//! the reference route through two fully materialized scalar values. The
//! default route projects Number operands inside the column.
use foundation_probe::next;
use ruvex_kernel::{
    identity::{Domain, with_domain},
    primitive::Binary,
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const INPUTS: usize = 3;
const OUTPUTS: usize = 2;
const REGISTERS: usize = 4;
const CHAIN: [(Binary, usize, usize); 4] = [
    (Binary::Xor, 2, 1),
    (Binary::Multiply, 3, 0),
    (Binary::Subtract, 3, 1),
    (Binary::Add, 3, 0),
];

#[derive(Clone, Copy)]
struct Pattern {
    name: &'static str,
    stride: usize,
    conflict: bool,
}

impl Pattern {
    const fn new(name: &'static str, stride: usize, conflict: bool) -> Self {
        Self {
            name,
            stride,
            conflict,
        }
    }
}

const PATTERNS: [Pattern; 5] = [
    Pattern::new("finite", 0, false),
    Pattern::new("inline-64", 64, false),
    Pattern::new("conflict-64", 64, true),
    Pattern::new("inline-4", 4, false),
    Pattern::new("conflict-4", 4, true),
];

struct Fixture {
    seed: u64,
    pattern: Pattern,
    order: Vec<usize>,
}

impl Fixture {
    fn new(seed: u64, pattern: Pattern, n: usize) -> Self {
        let mut state = seed;
        let mut order: Vec<_> = (0..n).collect();
        for i in (1..n).rev() {
            let j = (next(&mut state) % (i + 1) as u64) as usize;
            order.swap(i, j);
        }
        Self {
            seed,
            pattern,
            order,
        }
    }

    fn nans(&self) -> usize {
        match self.pattern.stride {
            0 => 0,
            stride => self.order.len().div_ceil(stride),
        }
    }

    // Reconstruct each row by index for verification without a shadow column.
    fn row(&self, bank: usize, index: usize) -> [f64; INPUTS] {
        let mut state = self.seed ^ (index as u64).wrapping_mul(0xd134_2543_de82_ef95);
        let payload = next(&mut state) & 0x0000_ffff_ffff_ffff;
        let stride = self.pattern.stride;
        let raw = if stride != 0 && index.is_multiple_of(stride) {
            let prefix = if self.pattern.conflict {
                0xfff9 + (index / stride % 7) as u64
            } else {
                0xfff8
            };
            f64::from_bits((prefix << 48) | (payload ^ bank as u64))
        } else if index == 1 {
            if bank == 0 { -0.0 } else { 0.0 }
        } else {
            let finite = f64::from(payload as i32) / 128.0;
            if bank == 0 { finite } else { -finite }
        };
        state ^= (bank as u64).wrapping_mul(0xa076_1d64_78bd_642f);
        let x = f64::from(next(&mut state) as i16) / 256.0;
        let y = f64::from(next(&mut state) as i16) / 128.0;
        [x, y, raw]
    }

    fn fill<'d, L: Layout<'d>>(&self, c: &mut Column<'d, L>) {
        let n = self.order.len();
        for bank in 0..2 {
            for i in 0..n {
                let start = (bank * n + i) * INPUTS;
                for (j, x) in self.row(bank, i).into_iter().enumerate() {
                    c.set(start + j, Scalar::Number(x)).unwrap();
                }
            }
        }
    }
}

fn bits(value: Scalar<'_>) -> u64 {
    let Scalar::Number(x) = value else {
        panic!("expected a number")
    };
    x.to_bits()
}

fn mix(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(17) ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn pass<'d, L: Layout<'d>, const DECODED: bool>(
    c: &mut Column<'d, L>,
    order: &[usize],
    bank: usize,
) -> u64 {
    let c = black_box(c);
    let order = black_box(order);
    let steps = black_box(CHAIN.as_slice());
    let n = order.len();
    let mut hash = 0;
    for (i, &index) in order.iter().enumerate() {
        let src = (bank * n + index) * INPUTS;
        for reg in 0..INPUTS {
            c.load(reg, src + reg).unwrap();
        }
        for &(op, left, right) in steps {
            if DECODED {
                let x = c.register(left).unwrap();
                let y = c.register(right).unwrap();
                let result = op.checked(x, y).unwrap();
                c.set_register(3, Scalar::Number(result)).unwrap();
            } else {
                c.binary(3, op, left, right).unwrap();
            }
        }
        let dst = 2 * n * INPUTS + i * OUTPUTS;
        c.store(dst, 2).unwrap();
        c.store(dst + 1, 3).unwrap();
        let observed = black_box(&*c);
        hash = mix(hash, bits(observed.get(dst).unwrap()));
        hash = mix(hash, bits(observed.get(dst + 1).unwrap()));
    }
    hash
}

// All finite operands fit in i32 after truncation. Rust's NaN-to-i32 cast
// yields zero. This oracle does not share any kernel operator implementation.
fn expected([x, y, raw]: [f64; INPUTS]) -> [f64; REGISTERS] {
    let converted = f64::from((raw as i32) ^ (y as i32));
    [x, y, raw, converted * x - y + x]
}

fn verify<'d, L: Layout<'d>>(c: &Column<'d, L>, f: &Fixture, bank: usize) -> u64 {
    let n = f.order.len();
    for source in 0..2 {
        for i in 0..n {
            let src = (source * n + i) * INPUTS;
            for (j, value) in f.row(source, i).into_iter().enumerate() {
                assert_eq!(bits(c.get(src + j).unwrap()), value.to_bits());
            }
        }
    }
    let mut hash = 0;
    for (i, &index) in f.order.iter().enumerate() {
        let registers = expected(f.row(bank, index));
        let dst = 2 * n * INPUTS + i * OUTPUTS;
        for (j, &value) in registers[2..].iter().enumerate() {
            assert_eq!(bits(c.get(dst + j).unwrap()), value.to_bits());
            hash = mix(hash, value.to_bits());
        }
        if i + 1 == n {
            for (reg, value) in registers.into_iter().enumerate() {
                assert_eq!(bits(c.register(reg).unwrap()), value.to_bits());
            }
        }
    }
    assert_eq!(
        c.visit_roots(|_| panic!("unexpected reference")).unwrap(),
        0
    );
    hash
}

fn check<'d, L: Layout<'d>, const DECODED: bool>(c: &mut Column<'d, L>, f: &Fixture) -> [u64; 2] {
    let mut hashes = [0; 2];
    for (bank, poison) in [(0, true), (1, true), (0, false), (1, false)] {
        if poison {
            for dst in 2 * f.order.len() * INPUTS..c.len() {
                c.set(dst, Scalar::Null).unwrap();
            }
            for reg in 0..REGISTERS {
                c.set_register(reg, Scalar::Null).unwrap();
            }
        }
        let actual = pass::<L, DECODED>(c, &f.order, bank);
        let oracle = verify(c, f, bank);
        assert_eq!(actual, oracle);
        if poison {
            hashes[bank] = oracle;
        } else {
            assert_eq!(hashes[bank], oracle);
        }
    }
    hashes
}

fn run<'d, L: Layout<'d>, const DECODED: bool>(domain: &mut Domain<'d>, arm: &str, f: &Fixture) {
    let n = f.order.len();
    let records = 2 * n;
    let slots = n * (2 * INPUTS + OUTPUTS);
    let mut c = Column::<L>::new(domain, slots, REGISTERS, (3 * n) as u32).unwrap();
    let base = c.retained_bytes();
    f.fill(&mut c);
    let hashes = check::<L, DECODED>(&mut c, f);
    let live = if f.pattern.conflict {
        let banks = match arm {
            "wide" => 0,
            "packed" => 2,
            "mixed" => 3,
            _ => unreachable!(),
        };
        banks * f.nans()
    } else {
        0
    };
    assert_eq!(c.escapes(), live);
    let capacity = c.retained_bytes();
    let reps = (16_384 / n).max(2);
    // At most one renewal of each independent destination per pass. Include
    // all eight checks and both warmup pairs, even for a one-record column.
    assert!(8 + 2 * (reps + 2) < u16::MAX as usize);
    let mut pair = || {
        [
            pass::<L, DECODED>(&mut c, &f.order, 0),
            pass::<L, DECODED>(&mut c, &f.order, 1),
        ]
    };
    for _ in 0..2 {
        assert_eq!(black_box(pair()), hashes);
    }
    let mut mismatch = 0;
    let start = Instant::now();
    for _ in 0..reps {
        let [a, b] = black_box(pair());
        mismatch |= (a ^ hashes[0]) | (b ^ hashes[1]);
    }
    let elapsed = start.elapsed().as_nanos();
    assert_eq!(mismatch, 0);
    assert_eq!(verify(&c, f, 1), hashes[1]);
    assert_eq!(c.escapes(), live);
    assert_eq!(check::<L, DECODED>(&mut c, f), hashes);
    assert_eq!(c.retained_bytes(), capacity);
    assert!(!c.refresh_escapes(domain).unwrap());

    let cells = slots * size_of::<L::Cell>();
    let registers = REGISTERS * size_of::<L::Register>();
    let spare = base - cells - registers;
    let escapes = capacity - base;
    let order = f.order.capacity() * size_of::<usize>();
    let retained = capacity + order;
    let checksum = mix(hashes[0], hashes[1]);
    let name = f.pattern.name;
    println!(
        "transfers/{n}/{name},{arm},{records},{reps},{retained},{checksum},{elapsed},\
         {cells},{registers},{spare},{escapes},{order},{live},{},{},{},{},{},{}",
        2 * f.nans(),
        records * INPUTS,
        records * CHAIN.len(),
        records * OUTPUTS,
        records * OUTPUTS,
        f.seed,
    );
}

fn compare<'d, L: Layout<'d>>(domain: &mut Domain<'d>, arm: &str, f: &Fixture, decoded: bool) {
    if decoded {
        run::<L, true>(domain, arm, f);
    } else {
        run::<L, false>(domain, arm, f);
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "transfers SEED wide|packed|mixed [RECORDS [decoded]]";
    let mut args = std::env::args().skip(1);
    let seed = args
        .next()
        .ok_or(USAGE)?
        .parse::<u64>()
        .map_err(|_| USAGE)?;
    let arm = args.next().ok_or(USAGE)?;
    let n = args
        .next()
        .map_or(Ok(2048), |s| s.parse::<usize>())
        .map_err(|_| USAGE)?;
    let decoded = match args.next().as_deref() {
        None => false,
        Some("decoded") => true,
        _ => return Err(USAGE),
    };
    if !(1..=262_144).contains(&n)
        || args.next().is_some()
        || !matches!(arm.as_str(), "wide" | "packed" | "mixed")
    {
        return Err(USAGE);
    }
    for pattern in PATTERNS {
        let f = Fixture::new(seed, pattern, n);
        with_domain(NonZeroU64::MIN, |d| match arm.as_str() {
            "wide" => compare::<Wide>(d, &arm, &f, decoded),
            "packed" => compare::<Packed>(d, &arm, &f, decoded),
            "mixed" => compare::<Mixed>(d, &arm, &f, decoded),
            _ => unreachable!(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate<'d, L: Layout<'d>>(d: &mut Domain<'d>, f: &Fixture) -> [u64; 2] {
        let n = f.order.len();
        let slots = n * (2 * INPUTS + OUTPUTS);
        let mut c = Column::<L>::new(d, slots, REGISTERS, (3 * n) as u32).unwrap();
        f.fill(&mut c);
        let hashes = check::<L, true>(&mut c, f);
        assert_eq!(hashes, check::<L, false>(&mut c, f));
        for reg in 0..REGISTERS {
            c.set_register(reg, Scalar::Undefined).unwrap();
        }
        for i in 0..slots {
            c.set(i, Scalar::Undefined).unwrap();
        }
        assert_eq!(c.escapes(), 0);
        hashes
    }

    #[test]
    fn all_layouts_match_on_singletons_and_partial_strides() {
        with_domain(NonZeroU64::MIN, |d| {
            for n in [1, 67] {
                for pattern in PATTERNS {
                    let f = Fixture::new(u64::MAX, pattern, n);
                    let wide = validate::<Wide>(d, &f);
                    assert_eq!(validate::<Packed>(d, &f), wide);
                    assert_eq!(validate::<Mixed>(d, &f), wide);
                }
            }
        });
    }

    #[test]
    fn matched_pressure_changes_only_nan_tags_and_preserves_zero_signs() {
        for [inline, conflict] in [[PATTERNS[1], PATTERNS[2]], [PATTERNS[3], PATTERNS[4]]] {
            let a = Fixture::new(42, inline, 449);
            let b = Fixture::new(42, conflict, 449);
            assert_eq!(a.order, b.order);
            for bank in 0..2 {
                let mut tags = 0u8;
                for i in 0..a.order.len() {
                    let x = expected(a.row(bank, i)).map(f64::to_bits);
                    let y = expected(b.row(bank, i)).map(f64::to_bits);
                    if i.is_multiple_of(inline.stride) {
                        assert_eq!(x[2] >> 48, 0xfff8);
                        assert_eq!(x[2] << 16, y[2] << 16);
                        tags |= 1 << ((y[2] >> 48) - 0xfff9);
                        assert_eq!([x[0], x[1], x[3]], [y[0], y[1], y[3]]);
                    } else {
                        assert_eq!(x, y);
                    }
                }
                assert_eq!(tags, 0x7f);
                assert_eq!(a.row(bank, 1)[2].is_sign_negative(), bank == 0);
            }
        }
    }
}
