use core::num::NonZeroU64;
use ruvex_array::{self as array, Array};
use ruvex_collection::{self as collection, Map, Primitives, Set};
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_object::{self as object, Key, Objects};
use ruvex_value::{Column, Mixed, Packed, Scalar, Wide};

const BASE: u64 = 0xffff_0000_0000_0000;

fn nan<'d>(n: u16) -> Scalar<'d> {
    Scalar::Number(f64::from_bits(BASE | u64::from(n)))
}

fn bits(value: Option<Scalar<'_>>) -> u64 {
    let Some(Scalar::Number(n)) = value else {
        panic!("expected a numeric entry");
    };
    n.to_bits()
}

fn exhaust_owners(d: &mut Domain<'_>) {
    for _ in 0..d.remaining_owners() {
        d.heap::<()>(1).unwrap();
    }
    assert_eq!(d.remaining_owners(), 0);
}

#[test]
fn owner_limit_precedes_column_allocation() {
    with_domain(NonZeroU64::MIN, |d| {
        exhaust_owners(d);
        // A valid vector length that could never fit in a 64-bit user address
        // space must be rejected before any reservation is attempted.
        let slots = if cfg!(target_pointer_width = "64") {
            isize::MAX as usize / size_of::<u64>()
        } else {
            1
        };
        assert!(matches!(
            Column::<Packed>::new(d, slots, 0, 1),
            Err(Error::Limit)
        ));
        assert!(matches!(
            Column::<Mixed>::new(d, 0, 1, 1),
            Err(Error::Limit)
        ));
        Column::<Packed>::new(d, 1, 1, 0).unwrap();
        Column::<Wide>::new(d, 1, 1, 1).unwrap();
    });
}

#[test]
fn array_recovery_checks_live_escapes_only_after_retirement() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = array::Limits {
            dense: 2,
            sparse: 1,
            escapes: 2,
        };
        let mut a = Array::<Mixed>::new(d, limits).unwrap();
        let owners = d.remaining_owners();
        a.set(0, nan(0)).unwrap();
        a.set(100, Scalar::Number(-0.0)).unwrap();
        assert_eq!(a.reclaim_escapes(d), Ok(0));
        for i in 1..=u16::MAX {
            a.set(1, nan(i)).unwrap();
        }
        assert_eq!(a.delete(1), Ok(true));
        assert_eq!(a.set(1, nan(7)), Err(Error::Limit));
        assert_eq!(a.reclaim_escapes(d), Err(Error::Invalid));
        assert_eq!(d.remaining_owners(), owners);
        assert_eq!(bits(a.get(0).unwrap()), BASE);
        a.set(0, Scalar::Undefined).unwrap();
        assert_eq!(a.reclaim_escapes(d), Ok(1));
        assert_eq!(a.reclaim_escapes(d), Ok(0));
        assert_eq!(d.remaining_owners(), owners - 1);
        assert_eq!((a.len(), a.populated()), (101, 2));
        assert_eq!(a.get(0), Ok(Some(Scalar::Undefined)));
        assert_eq!(a.get(1), Ok(None));
        assert_eq!(bits(a.get(100).unwrap()), (-0.0f64).to_bits());
        a.set(0, nan(8)).unwrap();
        a.set(1, nan(7)).unwrap();
        assert_eq!(a.escapes(), 2);
        assert_eq!(bits(a.get(1).unwrap()), BASE + 7);
    });
}

#[test]
fn object_identity_and_shape_survive_escape_recovery() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(2).unwrap();
        let link = Key::atom(atoms.insert("link").unwrap());
        let field = Key::atom(atoms.insert("field").unwrap());
        let limits = object::Limits {
            objects: 1,
            shapes: 3,
            shape_keys: 3,
            properties: 2,
            escapes: 1,
        };
        let mut objects = Objects::<Packed>::new(d, limits).unwrap();
        let id = objects.create().unwrap();
        objects.set(id, link, Scalar::Object(id)).unwrap();
        for i in 1..=u16::MAX {
            objects.set(id, field, nan(i)).unwrap();
        }
        let shape = objects.shape(id).unwrap();
        assert_eq!(objects.set(id, field, nan(0)), Err(Error::Limit));
        assert_eq!(bits(objects.get(id, field).unwrap()), BASE + 65535);
        objects.set(id, field, Scalar::Null).unwrap();
        assert_eq!(objects.reclaim_escapes(d), Ok(1));
        objects.set(id, field, nan(0)).unwrap();
        assert_eq!(objects.shape(id), Ok(shape));
        assert_eq!(objects.get(id, link), Ok(Some(Scalar::Object(id))));
        assert_eq!(bits(objects.get(id, field).unwrap()), BASE);
    });
}

#[test]
fn map_recovery_preserves_order_and_set_keys_stay_canonical() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = collection::Limits {
            entries: 2,
            escapes: 1,
        };
        let mut map = Map::<Mixed>::new(d, limits).unwrap();
        let mut set = Set::<Packed>::new(d, limits).unwrap();
        let owners = d.remaining_owners();
        let first = Scalar::Null;
        let second = Scalar::Bool(true);
        map.set(&Primitives, first, Scalar::Undefined).unwrap();
        map.set(&Primitives, second, first).unwrap();
        for i in 1..=u16::MAX {
            map.set(&Primitives, first, nan(i)).unwrap();
        }
        map.set(&Primitives, first, second).unwrap();
        assert_eq!(map.reclaim_escapes(d), Ok(1));
        assert_eq!(map.set(&Primitives, first, nan(0)), Ok(false));
        assert_eq!(bits(map.get(&Primitives, first).unwrap()), BASE);
        assert!(
            map.keys(&Primitives)
                .map(Result::unwrap)
                .eq([first, second])
        );
        assert_eq!(set.add(&Primitives, nan(0)), Ok(true));
        assert_eq!(set.add(&Primitives, nan(1)), Ok(false));
        assert_eq!(set.escapes(), 0);
        assert_eq!(set.reclaim_escapes(d), Ok(0));
        assert_eq!(set.has(&Primitives, nan(2)), Ok(true));
        assert_eq!(d.remaining_owners(), owners - 1);
    });
}

#[test]
fn failed_recovery_preserves_retired_slots_and_current_contents() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = array::Limits {
            dense: 1,
            sparse: 0,
            escapes: 1,
        };
        let mut a = Array::<Packed>::new(d, limits).unwrap();
        exhaust_owners(d);
        assert_eq!(a.reclaim_escapes(d), Ok(0));
        for i in 1..=u16::MAX {
            a.set(0, nan(i)).unwrap();
        }
        a.set(0, Scalar::Bool(true)).unwrap();
        assert_eq!(a.reclaim_escapes(d), Err(Error::Limit));
        assert_eq!(a.reclaim_escapes(d), Err(Error::Limit));
        assert_eq!(a.set(0, nan(1)), Err(Error::Limit));
        assert_eq!(a.get(0), Ok(Some(Scalar::Bool(true))));
    });
}
