//! Opt-in Linux x86-64 numeric loop compiler. Without the feature the host
//! links only the interpreter and retains the same scripting API.
#[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
mod native;
#[cfg(feature = "jit")]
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
    #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
    if config.cache_bytes > 0
        && let Some(compiler) = native::Backend::new(config.dump_ir)
    {
        task.install_jit(Box::new(compiler), config.threshold, config.cache_bytes);
        return true;
    }
    let _ = (task, config);
    false
}
