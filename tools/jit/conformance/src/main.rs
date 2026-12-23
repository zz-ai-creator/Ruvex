#[path = "../../../conformance/host/src/main.rs"]
#[allow(dead_code)]
mod host;
use ruvex_jit::{Config, Stats};
use std::io::Write;
fn record(stats: Stats) {
    if (stats.compiled != 0 || stats.rejected != 0)
        && let Some(path) = std::env::var_os("JIT_LOG")
    {
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        let row = format!(
            "{},{},{},{},{},{},{},{}\n",
            stats.compiled,
            stats.entries,
            stats.iterations,
            stats.compile_ns,
            stats.rejected,
            stats.native_fuel,
            stats.guard_misses,
            stats.indexed_reads
        );
        out.write_all(row.as_bytes()).unwrap();
    }
}
fn main() -> std::io::Result<()> {
    host::run_with(|task| {
        let threshold = match std::env::var("RUVEX_JIT").as_deref() {
            Ok("force") => 1,
            Ok("auto") => 1000,
            _ => return Ok(()),
        };
        assert!(ruvex_jit::install(
            task,
            Config {
                threshold,
                ..Config::default()
            }
        ));
        task.report_jit_on_drop(record);
        Ok(())
    })
}
