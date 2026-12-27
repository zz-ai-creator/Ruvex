//! Optional aggregate for consumers using several native types together.
//! Type implementations depend on their direct prerequisites only.
#![no_std]
#![forbid(unsafe_code)]
pub use ruvex_array as array;
pub use ruvex_collection as collection;
pub use ruvex_identity as identity;
pub use ruvex_magnitude as bigint;
pub use ruvex_number::{numeric, primitive};
pub use ruvex_object as object;
pub use ruvex_typed as typed;
pub use ruvex_value as value;
