//! Measure the same receiver operations with a shared prefix and private edits.
use ruvex_kernel::object::Limits;
const INLINE: usize = match option_env!("FIELD_INLINE") {
    None => 0,
    Some(s) => match s.as_bytes() {
        b"0" => 0,
        b"1" => 1,
        b"2" => 2,
        b"4" => 4,
        _ => panic!("FIELD_INLINE must be 0, 1, 2 or 4"),
    },
};
const BRANCHES: usize = match option_env!("FIELD_BRANCHES") {
    None => usize::MAX,
    Some(s) => match s.as_bytes() {
        b"0" => 0,
        b"1" => 1,
        b"2" => 2,
        b"4" => 4,
        _ => panic!("FIELD_BRANCHES must be 0, 1, 2 or 4"),
    },
};
type Objects<'d, L> = ruvex_kernel::object::adaptive::Objects<'d, L, INLINE, BRANCHES>;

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

fn linear_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
) -> u64 {
    use field_driver::{bits, fold};
    let plan = store.linearize();
    let mut scanned = 0;
    for _ in 0..32 {
        let mut total = 0;
        let plan = std::hint::black_box(&plan);
        for &row in rows {
            let mut part = 0;
            plan.try_for_each(row, |key, v| {
                let atom = field_driver::resolve_atom(key, atoms).expect("live atom");
                part = fold(part, bits(v) + u64::from(*atom));
                Ok(())
            })
            .unwrap();
            total = fold(total, part);
        }
        scanned = fold(scanned, total);
    }
    scanned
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
