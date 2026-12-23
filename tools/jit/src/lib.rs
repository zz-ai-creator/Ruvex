//! Backend-neutral compiler interface for VM-owned transitions.
//!
//! A backend cannot publish an arbitrary exit or report guest completion.
//! ```compile_fail
//! use ruvex_jit::{Exit, Reason};
//! let fake = Exit { pc: usize::MAX, reason: Reason::Continue, retired: 0 };
//! ```
#![no_std]

extern crate alloc;
mod entry;
mod execution;
pub mod ir;

pub use entry::Unit;
pub use execution::{Compiled, Compiler, Executable};
pub use ruvex_vm::jit::{Action, Entry, Exit, FrameState, Operand, Reason, Session, Step};
