//! Linux x86-64 steady-state harness. One source for the three Ruvex builds.
use ruvex_engine::{Progress, Task, Value, compile_script_with_large_functions};
use std::{fs, time::Instant};
#[allow(unsafe_code)]
fn cpu() -> i64 {
    unsafe extern "C" {
        fn clock_gettime(id: i32, time: *mut [i64; 2]) -> i32;
    }
    let mut t = [0; 2];
    // SAFETY: on Linux x86-64 timespec is two i64s, clock 2 is process CPU.
    assert_eq!(unsafe { clock_gettime(2, &mut t) }, 0);
    t[0] * 1_000_000_000 + t[1]
}
fn memory(key: &str) -> u64 {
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
    #[cfg(g1_native)]
    if std::env::args().nth(1).as_deref() == Some("--g1-candidate") {
        println!("{}", ruvex_native::evaluation_phase());
        return;
    }
    let src = fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let p=compile_script_with_large_functions(&format!("if(!globalThis.__g1)globalThis.__g1=(function(){{\n{src}\nreturn main;}})();globalThis.__g1();"),262144).unwrap();
    let mut task = Task::with_limits(&p, 1 << 20, 1536 << 20).unwrap();
    #[cfg(g1_native)]
    if std::env::var_os("G1_ENABLE").is_some() {
        if let Ok(phase) = std::env::var("G1_PHASE") {
            ruvex_native::experiment::<128>(&mut task, phase.parse().unwrap());
        } else {
            ruvex_native::install_evaluation(&mut task);
        }
    }
    let short = std::env::var_os("G1_SHORT").is_some();
    #[cfg(g1_native)]
    let mut freeze_ns = 0;
    for i in 0..if short { 5 } else { 9 } {
        if i > 0 {
            task.restart().unwrap();
        }
        if i == 2 {
            #[cfg(g1_native)]
            let freezing = Instant::now();
            #[cfg(g1_native)]
            {
                task.freeze_accelerator();
                freeze_ns = freezing.elapsed().as_nanos();
            }
            #[cfg(g1_native)]
            if std::env::var_os("G1_TRACE").is_some() {
                eprintln!("freeze_ns {}", freeze_ns);
                eprintln!("warm {:?}", task.accelerator_stats());
            }
            println!("base {} {}", memory("Rss:"), memory("Private_Dirty:"));
        }
        #[cfg(g1_native)]
        let before = task.accelerator_stats();
        let mut fuel = 10_000_000_000u64;
        let c = cpu();
        let start = Instant::now();
        let v = std::hint::black_box(task.resume(&mut fuel));
        let elapsed = start.elapsed().as_nanos();
        let used = cpu() - c;
        let value = match v {
            Progress::Done(Value::Number(n)) => n.to_string(),
            Progress::Done(Value::Undefined) => "u".into(),
            Progress::Done(Value::String(s)) => format!("s{}", s.len()),
            other => panic!("unexpected {other:?}"),
        };
        if i < 2 {
            continue;
        }
        let paid = 10_000_000_000 - fuel;
        #[cfg(g1_native)]
        let counts = {
            let s = task.accelerator_stats();
            if s.boundary_ns != before.boundary_ns {
                eprintln!(
                    "boundary {} {}",
                    s.boundary_ns[0] - before.boundary_ns[0],
                    s.boundary_ns[1] - before.boundary_ns[1]
                );
            }
            if s.timing != before.timing || s.misses != before.misses {
                eprintln!(
                    "ns {:?} misses {:?}",
                    core::array::from_fn::<_, 4, _>(|i| s.timing[i] - before.timing[i]),
                    core::array::from_fn::<_, 4, _>(|i| s.misses[i] - before.misses[i])
                );
            }
            if std::env::var_os("G1_TRACE").is_some() {
                if s.long_lengths != before.long_lengths {
                    eprintln!(
                        "long {:?}",
                        core::array::from_fn::<_, 96, _>(|k| s.long_lengths[k / 32][k % 32]
                            - before.long_lengths[k / 32][k % 32])
                    );
                }
                eprintln!(
                    "paths {:?}",
                    core::array::from_fn::<_, 10, _>(|i| s.paths[i] - before.paths[i])
                );
                eprintln!(
                    "detail {} {:?} {:?} {}",
                    s.miss_ns - before.miss_ns,
                    core::array::from_fn::<_, 6, _>(|k| s.refused[k] - before.refused[k]),
                    core::array::from_fn::<_, 32, _>(|k| s.lengths[k] - before.lengths[k]),
                    s.contracted - before.contracted
                );
            }
            assert_eq!(before.compile_ns, s.compile_ns);
            [
                s.retired - before.retired,
                s.entries - before.entries,
                s.deopts - before.deopts,
                s.osr - before.osr,
                s.bytes as u64,
                (s.compile_ns
                    + if cfg!(feature = "g1-third") {
                        freeze_ns
                    } else {
                        0
                    }) as u64,
            ]
        };
        #[cfg(not(g1_native))]
        let counts = [0u64; 6];
        let [native, entries, deopts, osr, bytes, compile] = counts;
        assert!(native <= paid);
        println!(
            "{elapsed} {used} {} {} {value} {paid} {native} {entries} {deopts} {osr} {bytes} {compile}",
            memory("Rss:"),
            memory("Private_Dirty:")
        );
    }
}
