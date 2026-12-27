use core::num::NonZeroU64;
use ruvex_kernel::{
    identity::{Error, with_domain},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};

fn collision<'d>(i: u64) -> Scalar<'d> {
    Scalar::Number(f64::from_bits(0xffff_0000_0000_0000 + i))
}
fn raw(n: Scalar<'_>) -> u64 {
    let Scalar::Number(value) = n else { panic!() };
    value.to_bits()
}
fn rotation<'d, L: Layout<'d>>(d: &mut ruvex_kernel::identity::Domain<'d>) {
    let mut column = Column::<L>::new(d, 6, 2, 3).unwrap();
    let mut heap = d.heap(1).unwrap();
    let key = heap.insert(5).unwrap();
    column.set(0, collision(7)).unwrap();
    column.copy(1, 0).unwrap();
    column.load(1, 0).unwrap();
    column.set(3, Scalar::Object(key)).unwrap();
    column.set(4, Scalar::Number(-0.)).unwrap();
    let owners = d.remaining_owners();
    assert!(!column.refresh_escapes(d).unwrap());
    assert_eq!(owners, d.remaining_owners());
    for i in 0..65535 {
        column.set(2, collision(i)).unwrap();
        column.set(5, collision(i)).unwrap();
    }
    column.set(5, Scalar::Null).unwrap();
    assert_eq!(column.set(2, collision(80000)), Err(Error::Limit));
    assert!(column.refresh_escapes(d).unwrap());
    assert_eq!(owners - 1, d.remaining_owners());
    assert_eq!(column.escapes(), 2);
    assert_eq!(raw(column.get(0).unwrap()), raw(collision(7)));
    assert_eq!(raw(column.get(1).unwrap()), raw(collision(7)));
    assert_eq!(raw(column.register(1).unwrap()), raw(collision(7)));
    assert_eq!(raw(column.get(2).unwrap()), raw(collision(65534)));
    assert_eq!(column.get(3), Ok(Scalar::Object(key)));
    assert_eq!(raw(column.get(4).unwrap()), (-0.0f64).to_bits());
    assert_eq!(column.get(5), Ok(Scalar::Null));
    assert_eq!(heap.get(key), Some(&5));
    column.set(2, collision(80000)).unwrap();
    column.set(5, collision(90000)).unwrap();
    assert_eq!(column.escapes(), 3);
    column.set(0, Scalar::Null).unwrap();
    column.set(1, Scalar::Null).unwrap();
    column.set_register(1, Scalar::Null).unwrap();
    assert_eq!(column.escapes(), 2);
}

#[test]
fn aliases_and_other_roots_survive_live_refresh() {
    with_domain(NonZeroU64::MIN, |d| {
        rotation::<Packed>(d);
        rotation::<Mixed>(d);
        let mut wide = Column::<Wide>::new(d, 1, 0, 1).unwrap();
        wide.set(0, collision(1)).unwrap();
        assert_eq!(wide.refresh_escapes(d), Ok(false));
    });
}

#[test]
fn full_live_slot_at_generation_limit_is_recoverable_and_failure_is_atomic() {
    for exhaust in [false, true] {
        with_domain(NonZeroU64::MIN, |d| {
            let mut c = Column::<Packed>::new(d, 1, 0, 1).unwrap();
            for i in 0..65535 {
                c.set(0, collision(i)).unwrap();
            }
            assert_eq!(c.set(0, collision(65535)), Err(Error::Limit));
            if exhaust {
                while d.remaining_owners() > 0 {
                    d.heap::<()>(0).unwrap();
                }
                assert_eq!(c.refresh_escapes(d), Err(Error::Limit));
            } else {
                assert_eq!(c.refresh_escapes(d), Ok(true));
            }
            assert_eq!(raw(c.get(0).unwrap()), raw(collision(65534)));
            if !exhaust {
                c.set(0, collision(65535)).unwrap();
                assert_eq!(raw(c.get(0).unwrap()), raw(collision(65535)));
            }
        });
    }
}

fn array_rotation<'d, L: Layout<'d>>(d: &mut ruvex_kernel::identity::Domain<'d>, exhaust: bool) {
    use ruvex_kernel::array::{Array, Limits};
    let mut a = Array::<L>::new(
        d,
        Limits {
            dense: 8,
            sparse: 2,
            escapes: 3,
        },
    )
    .unwrap();
    a.set(0, collision(7)).unwrap();
    a.set(3, collision(11)).unwrap();
    for n in 0..u64::from(u16::MAX) {
        a.set(100, collision(n)).unwrap();
    }
    assert_eq!((a.escapes(), a.sparse_len()), (3, 2));
    assert_eq!(a.set(100, collision(90000)), Err(Error::Limit));
    if exhaust {
        while d.remaining_owners() != 0 {
            d.heap::<()>(0).unwrap();
        }
        assert_eq!(a.refresh_escapes(d), Err(Error::Limit));
    } else {
        let owners = d.remaining_owners();
        assert_eq!(a.refresh_escapes(d), Ok(true));
        assert_eq!(a.refresh_escapes(d), Ok(false));
        assert_eq!(d.remaining_owners(), owners - 1);
    }
    for (i, payload) in [(0, 7), (3, 11), (100, 65534)] {
        assert_eq!(raw(a.get(i).unwrap().unwrap()), raw(collision(payload)));
    }
    assert_eq!(a.visit_roots(|_| panic!("unexpected reference")), Ok(0));
    // Restore the prefix and promote one sparse word under a full escape quota.
    a.set(1, Scalar::Undefined).unwrap();
    a.set(2, Scalar::Bool(false)).unwrap();
    assert_eq!(a.sparse_len(), 1);
    assert_eq!(raw(a.get(3).unwrap().unwrap()), raw(collision(11)));
    if !exhaust {
        a.set(100, collision(90000)).unwrap();
        assert_eq!(raw(a.get(100).unwrap().unwrap()), raw(collision(90000)));
    }
    a.set_len(3).unwrap();
    assert_eq!(a.escapes(), 1);
    assert_eq!(a.sparse_len(), 0);
    assert_eq!(a.delete(0), Ok(true));
    assert_eq!(a.escapes(), 0);
}

#[test]
fn dense_and_sparse_words_survive_successful_and_rejected_rotation() {
    for exhausted in [true, false] {
        with_domain(NonZeroU64::MIN, |d| array_rotation::<Packed>(d, exhausted));
        with_domain(NonZeroU64::MIN, |d| array_rotation::<Mixed>(d, exhausted));
    }
}
