//! Own-field and dense-array rows from the standalone QuickJS-NG reference.
//! Output is the row name, wrapping checksum and elapsed nanoseconds.
//! The caller supplies the seed, input count and mode for each process.
//!
//! An extra borrowed row checks the same query against one pinned receiver.
//! Both drivers prepare 512 field names and resolve keys before timing.
//! The C loop uses JSAtom integers and a cached JSObject pointer. This loop
//! passes domain-local atom handles to Objects::get, including its recipient
//! and slot checks. The atom heap is immutable throughout both scans.
//! On hits Rust checks for a Number while C reads a known numeric payload.
//!
//! Dense reads are diagnostic. The C helper dispatches on the array class
//! and returns a value that the caller releases with JS_FreeValue. Array::get
//! checks bounds and presence, then returns a decoded scalar copy. Neither
//! driver measures construction, interning, deletion or prototype traversal.
use ruvex_kernel::{
    array::{Array, Limits as ArrayLimits},
    identity::{Domain, Error, with_domain},
    object::{Key, Limits as ObjectLimits, Objects},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const PASSES: usize = 128;
const NAMES: usize = 512;
type Measurements = [(u64, u128); 3];

fn advance(state: &mut u32) -> u16 {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (*state >> 16) as u16
}

fn width(mode: u8) -> u32 {
    match mode {
        1 => 4,
        2 => 32,
        3 => 128,
        _ => 256,
    }
}

fn index(mode: u8, i: usize, raw: u16) -> u32 {
    // Modes 4..=6 transform the reference text before reusing mode 0's
    // lookup policy. Keep those transformations ahead of the index mask.
    let unit = match mode {
        4 => raw >> 8,
        5 => 0xd800 + 1024 * (i & 1) as u16 + (raw & 1023),
        6 => 0xd800 + (raw & 1023),
        _ => raw,
    };
    let n = width(mode);
    match mode {
        1 | 3 => u32::from(unit) & (n - 1),
        2 => (u32::from(unit) & (n - 1)) + n,
        _ => u32::from(unit) & 511,
    }
}

fn indices(mut seed: u32, count: usize, mode: u8) -> Vec<u32> {
    // The reference fills its scalar input first with the same generator.
    for _ in 0..count {
        advance(&mut seed);
    }
    (0..count)
        .map(|i| index(mode, i, advance(&mut seed)))
        .collect()
}

fn time<'d, K: Copy>(
    keys: &[K],
    read: impl Fn(K) -> Result<Option<Scalar<'d>>, Error>,
) -> (u64, u128) {
    let mut sum = 0u64;
    let start = Instant::now();
    for _ in 0..PASSES {
        for &key in black_box(keys) {
            match read(key).expect("valid lookup") {
                Some(Scalar::Number(n)) => sum = sum.wrapping_add(n.to_bits()),
                None => {}
                Some(_) => panic!("expected a numeric property"),
            }
        }
    }
    (sum, start.elapsed().as_nanos())
}

fn measure<'d, L: Layout<'d>>(domain: &mut Domain<'d>, mode: u8, indices: &[u32]) -> Measurements {
    let n = width(mode);
    let deletions = if mode == 3 { n.div_ceil(3) } else { 0 };
    let limits = ObjectLimits {
        objects: 1,
        shapes: 1 + n + deletions,
        shape_keys: n * (n + 1) / 2 + n * deletions,
        properties: n,
        escapes: n,
    };
    let mut fields = Objects::<L>::new(domain, limits).unwrap();
    let object = fields.create().unwrap();
    let mut atoms = domain.heap(NAMES as u32).unwrap();
    let names: [Key<'d>; NAMES] = std::array::from_fn(|i| {
        let key = Key::atom(atoms.insert(format!("field_{i}")).unwrap());
        if i < n as usize {
            fields
                .set(object, key, Scalar::Number(i as f64 + 1.5))
                .unwrap();
        }
        key
    });
    if mode == 3 {
        for &key in names[..n as usize].iter().step_by(3) {
            assert!(fields.delete(object, key).unwrap());
        }
    }
    assert_eq!(fields.property_count(), (n - deletions) as usize);
    let keys: Vec<_> = indices.iter().map(|&i| names[i as usize]).collect();
    let field = time(&keys, |key| fields.get(object, key));
    // The reference holds a stable recipient pointer throughout the scan.
    // Keep both the checked-per-call and the immutable borrow results.
    let receiver = fields.fields(object).unwrap();
    let borrowed = time(&keys, |key| receiver.get(key));
    assert_eq!(field.0, borrowed.0);

    let mut array = Array::<L>::new(
        domain,
        ArrayLimits {
            dense: n,
            sparse: 0,
            escapes: n,
        },
    )
    .unwrap();
    for i in 0..n {
        array.set(i, Scalar::Number(f64::from(i) + 1.5)).unwrap();
    }
    // Only the object row has deletions in mode 3.
    assert_eq!(array.dense_len(), n as usize);
    assert_eq!(array.populated(), n as usize);
    assert_eq!(array.sparse_len(), 0);
    let dense = time(indices, |i| array.get(i));
    [field, dense, borrowed]
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "properties SEED COUNT MODE [scalar|wide|packed|mixed]";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, count, mode, rest @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u32>().map_err(|_| USAGE)?;
    let count = count.parse::<usize>().map_err(|_| USAGE)?;
    let mode = mode.parse::<u8>().map_err(|_| USAGE)?;
    if !(1..=1_000_000).contains(&count) || mode > 6 || rest.len() > 1 {
        return Err(USAGE);
    }
    let layout = rest.first().map_or("wide", String::as_str);
    let keys = indices(seed, count, mode);
    let rows = with_domain(NonZeroU64::MIN, |domain| match layout {
        // Wide stores Scalar directly. There is no preprojected object layout.
        "scalar" | "wide" => Ok(measure::<Wide>(domain, mode, &keys)),
        "packed" => Ok(measure::<Packed>(domain, mode, &keys)),
        "mixed" => Ok(measure::<Mixed>(domain, mode, &keys)),
        _ => Err(USAGE),
    })?;
    for (name, (sum, ns)) in ["field", "dense", "borrowed"].into_iter().zip(rows) {
        println!("{name} {sum} {ns}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn reference_key_boundaries_and_scalar_prefix() {
        for (mode, n, low, high) in [
            (0, 256, 0, 511),
            (1, 4, 0, 3),
            (2, 32, 32, 63),
            (3, 128, 0, 127),
            (4, 256, 0, 255),
            (5, 256, 0, 511),
            (6, 256, 0, 511),
        ] {
            assert_eq!(width(mode), n);
            assert_eq!(index(mode, 0, 0), low);
            assert_eq!(index(mode, 1, u16::MAX), high);
        }
        // Seed zero advances through 0x3c6ef35f before yielding 0x47502932.
        for (mode, key) in [336, 0, 48, 80, 71, 336, 336].into_iter().enumerate() {
            assert_eq!(indices(0, 1, mode as u8), [key]);
        }
    }

    fn checksum(values: &[f64]) -> u64 {
        values
            .iter()
            .fold(0u64, |sum, n| sum.wrapping_add(n.to_bits()))
            .wrapping_mul(128)
    }

    #[test]
    pub fn hits_misses_and_deleted_fields_are_distinct_in_all_layouts() {
        with_domain(NonZeroU64::MIN, |d| {
            let keys = [0, 1, 2, 3, 126, 127];
            let expected = [
                checksum(&[2.5, 3.5, 128.5]),
                checksum(&[1.5, 2.5, 3.5, 4.5, 127.5, 128.5]),
                checksum(&[2.5, 3.5, 128.5]),
            ];
            for result in [
                measure::<Wide>(d, 3, &keys),
                measure::<Packed>(d, 3, &keys),
                measure::<Mixed>(d, 3, &keys),
            ] {
                assert_eq!(result.map(|row| row.0), expected);
            }
            assert_eq!(
                measure::<Packed>(d, 2, &[32, 63]).map(|row| row.0),
                [0, 0, 0]
            );
            let mixed = measure::<Wide>(d, 0, &[0, 255, 256, 511]);
            assert_eq!(mixed.map(|row| row.0), [checksum(&[1.5, 256.5]); 3]);
        });
    }
}
