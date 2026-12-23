//! Run the regular conformance transport with the bundled locale provider.
#[path = "../../../tools/conformance/host/src/main.rs"]
pub mod driver;

fn main() -> std::io::Result<()> {
    driver::run_with(|task| {
        #[cfg(feature = "temporal-provider")]
        task.enable_temporal(&ruvex_temporal::Temporal)?;
        task.enable_intl(&ruvex_icu4x::Icu4x)
    })
}
