//! Non-moving handle storage and reachability independent of register layout.
#![no_std]
extern crate alloc;
mod arena;
mod collect;
mod environment;
mod object;
mod roots;
pub use object::{
    CallTarget, Callable, EnumerationStep, FieldName, FieldView, Iteration, Member, Namespace,
    NumericKey, PayloadKey, PropertyValue, Prototype, Realm, Scalar,
};
pub use object::{MethodTable, PropertyKey};
pub use ruvex_object::{Attributes, Data, LENGTH, Resize};
pub use ruvex_value::Symbol;
mod sequence;
#[cfg(test)]
mod tests;
mod text;

pub use arena::{Handle, Heap, HeapStats};
pub use roots::{Root, RootScope};

pub use text::text_charge;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageError {
    Limit,
    Allocation,
    IdentitySpace,
    InvalidHandle,
    Kind,
    Work,
}

impl From<alloc::collections::TryReserveError> for StorageError {
    fn from(_: alloc::collections::TryReserveError) -> Self {
        Self::Allocation
    }
}
