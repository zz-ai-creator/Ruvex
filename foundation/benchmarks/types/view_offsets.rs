//! Compare checked same-kind transfers against slice copies at fixed address residues.
use ruvex_kernel::typed::{Endian, Kind, View, ViewMut};
use std::{hint::black_box, time::Instant};

fn region(bytes: &mut [u8], residue: usize, n: usize) -> &mut [u8] {
    let start = residue.wrapping_sub(bytes.as_ptr() as usize) & 4095;
    &mut bytes[start..start + n * 8]
}
fn main() {
    use Kind::*;
    let mut seed = std::env::args().nth(1).unwrap().parse::<u64>().unwrap();
    let rotation = seed as usize % 8;
    let offsets = [
        (0, 0),
        (0, 8),
        (8, 0),
        (8, 8),
        (0, 32),
        (32, 8),
        (0, 64),
        (128, 2048),
    ];
    for n in [257usize, 4096] {
        let mut input = vec![0u8; 8 * n + 1];
        for b in &mut input {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (seed >> 56) as u8;
        }
        let rounds = (16384 / n) * 256;
        for step in 0..8 {
            let o = (step + rotation) % 8;
            let (a, b) = offsets[o];
            for kind in [Float64, BigInt64, BigUint64] {
                let mut source = vec![0; 8 * n + 4096];
                let mut target = vec![0; 8 * n + 4096];
                let src = region(&mut source, a, n);
                src.copy_from_slice(&input[1..]);
                let dst = region(&mut target, b, n);
                let mut elapsed = [0; 2];
                for phase in [rotation % 2, 1 - rotation % 2] {
                    dst.fill(0);
                    if phase == 0 {
                        let s = View::new(src, kind, Endian::Little, 0, n).unwrap();
                        let mut d = ViewMut::new(dst, kind, Endian::Little, 0, n).unwrap();
                        d.copy_from(0, s).unwrap();
                        let start = Instant::now();
                        for _ in 0..rounds {
                            black_box(&mut d).copy_from(0, black_box(s)).unwrap();
                        }
                        elapsed[phase] = start.elapsed().as_nanos();
                    } else {
                        dst.copy_from_slice(src);
                        let start = Instant::now();
                        for _ in 0..rounds {
                            black_box(&mut *dst).copy_from_slice(black_box(&*src));
                        }
                        elapsed[phase] = start.elapsed().as_nanos();
                    }
                    assert_eq!(dst, &input[1..]);
                }
                let digest = dst
                    .iter()
                    .fold(0u64, |x, &b| x.wrapping_mul(31).wrapping_add(u64::from(b)));
                println!(
                    "{o} {kind:?} {kind:?} Little {n} {rounds} {} {digest} {}",
                    elapsed[0], elapsed[1]
                );
            }
        }
    }
}
