//! Domain-scoped identities and paged storage. Consumers cannot decode
//! arbitrary integers into local handles.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
mod tagged;
pub use tagged::Tagged;
mod rotating;
pub use rotating::RotatingHeap;
mod identity;
pub use identity::*;
