//! Bounded sharing for receivers with both common and divergent keys.
//!
//! Reuse the flexible store's owner, cells, edit order and private index.
//! A prefix admits up to BRANCHES distinct append successors in encounter
//! order. Additional branches use private suffixes. Existing transitions
//! remain reusable, even at the limit. A limit of zero keeps all names
//! private. A large shared prefix alone never forces a copy.
//!
//! Use the parent store for persistent layout identities or the independent
//! dictionary for exclusively private tables with shared slot capacity.

pub use ruvex_memory::{Balanced, Compact, Profile, Throughput};

/// Visible storage state of a single live receiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// All names follow an interned prefix, including the empty layout.
    Shared,
    /// Local gaps or insertion order changes refer to shared names.
    Reordered,
    /// A private index owns new names, possibly alongside a shared prefix.
    Private,
}

/// Four inline values and at most four shared continuations per prefix by
/// default. Both choices are adjustable without adding receiver metadata.
pub type Objects<'d, L, const N: usize = 4, const BRANCHES: usize = 4, P = Balanced> =
    super::flexible::Objects<'d, L, N, BRANCHES, P>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Key, Limits,
        identity::{Error, with_domain},
        value::{Layout, Mixed, Packed, Scalar, Wide},
    };
    use alloc::vec::Vec;
    use core::num::NonZeroU64;

    fn check<L: for<'d> Layout<'d>, P: ruvex_memory::Profile>() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(12).unwrap();
            let keys: Vec<_> = (0..12)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<L, 4, 2, P>::new(
                d,
                Limits {
                    objects: 4,
                    properties: 12,
                    shapes: 64,
                    shape_keys: 256,
                    escapes: 1,
                },
            )
            .unwrap();
            let rows = [(); 4].map(|_| store.create().unwrap());
            for (i, row) in rows.into_iter().enumerate() {
                store.set(row, keys[0], Scalar::Null).unwrap();
                store.set(row, keys[1 + i % 3], Scalar::Bool(true)).unwrap();
                assert_eq!(
                    store.mode(row).unwrap(),
                    if i == 2 { Mode::Private } else { Mode::Shared }
                );
            }
            // The reverse edge consumes no branch. Hitting an admitted edge
            // still works after a divergent receiver starts a private suffix.
            assert_eq!(store.shape_count(), 4);
            let row = rows[0];
            store.set(row, keys[5], Scalar::Null).unwrap();
            assert!(store.delete(row, keys[0]).unwrap());
            assert_eq!(store.mode(row).unwrap(), Mode::Reordered);
            store.set(row, keys[0], Scalar::Undefined).unwrap();
            assert_eq!(
                store.keys(row).unwrap().collect::<Vec<_>>(),
                [keys[1], keys[5], keys[0]]
            );
            store.delete(row, keys[5]).unwrap();
            let bytes = store.retained_bytes();
            store.set(row, keys[6], Scalar::Null).unwrap();
            assert_eq!(store.mode(row).unwrap(), Mode::Private);
            assert!(store.retained_bytes() >= bytes);
            let stable = store.retained_bytes();
            for &key in &keys[7..] {
                assert!(!store.delete(row, key).unwrap());
                store.set(row, key, Scalar::Undefined).unwrap();
                assert_eq!(store.retained_bytes(), stable);
                assert!(store.delete(row, key).unwrap());
            }
            let mut result = Vec::new();
            store
                .linearize()
                .try_for_each(row, |k, _| {
                    result.push(k);
                    Ok(())
                })
                .unwrap();
            assert_eq!(result, [keys[1], keys[0], keys[6]]);
            for k in result {
                assert!(store.delete(row, k).unwrap());
            }
            assert_eq!(store.mode(row).unwrap(), Mode::Shared);
            store.remove(row).unwrap();
            assert_eq!(store.mode(row), Err(Error::Invalid));
            assert_eq!(store.property_count(), 6);
        });
    }

    #[test]
    fn branch_budget_preserves_hits_order_and_storage() {
        check::<Wide, ruvex_memory::Balanced>();
        check::<Packed, ruvex_memory::Balanced>();
        check::<Mixed, ruvex_memory::Balanced>();
        check::<Wide, ruvex_memory::Compact>();
        check::<Packed, ruvex_memory::Compact>();
        check::<Mixed, ruvex_memory::Compact>();
        check::<Wide, ruvex_memory::Throughput>();
        check::<Packed, ruvex_memory::Throughput>();
        check::<Mixed, ruvex_memory::Throughput>();
    }

    #[test]
    fn zero_admission_and_default_fanout_share_the_same_contract() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(5).unwrap();
            let limits = Limits {
                objects: 5,
                properties: 5,
                shapes: 8,
                shape_keys: 8,
                escapes: 0,
            };
            let mut bounded = Objects::<Wide>::new(d, limits).unwrap();
            let mut local = Objects::<Wide, 0, 0>::new(d, limits).unwrap();
            for i in 0..5 {
                let key = Key::atom(names.insert(()).unwrap());
                let x = bounded.create().unwrap();
                let y = local.create().unwrap();
                bounded.set(x, key, Scalar::Bool(true)).unwrap();
                local.set(y, key, Scalar::Bool(true)).unwrap();
                assert_eq!(local.mode(y), Ok(Mode::Private));
                assert_eq!(
                    bounded.mode(x),
                    Ok(if i < 4 { Mode::Shared } else { Mode::Private })
                );
                assert_eq!(local.mode(x), Err(Error::Invalid));
                assert!(bounded.keys(x).unwrap().eq(local.keys(y).unwrap()));
            }
            assert_eq!(bounded.shape_count(), 5);
            assert_eq!(local.shape_count(), 1);
            assert_eq!(bounded.visit_storage_roots(|_| {}).unwrap(), 5);
            assert_eq!(local.visit_storage_roots(|_| {}).unwrap(), 5);
        });
    }

    #[test]
    fn rejected_private_append_keeps_shared_prefix_and_numeric_roots() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(4).unwrap();
            let [a, b, c, s] = [(); 4].map(|_| names.insert(()).unwrap());
            let (a, b, c, s) = (Key::atom(a), Key::atom(b), Key::atom(c), Key::symbol(s));
            let limits = Limits {
                objects: 2,
                properties: 4,
                shapes: 32,
                shape_keys: 64,
                escapes: 1,
            };
            let mut store = Objects::<Packed, 1, 1>::new(d, limits).unwrap();
            let x = store.create().unwrap();
            let y = store.create().unwrap();
            let bits = 0xfffa_0000_0000_0001;
            let payload = Scalar::Number(f64::from_bits(bits));
            store.set(x, a, payload).unwrap();
            store.set(y, c, Scalar::Bool(false)).unwrap();
            assert_eq!(store.mode(y).unwrap(), Mode::Private);
            // A divergent first key with an exhausted escape budget must
            // not publish a private tail or disturb the existing receiver.
            store.delete(y, c).unwrap();
            assert_eq!(store.set(y, s, payload), Err(Error::Limit));
            assert_eq!(store.mode(y).unwrap(), Mode::Shared);
            assert_eq!(store.escapes(), 1);
            assert_eq!(store.property_count(), 1);
            store.set(y, s, Scalar::Bool(true)).unwrap();
            store.set(y, b, Scalar::Null).unwrap();
            store.set(y, c, Scalar::Undefined).unwrap();
            assert_eq!(store.set(y, a, Scalar::Undefined), Err(Error::Limit));
            assert_eq!(store.own_keys(y).unwrap().collect::<Vec<_>>(), [b, c, s]);
            assert!(matches!(store.get(x,a).unwrap(),Some(Scalar::Number(n)) if n.to_bits()==bits));
            store.remove(x).unwrap();
            store.set(y, b, payload).unwrap();
            store.remove(y).unwrap();
            assert_eq!((store.escapes(), store.property_count()), (0, 0));
        });
    }
}
