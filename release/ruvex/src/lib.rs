#![no_std]
#![doc = include_str!("../README.md")]

mod source;
mod syntax;

pub use source::Span;
pub use syntax::{Error, ErrorKind, Form, MAX_BYTES, Node, Tree, parse};
