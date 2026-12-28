//! Non-moving handle storage and reachability independent of register layout.
#![no_std]
extern crate alloc;
mod arena;
mod saved;
pub use saved::SavedSlots;
mod reuse;
pub use reuse::{ReusePolicy, ReuseStats, Traffic};
#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
pub use ruvex_buffer::SharedBlock;
pub use ruvex_buffer::Update;
mod realms;
mod regexp;
pub use regexp::RegExpStatics;
mod collect;
mod environment;
mod object;
mod private;
mod requests;
mod waiters;
pub use private::PrivateElement;
pub use requests::HostRequest;
mod roots;
pub use object::{
    Accessors, AssignmentTarget, CallTarget, Callable, CollectionKind, EnumerationStep, FieldName,
    FieldView, GeneratorFrame, GeneratorState, Iteration, Job, Member, MemberStep, MemoryRead,
    Namespace, NumericKey, OwnAssignment, PayloadKey, PayloadKind, PropertyValue, Prototype, Realm,
    SavedFrame, Scalar, Settlement, payloads,
};
pub use object::{MethodTable, PropertyKey, SharedValues, SymbolLookup};
pub use ruvex_object::{Attributes, Data, LENGTH, LiteralLayout, Resize, SharedLayout};
pub use ruvex_value::Symbol;
mod dense;
pub use dense::CallSnapshot;
mod sequence;
#[cfg(test)]
mod tests;
mod text;

pub use arena::{Handle, Heap, HeapStats};
pub use object::{Element, IndexedWrites, NumberFields};
pub use roots::{Root, RootScope};

pub use text::{PreparedText, text_charge};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageError {
    UninitializedBinding,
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
