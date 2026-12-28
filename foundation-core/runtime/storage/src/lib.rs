//! Owner-managed cells and point-in-time projections.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
pub mod cells;
pub mod order;
pub mod projection;
pub mod slots;
