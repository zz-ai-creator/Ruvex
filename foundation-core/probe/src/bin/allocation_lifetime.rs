//! One process per allocation history. No engine or arithmetic code is timed.
use std::{hint::black_box, time::Instant};

fn sample(words: usize, spare: &mut Option<Vec<u32>>, reuse: bool) -> u128 {
    let start = Instant::now();
    for _ in 0..2048 {
        let mut value = spare.take().unwrap_or_default();
        value.clear();
        value
            .try_reserve_exact(black_box(words))
            .expect("bounded allocation");
        value.resize(words, black_box(1));
        let value = black_box(value);
        if reuse {
            *spare = Some(value);
        }
    }
    start.elapsed().as_nanos()
}

fn stages(words: usize) -> [u128; 4] {
    let mut totals = [0; 4];
    for _ in 0..2048 {
        let start = Instant::now();
        let mut value = Vec::<u32>::new();
        value
            .try_reserve_exact(black_box(words))
            .expect("bounded allocation");
        let mut value = black_box(value);
        let reserved = Instant::now();
        value.resize(words, black_box(1));
        let value = black_box(value);
        let filled = Instant::now();
        drop(value);
        let released = Instant::now();
        let end = Instant::now();
        for (total, (from, to)) in totals.iter_mut().zip([
            (start, reserved),
            (reserved, filled),
            (filled, released),
            (released, end),
        ]) {
            *total += to.duration_since(from).as_nanos();
        }
    }
    totals
}

fn main() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let mut number = || {
        args.next()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n <= 1024)
            .ok_or("expected a count in 0..=1024")
    };
    let words = number()?;
    let count = number()?;
    let width = number()?;
    let mode = args.next().ok_or("expected hold, release, pop or reuse")?;
    if words == 0 || width == 0 {
        return Err("expected two positive widths and one mode");
    }
    let mut live: Vec<_> = (0..count).map(|_| vec![1u32; black_box(width)]).collect();
    let split = match args.next().as_deref() {
        None => false,
        Some("--stages") if mode != "reuse" && args.next().is_none() => true,
        _ => return Err("expected optional --stages for a fresh allocation mode"),
    };
    let reuse = match mode.as_str() {
        "hold" => false,
        "release" => {
            live.clear();
            false
        }
        "pop" => {
            live.pop().ok_or("pop requires live storage")?;
            false
        }
        "reuse" => true,
        _ => return Err("unknown mode"),
    };
    if split {
        let [reserve, fill, release, clock] = stages(words);
        black_box(live);
        println!("{words} {count} {width} {mode} stages 2048 {reserve} {fill} {release} {clock}");
        return Ok(());
    }
    let mut samples = [0; 4];
    let mut spare = None;
    for ns in &mut samples {
        *ns = sample(words, &mut spare, reuse);
    }
    black_box(live);
    println!(
        "{words} {count} {width} {mode} 2048 {} {} {} {}",
        samples[0], samples[1], samples[2], samples[3]
    );
    Ok(())
}
