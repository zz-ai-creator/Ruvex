//! Linux execution-only driver. See ../bench for the other engines.
use ruvex_engine::{Progress, Task, Value, compile_script_with_large_functions};
use std::{fs, time::Instant};
fn cpu() -> i64 {
    let mut t = [0i64; 2];
    unsafe extern "C" {
        fn clock_gettime(id: i32, t: *mut [i64; 2]) -> i32;
    }
    // SAFETY: Linux x86-64 timespec contains two 64-bit signed fields.
    assert_eq!(unsafe { clock_gettime(2, &mut t) }, 0);
    t[0] * 1000000000 + t[1]
}
fn mem(key: &str) -> u64 {
    fs::read_to_string("/proc/self/smaps_rollup")
        .unwrap()
        .lines()
        .find(|l| l.starts_with(key))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}
fn main() {
    let file = std::env::args().nth(1).unwrap();
    let src = fs::read_to_string(&file).unwrap();
    let p=compile_script_with_large_functions(&format!("if(!globalThis.__bench)globalThis.__bench=(function(console){{\n{src}\nreturn main;}})({{log:function(){{}}}});globalThis.__bench();"),262144).unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    t.set_wall_clock(Some(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }));
    if std::env::var_os("BENCH_JIT").is_some() {
        assert!(ruvex_jit::install(&mut t, Default::default()));
        #[cfg(any(feature = "jit", feature = "baseline"))]
        if let Ok(flags) = std::env::var("BENCH_DISABLE") {
            assert!(t.set_jit_disabled(flags.parse().expect("BENCH_DISABLE")));
        }
    }
    #[cfg(feature = "jit")]
    if std::env::var_os("BENCH_PROFILE").is_some() {
        t.profile_jit(profile_clock);
    }
    // Optional line protocol lets a parent alternate already warm
    // processes. Synchronization and output are outside both clocks.
    let gated = std::env::var_os("BENCH_STEP").is_some();
    let mut paid = 0u64;
    for i in 0..20 + usize::from(file.contains("kernels")) {
        if i > 0 {
            t.restart().unwrap();
        }
        if i == 5 {
            #[cfg(any(feature = "jit", feature = "baseline"))]
            {
                t.freeze_jit();
                eprintln!("warm {:?}", t.jit_stats());
            }
            println!("base {} {}", mem("Rss:"), mem("Private_Dirty:"));
        }
        if gated && (5..20).contains(&i) {
            let mut token = String::new();
            assert_ne!(std::io::stdin().read_line(&mut token).unwrap(), 0);
        }
        let mut fuel = 10_000_000_000;
        let c = cpu();
        let start = Instant::now();
        let res = std::hint::black_box(t.resume(&mut fuel));
        let ns = start.elapsed().as_nanos();
        let used = cpu() - c;
        let out = match res {
            Progress::Done(Value::Number(n)) => n.to_string(),
            Progress::Done(Value::String(s)) => format!("s{}", s.len()),
            Progress::Done(Value::Undefined) => "u".into(),
            other => panic!("{other:?}"),
        };
        if (5..20).contains(&i) {
            paid += 10_000_000_000 - fuel;
            println!(
                "{ns} {used} {} {} {out}",
                mem("Rss:"),
                mem("Private_Dirty:")
            );
        }
        #[cfg(any(feature = "jit", feature = "baseline"))]
        if i == 19 {
            eprintln!("end {:?} paid={paid}", t.jit_stats());
        }
    }
}

#[cfg(feature = "jit")]
fn profile_clock() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_nanos() as u64
}
