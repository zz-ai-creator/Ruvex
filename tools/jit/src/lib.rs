//! Opt-in native numeric region compiler. Without the feature the host
//! links only the interpreter and retains the same scripting API.
#[cfg(all(
    any(feature = "jit", feature = "baseline"),
    any(
        all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64"),
            target_endian = "little"
        ),
        all(target_os = "windows", target_arch = "x86_64")
    )
))]
mod baseline;
#[cfg(all(
    feature = "jit",
    any(
        all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64"),
            target_endian = "little"
        ),
        all(target_os = "windows", target_arch = "x86_64")
    )
))]
mod native;
#[cfg(all(
    all(feature = "baseline", not(feature = "jit")),
    any(
        all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64"),
            target_endian = "little"
        ),
        all(target_os = "windows", target_arch = "x86_64")
    )
))]
#[path = "native/platform.rs"]
mod platform;
#[cfg(any(feature = "jit", feature = "baseline"))]
pub use ruvex_vm::jit::Stats;

#[derive(Clone, Copy)]
pub struct Config {
    pub threshold: u32,
    pub cache_bytes: usize,
    pub dump_ir: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            threshold: 1000,
            cache_bytes: 4 << 20,
            dump_ir: false,
        }
    }
}
pub fn install(task: &mut ruvex_vm::Task<'_>, config: Config) -> bool {
    #[cfg(all(
        feature = "jit",
        any(
            all(
                any(target_os = "linux", target_os = "macos"),
                any(target_arch = "x86_64", target_arch = "aarch64"),
                target_endian = "little"
            ),
            all(target_os = "windows", target_arch = "x86_64")
        )
    ))]
    if config.cache_bytes > 0
        && let Some(compiler) = native::Backend::new(config.dump_ir)
    {
        task.install_jit(Box::new(compiler), config.threshold, config.cache_bytes);
        return true;
    }
    #[cfg(all(
        all(feature = "baseline", not(feature = "jit")),
        any(
            all(
                any(target_os = "linux", target_os = "macos"),
                any(target_arch = "x86_64", target_arch = "aarch64"),
                target_endian = "little"
            ),
            all(target_os = "windows", target_arch = "x86_64")
        )
    ))]
    if config.cache_bytes > 0 {
        task.install_jit(
            Box::new(baseline::Light),
            config.threshold,
            config.cache_bytes,
        );
        return true;
    }
    let _ = (task, config);
    false
}
