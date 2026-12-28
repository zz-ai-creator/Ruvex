//! Native power measurements. Input lines: B signed_hex decimal repetitions
//! or N base_bits_hex exponent_bits_hex repetitions. Output: result, ns, retained bytes.
mod cache {
    use ruvex_kernel::bigint::{BigInt, Block, BlockStorage, Blocks, Error, Limits};
    use std::cell::RefCell;
    thread_local! {
        static IDLE: RefCell<Blocks> = const { RefCell::new(Blocks::new()) };
    }
    struct Local;
    impl BlockStorage for Local {
        #[inline]
        fn take(words: usize) -> Option<Block> {
            IDLE.try_with(|b| b.try_borrow_mut().ok()?.take(words))
                .ok()
                .flatten()
        }
        #[inline]
        fn recycle(block: Block) {
            let _ = IDLE.try_with(|b| {
                if let Ok(mut blocks) = b.try_borrow_mut() {
                    blocks.recycle(block)
                }
            });
        }
    }
    pub fn clear() {
        IDLE.with_borrow_mut(Blocks::clear);
    }
    pub fn idle_bytes() -> usize {
        IDLE.with_borrow(Blocks::retained_bytes)
    }
    #[inline(always)]
    pub fn power(x: &BigInt, y: &BigInt, limits: Limits) -> Result<BigInt, Error> {
        x.power_with::<Local>(y, limits)
    }
}
use ruvex_kernel::{
    bigint::{BigInt, Buffers, Destination, Limits},
    primitive::Binary,
};
use std::{hint::black_box, io, time::Instant};

const LIMITS: Limits = Limits {
    words: 65_536,
    work: 100_000_000,
};

fn parse(s: &str) -> BigInt {
    let digits = s.trim_start_matches('-');
    let words = digits
        .as_bytes()
        .rchunks(8)
        .map(|b| u32::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    BigInt::from_words(s.starts_with('-'), &words, LIMITS).unwrap()
}

fn hex(x: &BigInt) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    if x.is_negative() {
        s.push('-');
    }
    for word in x.words().iter().rev() {
        write!(s, "{word:08x}").unwrap();
    }
    if s.is_empty() {
        s.push('0');
    }
    s
}

fn measure(mut run: impl FnMut(), reps: usize) -> u128 {
    for _ in 0..3 {
        run();
    }
    let start = Instant::now();
    for _ in 0..reps {
        run();
    }
    start.elapsed().as_nanos()
}

fn destination<const N: usize>(x: &BigInt, y: &BigInt, reps: usize) {
    let mut dst = Destination::<N>::new(1024);
    let ns = measure(
        || {
            black_box(
                dst.binary(Binary::Pow, black_box(x), black_box(y), LIMITS)
                    .unwrap(),
            );
        },
        reps,
    );
    println!("{} {ns} {}", hex(dst.current()), dst.retained_bytes());
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "owned".into());
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let mut tokens = line.split_whitespace();
        let kind = tokens.next().unwrap();
        let a = tokens.next().unwrap();
        let b = tokens.next().unwrap();
        let reps: usize = tokens.next().unwrap().parse().unwrap();
        assert!(reps > 0 && tokens.next().is_none());
        if kind == "N" {
            let f = |s| f64::from_bits(u64::from_str_radix(s, 16).unwrap());
            let (x, y) = (f(a), f(b));
            let mut value = 0.0;
            let ns = measure(
                || {
                    value = black_box(Binary::Pow.apply(black_box(x), black_box(y)));
                },
                reps,
            );
            println!("{:016x} {ns} 0", value.to_bits());
            continue;
        }
        assert_eq!(kind, "B");
        let x = parse(a);
        let y = BigInt::from_i64(b.parse().unwrap());
        match mode.as_str() {
            "destination" => destination::<2>(&x, &y, reps),
            "direct" => destination::<0>(&x, &y, reps),
            "pool" => {
                let mut pool = Buffers::<2>::new(1024);
                let ns = measure(
                    || {
                        let v = black_box(&x)
                            .binary_in(Binary::Pow, black_box(&y), LIMITS, &mut pool)
                            .unwrap();
                        black_box(&v);
                        pool.recycle(v);
                    },
                    reps,
                );
                let retained = pool.retained_words() * size_of::<u32>();
                let check = x.binary_in(Binary::Pow, &y, LIMITS, &mut pool).unwrap();
                println!("{} {ns} {retained}", hex(&check));
            }
            "owned" => {
                let ns = measure(
                    || {
                        let v = black_box(&x)
                            .binary(Binary::Pow, black_box(&y), LIMITS)
                            .unwrap();
                        black_box(&v);
                    },
                    reps,
                );
                let check = x.binary(Binary::Pow, &y, LIMITS).unwrap();
                println!("{} {ns} 0", hex(&check));
            }
            "blocks" => {
                cache::clear();
                let ns = measure(
                    || {
                        let v = cache::power(black_box(&x), black_box(&y), LIMITS).unwrap();
                        black_box(&v);
                    },
                    reps,
                );
                let retained = cache::idle_bytes();
                let check = cache::power(&x, &y, LIMITS).unwrap();
                println!("{} {ns} {retained}", hex(&check));
            }
            _ => panic!("unknown mode"),
        }
    }
}
