//! Select exactly one probe profile. An all-features correctness build
//! uses the default, just like a build without a profile flag.
#[cfg(any(
    all(feature = "bench-compact", feature = "bench-throughput"),
    not(any(feature = "bench-compact", feature = "bench-throughput"))
))]
pub use ruvex_memory::Balanced as Selected;
#[cfg(all(feature = "bench-compact", not(feature = "bench-throughput")))]
pub use ruvex_memory::Compact as Selected;
#[cfg(all(feature = "bench-throughput", not(feature = "bench-compact")))]
pub use ruvex_memory::Throughput as Selected;
