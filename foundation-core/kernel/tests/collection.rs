use core::num::NonZeroU64;
use ruvex_kernel::value::Wide;
use ruvex_kernel::{
    collection::{Content, Context, Limits, Map, Primitives, Set},
    identity::{Domain, Error, Heap, SLOTS, with_domain},
    value::{Layout, Mixed, Packed, Scalar},
};

fn limits(entries: u32) -> Limits {
    Limits {
        entries,
        escapes: 1,
    }
}

// Use length as a deliberately weak content hash. Distinct equal-length
// values test collision handling, including across growth and deletion.
struct Owners<'d> {
    text: Heap<'d, Vec<u16>>,
    words: Heap<'d, Vec<u32>>,
    objects: Heap<'d, ()>,
    symbols: Heap<'d, ()>,
    fail_hash: bool,
    fail_equal: bool,
}

impl<'d> Owners<'d> {
    fn new(d: &mut Domain<'d>) -> Self {
        Self {
            text: d.heap(8).unwrap(),
            words: d.heap(8).unwrap(),
            objects: d.heap(8).unwrap(),
            symbols: d.heap(8).unwrap(),
            fail_hash: false,
            fail_equal: false,
        }
    }
}

impl<'d> Context<'d> for Owners<'d> {
    fn validate(&self, value: Scalar<'d>) -> Result<(), Error> {
        let valid = match value {
            Scalar::String(id) => self.text.get(id).is_some(),
            Scalar::Object(id) => self.objects.get(id).is_some(),
            Scalar::Symbol(id) => self.symbols.get(id).is_some(),
            Scalar::BigInt { negative, words } => self
                .words
                .get(words)
                .is_some_and(|v| v.last() != Some(&0) && (!negative || !v.is_empty())),
            _ => false,
        };
        valid.then_some(()).ok_or(Error::Invalid)
    }

    fn hash(&self, value: Content<'d>) -> Result<u64, Error> {
        if self.fail_hash {
            return Err(Error::Limit);
        }
        let len = match value {
            Content::String(id) => self.text.get(id).ok_or(Error::Invalid)?.len(),
            Content::BigInt { words, .. } => self.words.get(words).ok_or(Error::Invalid)?.len(),
        };
        Ok(len as u64)
    }

    fn equal(&self, left: Content<'d>, right: Content<'d>) -> Result<bool, Error> {
        if self.fail_equal {
            return Err(Error::Limit);
        }
        Ok(match (left, right) {
            (Content::String(a), Content::String(b)) => {
                self.text.get(a).unwrap() == self.text.get(b).unwrap()
            }
            (
                Content::BigInt {
                    negative: a,
                    words: x,
                },
                Content::BigInt {
                    negative: b,
                    words: y,
                },
            ) => a == b && self.words.get(x).unwrap() == self.words.get(y).unwrap(),
            _ => panic!("different key families"),
        })
    }
}

#[test]
fn same_value_zero_normalizes_keys_without_rewriting_values() {
    with_domain(NonZeroU64::MIN, |d| {
        use Scalar::*;
        let ctx = Primitives;
        let mut map = Map::<Packed>::new(
            d,
            Limits {
                entries: 8,
                escapes: 0,
            },
        )
        .unwrap();
        let mut set = Set::<Mixed>::new(d, limits(8)).unwrap();
        let nan = Number(f64::from_bits(u64::MAX));
        for key in [
            Number(-0.0),
            nan,
            Bool(false),
            Null,
            Undefined,
            Number(f64::INFINITY),
            Number(f64::NEG_INFINITY),
        ] {
            assert!(map.set(&ctx, key, Undefined).unwrap());
            assert!(set.add(&ctx, key).unwrap());
        }
        for key in [Number(0.0), Number(f64::NAN)] {
            assert!(!map.set(&ctx, key, Number(-0.0)).unwrap());
            assert!(!set.add(&ctx, key).unwrap());
        }
        assert!(
            matches!(map.get(&ctx, nan).unwrap(), Some(Number(v)) if v.to_bits() == (-0.0_f64).to_bits())
        );
        assert!(matches!(map.keys(&ctx).next(), Some(Ok(Number(n))) if n.to_bits() == 0));
        assert!(matches!(set.keys(&ctx).next(), Some(Ok(Number(n))) if n.to_bits() == 0));
        assert_eq!(map.get(&ctx, Undefined), Ok(Some(Undefined)));
        assert_eq!(map.get(&ctx, Number(12.0)), Ok(None));
        assert_eq!(
            (map.len(), set.len(), map.escapes(), set.escapes()),
            (7, 7, 0, 0)
        );
        assert!(set.delete(&ctx, Number(f64::NAN)).unwrap());
        assert!(!set.has(&ctx, nan).unwrap());
    })
}

#[test]
fn equal_contents_preserve_original_keys_and_collision_order() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut ctx = Owners::new(d);
        let mut map = Map::<Packed>::new(d, limits(4)).unwrap();
        let [a, b, c, d, alias] = [0xd800, 0xabcd, 0x42, 0xdc00, 0xd800]
            .map(|n| Scalar::String(ctx.text.insert(vec![0, n]).unwrap()));
        for k in [a, b, c, d] {
            assert!(map.set(&ctx, k, Scalar::Null).unwrap());
        }
        assert!(!map.set(&ctx, alias, Scalar::Bool(true)).unwrap());
        assert_eq!(map.get(&ctx, a), Ok(Some(Scalar::Bool(true))));
        assert_eq!(
            map.keys(&ctx).collect::<Result<Vec<_>, _>>().unwrap(),
            [a, b, c, d]
        );
        let full = map.retained_bytes();
        for k in [b, d, alias, c] {
            assert!(map.delete(&ctx, k).unwrap());
            assert!(!map.delete(&ctx, k).unwrap());
        }
        for k in [c, alias, d, b] {
            assert!(map.set(&ctx, k, Scalar::Undefined).unwrap());
        }
        assert_eq!(
            map.keys(&ctx).collect::<Result<Vec<_>, _>>().unwrap(),
            [c, alias, d, b]
        );
        assert_eq!(map.retained_bytes(), full);
        assert!(map.has(&ctx, a).unwrap());
    })
}

#[test]
fn integer_magnitudes_require_content_equality_and_sign() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut ctx = Owners::new(d);
        let [x, y, z] = [7, 7, 8].map(|n| ctx.words.insert(vec![0, n]).unwrap());
        let integer = |words, negative| Scalar::BigInt { negative, words };
        let mut set = Set::<Wide>::new(d, limits(3)).unwrap();
        assert!(set.add(&ctx, integer(x, false)).unwrap());
        assert!(!set.add(&ctx, integer(y, false)).unwrap());
        assert!(set.add(&ctx, integer(y, true)).unwrap());
        assert!(set.add(&ctx, integer(z, true)).unwrap());
        assert_eq!(set.add(&ctx, integer(z, false)), Err(Error::Limit));
        assert_eq!(
            set.keys(&ctx).collect::<Result<Vec<_>, _>>().unwrap(),
            [integer(x, false), integer(y, true), integer(z, true)]
        );
        assert!(set.delete(&ctx, integer(x, true)).unwrap());
        assert!(set.has(&ctx, integer(y, false)).unwrap());
    })
}

#[test]
fn stale_handles_wrong_families_and_failed_content_callbacks_do_not_mutate_entries() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut ctx = Owners::new(d);
        let mut map = Map::<Mixed>::new(d, limits(4)).unwrap();
        let id = ctx.objects.insert(()).unwrap();
        let object = Scalar::Object(id);
        let symbol = Scalar::Symbol(ctx.symbols.insert(()).unwrap());
        let text_id = ctx.text.insert(vec![97]).unwrap();
        let text = Scalar::String(text_id);
        assert_eq!(map.has(&Primitives, object), Err(Error::Invalid));
        assert_eq!(map.has(&ctx, Scalar::Symbol(id)), Err(Error::Invalid));
        assert!(map.set(&ctx, text, object).unwrap());
        assert!(map.set(&ctx, symbol, text).unwrap());
        assert!(map.set(&ctx, object, symbol).unwrap());
        ctx.fail_hash = true;
        assert_eq!(map.delete(&ctx, text), Err(Error::Limit));
        ctx.fail_hash = false;
        ctx.fail_equal = true;
        assert_eq!(map.set(&ctx, text, symbol), Err(Error::Limit));
        ctx.fail_equal = false;
        assert_eq!(map.get(&ctx, text), Ok(Some(object)));
        ctx.objects.remove(id).unwrap();
        let fresh = Scalar::Object(ctx.objects.insert(()).unwrap());
        assert_eq!(map.get(&ctx, text), Err(Error::Invalid));
        assert_eq!(map.set(&ctx, symbol, object), Err(Error::Invalid));
        assert_eq!(map.has(&ctx, object), Err(Error::Invalid));
        assert_eq!(map.has(&ctx, fresh), Ok(false));
        assert_eq!(map.entries(&ctx).next(), Some(Err(Error::Invalid)));
        ctx.text.remove(text_id).unwrap();
        let replacement = Scalar::String(ctx.text.insert(vec![97]).unwrap());
        assert_eq!(map.get(&ctx, replacement), Err(Error::Invalid));
        assert_eq!(map.keys(&ctx).next(), Some(Err(Error::Invalid)));
        assert_eq!(map.len(), 3);
        map.clear().unwrap();
        assert_eq!(map.visit_roots(|_| panic!("stale root")), Ok(0));
        assert!(map.set(&ctx, replacement, fresh).unwrap());
    })
}

#[test]
fn rejected_numeric_writes_do_not_leak_keys_or_change_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut ctx = Owners::new(d);
        let a = Scalar::Object(ctx.objects.insert(()).unwrap());
        let b = Scalar::Object(ctx.objects.insert(()).unwrap());
        let nan = Scalar::Number(f64::from_bits(u64::MAX));
        let mut map = Map::<Packed>::new(d, limits(3)).unwrap();
        assert!(map.set(&ctx, a, nan).unwrap());
        assert_eq!(map.set(&ctx, b, nan), Err(Error::Limit));
        assert_eq!(map.visit_roots(|v| assert_eq!(v, a)), Ok(1));
        assert_eq!(map.get(&ctx, b), Ok(None));
        assert!(map.set(&ctx, b, a).unwrap());
        assert_eq!(map.set(&ctx, b, nan), Err(Error::Limit));
        assert_eq!(map.get(&ctx, b), Ok(Some(a)));
        assert_eq!(map.visit_roots(|_| {}), Ok(3));
        assert!(
            matches!(map.get(&ctx, a).unwrap(), Some(Scalar::Number(n)) if n.to_bits() == u64::MAX)
        );
        assert_eq!(map.escapes(), 1);
        map.delete(&ctx, a).unwrap();
        assert_eq!(map.escapes(), 0);
        assert!(!map.set(&ctx, b, nan).unwrap());
        map.clear().unwrap();
        assert_eq!((map.len(), map.escapes()), (0, 0));
        assert!(matches!(
            Map::<Wide>::new(
                d,
                Limits {
                    entries: 2,
                    escapes: SLOTS + 1
                }
            ),
            Err(Error::Limit)
        ));
        let mut empty = Set::<Packed>::new(d, limits(0)).unwrap();
        assert_eq!(empty.add(&ctx, Scalar::Null), Err(Error::Limit));
        assert_eq!(empty.retained_bytes(), 0);
    })
}

fn differential<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
    let cap = limits(17);
    let ctx = Primitives;
    let mut map = Map::<L>::new(domain, cap).unwrap();
    let mut set = Set::<L>::new(domain, cap).unwrap();
    let mut expected = Vec::<(Scalar<'d>, Scalar<'d>)>::new();
    let mut seed = 623_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 11
    };
    for _ in 0..4096 {
        let key = Scalar::Number(f64::from(next() % 31));
        let old = expected.iter().position(|entry| entry.0 == key);
        match next() % 73 {
            0 => {
                map.clear().unwrap();
                set.clear().unwrap();
                expected.clear();
            }
            1..=23 => {
                assert_eq!(map.delete(&ctx, key), Ok(old.is_some()));
                assert_eq!(set.delete(&ctx, key), Ok(old.is_some()));
                if let Some(i) = old {
                    expected.remove(i);
                }
            }
            _ => {
                let value = Scalar::Number(f64::from(next()));
                if old.is_none() && expected.len() == cap.entries as usize {
                    assert_eq!(map.set(&ctx, key, value), Err(Error::Limit));
                    assert_eq!(set.add(&ctx, key), Err(Error::Limit));
                } else {
                    assert_eq!(map.set(&ctx, key, value), Ok(old.is_none()));
                    assert_eq!(set.add(&ctx, key), Ok(old.is_none()));
                    if let Some(i) = old {
                        expected[i].1 = value;
                    } else {
                        expected.push((key, value));
                    }
                }
            }
        }
        let want = expected
            .iter()
            .find(|entry| entry.0 == key)
            .map(|entry| entry.1);
        assert_eq!(map.get(&ctx, key), Ok(want));
        assert_eq!(map.has(&ctx, key), Ok(want.is_some()));
        assert_eq!(set.has(&ctx, key), Ok(want.is_some()));
        assert_eq!((map.len(), set.len()), (expected.len(), expected.len()));
        assert!(map.entries(&ctx).eq(expected.iter().copied().map(Ok)));
        assert!(set.keys(&ctx).eq(expected.iter().map(|v| Ok(v.0))));
    }
}

#[test]
fn updates_rehashes_and_reused_slots_match_an_ordered_list() {
    with_domain(NonZeroU64::MIN, |d| {
        differential::<Wide>(d);
        differential::<Packed>(d);
        differential::<Mixed>(d);
    })
}
