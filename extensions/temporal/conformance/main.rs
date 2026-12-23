//! Run the regular conformance transport with the Temporal parser.
#[path = "../../../tools/conformance/host/src/main.rs"]
pub mod driver;

fn main() -> std::io::Result<()> {
    driver::run_with(|task| task.enable_temporal(&ruvex_temporal::Temporal))
}
