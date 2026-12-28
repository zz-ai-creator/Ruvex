//! Symbol creation, description access and release with the independent
//! QuickJS-NG workload. Arguments are SEED MODE ACCESS INDEX. The direct and
//! repeat modes print label, layout, count, samples per pass, total creation,
//! read and release nanoseconds over eight rounds, and one round's checksum.
//! For stream, ticks and phased modes INDEX is the record count.
//!
//! Owner setup and teardown, input generation and verification are untimed.
//! Reads include checked Rust symbol and text handles. QuickJS-NG reads a
//! borrowed atom pointer. Creation takes a fresh UTF-16 input even on registry
//! hits, except in --borrow mode which copies only on a registry miss.
//! Temporary Rust strings remain until the sweep. Release clears roots
//! and collects fresh symbols and text, whereas C releases each value by
//! reference count. Registry entries live until owner teardown. Stream memory
//! is dynamic owner storage above the empty baseline before release, excluding
//! inputs, output roots, allocator metadata and transient scratch.
use ruvex_kernel::{
    bigint,
    identity::{Domain, with_domain},
    object,
    value::{Scalar, Wide},
};
use ruvex_ops::{Limits, Values};
use ruvex_text::{View::Utf16, store::Budget};
use std::{
    hint::{black_box, spin_loop},
    io::Read,
    num::NonZeroU64,
    time::Instant,
};

const READS: usize = 65_536;
const ROUNDS: usize = 8;
const LAYOUTS: [&str; 6] = [
    "anonymous",
    "described",
    "sparse",
    "mixed",
    "registered",
    "repeated",
];

struct Input {
    kind: u32,
    first: u32,
    length: u32,
    units: [u16; 8],
}

fn generated(layout: &str, i: u32) -> Input {
    let absent = layout == "anonymous"
        || (layout == "sparse" && !i.is_multiple_of(16))
        || (layout == "mixed" && i.is_multiple_of(4));
    let shared = matches!(layout, "registered" | "repeated") || (layout == "mixed" && i % 4 == 3);
    let key = if layout == "repeated" { i % 16 } else { i };
    Input {
        kind: if absent {
            0
        } else if shared {
            2
        } else {
            1
        },
        first: key,
        length: if absent || key == 0 { 0 } else { 8 },
        units: [
            key as u16,
            (key >> 16) as u16,
            0,
            0xd800,
            65 + (key as u16 & 15),
            0x4e00,
            0xdc00,
            1,
        ],
    }
}

fn owner<'d>(domain: &mut Domain<'d>, seed: u32) -> Values<'d, Wide> {
    let limits = Limits {
        strings: Budget {
            nodes: 65_536,
            units_per_string: 8,
            payload_bytes: 0,
            atoms: 0,
        },
        symbols: 65_536,
        integers: 0,
        integer: bigint::Limits { words: 0, work: 0 },
        objects: object::Limits {
            objects: 0,
            shapes: 1,
            shape_keys: 0,
            properties: 0,
            escapes: 0,
        },
    };
    Values::new(domain, limits, u64::from(seed)).expect("symbol owner")
}

fn create<'d, const BORROW: bool>(
    v: &mut Values<'d, Wide>,
    input: &[Input],
    out: &mut [Scalar<'d>],
) {
    for (item, slot) in input.iter().zip(out) {
        *slot = if item.kind == 0 {
            v.symbol()
        } else {
            let text = Utf16(&item.units[..item.length as usize]);
            if BORROW && item.kind == 2 {
                *slot = v.symbol_for_view(text).expect("bounded registry input");
                continue;
            }
            let key = v.text.insert(text).expect("bounded UTF-16 input");
            if item.kind == 2 {
                v.symbol_for(key)
            } else {
                v.fresh_symbol(Some(key))
            }
        }
        .expect("bounded symbol creation");
    }
}

#[inline(never)]
fn read<'d>(v: &Values<'d, Wide>, out: &[Scalar<'d>], order: &[u32]) -> u64 {
    let mut sum = 0u64;
    for &i in order {
        let key = v.symbol_description(out[i as usize]).unwrap();
        let mut observed = 0;
        if let Some(id) = key {
            let len = v.text.length(id).unwrap();
            observed = 1 + len as u64;
            if len != 0 {
                observed += u64::from(v.text.get(id, 0).unwrap().unwrap()) << 8;
            }
        }
        sum = sum.wrapping_mul(31).wrapping_add(observed);
    }
    sum
}

fn verify<'d>(
    v: &Values<'d, Wide>,
    input: &[Input],
    out: &[Scalar<'d>],
) -> Result<u64, &'static str> {
    let mut sum = 0u64;
    let mut distinct = 0;
    for (i, item) in input.iter().enumerate() {
        let symbol = out[i];
        let desc = v.symbol_description(symbol).unwrap();
        let key = v.symbol_key_for(symbol).unwrap();
        if (item.kind != 0) != desc.is_some()
            || (item.kind == 2) != key.is_some()
            || (key.is_some() && key != desc)
            || symbol != out[item.first as usize]
        {
            return Err("invalid symbol identity or description");
        }
        distinct += usize::from(item.first as usize == i);
        let len = desc.map_or(0, |id| v.text.length(id).unwrap());
        if len != item.length as usize {
            return Err("invalid description length");
        }
        for word in [item.kind, item.first, len as u32] {
            sum = sum.wrapping_mul(31).wrapping_add(u64::from(word));
        }
        if let Some(id) = desc {
            for j in 0..len {
                let unit = v.text.get(id, j).unwrap().unwrap();
                if unit != item.units[j] {
                    return Err("invalid description unit");
                }
                sum = sum.wrapping_mul(31).wrapping_add(u64::from(unit));
            }
        }
    }
    if v.symbol_count() != distinct {
        return Err("inconsistent distinct symbol count");
    }
    Ok(sum)
}

fn release<'d>(v: &mut Values<'d, Wide>, out: &mut [Scalar<'d>]) {
    out.fill(Scalar::Undefined);
    v.collect_symbols(&[]).unwrap();
    v.collect_text(&[]).unwrap();
    black_box(v);
}

fn advance(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

fn measure<const BORROW: bool>(
    domain: &mut Domain<'_>,
    seed: u32,
    repeat: bool,
    access: &str,
    index: usize,
) -> Result<(), &'static str> {
    let layout = LAYOUTS[index % 6];
    let bits = if index < 6 { 7 } else { 12 };
    let count = 1usize << bits;
    let samples = if access == "--many" { READS } else { count };
    let passes = if repeat { READS / samples } else { 1 };
    let input: Vec<_> = (0..count as u32).map(|i| generated(layout, i)).collect();
    let mut out = vec![Scalar::Undefined; count];
    let mut state = seed;
    let mut order: Vec<_> = (0..READS)
        .map(|_| advance(&mut state) >> (32 - bits))
        .collect();
    if access == "--full" {
        state = seed;
        for (i, entry) in order[..count].iter_mut().enumerate() {
            *entry = i as u32;
        }
        for i in (1..count).rev() {
            let j = (u64::from(advance(&mut state)) * (i as u64 + 1)) >> 32;
            order.swap(i, j as usize);
        }
    }
    let order = &order[..samples];
    let mut checksum = 0;
    let (mut creation, mut reads, mut releases) = (0, 0, 0);
    for round in 0..=ROUNDS {
        let mut v = owner(domain, seed);
        let start = Instant::now();
        create::<BORROW>(&mut v, &input, &mut out);
        let created = Instant::now();
        let mut sum = 0u64;
        for _ in 0..passes {
            sum = sum.wrapping_add(read(&v, &out, black_box(order)));
        }
        let stop = Instant::now();
        verify(&v, &input, &out)?;
        if round == 0 {
            checksum = sum;
        } else if checksum != sum {
            return Err("unstable read checksum");
        }
        let before_release = Instant::now();
        release(&mut v, &mut out);
        let elapsed = before_release.elapsed().as_nanos();
        if round != 0 {
            creation += (created - start).as_nanos();
            reads += (stop - created).as_nanos();
            releases += elapsed;
        }
    }
    let mode = if BORROW {
        "borrow"
    } else if repeat {
        "repeat"
    } else {
        "direct"
    };
    println!("{mode} {layout} {count} {samples} {creation} {reads} {releases} {checksum}");
    Ok(())
}

fn records(n: usize) -> Result<Vec<Input>, &'static str> {
    let mut stdin = std::io::stdin().lock();
    let mut wire = vec![0u8; n * 28];
    stdin.read_exact(&mut wire).map_err(|_| "truncated input")?;
    if stdin.read(&mut [0u8]).map_err(|_| "input error")? != 0 {
        return Err("trailing input");
    }
    let mut inputs = Vec::with_capacity(n);
    for (i, bytes) in wire.chunks_exact(28).enumerate() {
        let word =
            |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let (kind, first, length) = (word(0), word(4), word(8));
        if kind > 2
            || first as usize > i
            || length > 8
            || (kind == 0 && length != 0)
            || (kind != 2 && first as usize != i)
        {
            return Err("invalid stream record");
        }
        inputs.push(Input {
            kind,
            first,
            length,
            units: std::array::from_fn(|j| {
                u16::from_le_bytes([bytes[12 + 2 * j], bytes[13 + 2 * j]])
            }),
        });
    }
    Ok(inputs)
}

fn stream(domain: &mut Domain<'_>, seed: u32, mode: &str, n: usize) -> Result<(), &'static str> {
    let extended = mode != "--stream";
    if n == 0 || n > if extended { 4096 } else { 65_536 } {
        return Err("invalid stream size");
    }
    let input = records(n)?;
    let mut out = vec![Scalar::Undefined; n];
    let windows = if extended { 513 } else { 1 + 3 * ROUNDS };
    let mut ticks = Vec::with_capacity(windows);
    let mut clocks = Vec::with_capacity(windows);
    let mut digest = 0;
    let mut retained = 0;
    let mut state = seed;
    for round in 0..windows {
        let mut v = owner(domain, seed);
        let empty = v.retained_bytes();
        if extended {
            clocks.push(Instant::now().elapsed().as_nanos());
            if mode == "--phased" {
                for _ in 0..(advance(&mut state) >> 27) {
                    spin_loop();
                }
            }
        }
        let start = Instant::now();
        create::<false>(&mut v, &input, &mut out);
        ticks.push(start.elapsed().as_nanos());
        let sum = verify(&v, &input, &out)?;
        let bytes = v.retained_bytes() - empty;
        if round == 0 {
            digest = sum;
            retained = bytes;
        } else if sum != digest || retained != bytes {
            return Err("unstable stream result");
        }
        release(&mut v, &mut out);
    }
    print!("{} {n} {digest} {retained}", &mode[2..]);
    for tick in ticks {
        print!(" {tick}");
    }
    if extended {
        for clock in clocks {
            print!(" {clock}");
        }
        print!(" 0 0");
    }
    println!();
    Ok(())
}

fn main() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, mode, access, index] = args.as_slice() else {
        return Err("expected SEED MODE ACCESS INDEX");
    };
    if !seed
        .bytes()
        .chain(index.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return Err("expected decimal integers");
    }
    let seed = seed.parse::<u32>().map_err(|_| "invalid seed")?;
    let index = index.parse::<u32>().map_err(|_| "invalid index")? as usize;
    with_domain(NonZeroU64::MIN, |d| {
        match (mode.as_str(), access.as_str()) {
            ("--direct" | "--repeat", "--once" | "--full" | "--many") if index < 12 => {
                measure::<false>(d, seed, mode == "--repeat", access, index)
            }
            ("--borrow", "--once" | "--full" | "--many") if index < 12 => {
                measure::<true>(d, seed, false, access, index)
            }
            ("--stream" | "--ticks" | "--phased", "--once") => stream(d, seed, mode, index),
            _ => Err("invalid mode, access or index"),
        }
    })
}
