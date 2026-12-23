use std::time::Instant;
pub fn input() -> (String, f64) {
    let mut a = std::env::args().skip(1);
    (
        std::fs::read_to_string(a.next().unwrap()).unwrap(),
        a.next().unwrap().parse().unwrap(),
    )
}
pub fn measure(t: Instant, expected: f64, mut run: impl FnMut() -> f64) {
    let compile = t.elapsed().as_nanos();
    let mut ns = Vec::with_capacity(7);
    for i in 0..8 {
        let start = Instant::now();
        for _ in 0..1000 {
            assert_eq!(std::hint::black_box(run()), expected);
        }
        let elapsed = start.elapsed().as_nanos();
        if i > 0 {
            ns.push(elapsed as f64 / 1000.);
        }
    }
    print!("{compile}");
    for v in ns {
        print!(" {v}")
    }
    println!();
    std::io::stdin().read_line(&mut String::new()).unwrap();
}
