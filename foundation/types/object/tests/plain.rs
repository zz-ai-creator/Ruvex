use core::num::NonZeroU64;
use ruvex_identity::{Error, with_domain};
use ruvex_object::{
    Key, Limits,
    plain::{Attributes, Objects, Position},
};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

const LIMITS: Limits = Limits {
    objects: 16,
    properties: 1500,
    escapes: 1,
    shape_keys: 300,
    shapes: 0,
};

#[test]
fn guards_observe_receiver_key_order_and_permissions() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(4).unwrap();
        let name = names.insert(()).unwrap();
        let (a, b, s) = (
            Key::atom(name),
            Key::atom(names.insert(()).unwrap()),
            Key::symbol(name),
        );
        let mut o = Objects::<Mixed>::new(d, LIMITS).unwrap();
        let x = o.create().unwrap();
        let y = o.create().unwrap();
        let mut pos = Position::default();
        for id in [x, y] {
            for k in [a, s, b] {
                o.set(id, k, Scalar::Null).unwrap();
            }
        }
        assert!(!o.read_at(x, a, &mut pos).unwrap().hit);
        assert!(o.write_at(y, a, Scalar::Bool(true), &mut pos).unwrap());
        assert_eq!(o.get(x, a).unwrap(), Some(Scalar::Null));
        assert!(o.delete(x, a).unwrap());
        assert_eq!(o.read_at(x, a, &mut pos).unwrap().value, None);
        o.set(x, a, Scalar::Number(42.)).unwrap();
        let access = o.read_at(x, a, &mut pos).unwrap();
        assert!(!access.hit);
        assert_eq!(access.value, Some(Scalar::Number(42.)));
        let locked = Attributes {
            writable: false,
            configurable: false,
            enumerable: false,
        };
        o.set_attributes(x, a, locked).unwrap();
        assert!(o.read_at(x, a, &mut pos).unwrap().hit);
        assert_eq!(
            o.write_at(x, a, Scalar::Undefined, &mut pos),
            Err(Error::Invalid)
        );
        assert!(!o.delete(x, a).unwrap());
        for next in [
            Attributes {
                configurable: true,
                ..locked
            },
            Attributes {
                writable: true,
                ..locked
            },
            Attributes {
                enumerable: true,
                ..locked
            },
        ] {
            assert_eq!(o.set_attributes(x, a, next), Err(Error::Invalid));
        }
        assert!(o.own_keys(x).unwrap().eq([b, a, s]));
        assert!(o.enumerable_names(x).unwrap().eq([b]));
        assert!(o.delete(x, b).unwrap());
        assert_eq!(o.attributes(x, a).unwrap(), Some(locked));
        assert_eq!(o.attributes(y, a).unwrap(), Some(Attributes::default()));
        o.set(x, b, Scalar::Null).unwrap();
        assert_eq!(o.attributes(x, b).unwrap(), Some(Attributes::default()));
        o.remove(x).unwrap();
        let z = o.create().unwrap();
        o.set(z, a, Scalar::Null).unwrap();
        assert!(matches!(o.read_at(x, a, &mut pos), Err(Error::Invalid)));
        pos.clear();
        assert!(!o.read_at(z, a, &mut pos).unwrap().hit);
    });
}

#[test]
fn escape_and_property_limits_do_not_publish_failed_writes() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(4).unwrap();
        let a = Key::atom(names.insert(()).unwrap());
        let b = Key::atom(names.insert(()).unwrap());
        let c = Key::atom(names.insert(()).unwrap());
        let mut o = Objects::<Packed>::new(
            d,
            Limits {
                properties: 2,
                shape_keys: 0,
                ..LIMITS
            },
        )
        .unwrap();
        let x = o.create().unwrap();
        let bits = 0xffff_0000_0000_0001;
        let v = Scalar::Number(f64::from_bits(bits));
        o.set(x, a, v).unwrap();
        assert_eq!(o.escapes(), 1);
        assert_eq!(o.set(x, b, v), Err(Error::Limit));
        assert_eq!(o.property_count(), 1);
        assert_eq!(o.get(x, b).unwrap(), None);
        o.set(x, b, Scalar::Null).unwrap();
        assert_eq!(o.set(x, c, Scalar::Null), Err(Error::Limit));
        assert!(matches!(o.get(x,a),Ok(Some(Scalar::Number(n))) if n.to_bits()==bits));
        o.delete(x, a).unwrap();
        o.set(x, c, v).unwrap();
        o.remove(x).unwrap();
        assert_eq!((o.property_count(), o.escapes()), (0, 0));
    });
}

fn exercise<'d, L: Layout<'d>>(d: &mut ruvex_identity::Domain<'d>) {
    let mut names = d.heap(400).unwrap();
    let keys: Vec<_> = (0..350)
        .map(|_| Key::atom(names.insert(()).unwrap()))
        .collect();
    let mut o = Objects::<L>::new(d, LIMITS).unwrap();
    let mut pos = Position::default();
    let ids = [
        o.create().unwrap(),
        o.create().unwrap(),
        o.create().unwrap(),
    ];
    let mut expected = [Vec::new(), Vec::new(), Vec::new()];
    for (j, id) in ids.into_iter().enumerate() {
        for &key in keys.iter().take([350, 260, 5][j]) {
            o.set(id, key, Scalar::Null).unwrap();
            expected[j].push((key, Scalar::Null));
        }
    }
    let mut seed = 17u32;
    for i in 0..4500 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let j = seed as usize % ids.len();
        let id = ids[j];
        let list = &mut expected[j];
        let k = keys[(seed >> 8) as usize % keys.len()];
        let index = list.iter().position(|&(key, _)| key == k);
        assert_eq!(
            o.read_at(id, k, &mut pos).unwrap().value,
            index.map(|n| list[n].1)
        );
        if seed >> 30 == 0 {
            assert_eq!(o.delete(id, k).unwrap(), index.is_some());
            if let Some(n) = index {
                list.remove(n);
            }
        } else {
            let v = Scalar::Number(i as f64);
            o.write_at(id, k, v, &mut pos).unwrap();
            if let Some(n) = index {
                list[n].1 = v;
            } else {
                list.push((k, v));
            }
        }
        if i % 61 == 0 {
            assert!(
                o.entries(id)
                    .unwrap()
                    .map(Result::unwrap)
                    .eq(list.iter().copied())
            );
        }
    }
    assert_eq!(
        o.property_count() as usize,
        expected.iter().map(Vec::len).sum::<usize>()
    );
}
#[test]
fn trace_matches_insertion_order_across_storage_widths() {
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Mixed>(d);
        exercise::<Wide>(d);
        exercise::<Packed>(d);
    });
}
