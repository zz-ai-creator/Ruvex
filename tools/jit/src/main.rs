use ruvex_engine::{Task, compile_script};
fn main() -> Result<(), String> {
    let mut config = ruvex_jit::Config::default();
    let mut enabled = false;
    #[cfg(feature = "jit")]
    let mut disabled = Default::default();
    let mut stats = false;
    let mut file = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--jit" => enabled = true,
            #[cfg(feature = "jit")]
            "--jit-disable" => {
                disabled = args
                    .next()
                    .ok_or("missing switches")?
                    .parse()
                    .map_err(str::to_string)?;
                enabled = true;
            }
            "--no-jit" => enabled = false,
            "--jit-force" => {
                enabled = true;
                config.threshold = 1
            }
            "--jit-stats" => stats = true,
            "--jit-dump-ir" => config.dump_ir = true,
            "--jit-threshold" => {
                config.threshold = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid threshold")?
            }
            "--jit-cache-size" => {
                config.cache_bytes = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid cache size")?
            }
            _ if !a.starts_with('-') && file.is_none() => file = Some(a),
            _ => return Err(format!("unexpected argument: {a}")),
        }
    }
    let src = std::fs::read_to_string(
        file.ok_or("usage: ruvex-jit [--jit|--jit-force] [--jit-stats] file.js")?,
    )
    .map_err(|e| e.to_string())?;
    let p = compile_script(&src).map_err(|e| format!("{e:?}"))?;
    let mut task = Task::start(&p, 1 << 20).map_err(|e| format!("{e:?}"))?;
    if enabled && !ruvex_jit::install(&mut task, config) {
        eprintln!("JIT unavailable; using interpreter")
    } else if enabled {
        #[cfg(feature = "jit")]
        assert!(task.set_jit_disabled(disabled));
    }
    let result = task.resume(&mut 10_000_000_000);
    println!("{result:?}");
    let ok = matches!(result, ruvex_engine::Progress::Done(_));
    #[cfg(any(feature = "jit", feature = "baseline"))]
    if stats {
        eprintln!("{:?}", task.jit_stats());
    }
    let _ = stats;
    if ok {
        Ok(())
    } else {
        Err("script failed or exhausted fuel".into())
    }
}
