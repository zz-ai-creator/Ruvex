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
        if !self.entries.flags().extensible
            || self.string_count() != self.physical_count()
            || layout.0.iter().any(|(key, _)| self.position(key).is_some())
        {
            return Ok(false);
        }
        // Bulk appends bypass individual insertion.
        if self.entries.flags().length_writable.is_none() {
            self.entries.set_length(0);
        }
        let entries = self.entries.reserve_full(layout.count())?;
        for (key, item) in layout.0 {
            entries.push(Field {
                key: Name::Borrowed(key),
                data: materialize(item),
            });
        }
        Ok(true)
    }
}

/// Bounded, reusable construction metadata. No guest references or values.
#[derive(Default)]
pub struct LiteralLayout {
    keys: [[u16; 7]; 12],
    lengths: [u8; 12],
    count: u8,
    bytes: u8,
}

impl LiteralLayout {
    pub fn push(&mut self, name: &[u16]) -> bool {
        let n = self.len();
        if n == self.keys.len()
            || name.len() > 7
            || matches!(name.first(), Some(48..=57))
            || self.keys[..n]
                .iter()
                .zip(&self.lengths)
                .any(|(k, l)| &k[..usize::from(*l)] == name)
        {
            return false;
        }
        self.keys[n][..name.len()].copy_from_slice(name);
        self.lengths[n] = name.len() as u8;
        // Twelve keys of at most seven UTF-16 units fit in one byte of accounting.
        self.bytes += size_of_val(name) as u8;
        self.count += 1;
        true
    }

    pub fn len(&self) -> usize {
        usize::from(self.count)
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn cost<V>(&self) -> usize {
        usize::from(self.bytes) + self.len() * size_of::<Field<V>>()
    }
}

#[cfg(not(target_has_atomic = "ptr"))]
use alloc::rc::Rc as Owner;
#[cfg(target_has_atomic = "ptr")]
use alloc::sync::Arc as Owner;

/// A sealed layout has no guest handles. Individual instances own only
/// descriptors and a bit mask of removed slots.
#[derive(Clone)]
pub struct SharedLayout(Owner<LiteralLayout>);

impl LiteralLayout {
    pub fn seal(self) -> SharedLayout {
        SharedLayout(Owner::new(self))
    }
}

impl SharedLayout {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn cost<V>(&self) -> usize {
        self.0.cost::<V>()
    }
    #[inline]
    pub(super) fn key(&self, slot: usize) -> Option<&[u16]> {
        if slot >= self.len() {
            return None;
        }
        Some(&self.0.keys[slot][..usize::from(self.0.lengths[slot])])
    }
    #[inline]
    pub(super) fn slot(&self, removed: u16, i: usize) -> Option<usize> {
        if i >= self.len() {
            return None;
        }
        if !cfg!(feature = "disable-layout-identity") && removed == 0 {
            return Some(i);
        }
        let mut active = (!removed) & ((1u16 << self.len()) - 1);
        for _ in 0..i {
            active &= active.wrapping_sub(1);
        }
        (active != 0).then_some(active.trailing_zeros() as usize)
    }
    pub(super) fn position(&self, removed: u16, name: &[u16]) -> Option<usize> {
        let slot = self.0.keys[..self.len()]
            .iter()
            .zip(&self.0.lengths)
            .position(|(units, len)| &units[..usize::from(*len)] == name)?;
        let bit = 1u16 << slot;
        if removed & bit != 0 {
            return None;
        }
        Some(slot - (removed & (bit - 1)).count_ones() as usize)
    }
}

impl<V> Properties<V> {
    pub fn has_shared_layout(&self) -> bool {
        matches!(self.entries, super::Entries::Shared(_, _, 0, _))
    }

    /// Reuse only a complete, ordered set of text keys. Descriptors and
    /// deletion masks always belong to the individual receiver.
    pub fn matching_layout(&self, names: &[&[u16]]) -> Option<SharedLayout> {
        if self.physical_count() != names.len() || names.is_empty() {
            return None;
        }
        if let super::Entries::Shared(_, layout, 0, _) = &self.entries {
            return names
                .iter()
                .enumerate()
                .all(|(i, name)| layout.key(i) == Some(*name))
                .then(|| layout.clone());
        }
        let mut layout = LiteralLayout::default();
        for (i, &name) in names.iter().enumerate() {
            if !self.entries.matches(i, name) || !layout.push(name) {
                return None;
            }
        }
        Some(layout.seal())
    }

    /// Physical slots keep their key across deletion. An absent slot or
    /// different owner must go through normal lookup, including prototypes.
    #[inline]
    pub fn shared_slots(&self, layout: &SharedLayout) -> Option<&[Option<Data<V>>]> {
        let super::Entries::Shared(data, owner, ..) = &self.entries else {
            return None;
        };
        Owner::ptr_eq(&owner.0, &layout.0).then_some(data)
    }

    #[inline]
    pub fn shared_writable(&mut self, layout: &SharedLayout, slot: usize) -> Option<&mut V> {
        let super::Entries::Shared(data, owner, ..) = &mut self.entries else {
            return None;
        };
        if !Owner::ptr_eq(&owner.0, &layout.0) {
            return None;
        }
        let field = data.get_mut(slot)?.as_mut()?;
        field.attributes.writable.then_some(&mut field.value)
    }

    pub fn initialize_layout(
        &mut self,
        layout: &SharedLayout,
        mut value: impl FnMut(usize) -> V,
    ) -> Result<bool, TryReserveError> {
        self.try_initialize_layout(layout, |i| Some(value(i)))
    }

    /// Publish a layout only after every field is available. A missing
    /// source discards the unpublished buffer without touching the receiver.
    pub fn try_initialize_layout(
        &mut self,
        layout: &SharedLayout,
        mut value: impl FnMut(usize) -> Option<V>,
    ) -> Result<bool, TryReserveError> {
        let flags = self.entries.flags();
        if self.physical_count() != 0
            || !flags.extensible
            || flags.lexical()
            || flags.length_writable.is_some()
        {
            return Ok(false);
        }
        let mut data = alloc::vec::Vec::new();
        data.try_reserve_exact(layout.len())?;
        for i in 0..layout.len() {
            let Some(field) = value(i) else {
                return Ok(false);
            };
            data.push(Some(Data::ordinary(field)));
        }
        self.entries = super::Entries::Shared(data.into_boxed_slice(), layout.clone(), 0, flags);
        self.key_bytes = usize::from(layout.0.bytes);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    const LAYOUT: StaticLayout<u32> = StaticLayout::checked(&[(&[97], 1), (&[98], 2)]).unwrap();

    #[test]
    fn full_layout_retains_each_length_and_charge() {
        let mut keys = LiteralLayout::default();
        for i in 0..12 {
            assert!(keys.push(&[97 + i; 7]));
        }
        assert!(!keys.push(&[]));
        let cost = keys.cost::<u64>();
        let layout = keys.seal();
        assert_eq!(layout.cost::<u64>(), cost);
        for i in 0..12 {
            assert_eq!(layout.key(i), Some(&[97 + i as u16; 7][..]));
        }
    }
    #[test]
    fn matching_records_reuse_only_complete_ordered_keys() {
        let names: &[&[u16]] = &[&[97], &[98], &[99], &[100]];
        let mut source = Properties::default();
        for (i, name) in names.iter().enumerate() {
            source
                .define_literal_checked(name, i, |_| Ok::<_, TryReserveError>(()))
                .unwrap();
        }
        let layout = source.matching_layout(names).unwrap();
        let mut next = Properties::default();
        assert!(next.initialize_layout(&layout, |i| i + 4).unwrap());
        let shared = next.matching_layout(names).unwrap();
        assert!(Owner::ptr_eq(&layout.0, &shared.0));
        assert!(
            next.matching_layout(&[&[98], &[97], &[99], &[100]])
                .is_none()
        );
        assert!(next.delete(&[97]));
        assert!(!next.has_shared_layout());
        assert!(next.matching_layout(names).is_none());
    }

    #[test]
    fn shared_names_survive_independent_deletions_and_promotion() {
        let mut builder = LiteralLayout::default();
        for i in 0..12 {
            assert!(builder.push(&[97 + i]));
        }
        let layout = builder.seal();
        let mut original = Properties::default();
        assert!(original.initialize_layout(&layout, |i| i).unwrap());
        for removed in 0..4096u16 {
            let mut p = Properties::default();
            assert!(p.initialize_layout(&layout, |i| 100 + i).unwrap());
            assert!(core::ptr::eq(
                p.lexical_key(0).unwrap(),
                original.lexical_key(0).unwrap()
            ));
            for i in 0..12 {
                if removed & (1 << i) != 0 {
                    assert!(p.delete(&[97 + i]));
                }
            }
            assert!(p.entries.reserve_full(usize::MAX).is_err());
            let mut pos = 0;
            for i in 0..12 {
                let k = [97 + i];
                let present = removed & (1 << i) == 0;
                assert_eq!(p.position(&k), present.then_some(pos));
                for mut hint in [0, pos as u16, u16::MAX] {
                    assert_eq!(p.hinted(&k, &mut hint), p.get(&k));
                    if present {
                        assert_eq!(usize::from(hint), pos);
                    }
                }
                if present {
                    assert_eq!(p.get(&k).unwrap().value, 100 + usize::from(i));
                    assert_eq!(p.lexical_key(pos), Some(k.as_slice()));
                    pos += 1;
                }
            }
            assert_eq!(p.physical_count(), pos);
            assert!(
                p.define(vec![49], Data::ordinary(42), |_, _| false)
                    .unwrap()
            );
            assert_eq!(p.indexed(1).unwrap().value, 42);
            assert_eq!(p.keys().count(), pos + 1);
            assert_eq!(original.get(&[97]).unwrap().value, 0);
        }
        drop(layout);
        assert_eq!(original.get(&[108]).unwrap().value, 11);
    }

    #[test]
    fn name_filter_survives_collisions_deletion_and_bulk_append() {
        for mut table in [Properties::default(), Properties::array()] {
            let array = table.length().is_some();
            for i in 0..10u16 {
                let name = vec![0xd800, 120 + 32 * i];
                table
                    .define(name, Data::ordinary(u32::from(i)), |_, _| false)
                    .unwrap();
            }
            for i in 0..10u16 {
                assert_eq!(
                    table.get(&[0xd800, 120 + 32 * i]).unwrap().value,
                    u32::from(i)
                );
            }
            for i in 4..10u16 {
                assert!(table.delete(&[0xd800, 120 + 32 * i]));
            }
            for i in 0..4u16 {
                table
                    .define(vec![100 + i], Data::ordinary(3), |_, _| false)
                    .unwrap();
            }
            assert!(
                table
                    .append_static(&LAYOUT, |n| Data::ordinary(*n))
                    .unwrap()
            );
            table
                .define(vec![49], Data::ordinary(4), |_, _| false)
                .unwrap();
            assert_eq!(table.get(&[97]).unwrap().value, 1);
            assert_eq!(table.get(&[98]).unwrap().value, 2);
            assert_eq!(table.get(&[101]).unwrap().value, 3);
            assert!(table.get(&[0xd800, 120 + 32 * 8]).is_none());
            assert_eq!(table.length().map(|d| d.value), array.then_some(2));
        }
    }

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
