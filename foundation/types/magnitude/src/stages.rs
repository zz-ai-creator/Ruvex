//! Release-only diagnostic for ownership and call overhead. Not a JS benchmark.
extern crate std;

use super::*;
use core::hint::black_box;
use std::{println, time::Instant};

const RUNS: usize = 65536;
const LIMITS: Limits = Limits {
    words: 256,
    work: 100000,
};

fn measure(mut run: impl FnMut() -> u32) -> (u128, u32) {
    for _ in 0..256 {
        black_box(run());
    }
    let mut sum = 0_u32;
    let start = Instant::now();
    for _ in 0..RUNS {
        sum = sum.wrapping_add(run());
    }
    (start.elapsed().as_nanos(), sum)
}

#[inline(never)]
fn transfer(x: BigInt) -> BigInt {
    x
}

#[test]
#[ignore = "run explicitly with --release and --nocapture"]
fn magnitude_stages() {
    let mut scratch = Buffers::<16>::new(1024);
    for width in [3, 4, 7, 8, 13, 16, 24, 32, 64, 128] {
        scratch.clear();
        let x = BigInt::from_words(false, &[0xace13579; 128][..width], LIMITS).unwrap();
        let y = BigInt::from_words(false, &[0xbdf24683; 128][..width], LIMITS).unwrap();
        let source = x.words();
        let mut held = x.unary(Unary::Negate, LIMITS).unwrap();
        let direct = measure(|| black_box(&held).words()[0]);
        let moved = measure(|| {
            let value = core::mem::replace(&mut held, BigInt::from_i64(0));
            held = transfer(value);
            black_box(&held).words()[0]
        });
        assert_eq!(direct.1, moved.1);
        scratch.recycle(held);
        let capacity = scratch.retained_words();
        let pooled = measure(|| {
            let buf = black_box(&mut scratch.0).take();
            let cap = black_box(buf.capacity());
            // Return an empty allocation directly, without forming a noncanonical integer.
            scratch.0.put_buffer(buf);
            cap as u32
        });
        assert_eq!(pooled.1, (capacity as u32).wrapping_mul(RUNS as u32));
        let raw_copy = measure(|| {
            let mut buf = scratch.0.take();
            let words = black_box(source);
            buf.try_reserve_exact(words.len()).unwrap();
            buf.copy_reserved(words);
            let low = black_box(&buf)[0];
            scratch.0.put_buffer(buf);
            low
        });
        assert_eq!(raw_copy.1, direct.1);
        let raw_and = measure(|| {
            let mut buf = scratch.0.take();
            let a = black_box(source);
            let b = black_box(y.words());
            buf.try_reserve_exact(a.len()).unwrap();
            buf.extend_reserved(a.iter().zip(b).map(|(x, y)| x & y));
            let low = black_box(&buf)[0];
            scratch.0.put_buffer(buf);
            low
        });
        let copy = measure(|| {
            let value = black_box(&x)
                .unary_in(Unary::Negate, LIMITS, &mut scratch)
                .unwrap();
            let low = black_box(&value).words()[0];
            scratch.recycle(value);
            low
        });
        assert_eq!(copy.1, direct.1);
        let mut run = |op: Binary| {
            let value = black_box(&x)
                .binary_in(op, black_box(&y), LIMITS, &mut scratch)
                .unwrap();
            let low = black_box(&value).words()[0];
            scratch.recycle(value);
            low
        };
        let known = measure(|| run(Binary::And));
        let dynamic = measure(|| run(black_box(Binary::And)));
        assert_eq!(raw_and.1, known.1);
        assert_eq!(known.1, dynamic.1);
        assert_eq!(
            known.1,
            (source[0] & y.words()[0]).wrapping_mul(RUNS as u32)
        );
        assert_eq!(scratch.retained_words(), capacity);
        println!(
            "stages {width} {RUNS} {} {} {} {} {} {} {} {}",
            direct.0, moved.0, pooled.0, raw_copy.0, copy.0, raw_and.0, known.0, dynamic.0
        );
    }
}

#[test]
#[ignore = "run explicitly with --release and --nocapture"]
fn magnitude_ownership_stages() {
    const LIVE: usize = 64;
    for width in [3, 4, 7, 8, 13, 16, 24, 32, 64, 128] {
        let a = black_box([0xace13579u32; 128]);
        let b = black_box([0xbdf24683u32; 128]);
        let mut batch: [StdVec<u32>; LIVE] = core::array::from_fn(|_| StdVec::new());
        for pooled in [false, true] {
            let mut pool = Buffers::<LIVE>::new(width * LIVE);
            let mut ns = [0u128; 3];
            for pass in 0..=RUNS / LIVE {
                let start = Instant::now();
                for slot in &mut batch {
                    let mut v = if pooled { pool.0.take() } else { StdVec::new() };
                    v.try_reserve_exact(width).unwrap();
                    *slot = v;
                }
                let acquired = Instant::now();
                for v in black_box(&mut batch) {
                    v.extend_reserved(a[..width].iter().zip(&b[..width]).map(|(x, y)| x & y));
                }
                let filled = Instant::now();
                for v in black_box(&batch) {
                    assert_eq!(v.len(), width);
                    assert_eq!(v[width - 1], a[width - 1] & b[width - 1]);
                }
                let release = Instant::now();
                for slot in &mut batch {
                    let v = core::mem::take(slot);
                    if pooled {
                        pool.0.put_buffer(v);
                    }
                }
                let end = Instant::now();
                assert_eq!(pool.0.count(), if pooled { LIVE } else { 0 });
                if pass != 0 {
                    ns[0] += (acquired - start).as_nanos();
                    ns[1] += (filled - acquired).as_nanos();
                    ns[2] += (end - release).as_nanos();
                }
            }
            println!(
                "ownership {width} {} {RUNS} {} {} {}",
                u8::from(pooled),
                ns[0],
                ns[1],
                ns[2]
            );
        }
    }
}

#[test]
#[ignore = "run explicitly with --release and --nocapture"]
fn magnitude_block_stages() {
    use core::cell::RefCell;

    std::thread_local! {
        static IDLE: RefCell<Blocks> = const { RefCell::new(Blocks::new()) };
    }
    struct Warm;
    impl BlockStorage for Warm {
        fn take(words: usize) -> Option<Block> {
            IDLE.try_with(|cell| cell.try_borrow_mut().ok()?.take(words))
                .ok()
                .flatten()
        }
        fn recycle(block: Block) {
            let _ = IDLE.try_with(|cell| {
                if let Ok(mut idle) = cell.try_borrow_mut() {
                    idle.recycle(block);
                }
            });
        }
    }

    // Every request misses. This measures allocation and destruction with
    // a warm system allocator, without the thread-local cache callbacks.
    struct Fresh;
    impl BlockStorage for Fresh {
        fn take(_: usize) -> Option<Block> {
            None
        }
        fn recycle(_: Block) {}
    }

    fn acquire<H: BlockStorage>(width: usize) -> blocks::Lease {
        blocks::Lease::acquire::<Cached<H>>(width).unwrap()
    }

    // Keep one copy of the production multiplication loop across all writers.
    // The bounded high input limb guarantees the product fits the given width.
    const FACTOR: u32 = 0x13579bdf;
    #[inline(never)]
    fn write(src: &[u32], dst: &mut [u32]) -> u32 {
        let carry = multiply_words(&[black_box(FACTOR)], black_box(src), dst);
        let out = black_box(dst);
        out[0] ^ out[out.len() - 1] ^ carry
    }

    fn leased<H: BlockStorage>(src: &[u32]) -> u32 {
        let mut lease = acquire::<H>(black_box(src.len()));
        write(src, lease.buffer())
    }

    fn round_trip<H: BlockStorage>(width: usize) -> u32 {
        let n = black_box(width);
        drop(black_box(acquire::<H>(n)));
        n as u32
    }

    #[derive(Clone, Copy, Debug)]
    enum Stage {
        Direct,
        Host,
        Lease,
        FreshLease,
        HeldWrite,
        WarmWrite,
        FreshWrite,
    }
    use Stage::*;

    println!();
    for width in [3, 8, 9, 16, 17, 32, 33, 64] {
        let mut input = [0xace13579u32; 64];
        input[0] ^= width as u32;
        input[width - 1] = 1;
        let src = &input[..width];
        let factor = BigInt::from_i64(i64::from(FACTOR));
        let reference = BigInt::from_words(false, src, LIMITS)
            .unwrap()
            .binary(Binary::Multiply, &factor, LIMITS)
            .unwrap();
        assert_eq!(reference.words().len(), width);
        let sample = reference.words()[0] ^ reference.words()[width - 1];

        IDLE.with_borrow_mut(Blocks::clear);
        let mut held = acquire::<Warm>(width);
        let bytes = held.bytes();
        let dst = held.buffer();
        assert_eq!(write(src, dst), sample);
        assert_eq!(&*dst, reference.words());
        // Seed one idle block while the preborrowed destination stays live.
        assert_eq!(leased::<Warm>(src), sample);
        assert_eq!(leased::<Fresh>(src), sample);
        assert_eq!(IDLE.with_borrow(Blocks::retained_bytes), bytes);

        let mut stages = [
            Direct, Host, Lease, FreshLease, HeldWrite, WarmWrite, FreshWrite,
        ];
        for pass in 0..8 {
            let order = if pass % 2 == 0 { "forward" } else { "reverse" };
            for stage in stages {
                let (ns, sum) = match stage {
                    Direct => IDLE.with_borrow_mut(|idle| {
                        measure(|| {
                            let n = black_box(width);
                            let block = idle.take(n).unwrap();
                            idle.recycle(black_box(block));
                            n as u32
                        })
                    }),
                    Host => measure(|| {
                        let n = black_box(width);
                        Warm::recycle(black_box(Warm::take(n).unwrap()));
                        n as u32
                    }),
                    Lease => measure(|| round_trip::<Warm>(width)),
                    FreshLease => measure(|| round_trip::<Fresh>(width)),
                    HeldWrite => measure(|| write(src, dst)),
                    WarmWrite => measure(|| leased::<Warm>(src)),
                    FreshWrite => measure(|| leased::<Fresh>(src)),
                };
                let expected = match stage {
                    Direct | Host | Lease | FreshLease => width as u32,
                    HeldWrite | WarmWrite | FreshWrite => sample,
                };
                assert_eq!(sum, expected.wrapping_mul(RUNS as u32));
                assert_eq!(IDLE.with_borrow(Blocks::retained_bytes), bytes);
                println!("block {width} {pass} {order} {stage:?} {RUNS} {ns} {sum}");
            }
            stages.reverse();
        }
    }
    IDLE.with_borrow_mut(Blocks::clear);
}

#[test]
#[ignore = "run explicitly with --release and --nocapture"]
fn magnitude_sign_stages() {
    // Same XOR and operand widths. Control where the input borrow, output
    // carry and high cancellation stop. Check all words outside timing.
    for width in [
        4, 8, 12, 13, 15, 16, 17, 23, 24, 25, 29, 30, 31, 32, 33, 34, 35, 39, 40, 41, 47, 48, 49,
        63, 64, 65, 127, 128,
    ] {
        for pattern in ["positive", "negative", "borrow", "carry", "trim", "cancel"] {
            let mut a = [0xace13579_u32; 128];
            let mut b = [0xbdf24683_u32; 128];
            let negative = matches!(pattern, "negative" | "borrow" | "carry");
            match pattern {
                "borrow" => a[..width - 1].fill(0),
                "carry" => {
                    b[..width - 1].fill(!a[0]);
                    b[0] = !(a[0] - 1);
                }
                "trim" => b[3..width].copy_from_slice(&a[3..width]),
                "cancel" => b[..width].copy_from_slice(&a[..width]),
                _ => {}
            }
            let x = BigInt::from_words(negative, &a[..width], LIMITS).unwrap();
            let y = BigInt::from_words(false, &b[..width], LIMITS).unwrap();
            let mut pool = Buffers::<16>::new(1024);
            let z = x.binary_in(Binary::Xor, &y, LIMITS, &mut pool).unwrap();
            assert_eq!(z.negative, negative);
            let mut expected = [0u32; 128];
            // Convert the magnitude to two's complement, XOR, and invert
            // back to signed magnitude using an independent wide accumulator.
            let mut cin = u64::from(negative);
            let mut cout = cin;
            let mask = if negative { u32::MAX } else { 0 };
            for i in 0..width {
                cin += u64::from(a[i] ^ mask);
                cout += u64::from((cin as u32) ^ b[i] ^ mask);
                expected[i] = cout as u32;
                cin >>= 32;
                cout >>= 32;
            }
            assert_eq!(cout, 0);
            let len = expected.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
            assert_eq!(z.words(), &expected[..len]);
            pool.recycle(z);
            let (ns, sum) = measure(|| {
                let z = black_box(&x)
                    .binary_in(black_box(Binary::Xor), black_box(&y), LIMITS, &mut pool)
                    .unwrap();
                let low = word(black_box(&z).words(), 0);
                pool.recycle(z);
                low
            });
            assert_eq!(sum, expected[0].wrapping_mul(RUNS as u32));
            println!("sign {width} {pattern} {RUNS} {ns}");
        }
    }
}

#[test]
fn signed_logic_borrow_boundaries() {
    let mut spare = Buffers::<4>::new(1024);
    let mut result = BigInt::from_i64(0);
    let input = |n: usize, zeros: usize, neg: bool| {
        let mut words = [0xace13579; 40];
        words[..zeros].fill(0);
        words[zeros] = 1;
        BigInt::from_words(neg, &words[..n], LIMITS).unwrap()
    };
    for n in [1, 4, 12, 13, 17, 40] {
        for m in [1, 3, 12, 13, 21, 40] {
            for i in 0..n {
                for j in 0..m {
                    for (sx, sy) in [(true, true), (true, false), (false, true)] {
                        let x = input(n, i, sx);
                        let y = input(m, j, sy);
                        for (op, kind) in [
                            (Binary::And, Logic::And),
                            (Binary::Or, Logic::Or),
                            (Binary::Xor, Logic::Xor),
                        ] {
                            x.logic_into(kind, &y, &mut result, &mut spare, LIMITS)
                                .unwrap();
                            assert_eq!(
                                x.binary(op, &y, LIMITS).unwrap(),
                                result,
                                "{op:?} {n} {m} {i} {j} {sx} {sy}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn carry_and_cancellation_boundaries() {
    for width in [3, 8, 9, 10, 16, 17, 18, 19, 20, 33, 34, 35, 36, 65] {
        let mut words = [u32::MAX; 65];
        for stop in 0..=width {
            words.fill(u32::MAX);
            if stop < width {
                words[stop] = 23;
            }
            let mut expected = words;
            assert_eq!(
                carry_run(&mut words[..width]),
                propagate(&mut expected[..width], true)
            );
            assert_eq!(words, expected);
            let mut a = [0x55555555; 65];
            let mut b = [0xaaaaaaaa; 65];
            for (op, kind) in [(Binary::And, Logic::And), (Binary::Xor, Logic::Xor)] {
                a[..width].fill(0x55555555);
                b[..width].fill(0xaaaaaaaa);
                if op == Binary::And {
                    b[..stop].fill(0x55555555);
                } else {
                    b[stop..width].fill(0x55555555);
                }
                let x = BigInt::from_words(false, &a[..width], LIMITS).unwrap();
                let y = BigInt::from_words(false, &b[..width], LIMITS).unwrap();
                let mut dst = BigInt::from_i64(0);
                x.logic_into(kind, &y, &mut dst, &mut Buffers::<0>::new(0), LIMITS)
                    .unwrap();
                assert_eq!(dst.words().len(), stop);
                assert_eq!(x.binary(op, &y, LIMITS).unwrap(), dst);
            }
        }
    }
}
