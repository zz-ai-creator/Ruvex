use std::io::{Read, Write};
use std::time::Instant;

pub fn serve(execute: fn(String, f64)) {
    let mut args = std::env::args().skip(1);
    let input = args.next().unwrap();
    if input != "--resident" {
        execute(
            std::fs::read_to_string(input).unwrap(),
            args.next().unwrap().parse().unwrap(),
        );
        return;
    }
    let mut stream = std::io::stdin().lock();
    println!("ready-1");
    std::io::stdout().flush().unwrap();
    loop {
        let mut size = [0; 4];
        stream.read_exact(&mut size).unwrap();
        let len = u32::from_le_bytes(size) as usize;
        if len == 0 {
            return;
        }
        assert!(len <= 1 << 20);
        let mut expected = [0; 8];
        stream.read_exact(&mut expected).unwrap();
        let mut bytes = vec![0; len];
        stream.read_exact(&mut bytes).unwrap();
        execute(
            String::from_utf8(bytes).unwrap(),
            f64::from_le_bytes(expected),
        );
        // Acknowledge only after the engine has released this request's state.
        println!("done");
        std::io::stdout().flush().unwrap();
    }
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
    if std::env::args().nth(1).as_deref() != Some("--resident") {
        std::io::stdin().read_line(&mut String::new()).unwrap();
    }
}
