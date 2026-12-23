//! CLI builds with optional providers have an independent dependency lock.
#[path = "../../apps/cli/src/command.rs"]
mod command;

#[cfg(not(any(feature = "intl", feature = "temporal")))]
use ruvex_engine::execute_with_clock;

#[cfg(any(feature = "intl", feature = "temporal"))]
fn execute_with_clock(
    program: &ruvex_engine::Program,
    fuel: u64,
    frame_bytes: usize,
    clock: Option<fn() -> i64>,
) -> Result<ruvex_engine::Value, ruvex_engine::Error> {
    use ruvex_engine::{Error, execute_configured};
    execute_configured(program, fuel, frame_bytes, |task| {
        task.set_wall_clock(clock);
        #[cfg(feature = "temporal")]
        task.enable_temporal(&ruvex_temporal::Temporal)
            .map_err(Error::Storage)?;
        #[cfg(feature = "intl")]
        task.enable_intl(&ruvex_icu4x::Icu4x)
            .map_err(Error::Storage)?;
        Ok(())
    })
}

const PROVIDERS: (bool, bool) = (cfg!(feature = "intl"), cfg!(feature = "temporal"));

fn main() -> std::process::ExitCode {
    command::main()
}
