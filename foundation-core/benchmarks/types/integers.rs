//! Native integer diagnostics. Each line supplies op, signed hex operands,
//! operation count and live result count. Output is the signed hex result,
//! elapsed nanoseconds and retained idle bytes.
use ruvex_kernel::{
    bigint::{BigInt, Buffers, Error, Limits},
    primitive::{Binary, Unary},
};
use std::{fmt::Write, hint::black_box, io, time::Instant};

const LIMITS: Limits = Limits {
    words: 65_536,
    work: 100_000_000,
};
const WARMUP: usize = 3;

fn parse(s: &str) -> BigInt {
    let digits = s.strip_prefix('-').unwrap_or(s);
    assert!(!digits.is_empty() && digits.len().is_multiple_of(8));
    assert!(digits.len() / 8 <= LIMITS.words && digits.bytes().all(|b| b.is_ascii_hexdigit()));
    let words = digits
        .as_bytes()
        .rchunks_exact(8)
        .map(|b| u32::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    BigInt::from_words(s.starts_with('-'), &words, LIMITS).unwrap()
}

fn hex(value: &BigInt) -> String {
    let mut s = String::new();
    if value.is_negative() {
        s.push('-');
    }
    for word in value.words().iter().rev() {
        write!(s, "{word:08x}").unwrap();
    }
    if s.is_empty() {
        s.push_str("00000000");
    }
    s
}

fn low(value: &BigInt) -> u32 {
    value.words().first().copied().unwrap_or(0)
}

enum Op {
    One(Unary),
    Two(Binary),
}

fn operation(name: &str) -> Op {
    Op::Two(match name {
        "add" => Binary::Add,
        "sub" => Binary::Subtract,
        "mul" => Binary::Multiply,
        "div" => Binary::Divide,
        "rem" => Binary::Remainder,
        "and" => Binary::And,
        "or" => Binary::Or,
        "xor" => Binary::Xor,
        "shl" => Binary::Left,
        "shr" => Binary::Right,
        "not" => return Op::One(Unary::BitNot),
        "neg" => return Op::One(Unary::Negate),
        _ => panic!("unknown operation {name}"),
    })
}

fn time(groups: usize, mut group: impl FnMut() -> u32) -> (u128, u32) {
    let mut sum = 0u32;
    for _ in 0..WARMUP {
        sum = sum.wrapping_add(group());
    }
    let start = Instant::now();
    for _ in 0..groups {
        sum = sum.wrapping_add(group());
    }
    (start.elapsed().as_nanos(), sum)
}

struct Run {
    reps: usize,
    live: usize,
}

impl Run {
    fn measure<S>(
        &self,
        mut storage: S,
        apply: impl Fn(&mut S) -> Result<BigInt, Error>,
        release: impl Fn(&mut S, BigInt),
        idle: impl Fn(&S) -> usize,
    ) {
        let (ns, sum) = if self.live == 1 {
            time(self.reps, || {
                let value = apply(&mut storage).unwrap();
                let word = low(black_box(&value));
                release(&mut storage, value);
                word
            })
        } else {
            let mut values = Vec::with_capacity(self.live);
            time(self.reps / self.live, || {
                for _ in 0..self.live {
                    values.push(apply(&mut storage).unwrap());
                }
                let mut sum = 0u32;
                for value in black_box(values.as_slice()) {
                    sum = sum.wrapping_add(low(value));
                }
                for value in values.drain(..) {
                    release(&mut storage, value);
                }
                sum
            })
        };
        let retained = idle(&storage);
        let check = apply(&mut storage).unwrap();
        let count = self.reps.wrapping_add(WARMUP * self.live) as u32;
        assert_eq!(sum, low(&check).wrapping_mul(count));
        println!("{} {ns} {retained}", hex(&check));
    }

    fn owned(&self, apply: impl Fn() -> Result<BigInt, Error>, idle: impl Fn() -> usize) {
        self.measure((), |_| apply(), |_, value| drop(value), |_| idle());
    }

    fn pooled(&self, apply: impl Fn(&mut Buffers<2>) -> Result<BigInt, Error>) {
        self.measure(Buffers::<2>::new(1024), apply, Buffers::recycle, |pool| {
            pool.retained_words() * size_of::<u32>()
        });
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "owned".into());
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let mut tokens = line.split_whitespace();
        let op = operation(tokens.next().unwrap());
        let x = parse(tokens.next().unwrap());
        let y = parse(tokens.next().unwrap());
        let reps: usize = tokens.next().unwrap().parse().unwrap();
        let live: usize = tokens.next().unwrap().parse().unwrap();
        assert!((1..=256).contains(&live) && reps > 0 && reps.is_multiple_of(live));
        assert!(tokens.next().is_none());
        let run = Run { reps, live };
        match mode.as_str() {
            "owned" => match op {
                Op::One(u) => run.owned(|| black_box(&x).unary(u, LIMITS), || 0),
                Op::Two(b) => run.owned(|| black_box(&x).binary(b, black_box(&y), LIMITS), || 0),
            },
            "pool" => match op {
                Op::One(u) => run.pooled(|p| black_box(&x).unary_in(u, LIMITS, p)),
                Op::Two(b) => run.pooled(|p| black_box(&x).binary_in(b, black_box(&y), LIMITS, p)),
            },
            "blocks" => cache::blocks(&run, op, &x, &y),
            "batch" => cache::batch(&run, op, &x, &y),
            _ => panic!("unknown mode {mode}"),
        }
    }
}

mod cache {
    use super::{BigInt, LIMITS, Op, Run, black_box};
    use ruvex_kernel::bigint::{Block, BlockCache, BlockStorage, Blocks};
    use std::cell::RefCell;

    macro_rules! host {
        ($name:ident, $cache:ty) => {
            pub(super) fn $name(run: &Run, op: Op, x: &BigInt, y: &BigInt) {
                thread_local! {
                    static IDLE: RefCell<$cache> = const { RefCell::new(<$cache>::new()) };
                }
                struct Host;
                impl BlockStorage for Host {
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
                                blocks.recycle(block);
                            }
                        });
                    }
                }

                IDLE.with_borrow_mut(<$cache>::clear);
                let idle = || IDLE.with_borrow(<$cache>::retained_bytes);
                match op {
                    Op::One(u) => run.owned(|| black_box(x).unary_with::<Host>(u, LIMITS), idle),
                    Op::Two(b) => run.owned(
                        || black_box(x).binary_with::<Host>(b, black_box(y), LIMITS),
                        idle,
                    ),
                }
            }
        };
    }

    host!(blocks, Blocks);
    host!(batch, BlockCache<64, 64, 64, 64>);
}
