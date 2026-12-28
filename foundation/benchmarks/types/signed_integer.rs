//! Signed integer diagnostics matching the private 32-bit QuickJS-NG driver.
//! The arithmetic group uses subtraction (the C helper negates operand two)
//! and multiplication. Each dimension restarts its generator from the seed.
//! The checksum covers the signed low word in consumption order. The untimed
//! digest covers every result as n + m + 1 sign-extended two's complement words.
//! Use --case=NxM to split costly division runs without changing any passes.
use ruvex_kernel::bigint::Buffers;
use ruvex_kernel::{
    bigint::{BigInt, Limits},
    primitive::Binary,
};
use std::{hint::black_box, time::Instant};

const LIMITS: Limits = Limits {
    words: 256,
    work: 2_000_000,
};
const BATCH: usize = 64;
const SIZES: [(usize, usize); 24] = [
    (1, 1),
    (2, 2),
    (4, 4),
    (8, 8),
    (16, 16),
    (32, 32),
    (64, 64),
    (128, 128),
    (16, 1),
    (64, 3),
    (128, 16),
    (3, 64),
    (3, 2),
    (7, 3),
    (13, 6),
    (15, 14),
    (17, 2),
    (23, 7),
    (31, 16),
    (47, 5),
    (63, 31),
    (96, 17),
    (127, 65),
    (128, 127),
];

// Independent coverage around word boundaries. Keep the cross-engine cases fixed.
const SHIFT_GRID: [(usize, usize); 112] = {
    let widths = [1, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 17, 31, 65];
    let counts = [31, 32, 33, 63, 64, 65, 96, 128];
    let mut cases = [(0, 0); 112];
    let mut i = 0;
    while i < cases.len() {
        cases[i] = (widths[i / counts.len()], counts[i % counts.len()]);
        i += 1;
    }
    cases
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Arithmetic,
    Logic,
    Shifts,
    Division,
}

struct Config {
    seed: u32,
    signs: Option<u8>,
    spare_words: Option<usize>,
    spare_slots: Option<usize>,
    group: Group,
    shift_grid: bool,
    logic_grid: bool,
    swap: bool,
    destination: bool,
    slot: bool,
    words: bool,
    live: usize,
    retain: usize,
    scatter: bool,
    duration: usize,
    case: Option<(usize, usize)>,
}

impl Config {
    fn parse() -> Option<Self> {
        let mut args = std::env::args().skip(1);
        let mut cfg = Self {
            seed: args.next()?.parse().ok()?,
            signs: None,
            spare_words: None,
            spare_slots: None,
            group: Group::Arithmetic,
            shift_grid: false,
            logic_grid: false,
            swap: false,
            destination: false,
            slot: false,
            words: false,
            live: 0,
            retain: 0,
            scatter: false,
            duration: 1,
            case: None,
        };
        for arg in args {
            match arg.as_str() {
                "--logic-grid" if cfg.group == Group::Arithmetic => {
                    cfg.group = Group::Logic;
                    cfg.logic_grid = true;
                }
                "--swap" if !cfg.swap => cfg.swap = true,
                "--logic" if cfg.group == Group::Arithmetic => cfg.group = Group::Logic,
                "--shift-grid" if cfg.group == Group::Arithmetic => {
                    cfg.group = Group::Shifts;
                    cfg.shift_grid = true;
                }
                "--shifts" if cfg.group == Group::Arithmetic => cfg.group = Group::Shifts,
                "--division" if cfg.group == Group::Arithmetic => cfg.group = Group::Division,
                "--slot" if !cfg.slot => cfg.slot = true,
                "--destination" if !cfg.destination => cfg.destination = true,
                "--words" => cfg.words = true,
                "--scatter" => cfg.scatter = true,
                _ => {
                    let (name, value) = arg.split_once('=')?;
                    match name {
                        "--spare-slots" if cfg.spare_slots.is_none() => {
                            cfg.spare_slots = Some(match value {
                                "16" => 16,
                                "64" => 64,
                                _ => return None,
                            });
                        }
                        "--spare-words" if cfg.spare_words.is_none() => {
                            cfg.spare_words = Some(value.parse().ok()?);
                        }
                        "--live" => {
                            cfg.live = value.parse().ok()?;
                            if !(1..=BATCH).contains(&cfg.live) || !BATCH.is_multiple_of(cfg.live) {
                                return None;
                            }
                        }
                        "--signs" if cfg.signs.is_none() => {
                            cfg.signs = Some(match value {
                                "++" => 0,
                                "-+" => 1,
                                "+-" => 2,
                                "--" => 3,
                                _ => return None,
                            });
                        }
                        "--retain" => cfg.retain = value.parse().ok()?,
                        "--duration" => cfg.duration = value.parse().ok()?,
                        "--case" => {
                            let (n, m) = value.split_once('x')?;
                            cfg.case = Some((n.parse().ok()?, m.parse().ok()?));
                        }
                        _ => return None,
                    }
                }
            }
        }
        if (cfg.slot && (cfg.destination || cfg.live != 0 || cfg.spare_words.is_some()))
            || (cfg.destination && cfg.spare_words.is_some())
            || (cfg.spare_slots.is_some() && cfg.spare_words.is_none())
            || (cfg.signs.is_some() && cfg.group != Group::Logic)
            || (cfg.swap && !cfg.logic_grid)
            || cfg.retain > cfg.live
            || !(1..=256).contains(&cfg.duration)
            || (cfg.live == 0 && (cfg.scatter || cfg.duration > 1))
            || (cfg.live != 0 && (cfg.words || cfg.group == Group::Division))
            || (cfg.words && cfg.group == Group::Arithmetic)
            || cfg.case.is_some_and(|pair| !cfg.sizes().contains(&pair))
        {
            return None;
        }
        Some(cfg)
    }

    fn sizes(&self) -> &'static [(usize, usize)] {
        if self.shift_grid {
            &SHIFT_GRID
        } else if self.group == Group::Division || self.logic_grid {
            &SIZES
        } else {
            &SIZES[..12]
        }
    }

    fn order(&self) -> [usize; BATCH] {
        let mut order = std::array::from_fn(|i| i);
        if self.scatter {
            let mut state = self.seed;
            for i in (1..self.live).rev() {
                let j = (u64::from(advance(&mut state)) * (i as u64 + 1)) >> 32;
                order.swap(i, j as usize);
            }
        }
        order
    }
}

fn advance(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

fn input(state: &mut u32, width: usize, negative: bool) -> BigInt {
    let mut digits = [0u32; 128];
    let words = &mut digits[..width];
    words.fill_with(|| advance(state));
    words[width - 1] = (words[width - 1] & 0x1fff_ffff) | 0x2000_0000;
    BigInt::from_words(negative, words, LIMITS).unwrap()
}

fn fold(sum: u64, word: u32) -> u64 {
    sum.wrapping_mul(31).wrapping_add(u64::from(word))
}

fn consume(sum: u64, value: &BigInt) -> u64 {
    let low = value.words().first().copied().unwrap_or(0);
    fold(
        sum,
        if value.is_negative() {
            low.wrapping_neg()
        } else {
            low
        },
    )
}

fn verify(value: &BigInt, len: usize, mut digest: u64, print: bool) -> u64 {
    let mut carry = value.is_negative();
    for i in 0..len {
        let magnitude = value.words().get(i).copied().unwrap_or(0);
        let mut word = magnitude;
        if value.is_negative() {
            (word, carry) = (!magnitude).overflowing_add(u32::from(carry));
        }
        if print {
            print!("{word:08x}");
        }
        digest = fold(digest, word);
    }
    digest
}

fn measure<const N: usize>(cfg: &Config, n: usize, m: usize) {
    let budget = cfg.spare_words.unwrap_or(0);
    let mut seed = cfg.seed;
    let inputs: [(BigInt, BigInt); BATCH] = std::array::from_fn(|i| {
        let signs = cfg.signs.unwrap_or(i as u8);
        let pair = (
            input(&mut seed, n, signs & 1 != 0),
            input(&mut seed, m, signs & 2 != 0),
        );
        if cfg.swap { (pair.1, pair.0) } else { pair }
    });
    // Keep the generated dimensions in output so paired rows align.
    let count = BigInt::from_i64(m as i64);
    let order = cfg.order();
    let ops = if cfg.group == Group::Logic { 4 } else { 2 };
    for code in 0..ops {
        let passes = match (cfg.group, code) {
            (Group::Division, _) => (8192 / (n * m)).clamp(8, 256),
            (Group::Arithmetic, 1) => (8192 / (n * m)).max(2),
            _ => 256,
        };
        let apply = |(x, y): &(BigInt, BigInt), pool: &mut Buffers<N>| {
            let (op, rhs) = match cfg.group {
                Group::Arithmetic => ([Binary::Subtract, Binary::Multiply][code], y),
                Group::Shifts => ([Binary::Left, Binary::Right][code], &count),
                Group::Division => ([Binary::Divide, Binary::Remainder][code], y),
                Group::Logic if code == 3 => {
                    return if N == 0 {
                        x.unary(ruvex_kernel::primitive::Unary::BitNot, LIMITS)
                    } else {
                        x.unary_in(ruvex_kernel::primitive::Unary::BitNot, LIMITS, pool)
                    }
                    .unwrap();
                }
                Group::Logic => ([Binary::And, Binary::Or, Binary::Xor][code], y),
            };
            if N == 0 {
                x.binary(op, rhs, LIMITS)
            } else {
                x.binary_in(op, rhs, LIMITS, pool)
            }
            .unwrap()
        };
        let calculate = |pair: &(BigInt, BigInt),
                         slot: &mut ruvex_kernel::bigint::Destination<4>| {
            let (x, y) = pair;
            match cfg.group {
                Group::Logic if code == 3 => {
                    slot.unary(ruvex_kernel::primitive::Unary::BitNot, x, LIMITS)
                }
                Group::Logic => {
                    slot.binary([Binary::And, Binary::Or, Binary::Xor][code], x, y, LIMITS)
                }
                Group::Shifts => {
                    slot.binary([Binary::Left, Binary::Right][code], x, &count, LIMITS)
                }
                Group::Arithmetic => {
                    slot.binary([Binary::Subtract, Binary::Multiply][code], x, y, LIMITS)
                }
                Group::Division => {
                    slot.binary([Binary::Divide, Binary::Remainder][code], x, y, LIMITS)
                }
            }
            .unwrap();
        };
        let reuse = cfg.destination;
        let write = |(x, y): &(BigInt, BigInt),
                     dst: &mut BigInt,
                     spare: &mut Buffers<4>,
                     other: &mut BigInt| {
            if cfg.group == Group::Division {
                if code == 0 {
                    x.div_rem_into(y, dst, other, LIMITS)
                } else {
                    x.div_rem_into(y, other, dst, LIMITS)
                }
            } else if cfg.group == Group::Arithmetic {
                use ruvex_kernel::bigint::Arithmetic::*;
                x.arithmetic_into([Subtract, Multiply][code], y, dst, spare, LIMITS)
            } else if cfg.group == Group::Shifts {
                x.shift_into(&count, code == 0, dst, LIMITS)
            } else if code == 3 {
                x.complement_into(dst, LIMITS)
            } else {
                use ruvex_kernel::bigint::Logic::*;
                x.logic_into([And, Or, Xor][code], y, dst, spare, LIMITS)
            }
            .unwrap();
        };
        let mut digest = 0;
        {
            let mut validation = Buffers::new(budget);
            let mut dst = BigInt::from_i64(0);
            let mut other = BigInt::from_i64(0);
            let mut spare = Buffers::new(1024);
            let mut slot = ruvex_kernel::bigint::Destination::<4>::new(1024);
            for pair in &inputs {
                if cfg.slot {
                    calculate(pair, &mut slot);
                    digest = verify(slot.current(), n + m + 1, digest, cfg.words);
                    continue;
                }
                if reuse {
                    write(pair, &mut dst, &mut spare, &mut other);
                    digest = verify(&dst, n + m + 1, digest, cfg.words);
                    continue;
                }
                let value = apply(pair, &mut validation);
                digest = verify(&value, n + m + 1, digest, cfg.words);
                validation.recycle(value);
            }
        }
        if cfg.words {
            println!();
            continue;
        }
        let mut sum = 0;
        let mut batch: [Option<BigInt>; BATCH] = std::array::from_fn(|_| None);
        let mut saved = Vec::with_capacity(cfg.retain);
        let (mut renewals, mut remaining) = (0, 0);
        let start = Instant::now();
        let mut pool = Buffers::new(budget);
        let mut dst = BigInt::from_i64(0);
        let mut other = BigInt::from_i64(0);
        let mut spare = Buffers::new(1024);
        if cfg.slot {
            let mut slot = ruvex_kernel::bigint::Destination::<4>::new(1024);
            for _ in 0..passes {
                for pair in black_box(&inputs) {
                    calculate(pair, &mut slot);
                    sum = consume(sum, slot.current());
                }
            }
        } else if reuse && cfg.live != 0 {
            // One independent result per active slot. Retained values move
            // out of the write set until their full lifetime has elapsed.
            let mut active: Vec<_> = (0..cfg.live).map(|_| BigInt::from_i64(0)).collect();
            for _ in 0..passes {
                for chunk in black_box(&inputs).chunks_exact(cfg.live) {
                    for (dst, pair) in active.iter_mut().zip(chunk) {
                        write(pair, dst, &mut spare, &mut other);
                    }
                    let renew = remaining == 0;
                    let mut pending = &order[..cfg.live];
                    if renew {
                        renewals += 1;
                        remaining = cfg.duration;
                        for value in &saved {
                            sum = consume(sum, value);
                        }
                        saved.resize_with(cfg.retain, || BigInt::from_i64(0));
                        let (retain, rest) = pending.split_at(cfg.retain);
                        for (&index, retired) in retain.iter().zip(&mut saved) {
                            let value = &mut active[index];
                            sum = consume(sum, value);
                            core::mem::swap(value, retired);
                        }
                        pending = rest;
                    }
                    remaining -= 1;
                    for &index in pending {
                        sum = consume(sum, &active[index]);
                    }
                }
            }
        } else {
            for _ in 0..passes {
                let data = black_box(&inputs);
                if reuse {
                    for pair in data {
                        write(pair, &mut dst, &mut spare, &mut other);
                        sum = consume(sum, &dst);
                    }
                    continue;
                }
                if cfg.live == 0 {
                    for pair in data {
                        let value = apply(pair, &mut pool);
                        sum = consume(sum, &value);
                        pool.recycle(value);
                    }
                    continue;
                }
                for chunk in data.chunks_exact(cfg.live) {
                    for (slot, pair) in batch.iter_mut().zip(chunk) {
                        *slot = Some(apply(pair, &mut pool));
                    }
                    let renew = remaining == 0;
                    if renew {
                        renewals += 1;
                        remaining = cfg.duration;
                        for value in saved.drain(..) {
                            sum = consume(sum, &value);
                            pool.recycle(value);
                        }
                    }
                    remaining -= 1;
                    for (i, &index) in order[..cfg.live].iter().enumerate() {
                        let value = batch[index].take().unwrap();
                        sum = consume(sum, &value);
                        if renew && i < cfg.retain {
                            saved.push(value);
                        } else {
                            pool.recycle(value);
                        }
                    }
                }
            }
        }
        for value in saved.drain(..) {
            sum = consume(sum, &value);
        }
        drop(other);
        drop(dst);
        drop(spare);
        drop(pool);
        let ns = start.elapsed().as_nanos();
        if cfg.duration > 1 {
            print!("{} {renewals} ", cfg.duration);
        }
        if cfg.scatter {
            print!("scatter ");
        }
        if cfg.retain != 0 {
            print!("{} ", cfg.retain);
        }
        if cfg.live != 0 {
            print!("{} ", cfg.live);
        }
        println!("{n} {m} {code} {passes} {ns} {sum} {digest}");
    }
    if std::env::var_os("FOUNDATION_ALLOCATION_CONTROL").is_some() {
        // Run after every measured operation so the control cannot warm up
        // the allocator for a following timed case in this process.
        for words in [n, m, n] {
            let start = Instant::now();
            for _ in 0..BATCH * 256 {
                let mut buffer = Vec::<u32>::new();
                buffer
                    .try_reserve_exact(black_box(words))
                    .expect("control allocation failed");
                drop(black_box(buffer));
            }
            let ns = start.elapsed().as_nanos();
            eprintln!("reserve_u32 {words} {} {ns}", BATCH * 256);
        }
    }
}

fn main() -> Result<(), &'static str> {
    let cfg = Config::parse().ok_or(
        "signed_integer SEED [--logic|--logic-grid [--swap]|--shifts|--shift-grid|--division] [--signs=++|-+|+-|--] [--words] [--live=N [--retain=N] [--scatter] [--duration=N]] [--case=NxM] [--spare-words=N [--spare-slots=16|64]|--destination|--slot]"
    )?;
    let control = std::env::var_os("FOUNDATION_ALLOCATION_CONTROL").is_some();
    if control && cfg.case.is_none() {
        return Err("allocation control requires --case=NxM");
    }
    for &(n, m) in cfg.sizes() {
        if cfg.case.is_none_or(|size| size == (n, m)) {
            if cfg.spare_slots == Some(64) {
                measure::<64>(&cfg, n, m);
            } else if cfg.spare_words.is_some() {
                measure::<16>(&cfg, n, m);
            } else {
                measure::<0>(&cfg, n, m);
            }
        }
    }
    Ok(())
}
