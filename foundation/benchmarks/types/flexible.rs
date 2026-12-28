//! Measure the same receiver operations with a shared prefix and private edits.
#[path = "../runtime/profile.rs"]
mod profile;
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
type Objects<'d, L> =
    ruvex_kernel::object::adaptive::Objects<'d, L, INLINE, BRANCHES, profile::Selected>;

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

// The direct timer can measure one traversal without paying for a
// runtime mode check at each receiver. Prepared batches always use 32.
const DIRECT_PASSES: usize = match option_env!("FIELD_DIRECT_PASSES") {
    Some(s) if matches!(s.as_bytes(), b"1") => 1,
    Some(s) if matches!(s.as_bytes(), b"32") => 32,
    None => 32,
    _ => panic!("FIELD_DIRECT_PASSES must be 1 or 32"),
};

fn visit_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    linear: bool,
) -> u64 {
    use field_driver::{bits, fold};
    // The direct consumer reads the same numeric tag and bits as the
    // reference. Keep the full scalar visitor as a separate control.
    macro_rules! scan {
        ($source:expr, |$plan:ident, $row:ident, $accept:ident| $visit:expr) => {{
            let source = $source;
            let mut scanned = 0;
            for _ in 0..DIRECT_PASSES {
                let mut total = 0;
                let $plan = std::hint::black_box(source);
                for &$row in rows {
                    let mut part = 0;
                    let mut $accept = |key, raw: u64| {
                        let atom = field_driver::resolve_atom(key, atoms).expect("live atom");
                        part = fold(part, raw + u64::from(*atom));
                        Ok(())
                    };
                    ($visit).unwrap();
                    total = fold(total, part);
                }
                scanned = fold(scanned, total);
            }
            scanned
        }};
    }
    if linear {
        scan!(&store.linearize(), |plan, row, accept| plan
            .try_for_each(row, |key, v| accept(key, bits(v))))
    } else if option_env!("FIELD_SCALAR_SCAN").is_some() {
        scan!(&*store, |plan, row, accept| plan
            .try_for_each_field(row, |key, v| accept(key, bits(v))))
    } else {
        let mut scanned = 0;
        for _ in 0..DIRECT_PASSES {
            let plan = std::hint::black_box(&*store);
            let mut total = 0;
            macro_rules! visit {
                ($view:expr) => {{
                    let mut part = 0;
                    $view
                        .try_for_each_ref(|field| {
                            #[cfg(feature = "table-atoms")]
                            let (atom, slot) = field.table_atom(atoms)?;
                            #[cfg(not(feature = "table-atoms"))]
                            let (atom, slot) = field.atom(atoms)?;
                            let n = slot.number()?.expect("expected a numeric field");
                            part = fold(part, (n.to_bits() >> 24) + u64::from(*atom));
                            Ok(())
                        })
                        .unwrap();
                    total = fold(total, part);
                }};
            }
            if option_env!("FIELD_PHYSICAL_SCAN").is_some() {
                // Only this optional full-store measurement requests slot order.
                for (_, view) in plan.scans() {
                    visit!(view);
                }
            } else {
                for &id in rows {
                    visit!(plan.scan(id).unwrap());
                }
            }
            scanned = fold(scanned, total);
        }
        scanned
    }
}
// Include construction and destruction in the measured interval. Hold no
// cached property offsets or copied values across independent borrows.
fn prepared_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    _: Option<&str>,
    passes: usize,
) -> (u64, usize) {
    use field_driver::{bits, fold};
    let mut scanned = 0;
    let mut bytes = 0;
    let mode = std::env::var("FIELD_PREPARE_SCAN").expect("validated scan mode");
    for _ in 0..32 / passes {
        macro_rules! scan_batch {
            ($heap:ident, $table:ident) => {{
                #[cfg(feature = "table-atoms")]
                let plan = store.$table(rows, atoms, store.property_count()).unwrap();
                #[cfg(not(feature = "table-atoms"))]
                let plan = store.$heap(rows, atoms, store.property_count()).unwrap();
                bytes = bytes.max(plan.retained_bytes());
                for _ in 0..passes {
                    let mut total = 0;
                    std::hint::black_box(&plan).for_each_row(|row| {
                        let mut part = 0;
                        row.try_for_each_ref(|atom, slot| {
                            let number = slot.number()?.expect("expected a numeric field");
                            part = fold(
                                part,
                                (number.to_bits() >> 24)
                                    + u64::from(*std::borrow::Borrow::<u32>::borrow(&atom)),
                            );
                            Ok(())
                        })
                        .unwrap();
                        total = fold(total, part);
                    });
                    scanned = fold(scanned, total);
                }
            }};
        }
        if mode == "tokens" {
            scan_batch!(token_fields, table_token_fields);
        } else if mode == "atoms" {
            scan_batch!(bind_atoms, bind_table);
        } else {
            // Iterate both kinds of borrowed rows with the same consumer.
            macro_rules! visit_rows {
                ($rows:expr) => {{
                    for _ in 0..passes {
                        let mut total = 0;
                        for view in $rows {
                            let mut part = 0;
                            view.try_for_each(|key, v| {
                                let atom = field_driver::resolve_atom(key, atoms).unwrap();
                                part = fold(part, bits(v) + u64::from(*atom));
                                Ok(())
                            })
                            .unwrap();
                            total = fold(total, part);
                        }
                        scanned = fold(scanned, total);
                    }
                }};
            }
            if mode == "fields" {
                let batch = store.borrow_fields(rows, store.property_count()).unwrap();
                bytes = bytes.max(batch.retained_bytes());
                visit_rows!(std::hint::black_box(&batch).rows());
            } else {
                let mut views = ruvex_memory::StdVec::new();
                ruvex_memory::reserve_to(&mut views, rows.len(), rows.len()).unwrap();
                for &row in rows {
                    views.push_reserved(store.scan(row).unwrap());
                }
                bytes = bytes.max(views.retained_bytes());
                visit_rows!(std::hint::black_box(views.as_slice()));
            }
        }
    }
    (scanned, bytes)
}

fn main() -> Result<(), &'static str> {
    field_driver::run()
}
fn configure_growth<'d, L: ruvex_kernel::value::Layout<'d>>(_: &mut Objects<'d, L>, _: usize) {
    unreachable!("private dictionary option")
}
