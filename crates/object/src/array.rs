//! Sparse array length is independent of physical element storage. No
//! conversion or guest callbacks take place during descending deletion.
use super::{Attributes, Data, Properties};

pub const LENGTH: &[u16] = &[108, 101, 110, 103, 116, 104];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resize {
    More,
    Complete(bool),
}

#[inline]
pub(super) fn index_bytes(n: u32) -> usize {
    (n.checked_ilog10().unwrap_or(0) as usize + 1) * size_of::<u16>()
}
impl<V> Properties<V> {
    /// A dense numeric table has one physical entry per logical index.
    /// Borrowing it prevents any structural change until traversal ends.
    #[inline]
    pub fn dense_values(
        &self,
        range: core::ops::Range<usize>,
    ) -> Option<impl DoubleEndedIterator<Item = &V> + Clone> {
        if range.start > range.end || range.end > self.dense_length()? {
            return None;
        }
        Some(range.map(|i| &self.entries.data(i).expect("dense range").value))
    }

    /// Consume unreachable indexed storage and restore every array flag.
    /// No values, descriptors or sparse length survive this transfer.
    pub fn into_empty_array(self) -> Option<Self> {
        if let super::Entries::Dense(mut values, ..) = self.entries {
            if values.capacity() == 0 {
                return None;
            }
            values.clear();
            let mut fresh = Self::contiguous_array();
            if let super::Entries::Dense(v, ..) = &mut fresh.entries {
                *v = values;
            }
            return Some(fresh);
        }
        let super::Entries::Numeric(mut values, ..) = self.entries else {
            return None;
        };
        if values.capacity() == 0 {
            return None;
        }
        values.clear();
        let mut fresh = Self::array();
        let super::Entries::Numeric(target, ..) = &mut fresh.entries else {
            unreachable!()
        };
        *target = values;
        Some(fresh)
    }

    pub fn contiguous_array() -> Self {
        let mut a = Self::array();
        a.entries = super::Entries::Dense(alloc::vec::Vec::new(), 0, a.entries.flags());
        a
    }
    pub fn array() -> Self {
        Self {
            entries: super::Entries::Numeric(
                alloc::vec::Vec::new(),
                0,
                super::Flags {
                    kind: super::entries::Kind::ConfigurableArray,
                    length_writable: Some(true),
                    ..super::Flags::ORDINARY
                },
            ),
            key_bytes: 0,
        }
    }
    pub fn length(&self) -> Option<Data<u32>> {
        Some(Data {
            value: self.entries.length(),
            attributes: Attributes {
                writable: self.entries.flags().length_writable?,
                enumerable: false,
                configurable: false,
            },
        })
    }
    /// Define the next element without storing a redundant key spelling.
    /// Keep the same logical quota as a decimal property defined by name.
    pub fn append_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        value: V,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.extend_checked(self.entries.length(), value, admit)
    }

    /// Create an own index beyond the last element without allocating holes.
    /// The caller must resolve inherited assignment restrictions first.
    pub fn extend_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        index: u32,
        value: V,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if index < self.entries.length() {
            return Ok(false);
        }
        self.insert_index_checked(index, value, admit)
    }

    /// Update only consecutive writable data fields, stopping before a miss.
    #[inline]
    pub fn update_dense_prefix(
        &mut self,
        start: u32,
        end: u32,
        mut update: impl FnMut(&mut V) -> bool,
    ) -> u32 {
        if let super::Entries::Dense(v, length, _) = &mut self.entries {
            if v.len() != *length as usize || start >= end || end > *length {
                return 0;
            }
            let mut count = 0;
            for data in &mut v[start as usize..end as usize] {
                if !data.attributes.writable || !update(&mut data.value) {
                    break;
                }
                count += 1;
            }
            return count;
        }
        let super::Entries::Numeric(v, length, _) = &mut self.entries else {
            return 0;
        };
        if v.len() != *length as usize || start >= end || end > *length {
            return 0;
        }
        let mut done = 0;
        for field in &mut v[start as usize..end as usize] {
            if !field.data.attributes.writable || !update(&mut field.data.value) {
                break;
            }
            done += 1;
        }
        done
    }

    fn range_cost(start: u32, end: u32) -> Option<(usize, usize)> {
        let count = (end - start) as usize;
        // Each decimal boundary adds one UTF-16 unit to the remaining keys.
        let mut units = count;
        let mut boundary = 10u32;
        while boundary < end {
            units = units.checked_add((end - start.max(boundary)) as usize)?;
            boundary = boundary.saturating_mul(10);
        }
        let bytes = units.checked_mul(size_of::<u16>())?;
        let cost = count
            .checked_mul(size_of::<super::Field<V>>())?
            .checked_add(bytes)?;
        Some((bytes, cost))
    }

    /// Append own data properties to a dense array without inherited
    /// assignment semantics. Reserve the entire run before mutation.
    pub fn append_dense(
        &mut self,
        start: u32,
        values: &[V],
        admit: impl FnOnce(usize) -> bool,
    ) -> Option<usize>
    where
        V: Copy,
    {
        if let super::Entries::Dense(v, length, flags) = &mut self.entries {
            let end = start.checked_add(u32::try_from(values.len()).ok()?)?;
            if values.is_empty()
                || *length != start
                || v.len() != start as usize
                || !flags.extensible
                || flags.length_writable != Some(true)
                || index_bytes(end - 1) > super::INDEX_UNITS * 2
            {
                return None;
            }
            let (bytes, cost) = Self::range_cost(start, end)?;
            if !admit(cost) {
                return None;
            }
            v.try_reserve(values.len()).ok()?;
            v.extend(values.iter().copied().map(Data::ordinary));
            *length = end;
            self.key_bytes += bytes;
            return Some(cost);
        }
        let super::Entries::Numeric(v, length, flags) = &mut self.entries else {
            return None;
        };
        let end = start.checked_add(u32::try_from(values.len()).ok()?)?;
        if values.is_empty()
            || *length != start
            || v.len() != start as usize
            || !flags.extensible
            || flags.length_writable != Some(true)
            || index_bytes(end - 1) > super::INDEX_UNITS * size_of::<u16>()
        {
            return None;
        }
        let (bytes, cost) = Self::range_cost(start, end)?;
        if !admit(cost) {
            return None;
        }
        super::entries::Numeric::reserve(v, values.len()).ok()?;
        v.extend(
            (start..end)
                .zip(values)
                .map(|(index, &value)| super::entries::Numeric {
                    index,
                    data: Data::ordinary(value),
                }),
        );
        self.key_bytes += bytes;
        *length = end;
        Some(cost)
    }

    /// Fill an absent numeric suffix below the existing length. The caller
    /// must check inherited descriptors before admitting this entire range.
    #[inline]
    pub fn fill_absent_tail(
        &mut self,
        start: u32,
        end: u32,
        value: V,
        admit: impl FnOnce(usize) -> bool,
    ) -> Option<usize>
    where
        V: Copy,
    {
        if let super::Entries::Dense(v, length, flags) = &mut self.entries {
            if !flags.extensible
                || start >= end
                || end > *length
                || v.len() > start as usize
                || index_bytes(end - 1) > super::INDEX_UNITS * 2
            {
                return None;
            }
            let (bytes, cost) = Self::range_cost(start, end)?;
            if !admit(cost) {
                return None;
            }
            let count = (end - start) as usize;
            if v.len() == start as usize {
                if end == *length && count >= (v.len() >> 3).max(4) {
                    v.try_reserve_exact(count).ok()?;
                } else {
                    v.try_reserve(count).ok()?;
                }
                v.resize(end as usize, Data::ordinary(value));
            } else {
                self.entries.materialize_indices(count).ok()?;
                let super::Entries::Numeric(v, ..) = &mut self.entries else {
                    unreachable!()
                };
                v.extend((start..end).map(|index| super::entries::Numeric {
                    index,
                    data: Data::ordinary(value),
                }));
            }
            self.key_bytes += bytes;
            return Some(cost);
        }
        let super::Entries::Numeric(v, length, flags) = &mut self.entries else {
            return None;
        };
        if !flags.extensible
            || start >= end
            || end > *length
            || v.last().is_some_and(|field| field.index >= start)
            || index_bytes(end - 1) > super::INDEX_UNITS * size_of::<u16>()
        {
            return None;
        }
        let count = (end - start) as usize;
        let (bytes, cost) = Self::range_cost(start, end)?;
        if !admit(cost) {
            return None;
        }
        // A substantial final batch already grows storage geometrically.
        // Keep spare capacity for small writes, even when the caller keeps
        // extending the logical length before each fill.
        if end == *length && count >= (v.len() >> 3).max(4) {
            v.try_reserve_exact(count).ok()?;
        } else {
            super::entries::Numeric::reserve(v, count).ok()?;
        }
        v.extend((start..end).map(|index| super::entries::Numeric {
            index,
            data: Data::ordinary(value),
        }));
        self.key_bytes += bytes;
        Some(cost)
    }

    /// Insert only an absent array index. A fixed length permits filling a
    /// hole below it, but existing descriptors are never reconfigured.
    pub fn insert_index_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        index: u32,
        value: V,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.insert_index_charged(index, value, |_| admit(&super::FieldName::index(index)))
    }

    /// Admit the logical byte cost without constructing a decimal spelling.
    #[inline]
    pub fn insert_index_charged<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        index: u32,
        value: V,
        admit: impl FnOnce(usize) -> Result<(), E>,
    ) -> Result<bool, E> {
        if self.entries.flags().length_writable.is_none()
            || !self.entries.flags().extensible
            || index == u32::MAX
            || (index >= self.entries.length()
                && self.entries.flags().length_writable != Some(true))
        {
            return Ok(false);
        }
        let bytes = index_bytes(index);
        if !cfg!(feature = "disable-index-append")
            && bytes <= super::INDEX_UNITS * 2
            && let super::Entries::Dense(v, length, _) = &mut self.entries
            && index >= *length
            && index as usize == v.len()
        {
            admit(size_of::<super::Field<V>>() + bytes)?;
            v.try_reserve(1)?;
            v.push(Data::ordinary(value));
            self.key_bytes += bytes;
            *length = index + 1;
            return Ok(true);
        }
        if !cfg!(feature = "disable-index-append")
            && bytes <= super::INDEX_UNITS * size_of::<u16>()
            && let super::Entries::Numeric(v, length, _) = &mut self.entries
            && index >= *length
        {
            admit(size_of::<super::Field<V>>() + bytes)?;
            super::entries::Numeric::reserve_one(v)?;
            v.push(super::entries::Numeric {
                index,
                data: Data::ordinary(value),
            });
            self.key_bytes += bytes;
            *length = index + 1;
            return Ok(true);
        }
        self.insert_other_index(index, value, bytes, admit)
    }

    // Keep sparse and named storage out of the numeric append path.
    #[inline(never)]
    fn insert_other_index<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        index: u32,
        value: V,
        bytes: usize,
        admit: impl FnOnce(usize) -> Result<(), E>,
    ) -> Result<bool, E> {
        let at = self.index_bound(index);
        if index < self.entries.length() && self.entries.index(at) == Some(index) {
            return Ok(false);
        }
        admit(size_of::<super::Field<V>>() + bytes)?;
        self.insert_at(
            super::Vacancy::Ordered {
                at,
                index: Some(index),
            },
            bytes,
            Data::ordinary(value),
            || {
                let digits = super::FieldName::index(index);
                super::Name::from_key(alloc::borrow::Cow::Borrowed(&digits), Some(index))
            },
        )?;
        Ok(true)
    }

    /// Length follows every index, preceding every ordinary name.
    pub fn length_position(&self) -> Option<usize> {
        self.entries.flags().length_writable?;
        Some(self.entries.index_count())
    }
    /// Charge one step per occupied index and move trailing names at most once.
    /// Completion and rejection remain observable on the next resize step.
    pub fn remove_index_tail(&mut self, target: u32, limit: u64) -> u64 {
        if self.entries.flags().length_writable != Some(true)
            || self.entries.length() <= target
            || limit == 0
        {
            return 0;
        }
        // Numeric tables have at most nine digits per key. For a
        // dense prefix, each power of ten adds one unit to every later key.
        if !cfg!(feature = "disable-dense-truncate")
            && self.entries.flags().kind == super::entries::Kind::ConfigurableArray
            && let Some(end) = self.dense_length()
        {
            let start = (target as usize)
                .max(end.saturating_sub(usize::try_from(limit).unwrap_or(usize::MAX)));
            let units = |n: usize| {
                n + n.saturating_sub(10)
                    + n.saturating_sub(100)
                    + n.saturating_sub(1000)
                    + n.saturating_sub(10000)
                    + n.saturating_sub(100000)
                    + n.saturating_sub(1_000_000)
                    + n.saturating_sub(10_000_000)
                    + n.saturating_sub(100_000_000)
            };
            self.key_bytes -= (units(end) - units(start)) * size_of::<u16>();
            self.entries.remove_range(start, end);
            self.entries.set_length(start as u32);
            return (end - start) as u64;
        }
        let end = self.entries.index_count();
        let mut start = end;
        let mut length = self.entries.length();
        let floor = end.saturating_sub(usize::try_from(limit).unwrap_or(usize::MAX));
        while start > floor {
            let field = self.entries.data(start - 1).unwrap();
            let index = self.entries.index(start - 1).expect("index prefix");
            if index < target || !field.attributes.configurable {
                break;
            }
            self.key_bytes -= index_bytes(index);
            length = index;
            start -= 1;
        }
        if start != end {
            self.entries.remove_range(start, end);
            self.entries.set_length(length);
        }
        (end - start) as u64
    }

    /// One step per occupied element, followed by a completion check.
    /// Caller retains the request and exclusive access until completion.
    pub fn resize_step(&mut self, target: u32, writable: bool) -> Resize {
        match self.entries.flags().length_writable {
            None => return Resize::Complete(false),
            Some(false) => return Resize::Complete(target == self.entries.length() && !writable),
            Some(true) => {}
        }
        if target < self.entries.length() {
            let end = self.entries.index_count();
            if let Some(i) = end.checked_sub(1) {
                let field = self.entries.data(i).unwrap();
                let index = self.entries.index(i).expect("index prefix");
                if index >= target {
                    if !field.attributes.configurable {
                        self.entries.set_length(index + 1);
                        self.entries.flags_mut().length_writable = Some(writable);
                        return Resize::Complete(false);
                    }
                    self.remove(i);
                    self.entries.set_length(index);
                    return Resize::More;
                }
            }
        }
        self.entries.set_length(target);
        self.entries.flags_mut().length_writable = Some(writable);
        Resize::Complete(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    fn put(p: &mut Properties<i32>, name: &str, fixed: bool) -> bool {
        let mut item = Data::ordinary(42);
        item.attributes.configurable = !fixed;
        p.define(name.encode_utf16().collect(), item, |a, b| a == b)
            .unwrap()
    }
    #[test]
    fn dense_runs_match_individual_charges_and_fail_atomically() {
        let mut bulk = Properties::array();
        let mut single = Properties::array();
        for start in (0..1024u32).step_by(16) {
            let values = core::array::from_fn::<_, 16, _>(|i| start + i as u32);
            let before = (bulk.bytes(), bulk.field_capacity_bytes(), bulk.length());
            assert_eq!(bulk.append_dense(start, &values, |_| false), None);
            assert_eq!(bulk.append_dense(start + 1, &values, |_| panic!()), None);
            assert_eq!(
                (bulk.bytes(), bulk.field_capacity_bytes(), bulk.length()),
                before
            );
            for value in values {
                assert!(
                    single
                        .insert_index_charged(value, value, |_| Ok::<
                            _,
                            alloc::collections::TryReserveError,
                        >(()))
                        .unwrap()
                );
            }
            let expected = single.bytes() - before.0;
            assert_eq!(
                bulk.append_dense(start, &values, |cost| cost == expected),
                Some(expected)
            );
            assert_eq!(bulk.bytes(), single.bytes());
            assert_eq!(bulk.length(), single.length());
            assert!(
                bulk.dense_values(start as usize..start as usize + 16)
                    .unwrap()
                    .copied()
                    .eq(values)
            );
        }
    }

    #[test]
    fn final_bulk_fill_limits_slack_without_changing_admission() {
        let mut a = Properties::array();
        assert_eq!(a.resize_step(640, false), Resize::Complete(true));
        let value = [42u64; 3];
        a.fill_absent_tail(0, 512, value, |_| true).unwrap();
        let before = (a.bytes(), a.field_capacity_bytes());
        assert_eq!(a.fill_absent_tail(512, 640, value, |_| false), None);
        assert_eq!((a.bytes(), a.field_capacity_bytes()), before);
        let cost = a.fill_absent_tail(512, 640, value, |_| true).unwrap();
        assert_eq!(a.bytes(), before.0 + cost);
        assert_eq!(
            a.field_capacity_bytes(),
            640 * size_of::<crate::entries::Numeric<[u64; 3]>>()
        );
        assert_eq!(a.indexed(639).unwrap().value, value);
        assert!(!a.length().unwrap().attributes.writable);
    }

    #[test]
    fn small_tail_fills_still_grow_geometrically() {
        let mut a = Properties::array();
        let mut changes = 0;
        for i in (0..4096).step_by(4) {
            let old = a.field_capacity_bytes();
            assert_eq!(a.resize_step(i + 4, true), Resize::Complete(true));
            a.fill_absent_tail(i, i + 4, 42, |_| true).unwrap();
            changes += usize::from(a.field_capacity_bytes() != old);
        }
        assert!(changes < 32);
        assert_eq!(a.indexed(4095).unwrap().value, 42);
    }

    #[test]
    fn tail_cost_matches_individual_insertions_across_decimal_boundaries() {
        let mut bulk = Properties::array();
        let mut single = Properties::array();
        for table in [&mut bulk, &mut single] {
            assert_eq!(table.resize_step(10005, false), Resize::Complete(true));
        }
        for (start, end) in [(0, 14), (14, 102), (991, 1002), (9998, 10005)] {
            let before = (bulk.bytes(), bulk.field_capacity_bytes());
            assert_eq!(bulk.fill_absent_tail(start, end, 42, |_| false), None);
            assert_eq!(before, (bulk.bytes(), bulk.field_capacity_bytes()));
            let mut cost = 0;
            for i in start..end {
                assert!(
                    single
                        .insert_index_charged(i, 42, |n| {
                            cost += n;
                            Ok::<_, alloc::collections::TryReserveError>(())
                        })
                        .unwrap()
                );
            }
            assert_eq!(
                bulk.fill_absent_tail(start, end, 42, |n| n == cost),
                Some(cost)
            );
            assert_eq!(bulk.bytes(), single.bytes());
            assert_eq!(bulk.bytes() - before.0, cost);
            assert_eq!(bulk.fill_absent_tail(start, end, 1, |_| panic!()), None);
            assert_eq!(bulk.indexed(end - 1).unwrap().value, 42);
        }
        assert!(bulk.indexed(200).is_none());
    }

    #[test]
    fn sparse_insert_respects_fixed_length_and_occupied_slots() {
        let mut a = Properties::array();
        assert!(put(&mut a, "tag", false));
        assert!(put(&mut a, "4", true));
        assert_eq!(a.resize_step(6, false), Resize::Complete(true));
        let admit = |_: &[u16]| Ok::<_, alloc::collections::TryReserveError>(());
        for i in [5, 2, 0] {
            assert!(a.insert_index_checked(i, 42, admit).unwrap());
            assert_eq!(a.length().unwrap().value, 6);
            assert_eq!(a.indexed(i).unwrap().value, 42);
        }
        let bytes = a.bytes();
        for i in [0, 4, 5, 6, u32::MAX] {
            assert!(
                !a.insert_index_checked::<alloc::collections::TryReserveError>(i, 1, |_| panic!())
                    .unwrap()
            );
        }
        a.prevent_extensions();
        assert!(!a.insert_index_checked(1, 42, admit).unwrap());
        assert_eq!(a.bytes(), bytes);
        assert_eq!(a.length_position(), Some(4));
    }

    #[test]
    fn compact_extension_admits_only_the_exact_key_before_mutating() {
        let mut a = Properties::array();
        for i in [0, 9, 10, 99, 100, 999, 1000, 9999, 10000] {
            let expected = alloc::format!("{i}");
            let before = (a.bytes(), a.length(), a.field_capacity_bytes());
            let rejected = a.extend_checked(i, i, |key| {
                assert!(key.iter().copied().eq(expected.encode_utf16()));
                Vec::<u8>::new().try_reserve(usize::MAX)
            });
            assert!(rejected.is_err());
            assert_eq!((a.bytes(), a.length(), a.field_capacity_bytes()), before);
            assert!(a.indexed(i).is_none());
            assert!(
                a.extend_checked(i, i, |key| {
                    assert!(key.iter().copied().eq(expected.encode_utf16()));
                    Ok::<_, alloc::collections::TryReserveError>(())
                })
                .unwrap()
            );
            assert_eq!(a.length().unwrap().value, i + 1);
            assert_eq!(a.indexed(i).unwrap().value, i);
        }
    }

    #[test]
    fn sparse_extension_charges_only_the_inserted_key() {
        let mut a = Properties::array();
        let mut reference = Properties::array();
        for p in [&mut a, &mut reference] {
            assert!(put(p, "tag", false));
        }
        for index in [1, 12, 100_000, u32::MAX - 1] {
            let name = alloc::format!("{index}");
            assert!(
                a.extend_checked(index, 42, |key| {
                    assert!(key.iter().copied().eq(name.encode_utf16()));
                    Ok::<_, alloc::collections::TryReserveError>(())
                })
                .unwrap()
            );
            assert!(put(&mut reference, &name, false));
            assert_eq!(a.length(), reference.length());
            assert_eq!(a.bytes(), reference.bytes());
            assert!(a.keys().eq(reference.keys()));
            assert!(a.indexed(index - 1).is_none());
        }
        for index in [0, 1, u32::MAX] {
            assert!(
                !a.extend_checked(
                    index,
                    0,
                    |_| -> Result<(), alloc::collections::TryReserveError> { panic!() }
                )
                .unwrap()
            );
        }
    }

    #[test]
    fn decimal_tail_reclaims_the_exact_key_charge() {
        let mut a = Properties::array();
        let mut expected = Vec::new();
        for i in 0..100_003 {
            if matches!(i, 0 | 9999 | 10000 | 99999 | 100000) {
                expected.push((i, a.bytes()));
            }
            assert!(
                a.append_checked(i, |_| Ok::<_, alloc::collections::TryReserveError>(()))
                    .unwrap()
            );
        }
        for (target, bytes) in expected.into_iter().rev() {
            let count = a.length().unwrap().value - target;
            assert_eq!(a.remove_index_tail(target, u64::MAX), u64::from(count));
            assert_eq!(a.bytes(), bytes);
            assert_eq!(a.length().unwrap().value, target);
        }
    }

    #[test]
    fn dense_tail_matches_single_steps_across_digit_boundaries() {
        for fixed in [None, Some(false), Some(true)] {
            let mut batch = Properties::array();
            let mut single = Properties::array();
            for p in [&mut batch, &mut single] {
                for i in 0..10000 {
                    if i == 97 && fixed == Some(false) {
                        assert!(put(p, "97", true));
                    } else {
                        assert!(
                            p.append_checked(i, |_| Ok::<_, alloc::collections::TryReserveError>(
                                ()
                            ))
                            .unwrap()
                        );
                    }
                }
                if fixed == Some(true) {
                    assert!(put(p, "97", true));
                }
            }
            for (target, limit) in [
                (0, 0),
                (999, 8999),
                (999, 2),
                (101, u64::MAX),
                (9, 92),
                (0, u64::MAX),
            ] {
                let count = batch.remove_index_tail(target, limit);
                let floor = if fixed.is_some() {
                    target.max(98)
                } else {
                    target
                };
                let expected =
                    u64::from(single.length().unwrap().value.saturating_sub(floor)).min(limit);
                assert_eq!(count, expected);
                for _ in 0..count {
                    assert_eq!(single.resize_step(target, false), Resize::More);
                }
                assert_eq!(batch.bytes(), single.bytes());
                assert_eq!(batch.length(), single.length());
                assert!(batch.keys().eq(single.keys()));
            }
            assert_eq!(
                batch.resize_step(0, false),
                Resize::Complete(fixed.is_none())
            );
            assert_eq!(batch.length(), {
                single.resize_step(0, false);
                single.length()
            });
        }
    }

    #[test]
    fn batched_resize_matches_paused_steps() {
        for target in [0, 4, 8, 32, u32::MAX] {
            let mut batch = Properties::array();
            let mut single = Properties::array();
            for p in [&mut batch, &mut single] {
                for key in ["tag", "0", "3", "7", "9", "4294967294", "label", "01"] {
                    assert!(put(p, key, key == "3"));
                }
            }
            for limit in [0, 1, 2, u64::MAX] {
                let count = batch.remove_index_tail(target, limit);
                assert!(count <= limit);
                for _ in 0..count {
                    assert_eq!(single.resize_step(target, false), Resize::More);
                }
                assert_eq!(batch.bytes(), single.bytes());
                assert_eq!(batch.length(), single.length());
                assert!(batch.keys().eq(single.keys()));
            }
            let result = batch.resize_step(target, false);
            assert_ne!(result, Resize::More);
            assert_eq!(result, single.resize_step(target, false));
            assert_eq!(batch.length(), single.length());
        }
    }

    #[test]
    fn inline_indices_match_named_definitions_and_quota() {
        let mut a = Properties::array();
        let mut b = Properties::array();
        for p in [&mut a, &mut b] {
            assert!(put(p, "tag", false));
        }
        let initial = a.bytes();
        for n in [
            0,
            1,
            9,
            10,
            99,
            100,
            999,
            1000,
            9999,
            10000,
            99999,
            100000,
            999999,
            1000000,
            9999999,
            10000000,
            99999999,
            100000000,
            999999999,
            1000000000,
            u32::MAX - 1,
        ] {
            for p in [&mut a, &mut b] {
                assert_eq!(p.resize_step(n, true), Resize::Complete(true));
            }
            let digits = alloc::format!("{n}");
            assert!(
                a.append_checked(42, |key| {
                    assert!(key.iter().copied().eq(digits.encode_utf16()));
                    Ok::<_, alloc::collections::TryReserveError>(())
                })
                .unwrap()
            );
            assert!(put(&mut b, &digits, false));
            assert!(a.keys().eq(b.keys()));
            assert_eq!(a.bytes(), b.bytes());
            assert_eq!(a.indexed(n), b.indexed(n));
        }
        assert!(
            !a.append_checked(42, |_| -> Result<(), alloc::collections::TryReserveError> {
                panic!()
            })
            .unwrap()
        );
        while a.resize_step(0, true) == Resize::More {}
        assert_eq!(a.bytes(), initial);
        assert_eq!(a.resize_step(0, false), Resize::Complete(true));
        assert!(
            !a.append_checked(42, |_| -> Result<(), alloc::collections::TryReserveError> {
                panic!()
            })
            .unwrap()
        );
    }

    #[test]
    fn sparse_growth_holes_and_order() {
        let mut a = Properties::array();
        for k in ["tag", "-0", "4294967295", "3", "01", "4294967294"] {
            assert!(put(&mut a, k, false));
        }
        assert_eq!(a.length().unwrap().value, u32::MAX);
        assert_eq!(a.length_position(), Some(2));
        assert!(
            a.keys().eq(
                ["3", "4294967294", "length", "tag", "-0", "4294967295", "01"]
                    .iter()
                    .map(|s| s.encode_utf16().collect::<Vec<_>>())
            )
        );
        assert!(!put(&mut a, "length", false));
        assert!(!a.delete(LENGTH));
        assert!(a.delete(&[51]));
        assert_eq!(a.length().unwrap().value, u32::MAX);
        assert_eq!(a.resize_step(10, true), Resize::More);
        assert_eq!(a.resize_step(10, true), Resize::Complete(true));
        assert_eq!(a.length_position(), Some(0));
        assert_eq!(a.length().unwrap().value, 10);
        a.prevent_extensions();
        assert!(!put(&mut a, "20", false));
        assert_eq!(a.length().unwrap().value, 10);
        assert_eq!(a.resize_step(40, true), Resize::Complete(true));
        assert_eq!(a.length().unwrap().value, 40);
    }
    #[test]
    fn shrink_failure_commits_deletions_above_blocker_then_locks() {
        let mut a = Properties::array();
        for k in ["9", "2", "12", "20", "key"] {
            assert!(put(&mut a, k, k == "9"))
        }
        assert_eq!(a.resize_step(0, false), Resize::More);
        assert_eq!(a.resize_step(0, false), Resize::More);
        assert_eq!(a.resize_step(0, false), Resize::Complete(false));
        let d = a.length().unwrap();
        assert_eq!(d.value, 10);
        assert!(!d.attributes.writable && !d.attributes.configurable && !d.attributes.enumerable);
        assert_eq!(a.length_position(), Some(2));
        assert_eq!(a.resize_step(10, false), Resize::Complete(true));
        assert_eq!(a.resize_step(10, true), Resize::Complete(false));
        assert!(put(&mut a, "5", false));
        assert!(!put(&mut a, "10", false));
        assert!(!a.delete(&[57]));
        assert!(a.delete(&[50]));
        assert_eq!(a.length().unwrap().value, 10);
    }
}

#[cfg(test)]
mod contiguous_tests {
    use super::*;
    use alloc::collections::TryReserveError;
    #[test]
    fn implicit_indices_survive_failed_writes_and_promote_on_middle_delete() {
        let mut a = Properties::contiguous_array();
        let mut reference = Properties::array();
        for p in [&mut a, &mut reference] {
            p.append_dense(0, &[10u64, 11, 12, 13], |_| true).unwrap();
            assert_eq!(p.append_dense(4, &[14], |_| false), None);
            assert!(p.try_delete(&[51]).unwrap());
        }
        assert!(matches!(a.entries, crate::Entries::Dense(..)));
        assert!(a.field_capacity_bytes() < reference.field_capacity_bytes());
        for p in [&mut a, &mut reference] {
            assert!(p.try_delete(&[49]).unwrap());
            assert!(p.indexed(1).is_none());
            assert_eq!(p.indexed(2).unwrap().value, 12);
            p.insert_index_checked(1, 11, |_| Ok::<_, TryReserveError>(()))
                .unwrap();
            assert_eq!(p.dense_length(), None);
            assert_eq!(p.length().unwrap().value, 4);
            p.insert_index_checked(3, 13, |_| Ok::<_, TryReserveError>(()))
                .unwrap();
            assert_eq!(p.dense_length(), Some(4));
            assert_eq!(p.indexed(1).unwrap().value, 11);
            p.insert_index_checked(900, 9, |_| Ok::<_, TryReserveError>(()))
                .unwrap();
        }
        assert_eq!(a.bytes(), reference.bytes());
        assert_eq!(a.length(), reference.length());
        assert_eq!(a.indexed(900), reference.indexed(900));
    }
    #[test]
    fn descriptors_and_keys_match_through_sparse_promotion() {
        let mut a = Properties::contiguous_array();
        let mut b = Properties::array();
        for p in [&mut a, &mut b] {
            assert_eq!(p.resize_step(128, true), Resize::Complete(true));
            p.fill_absent_tail(0, 112, 7, |_| true).unwrap();
            p.fill_absent_tail(117, 128, 8, |_| true).unwrap();
            p.try_delete(&[49, 48]).unwrap();
            p.insert_index_checked(115, 9, |_| Ok::<_, TryReserveError>(()))
                .unwrap();
            p.remove_index_tail(60, 40);
        }
        assert_eq!(a.length(), b.length());
        assert_eq!(a.bytes(), b.bytes());
        for i in 0..128 {
            assert_eq!(a.indexed(i), b.indexed(i));
        }
        assert!(a.keys().zip(b.keys()).all(|(l, r)| *l == *r));
    }
    #[test]
    fn compact_names_promote_without_losing_properties() {
        let mut p = Properties::default();
        for i in 0..4 {
            p.define_literal_checked(&[97 + i], [i as u64; 3], |_| Ok::<_, TryReserveError>(()))
                .unwrap();
        }
        assert!(matches!(p.entries, crate::Entries::Tiny(..)));
        p.define_literal_checked(&[100, 101, 102, 103], [8; 3], |_| {
            Ok::<_, TryReserveError>(())
        })
        .unwrap();
        for i in 0..4 {
            assert_eq!(p.get(&[97 + i]).unwrap().value, [i as u64; 3]);
        }
    }
}
