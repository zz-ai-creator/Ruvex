use ruvex_value::Decimal;
use std::{fmt::Write, hint::black_box, time::Instant};

fn widen(d: &Decimal, units: &mut Vec<u16>) {
    units.clear();
    units.try_reserve_exact(d.as_bytes().len()).unwrap();
    units.extend(d.as_bytes().iter().copied().map(u16::from));
    black_box(units.as_slice());
}
fn main() {
    println!("input\ttrial\toperation\tns_per_key");
    for (name, numbers) in [
        ("index", (0..256).map(f64::from).collect::<Vec<_>>()),
        (
            "fraction",
            (0..256).map(|i| (f64::from(i) - 128.) / 7.).collect(),
        ),
        ("exponent", (-128..128).map(|i| 10f64.powi(i)).collect()),
    ] {
        let digits: Vec<_> = numbers.iter().copied().map(Decimal::render).collect();
        let mut spare = Vec::new();
        for (n, d) in numbers.iter().zip(&digits) {
            widen(d, &mut spare);
            assert_eq!(spare, d.as_str().encode_utf16().collect::<Vec<_>>());
            assert_eq!(d.as_str().parse::<f64>().unwrap(), *n);
        }
        for trial in 0..17 {
            for offset in 0..5 {
                let op =
                    ["lower_exp", "render", "reuse", "allocate", "combined"][(trial + offset) % 5];
                let start = Instant::now();
                for _ in 0..256 {
                    match op {
                        "lower_exp" => {
                            for &n in &numbers {
                                let mut out = Decimal::default();
                                write!(&mut out, "{:e}", black_box(n).abs()).unwrap();
                                black_box(out);
                            }
                        }
                        "render" => {
                            for &n in &numbers {
                                black_box(Decimal::render(black_box(n)));
                            }
                        }
                        "reuse" => {
                            for d in &digits {
                                widen(black_box(d), &mut spare)
                            }
                        }
                        "allocate" => {
                            for d in &digits {
                                widen(black_box(d), &mut Vec::new())
                            }
                        }
                        _ => {
                            for &n in &numbers {
                                widen(&Decimal::render(black_box(n)), &mut Vec::new())
                            }
                        }
                    }
                }
                let ns = start.elapsed().as_nanos() as f64 / 65536.;
                if trial > 0 {
                    println!("{name}\t{trial}\t{op}\t{ns:.3}");
                }
            }
        }
    }
}
