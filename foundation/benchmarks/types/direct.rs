//! Ordered direct properties with the same workload as the shared stores.
use ruvex_kernel::object::Limits;

const INLINE: usize = match option_env!("FIELD_INLINE") {
    None => 2,
    Some(s) => match s.as_bytes() {
        b"0" => 0,
        b"1" => 1,
        b"2" => 2,
        b"4" => 4,
        _ => panic!("FIELD_INLINE must be 0, 1, 2 or 4"),
    },
};
type Objects<'d, L> = ruvex_kernel::object::direct::Objects<'d, L, INLINE>;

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
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    _: bool,
) -> u64 {
    use field_driver::fold;
    let mut result = 0;
    let passes = match option_env!("FIELD_DIRECT_PASSES") {
        Some("1") => 1,
        None | Some("32") => 32,
        _ => panic!("invalid passes"),
    };
    for _ in 0..passes {
        let store = std::hint::black_box(&*store);
        let mut total = 0;
        for &id in rows {
            let mut part = 0;
            store
                .fields(id)
                .unwrap()
                .try_for_each_ref(|field| {
                    #[cfg(feature = "table-atoms")]
                    let (atom, slot) = field.table_atom(atoms)?;
                    #[cfg(not(feature = "table-atoms"))]
                    let (atom, slot) = field.atom(atoms)?;
                    let n = slot.number()?.expect("numeric field");
                    part = fold(part, (n.to_bits() >> 24) + u64::from(*atom));
                    Ok(())
                })
                .unwrap();
            total = fold(total, part);
        }
        result = fold(result, total);
    }
    result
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
