//! Own-property diagnostic with immutable layouts shared by all rows.
use ruvex_kernel::object::{Limits, Objects};

fn limits(objects: u32, properties: u32, shapes: u32, shape_keys: u32) -> Limits {
    Limits {
        objects,
        properties,
        shapes,
        shape_keys,
        escapes: 0,
    }
}

#[path = "field_driver.rs"]
mod field_driver;

use field_driver::replace_checked as replace;

fn reserve_properties<'d, L: ruvex_kernel::value::Layout<'d>>(_: &mut Objects<'d, L>, _: usize) {
    unreachable!("private dictionary option")
}

fn reserve_indices<'d, L: ruvex_kernel::value::Layout<'d>>(
    _: &mut Objects<'d, L>,
    _: &[ruvex_kernel::identity::Local<'d>],
    _: &[usize],
) {
    unreachable!("private dictionary option")
}

#[inline]
fn scan_rows<'d, L: ruvex_kernel::value::Layout<'d>, const N: usize>(
    _: &Objects<'d, L>,
    _: [ruvex_kernel::identity::Local<'d>; N],
    _: &field_driver::Atoms<'d>,
) -> [u64; N] {
    unreachable!("private dictionary option")
}

fn visit_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    _store: &mut Objects<'d, L>,
    _rows: &[ruvex_kernel::identity::Local<'d>],
    _atoms: &field_driver::Atoms<'d>,
    _: bool,
) -> u64 {
    unreachable!("private dictionary option")
}
fn prepared_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    _: &mut Objects<'d, L>,
    _: &[ruvex_kernel::identity::Local<'d>],
    _: &field_driver::Atoms<'d>,
    _: Option<&str>,
    _: usize,
) -> (u64, usize) {
    unreachable!("private dictionary option")
}

fn main() -> Result<(), &'static str> {
    field_driver::run()
}
fn configure_growth<'d, L: ruvex_kernel::value::Layout<'d>>(_: &mut Objects<'d, L>, _: usize) {
    unreachable!("private dictionary option")
}
