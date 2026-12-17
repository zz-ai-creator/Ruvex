//! Immutable metadata for non-index names shared by fresh object layouts.
//! The spelling is static. Every instance owns independent descriptors.
use super::{Data, Field, LENGTH, Name, Properties};
use alloc::collections::TryReserveError;

pub struct StaticLayout<T: 'static>(&'static [(&'static [u16], T)]);

const fn equal(a: &[u16], b: &[u16]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

impl<T> StaticLayout<T> {
    /// Check a fixed list once, normally during constant evaluation. Leave
    /// numeric spellings and virtual lengths to the exotic property paths.
    pub const fn checked(items: &'static [(&'static [u16], T)]) -> Option<Self> {
        let mut i = 0;
        while i < items.len() {
            let key = items[i].0;
            if key.is_empty() || (key[0] >= 48 && key[0] <= 57) || equal(key, LENGTH) {
                return None;
            }
            let mut j = 0;
            while j < i {
                if equal(items[j].0, key) {
                    return None;
                }
                j += 1;
            }
            i += 1;
        }
        Some(Self(items))
    }
    pub fn count(&self) -> usize {
        self.0.len()
    }
}

impl<V> Properties<V> {
    /// Append ordinary names before any symbols are published. Reject a
    /// conflicting layout in full. Dynamic guest writes use define_checked.
    pub fn append_static<T>(
        &mut self,
        layout: &StaticLayout<T>,
        materialize: impl Fn(&T) -> Data<V>,
    ) -> Result<bool, TryReserveError> {
        if !self.extensible
            || matches!(
                self.entries.last(),
                Some(Field {
                    key: Name::Symbol(_),
                    ..
                })
            )
            || layout.0.iter().any(|(key, _)| {
                self.entries
                    .iter()
                    .any(|entry| entry.key.text() == Some(*key))
            })
        {
            return Ok(false);
        }
        self.entries.try_reserve_exact(layout.count())?;
        for (key, item) in layout.0 {
            self.entries.push(Field {
                key: Name::Borrowed(key),
                index: None,
                data: materialize(item),
            });
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    const LAYOUT: StaticLayout<u32> = StaticLayout::checked(&[(&[97], 1), (&[98], 2)]).unwrap();

    #[test]
    fn fixed_names_exclude_duplicates_and_exotic_keys() {
        assert!(StaticLayout::checked(&[(&[97], 1), (&[98], 2), (&[97], 3)]).is_none());
        assert!(StaticLayout::checked(&[(LENGTH, 1)]).is_none());
        assert!(StaticLayout::checked(&[(&[49], 1)]).is_none());
        assert!(StaticLayout::checked(&[(&[], 1)]).is_none());
    }

    #[test]
    fn insertion_is_ordered_atomic_and_charged_only_for_fields() {
        let mut p = Properties::array();
        let to_data = |n: &u32| Data::ordinary(*n);
        p.define(vec![98], Data::ordinary(42), |_, _| false)
            .unwrap();
        let before = p.bytes();
        assert!(!p.append_static(&LAYOUT, to_data).unwrap());
        assert_eq!(before, p.bytes());
        assert!(p.get(&[97]).is_none());
        assert!(p.delete(&[98]));
        assert!(p.append_static(&LAYOUT, to_data).unwrap());
        assert_eq!(p.bytes(), Properties::<u32>::static_bytes(2).unwrap());
        assert_eq!(p.get(&[98]).unwrap().value, 2);
        assert_eq!(p.length().unwrap().value, 0);
        assert!(p.delete(&[97]) && p.delete(&[98]));
        assert_eq!(p.bytes(), 0);
        let symbol = [0, 1, 2];
        assert!(
            p.define_symbol::<TryReserveError>(
                symbol,
                Data::ordinary(42),
                |_, _| false,
                |_| Ok(())
            )
            .unwrap()
        );
        let before = p.bytes();
        assert!(!p.append_static(&LAYOUT, |_| unreachable!()).unwrap());
        assert_eq!(p.bytes(), before);
        assert_eq!(p.symbol(symbol).unwrap().value, 42);
        assert_eq!(p.string_count(), 0);
        assert!(p.delete_symbol(symbol));
        p.prevent_extensions();
        assert!(!p.append_static(&LAYOUT, to_data).unwrap());
    }
}
