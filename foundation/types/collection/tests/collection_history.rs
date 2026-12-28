use Scalar::{Bool, Null, Number, Undefined};
use core::num::NonZeroU64;
use ruvex_collection::{Content, Context, Limits, Map, Primitives, Set};
use ruvex_identity::{Domain, Error, Heap, with_domain};
use ruvex_value::{Layout, Mixed, Packed, Scalar, Wide};

// Each class has a stable identity independent of the collection's equality
// code. Two classes admit multiple input representations for the same key.
fn sample<'d>(class: u32, bits: u32) -> Scalar<'d> {
    match class {
        0 if bits & 1 != 0 => Number(-0.0),
        0 => Number(0.0),
        1 if bits & 1 != 0 => Number(f64::from_bits(0xffff_0000_0000_0000 | u64::from(bits))),
        1 => Number(f64::from_bits(0x7ff8_0000_0000_0000 | u64::from(bits))),
        2 => Undefined,
        3 => Null,
        4 => Bool(false),
        5 => Bool(true),
        6 => Number(f64::NEG_INFINITY),
        7 => Number(f64::INFINITY),
        _ => Number(f64::from(class) + 0.5),
    }
}

fn exact<'d>(actual: Scalar<'d>, expected: Scalar<'d>) {
    match (actual, expected) {
        (Number(x), Number(y)) => assert_eq!(x.to_bits(), y.to_bits()),
        _ => assert_eq!(actual, expected),
    }
}

fn check<'d, L: Layout<'d>, P: ruvex_memory::Profile>(
    map: &Map<'d, L, P>,
    set: &Set<'d, L, P>,
    order: &[(u32, Scalar<'d>)],
    packed: bool,
) {
    assert_eq!((map.len(), set.len()), (order.len(), order.len()));
    assert_eq!(map.is_empty(), order.is_empty());
    assert_eq!(set.is_empty(), order.is_empty());
    let mut entries = map.entries(&Primitives);
    let mut keys = map.keys(&Primitives);
    let mut members = set.keys(&Primitives);
    let mut escapes = 0;
    for &(class, value) in order {
        let key = sample(class, 0);
        let alias = sample(class, 1);
        let (returned, stored) = entries.next().unwrap().unwrap();
        exact(returned, key);
        exact(keys.next().unwrap().unwrap(), key);
        exact(members.next().unwrap().unwrap(), key);
        exact(stored, value);
        exact(map.get(&Primitives, alias).unwrap().unwrap(), value);
        assert_eq!(set.has(&Primitives, alias), Ok(true));
        if packed && matches!(value, Number(x) if x.to_bits() >> 48 == 0xffff) {
            escapes += 1;
        }
    }
    assert_eq!(entries.next(), None);
    assert_eq!(keys.next(), None);
    assert_eq!(members.next(), None);
    assert_eq!((map.escapes(), set.escapes()), (escapes, 0));
}

fn history<'d, L: Layout<'d>, P: ruvex_memory::Profile>(d: &mut Domain<'d>, packed: bool) {
    for n in [0u32, 1, 3, 5, 7, 9, 15, 17, 31, 33, 65] {
        let limits = Limits {
            entries: n,
            escapes: n,
        };
        let mut map = Map::<L, P>::new(d, limits).unwrap();
        let mut set = Set::<L, P>::new(d, limits).unwrap();
        let mut order = Vec::<(u32, Scalar<'d>)>::new();
        let mut seed = 0x5f74_8b61 ^ n;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };

        // Fill exactly, reject overflow, delete every row without clearing,
        // then fill again in reverse. The second insertion order differs
        // from the order in which vacant physical slots become available.
        for step in 0..(3 * n + 1 + 1024) {
            let (class, op) = if step <= n {
                (step, 0)
            } else if step <= 2 * n {
                (2 * n - step, 1)
            } else if step <= 3 * n {
                (3 * n - step, 0)
            } else {
                (next() % (n + 8), next() & 63)
            };
            let key = sample(class, next());
            let pos = order.iter().position(|row| row.0 == class);
            match op {
                63 => {
                    map.clear().unwrap();
                    set.clear().unwrap();
                    order.clear();
                }
                1..=18 => {
                    assert_eq!(map.delete(&Primitives, key), Ok(pos.is_some()));
                    assert_eq!(set.delete(&Primitives, key), Ok(pos.is_some()));
                    if let Some(i) = pos {
                        order.remove(i);
                    }
                }
                19..=25 => {
                    assert_eq!(map.has(&Primitives, key), Ok(pos.is_some()));
                    assert_eq!(set.has(&Primitives, key), Ok(pos.is_some()));
                }
                _ => {
                    let value = sample(next() % 12, next());
                    let result = if let Some(i) = pos {
                        order[i].1 = value;
                        Ok(false)
                    } else if order.len() == n as usize {
                        Err(Error::Limit)
                    } else {
                        order.push((class, value));
                        Ok(true)
                    };
                    assert_eq!(map.set(&Primitives, key, value), result);
                    assert_eq!(set.add(&Primitives, key), result);
                }
            }
            if !order.iter().any(|row| row.0 == class) {
                assert_eq!(map.get(&Primitives, key), Ok(None));
                assert_eq!(set.has(&Primitives, key), Ok(false));
            }
            check(&map, &set, &order, packed);
        }
    }
}

#[test]
fn ordered_histories_preserve_key_classes_and_exact_values_at_odd_limits() {
    with_domain(NonZeroU64::MIN, |d| {
        history::<Wide, ruvex_memory::Balanced>(d, false);
        history::<Packed, ruvex_memory::Balanced>(d, true);
        history::<Mixed, ruvex_memory::Balanced>(d, true);
        history::<Wide, ruvex_memory::Compact>(d, false);
        history::<Packed, ruvex_memory::Compact>(d, true);
        history::<Mixed, ruvex_memory::Compact>(d, true);
        history::<Wide, ruvex_memory::Throughput>(d, false);
        history::<Packed, ruvex_memory::Throughput>(d, true);
        history::<Mixed, ruvex_memory::Throughput>(d, true);
    });
}

struct Text<'d> {
    data: Heap<'d, u16>,
    fail_equal: bool,
}

impl<'d> Context<'d> for Text<'d> {
    fn validate(&self, value: Scalar<'d>) -> Result<(), Error> {
        match value {
            Scalar::String(k) if self.data.get(k).is_some() => Ok(()),
            _ => Err(Error::Invalid),
        }
    }

    fn hash(&self, _: Content<'d>) -> Result<u64, Error> {
        Ok(0)
    }

    fn equal(&self, a: Content<'d>, b: Content<'d>) -> Result<bool, Error> {
        let (Content::String(a), Content::String(b)) = (a, b) else {
            return Err(Error::Invalid);
        };
        if self.fail_equal {
            return Err(Error::Limit);
        }
        Ok(self.data.get(a).unwrap() == self.data.get(b).unwrap())
    }
}

fn collisions<'d, L: Layout<'d>>(d: &mut Domain<'d>, packed: bool) {
    let mut ctx = Text {
        data: d.heap(5).unwrap(),
        fail_equal: false,
    };
    let [a, b, c, alias, other] = [1, 2, 3, 1, 4].map(|x| ctx.data.insert(x).unwrap());
    let old = c;
    let [a, b, c, alias, other] = [a, b, c, alias, other].map(Scalar::String);
    let limits = Limits {
        entries: 3,
        escapes: 1,
    };
    let mut map = Map::<L>::new(d, limits).unwrap();
    let mut set = Set::<L>::new(d, limits).unwrap();
    let nan = sample(1, 3);
    for key in [a, b, c] {
        assert_eq!(
            map.set(&ctx, key, if key == a { nan } else { key }),
            Ok(true)
        );
        assert_eq!(set.add(&ctx, key), Ok(true));
    }
    assert_eq!(map.delete(&ctx, b), Ok(true));
    assert_eq!(set.delete(&ctx, b), Ok(true));
    ctx.fail_equal = true;
    assert_eq!(map.delete(&ctx, alias), Err(Error::Limit));
    assert_eq!(set.delete(&ctx, alias), Err(Error::Limit));
    assert_eq!(map.set(&ctx, other, other), Err(Error::Limit));
    assert_eq!(set.add(&ctx, other), Err(Error::Limit));
    ctx.fail_equal = false;
    if packed {
        // A failure after the key is staged must also leave the free row
        // available. No root for the rejected key may become visible.
        assert_eq!(map.set(&ctx, other, nan), Err(Error::Limit));
    }
    assert_eq!(map.visit_roots(|v| assert_ne!(v, other)), Ok(3));
    exact(map.get(&ctx, alias).unwrap().unwrap(), nan);
    assert_eq!(map.set(&ctx, alias, b), Ok(false));
    assert_eq!(map.set(&ctx, other, nan), Ok(true));
    assert_eq!(set.add(&ctx, other), Ok(true));
    assert!(map.keys(&ctx).eq([a, c, other].map(Ok)));
    assert!(set.keys(&ctx).eq([a, c, other].map(Ok)));

    // Reuse the same external slot while its stale identity survives in
    // the middle of both iteration orders, among colliding entries.
    let fresh = Scalar::String(ctx.data.renew(old, 3).unwrap());
    assert_eq!(map.set(&ctx, fresh, a), Err(Error::Invalid));
    assert_eq!(set.delete(&ctx, fresh), Err(Error::Invalid));
    assert_eq!(map.set(&ctx, other, c), Err(Error::Invalid));
    let (last, value) = map.entries(&ctx).nth(2).unwrap().unwrap();
    assert_eq!(last, other);
    exact(value, nan);
    let expected = [Ok(a), Err(Error::Invalid), Ok(other)];
    assert!(map.keys(&ctx).eq(expected));
    assert!(set.keys(&ctx).eq(expected));
    map.clear().unwrap();
    set.clear().unwrap();
    assert_eq!(map.escapes(), 0);
    assert_eq!(map.visit_roots(|_| panic!("dangling map root")), Ok(0));
    assert_eq!(set.visit_roots(|_| panic!("dangling set root")), Ok(0));
    assert_eq!(map.set(&ctx, fresh, nan), Ok(true));
    assert_eq!(set.add(&ctx, fresh), Ok(true));
    exact(map.get(&ctx, fresh).unwrap().unwrap(), nan);
}

#[test]
fn failed_reuse_does_not_publish_a_key_or_displace_colliding_rows() {
    with_domain(NonZeroU64::MIN, |d| {
        collisions::<Wide>(d, false);
        collisions::<Packed>(d, true);
        collisions::<Mixed>(d, true);
    });
}

// These different content hashes mix to 0x842da0390edf1b27 and
// 0x11aedc7a0edf1b27. A low-word match must not invoke a fallible
// equality callback or validate an unrelated stored reference.
struct Distinct<'d>(Heap<'d, u64>);

impl<'d> Context<'d> for Distinct<'d> {
    fn validate(&self, value: Scalar<'d>) -> Result<(), Error> {
        match value {
            Scalar::String(id) if self.0.get(id).is_some() => Ok(()),
            _ => Err(Error::Invalid),
        }
    }

    fn hash(&self, value: Content<'d>) -> Result<u64, Error> {
        match value {
            Content::String(id) => self.0.get(id).copied().ok_or(Error::Invalid),
            _ => Err(Error::Invalid),
        }
    }

    fn equal(&self, _: Content<'d>, _: Content<'d>) -> Result<bool, Error> {
        Err(Error::Limit)
    }
}

#[test]
fn different_full_hashes_do_not_trigger_fallible_content_checks() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut ctx = Distinct(d.heap(2).unwrap());
        let a = ctx.0.insert(185_197).unwrap();
        let b = ctx.0.insert(190_053).unwrap();
        let limits = Limits {
            entries: 2,
            escapes: 0,
        };
        let mut map = Map::<Wide>::new(d, limits).unwrap();
        let mut set = Set::<Packed>::new(d, limits).unwrap();
        let probe = Scalar::String(b);
        assert_eq!(map.set(&ctx, Scalar::String(a), Null), Ok(true));
        assert_eq!(set.add(&ctx, Scalar::String(a)), Ok(true));
        assert_eq!(map.get(&ctx, probe), Ok(None));
        assert_eq!(set.has(&ctx, probe), Ok(false));
        ctx.0.renew(a, 0).unwrap();
        assert_eq!(map.delete(&ctx, probe), Ok(false));
        assert_eq!(set.delete(&ctx, probe), Ok(false));
        assert_eq!(map.set(&ctx, probe, Null), Ok(true));
        assert_eq!(set.add(&ctx, probe), Ok(true));
        assert!(map.keys(&ctx).eq([Err(Error::Invalid), Ok(probe)]));
        assert!(set.keys(&ctx).eq([Err(Error::Invalid), Ok(probe)]));
    });
}

#[test]
fn insertion_order_survives_reuse_growth_and_a_partial_clear() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut set = Set::<Wide>::new(
            d,
            Limits {
                entries: 9,
                escapes: 0,
            },
        )
        .unwrap();
        for i in 0..4 {
            assert_eq!(set.add(&Primitives, Number(f64::from(i))), Ok(true));
        }
        assert_eq!(set.delete(&Primitives, Number(1.0)), Ok(true));
        assert_eq!(set.add(&Primitives, Number(1.0)), Ok(true));
        let order = [0, 2, 3, 1, 4, 5, 6, 7, 8];
        for len in 4..=9 {
            if len > 4 {
                assert_eq!(set.add(&Primitives, Number((len - 1) as f64)), Ok(true));
            }
            assert!(
                set.keys(&Primitives)
                    .eq(order[..len].iter().map(|&i| Ok(Number(f64::from(i)))))
            );
        }
        let retained = set.retained_bytes();
        for i in 0..8 {
            assert_eq!(set.delete(&Primitives, Number(f64::from(i))), Ok(true));
        }
        set.clear().unwrap();
        set.clear().unwrap();
        for i in order {
            let k = Number(f64::from(i));
            assert_eq!(set.has(&Primitives, k), Ok(false));
            assert_eq!(set.add(&Primitives, k), Ok(true));
        }
        assert!(
            set.keys(&Primitives)
                .eq(order.map(|i| Ok(Number(f64::from(i)))))
        );
        assert_eq!(set.retained_bytes(), retained);
    });
}

fn escaped_release_order<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut map = Map::<L>::new(
        d,
        Limits {
            entries: 2,
            escapes: 2,
        },
    )
    .unwrap();
    let nan = |bits: u16| Number(f64::from_bits(0xffff_0000_0000_0000 | u64::from(bits)));
    map.set(&Primitives, Null, Null).unwrap();
    map.set(&Primitives, Undefined, nan(0)).unwrap();
    map.delete(&Primitives, Null).unwrap();
    // Row zero now follows row one in iteration order. Only its escape
    // is close to retirement. Clearing in insertion order would reuse
    // the nearly retired slot for the first new value.
    for n in 1..u16::MAX {
        map.set(&Primitives, Bool(true), nan(n)).unwrap();
    }
    assert_eq!(map.escapes(), 2);
    map.clear().unwrap();
    assert_eq!(map.escapes(), 0);
    map.set(&Primitives, Null, nan(1)).unwrap();
    map.set(&Primitives, Undefined, nan(2)).unwrap();
    assert_eq!(map.set(&Primitives, Null, nan(3)), Ok(false));
    exact(map.get(&Primitives, Null).unwrap().unwrap(), nan(3));
    exact(map.get(&Primitives, Undefined).unwrap().unwrap(), nan(2));
}

#[test]
fn clear_keeps_escape_reuse_stable_near_generation_exhaustion() {
    with_domain(NonZeroU64::MIN, |d| {
        escaped_release_order::<Packed>(d);
        escaped_release_order::<Mixed>(d);
    });
}
