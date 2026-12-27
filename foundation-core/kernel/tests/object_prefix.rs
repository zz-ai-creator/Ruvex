use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Error, with_domain},
    object::{Key, Limits, Objects},
    value::{Packed, Scalar},
};

#[test]
fn branching_and_failed_index_rebuild_do_not_change_older_prefixes() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut keys = d.heap(8192).unwrap();
        let mut o = Objects::<Packed>::new(
            d,
            Limits {
                objects: 3,
                shapes: 4200,
                shape_keys: 9_000_000,
                properties: 9000,
                escapes: 0,
            },
        )
        .unwrap();
        let a = o.create().unwrap();
        let b = o.create().unwrap();
        let c = o.create().unwrap();
        let names: Vec<_> = (0..4097)
            .map(|_| Key::atom(keys.insert(()).unwrap()))
            .collect();
        for (i, &key) in names[..4096].iter().enumerate() {
            if i.is_power_of_two() {
                let shape = o.shape(a).unwrap();
                assert_eq!(
                    o.set(a, key, Scalar::Number(f64::from_bits(u64::MAX))),
                    Err(Error::Limit)
                );
                assert_eq!(o.shape(a).unwrap(), shape);
                assert_eq!(o.get(a, key), Ok(None));
            }
            o.set(a, key, Scalar::Number(i as f64)).unwrap();
            if i < 30 {
                o.set(b, key, Scalar::Bool(true)).unwrap();
                o.set(c, key, Scalar::Bool(false)).unwrap();
            }
        }
        assert_eq!(o.shape_key_count(), 8_390_656);
        assert_eq!(o.visit_storage_roots(|_| {}).unwrap(), 4096);
        assert!(o.retained_bytes() < 2 * 1024 * 1024);
        assert_eq!(o.get(b, names[4095]), Ok(None));
        assert_eq!(o.delete(b, names[30]), Ok(false));
        assert_eq!(o.fields(b).unwrap().entries().count(), 30);
        let shared = o.shape(b).unwrap();
        o.set(b, names[4095], Scalar::Undefined).unwrap();
        assert_eq!(o.keys(b).unwrap().last(), Some(&names[4095]));
        assert_eq!(o.get(a, names[4095]), Ok(Some(Scalar::Number(4095.))));
        assert_eq!(o.get(b, names[4095]), Ok(Some(Scalar::Undefined)));
        assert_eq!(o.get(c, names[4095]), Ok(None));
        assert_eq!(o.delete(b, names[4095]), Ok(true));
        assert_eq!(o.shape(b).unwrap(), shared);
        for &key in &names[30..4096] {
            o.set(b, key, Scalar::Null).unwrap();
        }
        assert_eq!(o.shape(a), o.shape(b));
        assert_eq!(o.keys(c).unwrap(), &names[..30]);
        o.remove(a).unwrap();
        o.remove(b).unwrap();
        assert_eq!(o.visit_storage_roots(|_| {}).unwrap(), 4096 + 31);
        assert_eq!(o.visit_roots(|_| {}).unwrap(), 8_390_656 + 31);
    })
}
