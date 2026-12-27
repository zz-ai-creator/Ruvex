//! Private source boundary for the packed identity codec. Compiling this
//! module here keeps payload reconstruction inside the kernel. Use the
//! standalone ruvex-identity crate when packed value access is not required.
#[path = "../../identity/src/identity.rs"]
mod implementation;
pub use implementation::*;
