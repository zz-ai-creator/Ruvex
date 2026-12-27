//! Domain-scoped identities and paged storage. Consumers cannot decode
//! arbitrary integers into local handles.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
// The standalone facade intentionally excludes the kernel's private codecs.
#[allow(dead_code)]
mod identity;
pub use identity::*;
