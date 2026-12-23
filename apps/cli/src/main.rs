mod command;
use ruvex_engine::execute_with_clock;

/// Core Temporal support does not require an external provider.
const PROVIDERS: (bool, bool) = (false, false);

fn main() -> std::process::ExitCode {
    command::main()
}
