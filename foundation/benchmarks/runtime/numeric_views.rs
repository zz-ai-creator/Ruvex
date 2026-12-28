//! Parse Latin-1 samples through the iterator or contiguous view.
//! Compile the same source with --cfg contiguous to select number_view.
//! Each line gives grammar, digit count, total nanoseconds and a bit digest.
#![forbid(unsafe_code)]
use ruvex_text::View;
use std::{hint::black_box, time::Instant};
fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .expect("seed")
        .parse()
        .expect("unsigned seed");
    for (name, prefix, digits) in [
        ("decimal", "", 10),
        ("hex", "0x", 16),
        ("binary", "0b", 2),
        ("octal", "0o", 8),
    ] {
        for n in [7, 27, 81, 267] {
            let mut state = seed;
            let samples: Vec<_> = (0..256)
                .map(|_| {
                    let mut s = prefix.to_string();
                    for _ in 0..n {
                        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                        s.push(char::from_digit((state >> 32) as u32 % digits, digits).unwrap());
                    }
                    s
                })
                .collect();
            let start = Instant::now();
            let mut digest = 0u64;
            for _ in 0..31 {
                for s in black_box(&samples) {
                    let view = View::Latin1(s.as_bytes());
                    #[cfg(contiguous)]
                    let result = ruvex_ops::parse::number_view(view, 512);
                    #[cfg(not(contiguous))]
                    let result = ruvex_ops::parse::number(view.units(), 512);
                    digest = digest
                        .wrapping_mul(31)
                        .wrapping_add(result.unwrap().to_bits());
                }
            }
            println!("{name} {n} {} {digest}", start.elapsed().as_nanos());
        }
    }
}
