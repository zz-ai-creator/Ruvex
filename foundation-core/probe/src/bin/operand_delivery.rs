//! Usage: operand_delivery SEED. List validation and input setup are untimed.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_ops::stream::{Binary, List, Mode, Source, Step};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const WIDTH: usize = 16;
fn draw(s: &mut u32) -> u32 {
    *s = s.wrapping_mul(1664525).wrapping_add(1013904223);
    *s
}

fn generate(mut seed: u32, n: usize, quarters: u32) -> Vec<Step> {
    let ops = [
        Binary::Add,
        Binary::Subtract,
        Binary::Xor,
        Binary::And,
        Binary::Or,
        Binary::Left,
        Binary::LogicalRight,
        Binary::Right,
    ];
    let mut slots: Vec<_> = (0..2 * n).collect();
    for i in (1..slots.len()).rev() {
        let j = ((u64::from(draw(&mut seed)) * (i + 1) as u64) >> 32) as usize;
        slots.swap(i, j);
    }
    let inputs: Vec<_> = slots
        .iter()
        .map(|&rank| {
            let x = draw(&mut seed);
            if rank < n * quarters as usize / 2 {
                Source::Literal((x >> 24) as i8)
            } else {
                Source::Cell((x >> 28) as usize)
            }
        })
        .collect();
    inputs
        .chunks_exact(2)
        .map(|pair| Step {
            op: ops[(draw(&mut seed) >> 29) as usize],
            dst: (draw(&mut seed) >> 28) as usize,
            left: pair[0],
            right: pair[1],
        })
        .collect()
}

fn reference(mut cells: [f64; WIDTH], steps: &[Step], reps: usize) -> [u64; WIDTH] {
    for _ in 0..reps {
        for step in steps {
            let read = |s| match s {
                Source::Cell(i) => cells[i],
                Source::Literal(n) => f64::from(n),
            };
            cells[step.dst] = step.op.apply(read(step.left), read(step.right));
        }
    }
    cells.map(f64::to_bits)
}

fn measure<'d, L: Layout<'d>>(
    d: &mut Domain<'d>,
    list: &List<'_>,
    input: [f64; WIDTH],
    mode: Mode,
    reps: usize,
    expected: &[u64; WIDTH],
) -> (u128, usize) {
    let mut c = Column::<L>::new(d, WIDTH + 1, 0, 0).unwrap();
    for (i, x) in input.into_iter().enumerate() {
        c.set(i, Scalar::Number(x)).unwrap();
    }
    let list = black_box(list);
    let mode = black_box(mode);
    let start = Instant::now();
    for _ in 0..reps {
        list.apply(&mut c, mode, |op, x, y| {
            op.checked(x, y).map(Scalar::Number)
        })
        .unwrap();
    }
    let ns = start.elapsed().as_nanos();
    for (i, &bits) in expected.iter().enumerate() {
        assert_eq!(c.number_at(i).unwrap().unwrap().to_bits(), bits);
    }
    assert_eq!(c.get(WIDTH), Ok(Scalar::Undefined));
    (ns, c.retained_bytes())
}

fn main() {
    let seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap();
    let input = std::array::from_fn(|i| f64::from(seed.wrapping_add(i as u32) as i32));
    with_domain(NonZeroU64::MIN, |d| {
        for n in [4, 32, 256] {
            for q in 0..=4 {
                let steps = generate(seed, n, q);
                let list = List::new(&steps, WIDTH + 1, WIDTH, n).unwrap();
                let reps = 65536 / n;
                let expected = reference(input, &steps, reps);
                let digest = expected.iter().fold(0u64, |a, &b| a.rotate_left(7) ^ b);
                for turn in 0..6 {
                    let arm = (turn + seed as usize % 6) % 6;
                    let mode = if arm.is_multiple_of(2) {
                        Mode::Materialized
                    } else {
                        Mode::Direct
                    };
                    let (ns, bytes) = match arm / 2 {
                        0 => measure::<Wide>(d, &list, input, mode, reps, &expected),
                        1 => measure::<Packed>(d, &list, input, mode, reps, &expected),
                        _ => measure::<Mixed>(d, &list, input, mode, reps, &expected),
                    };
                    println!("{n} {q} {arm} {ns} {bytes} {digest}");
                }
            }
        }
    });
}

#[test]
fn literals_have_exact_density() {
    for n in [4, 32, 256] {
        for q in 0..=4 {
            let steps = generate(91, n, q);
            assert_eq!(
                steps
                    .iter()
                    .flat_map(|s| [s.left, s.right])
                    .filter(|s| matches!(s, Source::Literal(_)))
                    .count(),
                n * q as usize / 2
            );
        }
    }
}
