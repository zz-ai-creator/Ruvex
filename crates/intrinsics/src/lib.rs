//! Intrinsic global data independent of evaluation or host services.
#![no_std]
extern crate alloc;
mod json;
pub mod math;
pub mod octets;
mod ordinary;
pub mod utf16;
pub use json::{quote_json, quote_json_into, valid_raw_json};
mod realm;
pub use ordinary::{append, copy_key, decimal, has_own, is_array, string_index};
#[cfg(feature = "intl")]
pub use realm::install_intl;
pub use realm::{
    Method, adapter_prototype, async_prototype, binary_constructor, collection_family,
    collection_iterator, disposable_family, duration_prototype, error, error_name, expose_symbols,
    generator_family, install, install_global, instant_prototype, internal_method, iterator_family,
    iterator_prototype, month_day_prototype, plain_date_prototype, plain_date_time_prototype,
    plain_time_prototype, promise_callback, promise_family, proxy_revoker, reference_family,
    regexp_iterator_prototype, scalar_prototype, species_key, weak_family, year_month_prototype,
    zoned_date_time_prototype,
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
