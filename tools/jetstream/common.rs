use std::io::Write;
use std::time::Instant;
pub fn serve(execute: fn(String, f64)) {
    let args: Vec<_> = std::env::args().collect();
    execute(
        std::fs::read_to_string(&args[1]).unwrap(),
        args[2].parse().unwrap(),
    )
}
pub fn measure(t: Instant, expected: f64, mut run: impl FnMut() -> f64) {
    let compile = t.elapsed().as_nanos();
    let start = Instant::now();
    assert_eq!(std::hint::black_box(run()), expected);
    println!("{} {}", compile, start.elapsed().as_nanos());
    std::io::stdout().flush().unwrap();
    let n: usize = std::env::args().nth(3).unwrap().parse().unwrap();
    if n == 0 {
        return;
    }
    for _ in 0..2 * n {
        assert_eq!(std::hint::black_box(run()), expected);
    }
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..n {
            assert_eq!(std::hint::black_box(run()), expected);
        }
        print!("{} ", start.elapsed().as_nanos() as f64 / n as f64);
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let hwm = status
        .lines()
        .find(|s| s.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    println!("{hwm}");
}
