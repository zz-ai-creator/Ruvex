//! Compare root walks over equal input streams. The scan covers cells only,
//! so Mixed has the same representation as Packed here.
use std::{hint::black_box, num::NonZeroU64, time::Instant};
fn measure(wide: bool, prob: u64, seed: u64, escapes: bool) -> (u64, u128) {
    use ruvex_kernel::{
        identity::{Domain, with_domain},
        value::{Column, Layout, Packed, Scalar::*, Wide},
    };
    fn go<'d, L: Layout<'d>>(
        d: &mut Domain<'d>,
        prob: u64,
        mut r: u64,
        escapes: bool,
    ) -> (u64, u128) {
        let mut expected = 0u64;
        let mut c = Column::<L>::new(d, 8192, 0, 8192).unwrap();
        let mut heap = d.heap(1).unwrap();
        let k = heap.insert(12).unwrap();
        for i in 0..8192 {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1);
            let v = if r >> 56 < prob {
                match (r >> 32) % 5 {
                    0 => Object(k),
                    1 => String(k),
                    2 => Symbol(k),
                    _ => BigInt {
                        negative: r & 1 != 0,
                        words: k,
                    },
                }
            } else if escapes && r & 63 == 0 {
                Number(f64::from_bits(0xffff_0000_0000_0000 + i as u64))
            } else if r & 8 == 0 {
                Bool(false)
            } else {
                Number(i as f64)
            };
            expected += match v {
                Object(_) => 1,
                String(_) => 2,
                Symbol(_) => 3,
                BigInt { negative, .. } => 4 + negative as u64,
                _ => 0,
            };
            c.set(i, v).unwrap();
        }
        let start = Instant::now();
        let mut z = 0u64;
        for _ in 0..96 {
            black_box(&c)
                .visit_roots(|v| {
                    z = z.wrapping_add(match black_box(v) {
                        Object(_) => 1,
                        String(_) => 2,
                        Symbol(_) => 3,
                        BigInt { negative, .. } => 4 + negative as u64,
                        _ => panic!(),
                    });
                })
                .unwrap();
        }
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(z, expected * 96);
        (z, elapsed)
    }
    with_domain(NonZeroU64::MIN, |d| {
        if wide {
            go::<Wide>(d, prob, seed, escapes)
        } else {
            go::<Packed>(d, prob, seed, escapes)
        }
    })
}

fn main() {
    println!("seed,layout,escape_inputs,reference_threshold_256,checksum,ns");
    for seed in 0..34 {
        for escapes in [false, true] {
            for p in [0, 16, 64, 128, 240, 256] {
                let mut digest = None;
                for wide in [seed % 2 == 0, seed % 2 != 0] {
                    let (sum, ns) = measure(wide, p, seed, escapes);
                    assert_eq!(*digest.get_or_insert(sum), sum);
                    let layout = if wide { "wide" } else { "packed" };
                    println!("{seed},{layout},{escapes},{p},{sum},{ns}");
                }
            }
        }
    }
}
