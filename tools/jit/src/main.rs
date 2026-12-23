use ruvex_engine::{Task, compile_script};
fn main() -> Result<(), String> {
    let mut config = ruvex_jit::Config::default();
    let mut enabled = false;
    #[cfg(feature = "jit")]
    let mut disabled = Default::default();
    let mut stats = false;
    #[cfg(feature = "jit")]
    let mut profile = None;
    let mut file = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            #[cfg(feature = "jit")]
            "--jit-profile" | "--jit-profile-json" | "--jit-dump-regions" | "--jit-exit-stats" => {
                enabled = true;
                profile = Some(a);
            }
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
        #[cfg(feature = "jit")]
        if profile.is_some() {
            task.profile_jit(profile_clock);
        }
    }
    let result = task.resume(&mut 10_000_000_000);
    println!("{result:?}");
    let ok = matches!(result, ruvex_engine::Progress::Done(_));
    #[cfg(any(feature = "jit", feature = "baseline"))]
    if stats {
        eprintln!("{:?}", task.jit_stats());
    }
    #[cfg(feature = "jit")]
    if let Some(mode) = profile {
        if mode == "--jit-dump-regions" {
            for stage in ["installed", "frozen"] {
                if stage == "frozen" {
                    task.freeze_jit();
                }
                task.visit_jit_images(|leaf, pc, alt, bytes| {
                    eprint!(
                        "{stage} leaf={leaf} pc={pc} alt={alt} size={} machine=",
                        bytes.len()
                    );
                    for b in bytes {
                        eprint!("{b:02x}");
                    }
                    eprintln!();
                });
            }
        }
        task.visit_jit_profile(|leaf, pc, h, bytes, reason| {
            if mode == "--jit-profile-json" {
                eprintln!(
                    r#"{{"leaf":{leaf},"pc":{pc},"status":"{reason}","code_bytes":{bytes},"before_ns":{},"kernel_ns":{},"after_ns":{},"period":{},"field_write":{},"folded_rows":{},"linked":{},"instructions":{},"calls":{},"jumps":{},"side_exit":{},"integer":{},"misses":{},"attempts":{},"hits":{},"guards":{},"deopts":{},"fuel":{},"compile_ns":{},"total_ns":{}}}"#,
                    h.before_ns,h.kernel_ns,h.after_ns,h.periodic,h.field_write,h.folded_rows,h.linked,h.instructions,h.calls,h.jumps,h.side_exit,h.integer,h.misses,h.attempts, h.hits, h.guards, h.deopts, h.native_fuel, h.compile_ns, h.total_ns
                );
                return;
            }
            if mode == "--jit-exit-stats" && h.hits == h.attempts && h.deopts == 0 {
                return;
            }
            eprintln!("leaf={leaf} pc={pc} {reason} bytes={bytes} {h:?}");
            if mode == "--jit-dump-regions" {
                let (start,end) = if leaf {
                    (pc,pc.saturating_add(64).min(p.words().len()))
                } else if let Some(branch)=pc.checked_sub(1).and_then(|at|p.at(at)) {
                    (pc.saturating_add_signed(branch.displacement() as isize),pc)
                } else {return;};
                let mut frontier=start;
                for at in start..end {
                    let Some(d)=p.at(at) else{break;};
                    eprintln!("  {at} {:?} {} {} {}",d.op,d.a,d.b,d.c);
                    use ruvex_bytecode::Op::*;
                    if matches!(d.op,IfTrue|IfFalse|Jump) {
                        frontier=frontier.max((at+1).saturating_add_signed(d.displacement() as isize));
                    }
                    if leaf && d.op==Return && at>=frontier{break;}
                }
            }
        });
    }
    let _ = stats;
    if ok {
        Ok(())
    } else {
        Err("script failed or exhausted fuel".into())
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
