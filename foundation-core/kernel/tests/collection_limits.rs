use core::num::NonZeroU64;
use ruvex_kernel::{
    collection::{Limits, Map, Primitives, Set},
    identity::{Domain, Error, SLOTS, with_domain},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};

fn keys_without_owners<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
    let limits = Limits {
        entries: u32::MAX,
        escapes: SLOTS,
    };
    let mut set = Set::<L>::new(domain, limits).unwrap();
    assert_eq!(set.retained_bytes(), 0);
    for (i, bits) in [u64::MAX, 0xfff9_0000_0000_0004, 0x7ff0_0000_0000_0001]
        .into_iter()
        .enumerate()
    {
        let nan = Scalar::Number(f64::from_bits(bits));
        assert_eq!(set.add(&Primitives, nan), Ok(i == 0));
        assert_eq!(set.has(&Primitives, nan), Ok(true));
    }
    assert_eq!(set.escapes(), 0);
    assert_eq!(set.reclaim_escapes(domain), Ok(0));
    assert_eq!(set.refresh_escapes(domain), Ok(false));
    let mut empty = Map::<L>::new(
        domain,
        Limits {
            entries: 0,
            ..limits
        },
    )
    .unwrap();
    assert_eq!(
        empty.set(&Primitives, Scalar::Null, Scalar::Undefined),
        Err(Error::Limit)
    );
    assert_eq!(empty.retained_bytes(), 0);
}

#[test]
fn sets_and_zero_entry_maps_do_not_need_escape_owners() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = Limits {
            entries: 1,
            escapes: 1,
        };
        let owners = d.remaining_owners();
        let mut map = Map::<Packed>::new(d, limits).unwrap();
        let nan = Scalar::Number(f64::from_bits(u64::MAX));
        assert_eq!(map.set(&Primitives, nan, nan), Ok(true));
        assert_eq!(map.escapes(), 1);
        assert_eq!(d.remaining_owners(), owners - 1);
        for _ in 0..d.remaining_owners() {
            d.heap::<()>(1).unwrap();
        }
        assert!(matches!(Map::<Mixed>::new(d, limits), Err(Error::Limit)));
        keys_without_owners::<Packed>(d);
        keys_without_owners::<Mixed>(d);
        keys_without_owners::<Wide>(d);
        assert_eq!(d.remaining_owners(), 0);
    });
}

#[test]
fn unused_escape_limits_are_still_validated() {
    with_domain(NonZeroU64::MIN, |d| {
        let owners = d.remaining_owners();
        let invalid = Limits {
            entries: 0,
            escapes: SLOTS + 1,
        };
        assert!(matches!(Map::<Packed>::new(d, invalid), Err(Error::Limit)));
        assert!(matches!(Set::<Mixed>::new(d, invalid), Err(Error::Limit)));
        assert!(matches!(Set::<Wide>::new(d, invalid), Err(Error::Limit)));
        assert_eq!(d.remaining_owners(), owners);
    });
}
