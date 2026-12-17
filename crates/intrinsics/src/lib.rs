//! Intrinsic global data independent of evaluation or host services.
#![no_std]
extern crate alloc;
mod json;
pub mod math;
pub mod octets;
mod ordinary;
pub mod utf16;
pub use json::{quote_json, valid_raw_json};
mod realm;
pub use ordinary::{append, copy_key, decimal, has_own, is_array, string_index};
pub use realm::{
    Method, adapter_prototype, binary_constructor, error, expose_symbols, install, install_global,
    iterator_family, iterator_prototype, scalar_prototype,
};
use ruvex_value::Value;

/// Initial immutable data properties of the global object.
pub const GLOBAL_CONSTANTS: [(&str, Value); 3] = [
    ("NaN", Value::Number(f64::NAN)),
    ("Infinity", Value::Number(f64::INFINITY)),
    ("undefined", Value::Undefined),
];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn global_constant_identity() {
        assert!(GLOBAL_CONSTANTS[0].1.same_value(Value::Number(f64::NAN)));
        assert!(!GLOBAL_CONSTANTS[2].1.truthy());
    }
}
