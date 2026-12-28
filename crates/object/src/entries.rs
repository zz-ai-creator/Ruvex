//! Numeric arrays materialize decimal keys only for enumeration or promotion.
use super::{Data, Field, INDEX_UNITS, Name};
use alloc::{collections::TryReserveError, vec::Vec};

// Search a shrinking half-open interval. Both mixed and compact layouts
// use the same lower bound, including when the answer is either endpoint.
#[inline]
pub(super) fn lower_bound<T>(items: &[T], before: impl Fn(&T) -> bool) -> usize {
    let mut lo = 0;
    let mut hi = items.len();
    while lo < hi {
        let mid = lo + ((hi - lo) >> 1);
        if before(&items[mid]) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

// Share one byte between mutually exclusive layout facts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Plain,
    Lexical,
    ConfigurableArray,
}

// Keep the virtual length and descriptor flags next to the tag.
// A layout change must preserve all of them.
#[derive(Clone, Copy)]
pub(super) struct Flags {
    pub extensible: bool,
    pub kind: Kind,
    pub length_writable: Option<bool>,
}
impl Flags {
    pub fn lexical(self) -> bool {
        self.kind == Kind::Lexical
    }
    pub const ORDINARY: Self = Self {
        extensible: true,
        kind: Kind::Plain,
        length_writable: None,
    };
}

pub(super) struct Numeric<V> {
    pub index: u32,
    pub data: Data<V>,
}
impl<V> Numeric<V> {
    // Keep amortized constant-time growth but avoid doubling the unused
    // capacity of large tables. Never allocate before logical admission.
    #[inline]
    pub fn reserve_one(v: &mut Vec<Self>) -> Result<(), TryReserveError> {
        Self::reserve(v, 1)
    }
    #[inline]
    pub fn reserve(v: &mut Vec<Self>, count: usize) -> Result<(), TryReserveError> {
        if v.capacity() - v.len() < count {
            if v.len() >= 8192 {
                v.try_reserve_exact(count.max((v.len() >> 3) * 3))?;
            } else {
                v.try_reserve(count)?;
            }
        }
        Ok(())
    }
    fn into_field(self) -> Field<V> {
        let key = super::FieldName::index(self.index);
        let mut digits = [0; INDEX_UNITS];
        digits[..key.len()].copy_from_slice(&key);
        Field {
            key: Name::Index(digits, key.len() as u8, self.index),
            data: self.data,
        }
    }
}

// Ordinary literal names can stay inline without a discriminant or an
// owned spelling. The table tag covers every key in the record.
pub(super) struct Short<V, const N: usize = 7> {
    pub units: [u16; N],
    pub len: u8,
    pub data: Data<V>,
}
impl<V, const N: usize> Short<V, N> {
    #[inline]
    pub fn matches(&self, key: &[u16]) -> bool {
        if cfg!(feature = "disable-short-compare") {
            return self.name() == key;
        }
        if usize::from(self.len) != key.len() {
            return false;
        }
        // Fixed bounds let the compiler use word comparisons without
        // padding a borrowed lookup key or reading past its last unit.
        match key.len() {
            0 => true,
            1 => self.units[0] == key[0],
            2 => self.units[..2] == key[..2],
            3 => self.units[..3] == key[..3],
            4 => self.units[..4] == key[..4],
            5 => self.units[..5] == key[..5],
            6 => self.units[..6] == key[..6],
            7 => self.units == key[..7],
            _ => false,
        }
    }
    pub fn name(&self) -> &[u16] {
        &self.units[..usize::from(self.len)]
    }
    fn into_field(self) -> Field<V> {
        let mut units = [0; super::INLINE_UNITS];
        units[..self.units.len()].copy_from_slice(&self.units);
        Field {
            key: Name::Inline(units, self.len),
            data: self.data,
        }
    }
}

// Full ordinary records reuse the otherwise unused array length word as
// a negative name filter. Zero disables it. Hits still compare all UTF-16
// units, so collisions and stale bits from deletion are harmless.
#[inline]
pub(super) fn name_bit(key: &[u16]) -> u32 {
    let (last, prev) = match key {
        [.., a, b] => (*b, *a),
        [b] => (*b, 0),
        [] => (0, 0),
    };
    1u32.wrapping_shl(
        (u32::from(last) + 11 * u32::from(prev)).wrapping_add((key.len() as u32).wrapping_mul(13)),
    )
}

mod directory;
use directory::Directory;

pub(super) enum Entries<V> {
    Shared(
        alloc::boxed::Box<[Option<Data<V>>]>,
        super::SharedLayout,
        u16,
        Flags,
    ),
    Indexed(Vec<Directory<V>>, u32, Flags),
    Tiny(Vec<Short<V, 3>>, u32, Flags),
    Short(Vec<Short<V>>, u32, Flags),
    Dense(Vec<Data<V>>, u32, Flags),
    Numeric(Vec<Numeric<V>>, u32, Flags),
    Full(Vec<Field<V>>, u32, Flags),
}

impl<V> Entries<V> {
    pub fn flags(&self) -> Flags {
        match self {
            Self::Shared(_, _, _, f)
            | Self::Indexed(_, _, f)
            | Self::Tiny(_, _, f)
            | Self::Short(_, _, f)
            | Self::Full(_, _, f)
            | Self::Dense(_, _, f)
            | Self::Numeric(_, _, f) => *f,
        }
    }
    pub fn flags_mut(&mut self) -> &mut Flags {
        match self {
            Self::Shared(_, _, _, f)
            | Self::Indexed(_, _, f)
            | Self::Tiny(_, _, f)
            | Self::Short(_, _, f)
            | Self::Full(_, _, f)
            | Self::Dense(_, _, f)
            | Self::Numeric(_, _, f) => f,
        }
    }
    pub fn length(&self) -> u32 {
        match self {
            Self::Shared(..) => 0,
            Self::Indexed(_, n, _)
            | Self::Tiny(_, n, _)
            | Self::Short(_, n, _)
            | Self::Full(_, n, _)
            | Self::Dense(_, n, _)
            | Self::Numeric(_, n, _) => *n,
        }
    }
    pub fn set_length(&mut self, value: u32) {
        match self {
            Self::Shared(..) => debug_assert_eq!(value, 0),
            Self::Indexed(_, n, _)
            | Self::Tiny(_, n, _)
            | Self::Short(_, n, _)
            | Self::Full(_, n, _)
            | Self::Dense(_, n, _)
            | Self::Numeric(_, n, _) => *n = value,
        }
    }
    pub fn full(&self) -> &[Field<V>] {
        match self {
            Self::Shared(..) => &[],
            Self::Indexed(v, ..) => &v[0].fields,
            Self::Full(v, ..) => v,
            Self::Tiny(..) | Self::Short(..) | Self::Dense(..) | Self::Numeric(..) => &[],
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Shared(v, _, mask, _) => v.len() - mask.count_ones() as usize,
            Self::Tiny(v, ..) => v.len(),
            Self::Short(v, ..) => v.len(),
            Self::Indexed(v, ..) => v[0].fields.len(),
            Self::Full(v, ..) => v.len(),
            Self::Dense(v, ..) => v.len(),
            Self::Numeric(v, ..) => v.len(),
        }
    }
    pub fn capacity_bytes(&self) -> usize {
        match self {
            Self::Shared(v, ..) => size_of_val(v.as_ref()),
            Self::Tiny(v, ..) => v.capacity() * size_of::<Short<V, 3>>(),
            Self::Short(v, ..) => v.capacity() * size_of::<Short<V>>(),
            Self::Indexed(v, ..) => v[0].capacity_bytes(),
            Self::Full(v, ..) => v.capacity() * size_of::<Field<V>>(),
            Self::Dense(v, ..) => v.capacity() * size_of::<Data<V>>(),
            Self::Numeric(v, ..) => v.capacity() * size_of::<Numeric<V>>(),
        }
    }
    pub fn data(&self, i: usize) -> Option<&Data<V>> {
        match self {
            Self::Shared(v, l, m, _) => v[l.slot(*m, i)?].as_ref(),
            Self::Tiny(v, ..) => Some(&v.get(i)?.data),
            Self::Short(v, ..) => Some(&v.get(i)?.data),
            Self::Indexed(v, ..) => Some(&v[0].fields.get(i)?.data),
            Self::Full(v, ..) => Some(&v.get(i)?.data),
            Self::Dense(v, ..) => v.get(i),
            Self::Numeric(v, ..) => Some(&v.get(i)?.data),
        }
    }
    pub fn data_mut(&mut self, i: usize) -> Option<&mut Data<V>> {
        match self {
            Self::Shared(v, l, m, _) => v[l.slot(*m, i)?].as_mut(),
            Self::Tiny(v, ..) => Some(&mut v.get_mut(i)?.data),
            Self::Short(v, ..) => Some(&mut v.get_mut(i)?.data),
            Self::Indexed(v, ..) => Some(&mut v[0].fields.get_mut(i)?.data),
            Self::Full(v, ..) => Some(&mut v.get_mut(i)?.data),
            Self::Dense(v, ..) => v.get_mut(i),
            Self::Numeric(v, ..) => Some(&mut v.get_mut(i)?.data),
        }
    }
    pub fn index(&self, i: usize) -> Option<u32> {
        match self {
            Self::Shared(..) => None,
            Self::Tiny(..) | Self::Short(..) => None,
            Self::Indexed(v, ..) => v[0].fields.get(i)?.key.index(),
            Self::Full(v, ..) => v.get(i)?.key.index(),
            Self::Dense(v, ..) => (i < v.len()).then_some(i as u32),
            Self::Numeric(v, ..) => Some(v.get(i)?.index),
        }
    }
    pub fn text(&self, i: usize) -> Option<super::FieldName<'_>> {
        match self {
            Self::Shared(_, l, m, _) => l.key(l.slot(*m, i)?).map(super::FieldName::borrowed),
            Self::Tiny(v, ..) => Some(super::FieldName::borrowed(v.get(i)?.name())),
            Self::Short(v, ..) => Some(super::FieldName::borrowed(v.get(i)?.name())),
            Self::Indexed(v, ..) => v[0]
                .fields
                .get(i)?
                .key
                .text()
                .map(super::FieldName::borrowed),
            Self::Full(v, ..) => v.get(i)?.key.text().map(super::FieldName::borrowed),
            Self::Dense(v, ..) => (i < v.len()).then(|| super::FieldName::index(i as u32)),
            Self::Numeric(v, ..) => Some(super::FieldName::index(v.get(i)?.index)),
        }
    }
    pub fn matches(&self, i: usize, name: &[u16]) -> bool {
        match self {
            Self::Shared(_, l, m, _) => l.slot(*m, i).and_then(|slot| l.key(slot)) == Some(name),
            Self::Tiny(v, ..) => v.get(i).is_some_and(|f| f.matches(name)),
            Self::Short(v, ..) => v.get(i).is_some_and(|f| f.matches(name)),
            Self::Indexed(v, ..) => v[0].fields.get(i).is_some_and(|f| f.key.matches(name)),
            Self::Full(v, ..) => v.get(i).is_some_and(|f| f.key.matches(name)),
            Self::Dense(v, ..) => i < v.len() && super::array_index(name) == Some(i as u32),
            Self::Numeric(v, ..) => v
                .get(i)
                .is_some_and(|f| Some(f.index) == super::array_index(name)),
        }
    }
    /// Physical index count, independent of the virtual length and holes.
    /// Only mixed storage needs to locate the boundary before named fields.
    pub fn index_count(&self) -> usize {
        match self {
            Self::Dense(v, ..) => v.len(),
            Self::Numeric(fields, ..) => fields.len(),
            Self::Full(fields, ..) => lower_bound(fields, |f| f.key.index().is_some()),
            Self::Indexed(..) | Self::Tiny(..) | Self::Short(..) | Self::Shared(..) => 0,
        }
    }

    pub fn bound(&self, end: usize, n: u32) -> usize {
        match self {
            Self::Shared(..) => 0,
            Self::Tiny(..) | Self::Short(..) => 0,
            Self::Indexed(..) => 0,
            Self::Full(v, ..) => lower_bound(&v[..end], |e| e.key.index().is_some_and(|k| k < n)),
            Self::Dense(..) => end.min(n as usize),
            Self::Numeric(v, ..) => {
                // Bracket from the upper bound. Cost depends on holes before
                // the requested index, including sparse tails.
                let mut hi = end;
                let mut span = 1;
                while hi != 0 {
                    let lo = hi.saturating_sub(span);
                    if v[lo].index < n {
                        return lo + 1 + lower_bound(&v[lo + 1..hi], |e| e.index < n);
                    }
                    hi = lo;
                    span = span.saturating_mul(2);
                }
                0
            }
        }
    }
    // Materialize indices only when a gap becomes observable. Reserve before
    // draining so allocation failure cannot lose a live descriptor.
    pub fn materialize_indices(&mut self, additional: usize) -> Result<(), TryReserveError> {
        if let Self::Dense(values, length, flags) = self {
            let mut fields = Vec::new();
            fields.try_reserve_exact(values.len().saturating_add(additional))?;
            fields.extend(values.drain(..).enumerate().map(|(i, data)| Numeric {
                index: i as u32,
                data,
            }));
            *self = Self::Numeric(fields, *length, *flags);
        }
        Ok(())
    }
    pub fn note_fixed(&mut self) {
        if self.flags().kind == Kind::ConfigurableArray {
            self.flags_mut().kind = Kind::Plain;
        }
    }
    pub fn insert(
        &mut self,
        vacant: super::Vacancy,
        key: Name,
        data: Data<V>,
    ) -> Result<(), TryReserveError> {
        let fixed = !data.attributes.configurable;
        let (at, mut slot) = match vacant {
            super::Vacancy::Ordered { at, .. } => (at, None),
            super::Vacancy::Directory(slot) => (self.len(), Some(slot)),
        };
        if let Self::Indexed(v, ..) = self
            && key.index().is_none()
            && v[0].prepare_append(&mut slot)?
        {
            v[0].append(Field { key, data }, slot);
            return Ok(());
        }
        self.reserve_full(1)?.insert(at, Field { key, data });
        if fixed {
            self.note_fixed();
        }
        if let Self::Full(fields, _, flags) = self
            && !cfg!(feature = "disable-name-directory")
            && fields.len() == directory::THRESHOLD
            && flags.length_writable.is_none()
            && !flags.lexical()
            && let Some(index) = Directory::promote(fields)
        {
            *self = Self::Indexed(index, 0, *flags);
            return Ok(());
        }
        if !cfg!(feature = "disable-name-filter")
            && let Self::Full(fields, bits, flags) = self
            && fields.len() >= 5
            && flags.length_writable.is_none()
            && !flags.lexical()
        {
            if *bits == 0 {
                for field in fields.iter() {
                    if let Some(text) = field.key.text() {
                        *bits |= name_bit(text);
                    }
                }
            } else if *bits != u32::MAX {
                *bits |= name_bit(fields[at].key.text().expect("text insertion"));
            }
        }
        Ok(())
    }
    pub fn reserve_full(
        &mut self,
        additional: usize,
    ) -> Result<&mut Vec<Field<V>>, TryReserveError> {
        match self {
            Self::Full(v, ..) => {
                // Limit spare descriptor bytes at first allocation. Retain
                // geometric growth once there are live fields.
                if v.capacity() == 0 && additional != 0 {
                    let initial = (128 / size_of::<Field<V>>()).clamp(1, 4);
                    v.try_reserve_exact(additional.max(initial))?;
                } else {
                    v.try_reserve(additional)?;
                }
                Ok(v)
            }
            _ => self.convert_to_full(additional),
        }
    }

    // Reserve before moving any live fields or discarding the directory.
    #[inline(never)]
    fn convert_to_full(
        &mut self,
        additional: usize,
    ) -> Result<&mut Vec<Field<V>>, TryReserveError> {
        match self {
            Self::Shared(v, l, mask, flags) => {
                let mut fields = Vec::new();
                fields.try_reserve_exact(
                    additional.saturating_add(v.len() - mask.count_ones() as usize),
                )?;
                for (i, entry) in v.iter_mut().enumerate() {
                    if let Some(data) = entry.take() {
                        let key = l.key(i).expect("layout key");
                        let mut units = [0; super::INLINE_UNITS];
                        units[..key.len()].copy_from_slice(key);
                        fields.push(Field {
                            key: Name::Inline(units, key.len() as u8),
                            data,
                        });
                    }
                }
                *self = Self::Full(fields, 0, *flags);
            }
            Self::Indexed(v, ..) => {
                v[0].fields.try_reserve(additional)?;
                self.drop_index();
            }
            Self::Full(..) => unreachable!(),
            Self::Tiny(v, len, flags) => {
                let mut fields = Vec::new();
                fields.try_reserve_exact(v.len().saturating_add(additional))?;
                fields.extend(v.drain(..).map(Short::into_field));
                *self = Self::Full(fields, *len, *flags);
            }
            Self::Short(v, len, flags) => {
                let mut fields = Vec::new();
                fields.try_reserve_exact(v.len().saturating_add(additional))?;
                fields.extend(v.drain(..).map(Short::into_field));
                *self = Self::Full(fields, *len, *flags);
            }
            Self::Dense(v, len, flags) => {
                let mut fields = Vec::new();
                fields.try_reserve_exact(v.len().saturating_add(additional))?;
                fields.extend(v.drain(..).enumerate().map(|(i, data)| {
                    Numeric {
                        index: i as u32,
                        data,
                    }
                    .into_field()
                }));
                *self = Self::Full(fields, *len, *flags);
            }
            Self::Numeric(v, len, flags) => {
                let mut fields = Vec::new();
                fields.try_reserve_exact(v.len().saturating_add(additional))?;
                fields.extend(v.drain(..).map(Numeric::into_field));
                *self = Self::Full(fields, *len, *flags);
            }
        }
        let Self::Full(v, ..) = self else {
            unreachable!()
        };
        Ok(v)
    }
    fn drop_index(&mut self) {
        if let Self::Indexed(v, _, flags) = self {
            *self = Self::Full(core::mem::take(&mut v[0].fields), 0, *flags);
        }
    }
    pub fn remove(&mut self, i: usize) -> usize {
        // Keep a margin below the promotion threshold for repeated
        // deletion and reinsertion near the boundary.
        if let Self::Indexed(v, ..) = self
            && v[0].fields.len() > directory::THRESHOLD / 2
        {
            return match v[0].remove(i).key {
                Name::Borrowed(_) => 0,
                key => size_of_val(key.text().expect("named field")),
            };
        }
        self.drop_index();
        match self {
            Self::Shared(v, l, m, _) => {
                let slot = l.slot(*m, i).expect("existing key");
                *m |= 1 << slot;
                v[slot] = None;
                size_of_val(l.key(slot).expect("layout key"))
            }
            Self::Indexed(..) => unreachable!(),
            Self::Tiny(v, ..) => size_of_val(v.remove(i).name()),
            Self::Short(v, ..) => size_of_val(v.remove(i).name()),
            Self::Dense(v, ..) => {
                assert_eq!(i + 1, v.len());
                v.pop();
                super::array::index_bytes(i as u32)
            }
            Self::Numeric(v, ..) => super::array::index_bytes(v.remove(i).index),
            Self::Full(v, ..) => match v.remove(i).key {
                Name::Borrowed(_) | Name::Symbol(_) => 0,
                k => size_of_val(k.text().expect("text key")),
            },
        }
    }
    pub fn remove_range(&mut self, start: usize, end: usize) {
        fn erase<T>(v: &mut Vec<T>, start: usize, end: usize) {
            if end == v.len() {
                v.truncate(start)
            } else {
                v.drain(start..end);
            }
        }
        match self {
            Self::Shared(..) => unreachable!("array only"),
            Self::Tiny(v, ..) => erase(v, start, end),
            Self::Short(v, ..) => {
                erase(v, start, end);
            }
            Self::Dense(v, ..) => {
                assert_eq!(end, v.len());
                v.truncate(start)
            }
            Self::Numeric(v, ..) => {
                erase(v, start, end);
            }

            Self::Full(v, ..) => {
                erase(v, start, end);
            }
            Self::Indexed(..) => unreachable!("array only"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attributes, Properties, Resize};
    use alloc::string::ToString;

    #[test]
    fn sparse_bracketing_matches_every_truncated_prefix() {
        let mut fields = Vec::new();
        for n in 0..130u32 {
            fields.push(Numeric {
                index: n * 3 + n / 7,
                data: Data::ordinary(n),
            });
        }
        let entries = Entries::Numeric(fields, 500, Flags::ORDINARY);
        for end in 0..=entries.len() {
            for key in (0..420).chain([u32::MAX]) {
                let expected = (0..end)
                    .take_while(|&i| entries.index(i).unwrap() < key)
                    .count();
                assert_eq!(entries.bound(end, key), expected);
            }
        }
    }

    #[test]
    fn lower_bound_matches_slice_partition_at_every_boundary() {
        let keys: Vec<_> = (0..257).map(|n| n * 3).collect();
        for len in 0..=keys.len() {
            let slice = &keys[..len];
            for key in 0..=len * 3 + 1 {
                assert_eq!(
                    lower_bound(slice, |&x| x < key),
                    slice.partition_point(|&x| x < key),
                );
            }
        }
    }

    #[test]
    fn short_keys_preserve_holes_attributes_and_fixed_length_on_promotion() {
        let mut a = Properties::array();
        let frozen = Data {
            value: 42,
            attributes: Attributes::FROZEN,
        };
        for index in [999, 100, 10, 9, 0, 99] {
            let name = index.to_string().encode_utf16().collect();
            assert!(
                a.define(
                    name,
                    if index == 100 {
                        frozen
                    } else {
                        Data::ordinary(index)
                    },
                    |_, _| false
                )
                .unwrap()
            );
        }
        assert!(matches!(a.entries, Entries::Numeric(..)));
        assert!(a.delete(&[57]));
        assert_eq!(a.resize_step(1000, false), Resize::Complete(true));
        let charge = a.bytes();
        let before = a.keys().map(|k| k.to_vec()).collect::<Vec<_>>();
        assert!(a.entries.reserve_full(isize::MAX as usize).is_err());
        assert!(a.entries.reserve_full(usize::MAX).is_err());
        assert_eq!(a.bytes(), charge);
        assert!(matches!(a.entries, Entries::Numeric(..)));
        assert!(a.keys().eq(before.iter().map(Vec::as_slice)));
        assert!(
            a.define_symbol(
                [1, 2, 3],
                Data::ordinary(1),
                |_, _| false,
                |_| Ok::<_, TryReserveError>(())
            )
            .unwrap()
        );
        assert!(matches!(a.entries, Entries::Full(..)));
        assert!(a.keys().eq(before.iter().map(Vec::as_slice)));
        assert_eq!(a.indexed(100), Some(&frozen));
        assert!(a.writable_index(100).is_none());
        assert!(!a.delete(&[49, 48, 48]));
        assert_eq!(a.length().unwrap().value, 1000);
        assert!(!a.length().unwrap().attributes.writable);
        assert!(a.indexed(9).is_none());
        assert_eq!(a.symbol_at(0).unwrap().0, [1, 2, 3]);
    }

    #[test]
    fn direct_offsets_require_an_unbroken_numeric_table() {
        let mut a = Properties::array();
        for n in 0..=1001 {
            assert!(
                a.append_checked(n, |_| Ok::<_, TryReserveError>(()))
                    .unwrap()
            );
        }
        let mut cursor = u32::MAX;
        assert_eq!(a.dense_length(), Some(1002));
        let key = [49, 48, 48, 48];
        assert!(a.delete(&key));
        assert_eq!(a.dense_length(), None);
        assert!(a.indexed_cursor(1000, &mut cursor).is_none());
        assert_eq!(a.indexed_cursor(1001, &mut cursor).unwrap().value, 1001);
        assert!(
            a.insert_index_checked(1000, 42, |_| Ok::<_, TryReserveError>(()))
                .unwrap()
        );
        assert_eq!(a.dense_length(), Some(1002));
        assert_eq!(a.indexed_cursor(1000, &mut cursor).unwrap().value, 42);
        assert!(a.indexed_cursor(1002, &mut cursor).is_none());
        assert!(a.delete(&key));
        assert!(
            a.define(alloc::vec![120], Data::ordinary(7), |_, _| false)
                .unwrap()
        );
        assert_eq!(a.dense_length(), None);
        assert!(a.indexed(1000).is_none());
        assert_eq!(a.indexed(1001).unwrap().value, 1001);
    }

    #[test]
    fn four_digit_indices_keep_sparse_order_and_shrink_in_place() {
        let mut a = Properties::array();
        for n in [9999u32, 48, 1000, 999, 57, 4096] {
            assert!(
                a.insert_index_checked(n, n, |_| Ok::<_, TryReserveError>(()))
                    .unwrap()
            );
        }
        assert_eq!(a.next_index(1000), Some(1000));
        assert_eq!(a.previous_index(4096), Some(1000));
        assert_eq!(a.next_index(1001), Some(4096));
        assert!(a.delete(&[49, 48, 48, 48]));
        assert_eq!(a.previous_index(4096), Some(999));
        assert_eq!(a.resize_step(4096, false), Resize::More);
        assert_eq!(a.resize_step(4096, false), Resize::More);
        assert_eq!(a.resize_step(4096, false), Resize::Complete(true));
        assert_eq!(a.next_index(1000), None);
        assert!(matches!(a.entries, Entries::Numeric(..)));
    }

    #[test]
    fn decimal_keys_survive_holes_and_promotion_with_unchanged_quota() {
        let mut a = Properties::array();
        let mut reference = Properties::array();
        reference.entries.reserve_full(1).unwrap();
        for i in [0, 9999, 10000, 99999, 1, 99, 10001, 100000, 999999] {
            let key = i.to_string().encode_utf16().collect::<Vec<_>>();
            for table in [&mut a, &mut reference] {
                assert!(
                    table
                        .define(key.clone(), Data::ordinary(i), |_, _| false)
                        .unwrap()
                );
            }
            assert_eq!(a.bytes(), reference.bytes());
            assert!(a.keys().eq(reference.keys()));
            if i == 10000 {
                assert!(matches!(a.entries, Entries::Numeric(..)));
            }
        }
        for table in [&mut a, &mut reference] {
            assert!(table.delete(&[49, 48, 48, 48, 48]));
            assert!(
                table
                    .define(alloc::vec![120], Data::ordinary(42), |_, _| false)
                    .unwrap()
            );
        }
        assert!(matches!(a.entries, Entries::Full(..)));
        assert!(a.keys().eq(reference.keys()));
        assert_eq!(a.bytes(), reference.bytes());
        assert_eq!(a.indexed(10001).unwrap().value, 10001);
        assert!(a.indexed(10000).is_none());
    }

    #[test]
    fn numeric_table_keeps_its_allocation_across_decimal_widths() {
        let mut a = Properties::array();
        for i in [0, 10, 100, 1000, 9999, 10000, 99999] {
            assert!(
                a.extend_checked(i, i, |_| Ok::<_, TryReserveError>(()))
                    .unwrap()
            );
        }
        let Entries::Numeric(v, ..) = &a.entries else {
            panic!()
        };
        let ptr = v.as_ptr();
        assert!(
            a.insert_index_checked(42, 42, |_| Ok::<_, TryReserveError>(()))
                .unwrap()
        );
        let Entries::Numeric(v, ..) = &a.entries else {
            panic!()
        };
        assert_eq!(v.as_ptr(), ptr);
        assert_eq!(a.previous_index(100), Some(42));
        assert_eq!(a.indexed(10000).unwrap().value, 10000);
    }

    #[test]
    fn wide_and_named_keys_promote_without_changing_existing_values() {
        for tail in ["1000000000", "tag", "01", "4294967294"] {
            let mut a = Properties::array();
            for index in 0..10000 {
                assert!(
                    a.append_checked(index, |_| Ok::<_, TryReserveError>(()))
                        .unwrap()
                );
            }
            assert!(matches!(a.entries, Entries::Numeric(..)));
            let name = tail.encode_utf16().collect::<Vec<_>>();
            assert!(
                a.define(name.clone(), Data::ordinary(42), |_, _| false)
                    .unwrap()
            );
            assert!(matches!(a.entries, Entries::Full(..)));
            for index in 0..10000 {
                let (key, data) = a.field(index).unwrap();
                assert!(key.iter().copied().eq(index.to_string().encode_utf16()));
                assert_eq!(data.value, index);
            }
            assert_eq!(a.get(&name).unwrap().value, 42);
        }
    }
}

#[cfg(test)]
mod short_key_tests {
    use super::*;

    #[test]
    fn comparison_uses_exact_utf16_length_and_every_unit() {
        let units = [0, 0xd800, 0, 0xdc00, 0xffff, 0x4e00, 0x0301];
        for len in 0..=7 {
            let entry = Short {
                units,
                len,
                data: Data::ordinary(()),
            };
            for count in 0..=7 {
                assert_eq!(entry.matches(&units[..count]), usize::from(len) == count);
            }
            assert!(!entry.matches(&[0; 8]));
            for position in 0..usize::from(len) {
                let mut changed = units;
                changed[position] ^= 1;
                assert!(!entry.matches(&changed[..usize::from(len)]));
            }
        }
    }
}
