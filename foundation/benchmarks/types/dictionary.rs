//! Own-property diagnostic with private mutable rows and no shape history.
use ruvex_kernel::{
    identity::Local,
    object::{
        Key,
        dictionary::{Dictionary as Objects, Limits},
    },
    value::{Layout, Scalar},
};

fn limits(objects: u32, properties: u32, _shapes: u32, _shape_keys: u32) -> Limits {
    Limits {
        objects,
        properties,
        escapes: 0,
    }
}

#[path = "field_driver.rs"]
mod field_driver;

fn replace<'d, L: Layout<'d>>(
    store: &mut Objects<'d, L>,
    row: Local<'d>,
    work: &[Key<'d>],
) -> u128 {
    let Some(mode) = std::env::var_os("FIELD_HELD_WRITE") else {
        return field_driver::replace_checked(store, row, work);
    };
    let mut edit = store.edit(row).unwrap();
    if mode == "batch" {
        let start = std::time::Instant::now();
        edit.set_many(
            work.iter()
                .enumerate()
                .map(|(i, &key)| (key, Scalar::Number(i as f64))),
        )
        .unwrap();
        return start.elapsed().as_nanos();
    }
    if mode == "existing" {
        let start = std::time::Instant::now();
        for (i, &key) in work.iter().enumerate() {
            assert!(edit.replace(key, Scalar::Number(i as f64)).unwrap());
        }
        return start.elapsed().as_nanos();
    }
    let start = std::time::Instant::now();
    for (i, &key) in work.iter().enumerate() {
        edit.set(key, Scalar::Number(i as f64)).unwrap();
    }
    start.elapsed().as_nanos()
}

fn reserve_properties<'d, L: ruvex_kernel::value::Layout<'d>>(
    store: &mut Objects<'d, L>,
    total: usize,
) {
    store.reserve_properties(total).unwrap();
}

fn reserve_indices<'d, L: Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[Local<'d>],
    lengths: &[usize],
) {
    for (&row, &total) in rows.iter().zip(lengths) {
        store.edit(row).unwrap().reserve_index(total).unwrap();
    }
}

#[inline]
fn scan_rows<'d, L: ruvex_kernel::value::Layout<'d>, const N: usize>(
    store: &Objects<'d, L>,
    rows: [ruvex_kernel::identity::Local<'d>; N],
    atoms: &field_driver::Atoms<'d>,
) -> [u64; N] {
    store
        .reduce_rows(rows, 0, |sum, key, value| {
            let token = *field_driver::resolve_atom(key, atoms).expect("live atom");
            field_driver::fold(sum, field_driver::bits(value) + u64::from(token))
        })
        .unwrap()
}

fn visit_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    _: bool,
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
    store: &mut Objects<'d, L>,
    rows: &[ruvex_kernel::identity::Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    rebuild: Option<&str>,
    passes: usize,
) -> (u64, usize) {
    if std::env::var_os("FIELD_PREPARE_SCAN").as_deref() == Some(std::ffi::OsStr::new("keys")) {
        return scan_plan(store, rows, rebuild, passes, Ok, |key| {
            *field_driver::resolve_atom(key, atoms).expect("live atom")
        });
    }
    scan_plan(
        store,
        rows,
        rebuild,
        passes,
        |key| {
            field_driver::resolve_atom(key, atoms)
                .copied()
                .ok_or(ruvex_kernel::identity::Error::Invalid)
        },
        |token| token,
    )
}

// Keep the traversal identical while moving atom resolution across the
// preparation boundary. Both variants read the live column on every pass.
fn scan_plan<'d, L: Layout<'d>, T: Copy>(
    store: &mut Objects<'d, L>,
    rows: &[Local<'d>],
    rebuild: Option<&str>,
    passes: usize,
    token: impl Fn(Key<'d>) -> Result<T, ruvex_kernel::identity::Error> + Copy,
    resolve: impl Fn(T) -> u32,
) -> (u64, usize) {
    use field_driver::{bits, fold};
    let mut spare: Option<ruvex_kernel::object::dictionary::ScanBuffer<T>> = None;
    let mut scanned = 0;
    let mut bytes = 0;
    let builds = 32 / passes;
    for _ in 0..builds {
        let plan = match spare.take() {
            Some(buffer) => buffer.prepare(store, rows, token),
            None => store.prepare_scan(rows, store.property_count(), token),
        }
        .unwrap();
        bytes = bytes.max(plan.retained_bytes());
        for _ in 0..passes {
            let mut total = 0;
            std::hint::black_box(&plan).for_each_row(|row| {
                let mut part = 0;
                for (&atom, result) in row.entries() {
                    let value = result.unwrap();
                    part = fold(part, bits(value) + u64::from(resolve(atom)));
                }
                total = fold(total, part);
            });
            scanned = fold(scanned, total);
        }
        if rebuild == Some("reuse") {
            spare = plan.recycle(bytes);
        }
    }
    (scanned, bytes)
}

fn main() -> Result<(), &'static str> {
    field_driver::run()
}
fn configure_growth<'d, L: Layout<'d>>(store: &mut Objects<'d, L>, bytes: usize) {
    store.set_growth_allowance(bytes);
}
