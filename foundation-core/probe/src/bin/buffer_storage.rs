//! Indexed buffer diagnostic matching the QuickJS-NG buffer storage driver.
//! Usage: buffer_storage SEED [--lanes] [--sum | --layout RESIDUE]
//!
//! Default rows contain length, width, write ns, read ns, digest and order.
//! Additive rows have the same fields prefixed by "sum". Controlled rows
//! start with "layout", length, width, key and data residues modulo 4096,
//! first write ns, remaining write ns, additive read ns, digest and order.
//!
//! Setup, placement and verification are untimed. C indexes native arrays
//! after checking each key. Default accesses include Number conversion.
//! With --lanes the typed view is borrowed once before timing, then each
//! access uses a checked native lane with the same explicit byte order.
//! Both paths verify against the dynamic Number API. The output schema is
//! identical, so record the mode with the invocation.
use ruvex_kernel::typed::{Buffer, Endian, Kind, Lane, LanesMut, Value, ViewMut};
use std::{hint::black_box, ops::Range, time::Instant};

const ACCESSES: usize = 262_144;
const PERIOD: usize = 4096;
const KINDS: [Kind; 4] = [Kind::Uint8, Kind::Uint16, Kind::Uint32, Kind::Float64];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Ordered,
    Sum,
    Layout(usize),
}

fn parse(args: &[String]) -> Option<(u32, Mode, bool)> {
    let (seed, options) = args.split_first()?;
    let (options, lanes) = match options {
        [flag, rest @ ..] | [rest @ .., flag] if flag == "--lanes" => (rest, true),
        _ => (options, false),
    };
    let mode = match options {
        [] => Mode::Ordered,
        [flag] if flag == "--sum" => Mode::Sum,
        [flag, value] if flag == "--layout" => {
            let residue = value.parse::<usize>().ok()?;
            if residue >= PERIOD || !residue.is_multiple_of(8) {
                return None;
            }
            Mode::Layout(residue)
        }
        _ => return None,
    };
    Some((seed.parse().ok()?, mode, lanes))
}

fn permutation(mut seed: u32, n: usize) -> Vec<u32> {
    let mut keys: Vec<_> = (0..n as u32).collect();
    for end in (1..n).rev() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let index = (u64::from(seed) * (end as u64 + 1)) >> 32;
        keys.swap(end, index as usize);
    }
    keys
}

fn residue<T>(slice: &[T]) -> usize {
    slice.as_ptr().addr() % PERIOD
}

fn offset<T>(slice: &[T], target: usize) -> usize {
    target.wrapping_sub(residue(slice)) % PERIOD
}

trait Access {
    type Item;
    fn write_byte(&mut self, key: u32, value: u8);
    fn load(&self, key: u32) -> Self::Item;
}

impl Access for ViewMut<'_> {
    type Item = f64;

    fn write_byte(&mut self, key: u32, value: u8) {
        self.set(key as usize, Value::Number(f64::from(value)))
            .unwrap();
    }

    fn load(&self, key: u32) -> f64 {
        get(self, key)
    }
}

impl<T: Lane + From<u8>> Access for LanesMut<'_, T> {
    type Item = T;

    fn write_byte(&mut self, key: u32, value: u8) {
        self.set(key as usize, T::from(value)).unwrap();
    }

    fn load(&self, key: u32) -> T {
        self.get(key as usize).unwrap()
    }
}

#[inline(never)]
fn write(data: &mut impl Access, keys: &[u32], passes: Range<usize>) {
    for pass in passes {
        for (j, &key) in black_box(keys).iter().enumerate() {
            let value = ((j as u32 + pass as u32) & 255) as u8;
            data.write_byte(key, value);
        }
    }
}

#[inline]
fn get(data: &ViewMut<'_>, key: u32) -> f64 {
    let Value::Number(n) = data.get(key as usize).unwrap() else {
        panic!("expected a numeric lane");
    };
    n
}

fn integer_digest(n: f64) -> u64 {
    u64::from(n as u32)
}

fn float_digest(n: f64) -> u64 {
    n.to_bits() >> 24
}

#[inline(never)]
fn read<A: Access>(
    data: &A,
    keys: &[u32],
    passes: usize,
    sum: bool,
    digest: impl Fn(A::Item) -> u64,
) -> u64 {
    let mut hash = 0u64;
    for _ in 0..passes {
        let keys = black_box(keys);
        if sum {
            for &key in keys {
                hash = hash.wrapping_add(digest(data.load(key)));
            }
        } else {
            for &key in keys {
                hash = hash.wrapping_mul(31).wrapping_add(digest(data.load(key)));
            }
        }
    }
    hash
}

// Check every final lane, then independently compose each whole-pass
// polynomial to cover the ordered digest as well as the additive one.
fn verify(data: &ViewMut<'_>, keys: &[u32], passes: usize, sum: bool, hash: u64) -> u64 {
    let mut order = 0u64;
    let mut part = 0u64;
    let multiplier = if sum { 1 } else { 31 };
    for (j, &key) in keys.iter().enumerate() {
        order = order.wrapping_mul(0x9e37_79b1).wrapping_add(u64::from(key));
        let expected = ((j + passes - 1) & 255) as u64;
        assert_eq!(get(data, key).to_bits(), (expected as f64).to_bits());
        let digest = if data.kind() == Kind::Float64 {
            (expected as f64).to_bits() >> 24
        } else {
            expected
        };
        part = part.wrapping_mul(multiplier).wrapping_add(digest);
    }
    let factor = multiplier.wrapping_pow(keys.len() as u32);
    let expected = (0..passes).fold(0u64, |h, _| h.wrapping_mul(factor).wrapping_add(part));
    assert_eq!(hash, expected);
    order
}

struct Timings {
    first: u128,
    write_ns: u128,
    read_ns: u128,
    hash: u64,
}

fn timed<A: Access>(
    data: &mut A,
    keys: &[u32],
    mode: Mode,
    digest: impl Fn(A::Item) -> u64,
) -> Timings {
    let controlled = matches!(mode, Mode::Layout(_));
    let passes = ACCESSES / keys.len();
    let first = if controlled {
        let start = Instant::now();
        write(data, keys, 0..1);
        start.elapsed().as_nanos()
    } else {
        0
    };
    let start = Instant::now();
    write(data, keys, usize::from(controlled)..passes);
    let write_ns = start.elapsed().as_nanos();
    let start = Instant::now();
    let hash = read(data, keys, passes, mode != Mode::Ordered, digest);
    let read_ns = start.elapsed().as_nanos();
    Timings {
        first,
        write_ns,
        read_ns,
        hash,
    }
}

fn measure(keys: &[u32], kind: Kind, mode: Mode, lanes: bool) {
    let n = keys.len();
    let width = kind.width();
    let passes = ACCESSES / n;
    let controlled = matches!(mode, Mode::Layout(_));
    let sum = mode != Mode::Ordered;
    let total = n * width + if controlled { PERIOD } else { 0 };
    let mut buffer = Buffer::new(total, total).unwrap();
    let skip = if let Mode::Layout(target) = mode {
        buffer.as_bytes_mut().fill(0xa5);
        offset(black_box(buffer.as_bytes()), target)
    } else {
        0
    };
    // The byte allocation need not promise native u64 alignment. Rebase
    // the borrowed slice at the requested physical residue, then give the
    // typed view a zero logical offset in that slice.
    let bytes = &mut buffer.as_bytes_mut()[skip..skip + n * width];
    let mut data = ViewMut::new(bytes, kind, Endian::Little, 0, n).unwrap();
    if let Mode::Layout(target) = mode {
        assert_eq!(residue(keys), 0);
        assert_eq!(residue(data.as_bytes()), target);
    }
    let Timings {
        first,
        write_ns,
        read_ns,
        hash,
    } = match (lanes, kind) {
        (false, Kind::Float64) => timed(&mut data, keys, mode, float_digest),
        (false, _) => timed(&mut data, keys, mode, integer_digest),
        (true, Kind::Uint8) => timed(&mut data.lanes_mut::<u8>().unwrap(), keys, mode, u64::from),
        (true, Kind::Uint16) => timed(&mut data.lanes_mut::<u16>().unwrap(), keys, mode, u64::from),
        (true, Kind::Uint32) => timed(&mut data.lanes_mut::<u32>().unwrap(), keys, mode, u64::from),
        (true, Kind::Float64) => timed(
            &mut data.lanes_mut::<f64>().unwrap(),
            keys,
            mode,
            float_digest,
        ),
        _ => unreachable!("fixed reference widths"),
    };
    let order = verify(&data, keys, passes, sum, hash);
    match mode {
        Mode::Layout(_) => println!(
            "layout {n} {width} {} {} {first} {write_ns} {read_ns} {hash} {order}",
            residue(keys),
            residue(data.as_bytes())
        ),
        Mode::Ordered | Mode::Sum => {
            let prefix = if sum { "sum " } else { "" };
            println!("{prefix}{n} {width} {write_ns} {read_ns} {hash} {order}");
        }
    }
}

fn main() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (seed, mode, lanes) =
        parse(&args).ok_or("buffer_storage SEED [--lanes] [--sum | --layout RESIDUE]")?;
    for n in [64, 1024, 16_384, 65_536] {
        let input = permutation(seed, n);
        let mut storage;
        let keys = if matches!(mode, Mode::Layout(_)) {
            if n < 16_384 {
                continue;
            }
            storage = vec![0u32; n + PERIOD / size_of::<u32>()];
            let start = offset(&storage, 0) / size_of::<u32>();
            storage[start..start + n].copy_from_slice(&input);
            &storage[start..start + n]
        } else {
            input.as_slice()
        };
        for kind in KINDS {
            measure(keys, kind, mode, lanes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_use_unsigned_seeds_and_eight_byte_residues() {
        let parse_args =
            |s: &str| parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
        assert_eq!(parse_args("0"), Some((0, Mode::Ordered, false)));
        assert_eq!(parse_args("0 --lanes"), Some((0, Mode::Ordered, true)));
        assert_eq!(
            parse_args("4294967295 --sum"),
            Some((u32::MAX, Mode::Sum, false))
        );
        assert_eq!(parse_args("42 --sum --lanes"), Some((42, Mode::Sum, true)));
        assert_eq!(
            parse_args("731 --layout 4088"),
            Some((731, Mode::Layout(4088), false))
        );
        assert_eq!(
            parse_args("731 --lanes --layout 4088"),
            Some((731, Mode::Layout(4088), true))
        );
        for bad in [
            "",
            "-1",
            "1 --layout",
            "1 --layout 7",
            "1 --layout 4096",
            "1 --sum 0",
            "1 --lanes --lanes",
        ] {
            assert_eq!(parse_args(bad), None);
        }
    }

    #[test]
    fn native_and_number_access_produce_identical_bytes_and_digests() {
        fn compare<T: Lane + From<u8>>(kind: Kind, digest: impl Fn(T) -> u64) {
            let keys = permutation(41, 1024);
            let mut a = [0u8; 8192];
            let mut b = [0xa5; 8192];
            let mut dynamic = ViewMut::new(&mut a, kind, Endian::Little, 0, keys.len()).unwrap();
            let mut raw = ViewMut::new(&mut b, kind, Endian::Little, 0, keys.len()).unwrap();
            let mut lanes = raw.lanes_mut::<T>().unwrap();
            write(&mut dynamic, &keys, 0..5);
            write(&mut lanes, &keys, 0..1);
            write(&mut lanes, &keys, 1..5);
            for sum in [true, false] {
                let number = if kind == Kind::Float64 {
                    float_digest
                } else {
                    integer_digest
                };
                let hash = read(&lanes, &keys, 5, sum, &digest);
                assert_eq!(hash, read(&dynamic, &keys, 5, sum, number));
                verify(&dynamic, &keys, 5, sum, hash);
            }
            assert_eq!(dynamic.as_bytes(), raw.as_bytes());
        }
        compare::<u8>(Kind::Uint8, u64::from);
        compare::<u16>(Kind::Uint16, u64::from);
        compare::<u32>(Kind::Uint32, u64::from);
        compare::<f64>(Kind::Float64, float_digest);
    }

    #[test]
    fn shuffled_final_lanes_and_both_digest_policies() {
        let keys = permutation(0, 4);
        assert_eq!(keys, [2, 1, 3, 0]);
        for kind in KINDS {
            let mut storage = [0xa5; 32];
            let mut data = ViewMut::new(&mut storage, kind, Endian::Little, 0, 4).unwrap();
            write(&mut data, &keys, 0..1);
            write(&mut data, &keys, 1..3);
            assert_eq!([0, 1, 2, 3].map(|k| get(&data, k)), [5.0, 3.0, 2.0, 4.0]);
            for sum in [true, false] {
                let digest = if kind == Kind::Float64 {
                    float_digest
                } else {
                    integer_digest
                };
                let hash = read(&data, &keys, 3, sum, digest);
                let order = verify(&data, &keys, 3, sum, hash);
                let factor = 0x9e37_79b1u64;
                assert_eq!(
                    order,
                    ((2 * factor + 1).wrapping_mul(factor) + 3).wrapping_mul(factor)
                );
            }
        }
    }
}
