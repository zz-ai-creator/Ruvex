//! Immutable text addressed by UTF-16 code unit. Every u16 is valid, including
//! unpaired surrogates. [`View`] borrows an existing slice or inline sequence.
//! [`Flat`] owns an independent inline value or an exact-length heap payload.
//! [`pooled`] provides scoped owners with reusable overflow blocks.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod flat;
mod view;

pub use flat::{Flat, Limits, TINY_LATIN1, TINY_UTF16};
pub use ruvex_kernel::identity::Error;
pub use view::View;
pub mod pooled;
pub mod store;
