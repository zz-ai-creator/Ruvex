use core::num::NonZeroU64;
use ruvex_identity::{Error, with_domain};
use ruvex_object::{Key, Limits, Objects, Site, direct, feedback::Feedback};
use ruvex_value::{Mixed, Scalar};

const LIMITS: Limits = Limits {
    objects: 16,
    shapes: 2048,
    shape_keys: 16384,
    properties: 128,
    escapes: 4,
};

#[test]
fn bounded_replacement_and_disabled_control() {
    let mut off = Feedback::<u32, 0>::default();
    off.record_miss(1, 0);
    assert_eq!(off.probe(1), None);
    let mut poly = Feedback::<u32, 4>::default();
    for k in 0..5 {
        poly.record_miss(k, 10 + k);
    }
    assert_eq!(poly.probe(0), None);
    for k in 1..5 {
        assert_eq!(poly.probe(k), Some(k + 10));
    }
    poly.clear();
    assert_eq!(poly.probe(2), None);
}

#[test]
fn cross_store_and_receiver_reuse_preserve_identity_and_values() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(4).unwrap();
        let name = names.insert(42).unwrap();
        let (k, s) = (Key::atom(name), Key::symbol(name));
        let mut a = Objects::<Mixed>::new(d, LIMITS).unwrap();
        let mut b = Objects::<Mixed>::new(d, LIMITS).unwrap();
        let x = a.create().unwrap();
        let y = a.create().unwrap();
        let z = b.create().unwrap();
        let mut site = Site::<1>::default();
        assert!(!a.write_site(x, k, Scalar::Undefined, &mut site).unwrap());
        a.set(y, k, Scalar::Null).unwrap();
        b.set(z, k, Scalar::Bool(true)).unwrap();
        assert!(!a.read_site(x, k, &mut site).unwrap().hit);
        let r = a.read_site(y, k, &mut site).unwrap();
        assert!(r.hit);
        assert_eq!(r.value, Some(Scalar::Null));
        assert_eq!(a.read_site(x, s, &mut site).unwrap().value, None);
        assert!(a.write_site(y, k, Scalar::Number(-0.0), &mut site).unwrap());
        assert!(!b.read_site(z, k, &mut site).unwrap().hit);
        assert!(!a.read_site(x, k, &mut site).unwrap().hit);
        a.remove(x).unwrap();
        let new = a.create().unwrap();
        a.set(new, k, Scalar::Bool(false)).unwrap();
        assert_eq!(a.read_site(x, k, &mut site).unwrap_err(), Error::Invalid);
        assert_eq!(
            a.read_site(new, k, &mut site).unwrap().value,
            Some(Scalar::Bool(false))
        );
        let Some(Scalar::Number(v)) = a.read_site(y, k, &mut site).unwrap().value else {
            panic!()
        };
        assert_eq!(v.to_bits(), (-0.0f64).to_bits());
        site.clear();
        assert!(!a.read_site(y, k, &mut site).unwrap().hit);
    });
}

#[test]
fn direct_rechecks_permissions_visibility_and_relocation() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(16).unwrap();
        let keys: [_; 12] = core::array::from_fn(|_| Key::atom(names.insert(()).unwrap()));
        let mut a = direct::Objects::<Mixed, 2>::new(d, LIMITS).unwrap();
        let x = a.create().unwrap();
        let mut hint = direct::Position::default();
        let k = keys[0];
        a.set(x, k, Scalar::Null).unwrap();
        assert!(!a.fields(x).unwrap().read_at(k, &mut hint).unwrap().hit);
        for &key in &keys[1..10] {
            a.set(x, key, Scalar::Bool(false)).unwrap();
        }
        assert!(
            a.edit(x)
                .unwrap()
                .write_at(k, Scalar::Undefined, &mut hint)
                .unwrap()
        );
        a.edit(x)
            .unwrap()
            .set_attributes(
                k,
                direct::Attributes {
                    writable: false,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            a.edit(x).unwrap().write_at(k, Scalar::Null, &mut hint),
            Err(Error::Invalid)
        );
        assert_eq!(
            a.fields(x).unwrap().read_at(k, &mut hint).unwrap().value,
            Some(Scalar::Undefined)
        );
        a.delete(x, k).unwrap();
        a.set(x, keys[10], Scalar::Null).unwrap();
        assert_eq!(
            a.fields(x).unwrap().read_at(k, &mut hint).unwrap().value,
            None
        );
        a.set(x, k, Scalar::Bool(true)).unwrap();
        for key in keys {
            let fields = a.fields(x).unwrap();
            assert_eq!(
                fields.read_at(key, &mut hint).unwrap().value,
                fields.get(key).unwrap()
            );
        }
    });
}

#[test]
fn randomized_writes_and_reinsertions_match_plain_lookup() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(8).unwrap();
        let keys: [_; 6] = core::array::from_fn(|_| Key::atom(names.insert(()).unwrap()));
        let mut a = Objects::<Mixed>::new(d, LIMITS).unwrap();
        let mut b = Objects::<Mixed>::new(d, LIMITS).unwrap();
        let x = a.create().unwrap();
        let y = b.create().unwrap();
        let mut f = Site::<4>::default();
        let mut seed = 31u32;
        for _ in 0..2000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let key = keys[(seed >> 16) as usize % keys.len()];
            if seed & 3 == 0 {
                assert_eq!(a.delete(x, key), b.delete(y, key));
            } else {
                let v = Scalar::Number(f64::from(seed));
                assert_eq!(
                    a.write_site(x, key, v, &mut f).map(|_| ()),
                    b.set(y, key, v)
                );
            }
            for k in keys {
                assert_eq!(
                    a.read_site(x, k, &mut f).unwrap().value,
                    b.get(y, k).unwrap()
                );
            }
        }
    });
}

#[test]
fn cached_writes_cannot_skip_escape_budget() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(2).unwrap();
        let k = Key::atom(names.insert(()).unwrap());
        let v = Scalar::Number(f64::from_bits(0xffff_0000_0000_0001));
        let limits = Limits {
            escapes: 0,
            ..LIMITS
        };
        let mut a = Objects::<Mixed>::new(d, limits).unwrap();
        let mut b = direct::Objects::<Mixed, 2>::new(d, limits).unwrap();
        let x = a.create().unwrap();
        let y = b.create().unwrap();
        let mut f = Site::<1>::default();
        let mut hint = direct::Position::default();
        a.set(x, k, Scalar::Null).unwrap();
        b.set(y, k, Scalar::Null).unwrap();
        a.read_site(x, k, &mut f).unwrap();
        b.fields(y).unwrap().read_at(k, &mut hint).unwrap();
        assert_eq!(a.write_site(x, k, v, &mut f), Err(Error::Limit));
        assert_eq!(
            b.edit(y).unwrap().write_at(k, v, &mut hint),
            Err(Error::Limit)
        );
        assert_eq!(a.get(x, k).unwrap(), Some(Scalar::Null));
        assert_eq!(b.fields(y).unwrap().get(k).unwrap(), Some(Scalar::Null));
    });
}
