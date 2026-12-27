use ruvex_kernel::identity::{Domain, with_domain};
use ruvex_kernel::value::{Column, Layout, Mixed, Packed, Scalar, Wide};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn measure<'d, L: Layout<'d>>(
    d: &mut Domain<'d>,
    name: &str,
    n: usize,
    stride: usize,
    reverse: bool,
) {
    let mut c = Column::<L>::new(d, 3 * n, 0, 2 * n as u32).unwrap();
    for i in (0..n).chain(2 * n..3 * n) {
        let x = if stride != 0 && i % stride == 0 {
            f64::from_bits(0xffff_0000_0000_0000 + i as u64)
        } else {
            i as f64
        };
        c.set(i, Scalar::Number(x)).unwrap();
    }
    let reps = 262144 / n;
    assert_eq!(reps % 2, 0);
    for batch in [reverse, !reverse] {
        for i in n..2 * n {
            c.set(i, Scalar::Undefined).unwrap();
        }
        let start = Instant::now();
        for step in 0..reps {
            let src = if step & 1 == 0 { 2 * n } else { 0 };
            let col = black_box(&mut c);
            if batch {
                col.copy_within(src..src + n, n).unwrap();
            } else {
                for i in 0..n {
                    col.copy(i + n, src + i).unwrap();
                }
            }
            black_box(col);
        }
        let elapsed = start.elapsed().as_nanos();
        for i in 0..n {
            let (Scalar::Number(x), Scalar::Number(y)) = (c.get(i).unwrap(), c.get(i + n).unwrap())
            else {
                panic!()
            };
            assert_eq!(x.to_bits(), y.to_bits());
        }
        println!(
            "{name},{n},{stride},{batch},{elapsed},{}",
            c.retained_bytes()
        );
    }
}
fn main() {
    for round in 0..26 {
        with_domain(NonZeroU64::MIN, |d| {
            for n in [4, 32, 2048, 16384] {
                for stride in [0, 64, 4] {
                    measure::<Wide>(d, "wide", n, stride, round % 2 == 0);
                    measure::<Mixed>(d, "mixed", n, stride, round % 2 == 0);
                    measure::<Packed>(d, "packed", n, stride, round % 2 == 0);
                }
            }
        });
    }
}
