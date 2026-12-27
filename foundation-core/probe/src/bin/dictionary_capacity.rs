//! Private dictionary header and retained capacity at small growth boundaries.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::num::NonZeroU64;

fn measure<'d, L: Layout<'d>>(d: &mut Domain<'d>, name: &str) {
    let mut atoms = d.heap(33).unwrap();
    let keys: Vec<_> = (0..33)
        .map(|i| Key::atom(atoms.insert(i).unwrap()))
        .collect();
    for limit in [4, 8, 16, 64, 65536] {
        let mut store = Dictionary::<L>::new(
            d,
            Limits {
                objects: 1,
                properties: limit,
                escapes: 0,
            },
        )
        .unwrap();
        let row = store.create().unwrap();
        let header = size_of_val(&store);
        for count in 0..=keys.len().min(limit as usize) {
            if count != 0 {
                store
                    .set(row, keys[count - 1], Scalar::Number(count as f64))
                    .unwrap();
            }
            assert_eq!(store.property_count(), count);
            println!("{name} {limit} {count} {header} {}", store.retained_bytes());
        }
        store.remove(row).unwrap();
        let retained = store.retained_bytes();
        store.trim().unwrap();
        assert_eq!(store.property_count(), 0);
        assert!(store.retained_bytes() <= retained);
        println!("{name} {limit} removed {header} {retained}");
        println!("{name} {limit} trimmed {header} {}", store.retained_bytes());
    }
}
fn main() {
    with_domain(NonZeroU64::MIN, |d| {
        measure::<Wide>(d, "wide");
        measure::<Packed>(d, "packed");
        measure::<Mixed>(d, "mixed");
    });
}
