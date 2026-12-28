//! Ordinary own string and symbol properties. The caller owns identity, tracing and budgets.
#![no_std]
extern crate alloc;
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::vec::Vec;
mod array;
mod entries;
mod field_name;
pub use field_name::FieldName;
mod layout;
pub use array::{LENGTH, Resize};
use entries::{Entries, Flags};
pub use layout::{LiteralLayout, SharedLayout, StaticLayout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attributes {
    pub writable: bool,
    pub enumerable: bool,
    pub configurable: bool,
}
impl Attributes {
    pub const ORDINARY: Self = Self {
        writable: true,
        enumerable: true,
        configurable: true,
    };
    pub const FROZEN: Self = Self {
        writable: false,
        enumerable: true,
        configurable: false,
    };

    /// A complete data descriptor replaces a complete data descriptor.
    /// SameValue is only needed when replacing a frozen value.
    pub fn allows(self, next: Self, same: impl FnOnce() -> bool) -> bool {
        self.configurable
            || (!next.configurable
                && self.enumerable == next.enumerable
                && (self.writable || (!next.writable && same())))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Data<V> {
    pub value: V,
    pub attributes: Attributes,
}
impl<V> Data<V> {
    pub fn ordinary(value: V) -> Self {
        Self {
            value,
            attributes: Attributes::ORDINARY,
        }
    }
}

// Symbol identities are opaque to the descriptor store. The heap validates
// them and traces them independently of the value or accessor pair.
type Identity = [u32; 3];

// Fit the inline spelling into the existing payload beside the discriminant.
const INLINE_UNITS: usize = if usize::BITS >= 64 { 11 } else { 7 };
const INDEX_UNITS: usize = INLINE_UNITS - 2;
enum Name {
    Borrowed(&'static [u16]),
    Owned(Box<[u16]>),
    Inline([u16; INLINE_UNITS], u8),
    // Keep the common numeric offset inside the existing key payload.
    // Wide decimal names retain both their spelling and the parsed offset.
    Index([u16; INDEX_UNITS], u8, u32),
    WideIndex(Box<[u16]>, u32),
    Symbol(Identity),
}

impl Name {
    fn from_key(
        key: Cow<'_, [u16]>,
        index: Option<u32>,
    ) -> Result<Self, alloc::collections::TryReserveError> {
        if let Some(n) = index {
            if key.len() <= INDEX_UNITS {
                let mut units = [0; INDEX_UNITS];
                units[..key.len()].copy_from_slice(&key);
                return Ok(Self::Index(units, key.len() as u8, n));
            }
        } else if key.len() <= INLINE_UNITS {
            let mut units = [0; INLINE_UNITS];
            units[..key.len()].copy_from_slice(&key);
            return Ok(Self::Inline(units, key.len() as u8));
        }
        // A boxed spelling does not need a capacity word. Reserve fallibly
        // before conversion if the supplied buffer has spare capacity.
        let owned = match key {
            Cow::Owned(v) if v.capacity() == v.len() => v,
            text => {
                let mut v = Vec::new();
                v.try_reserve_exact(text.len())?;
                v.extend_from_slice(&text);
                v
            }
        }
        .into_boxed_slice();
        Ok(match index {
            Some(n) => Self::WideIndex(owned, n),
            None => Self::Owned(owned),
        })
    }

    #[inline]
    fn index(&self) -> Option<u32> {
        match self {
            Self::Index(_, _, n) | Self::WideIndex(_, n) => Some(*n),
            _ => None,
        }
    }

    #[inline]
    fn matches(&self, key: &[u16]) -> bool {
        if cfg!(feature = "disable-name-pairs") {
            return self.text() == Some(key);
        }
        match (self.text(), key) {
            (Some([a]), [b]) => a == b,
            (Some([a, b]), [x, y]) => a == x && b == y,
            (Some(name), _) => name == key,
            _ => false,
        }
    }

    fn text(&self) -> Option<&[u16]> {
        match self {
            Self::Owned(s) | Self::WideIndex(s, _) => Some(s),
            Self::Inline(units, len) => Some(&units[..usize::from(*len)]),
            Self::Index(units, len, _) => Some(&units[..usize::from(*len)]),
            Self::Borrowed(s) => Some(s),
            Self::Symbol(_) => None,
        }
    }
}

struct Field<V> {
    key: Name,
    data: Data<V>,
}

pub struct Properties<V> {
    entries: Entries<V>,
    key_bytes: usize,
}

pub fn array_index(key: &[u16]) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key[0] == b'0' as u16 && key.len() != 1) {
        return None;
    }
    // At most ten decimal digits fit in u64. Check the array-index
    // domain once after parsing, including the reserved length sentinel.
    let mut n = 0u64;
    for &unit in key {
        let digit = unit.wrapping_sub(u16::from(b'0'));
        if digit > 9 {
            return None;
        }
        n = n * 10 + u64::from(digit);
    }
    (n < u64::from(u32::MAX)).then_some(n as u32)
}

impl<V> Default for Properties<V> {
    fn default() -> Self {
        Self {
            entries: Entries::Full(Vec::new(), 0, Flags::ORDINARY),
            key_bytes: 0,
        }
    }
}

// A vacant position is consumed before the table can change. Numeric
// keys retain their parsed index for insertion and array length updates.
#[derive(Clone, Copy)]
enum Vacancy {
    Ordered { at: usize, index: Option<u32> },
    Directory(usize),
}

impl Vacancy {
    fn index(self) -> Option<u32> {
        match self {
            Self::Ordered { index, .. } => index,
            Self::Directory(_) => None,
        }
    }
}

impl<V> Properties<V> {
    /// Namespace strings follow UTF-16 order even for canonical decimal keys.
    pub fn lexical() -> Self {
        Self {
            entries: Entries::Full(
                Vec::new(),
                0,
                Flags {
                    kind: entries::Kind::Lexical,
                    ..Flags::ORDINARY
                },
            ),
            key_bytes: 0,
        }
    }
    pub fn prevent_extensions(&mut self) {
        self.entries.flags_mut().extensible = false;
    }
    pub fn extensible(&self) -> bool {
        self.entries.flags().extensible
    }
    /// Discard all keys, values and flags. Retain only a small field buffer.
    pub fn reset_small(&mut self) {
        let old = core::mem::take(self);
        match old.entries {
            Entries::Tiny(mut v, ..) if v.capacity() <= 4 => {
                v.clear();
                self.entries = Entries::Tiny(v, 0, Flags::ORDINARY);
            }
            Entries::Short(mut v, ..) if v.capacity() <= 4 => {
                v.clear();
                self.entries = Entries::Short(v, 0, Flags::ORDINARY);
            }
            Entries::Full(mut v, ..) if v.capacity() <= 4 => {
                v.clear();
                self.entries = Entries::Full(v, 0, Flags::ORDINARY);
            }
            _ => {}
        }
    }

    /// Discard oversized empty backing stores without changing the layout,
    /// array length or descriptor flags. No allocation or element moves.
    pub fn release_empty_storage(&mut self, retain_bytes: usize) {
        if self.entries.len() == 0 && self.entries.capacity_bytes() > retain_bytes {
            match &mut self.entries {
                Entries::Dense(v, ..) => *v = Vec::new(),
                Entries::Numeric(v, ..) => *v = Vec::new(),
                Entries::Shared(_, _, _, f) => self.entries = Entries::Full(Vec::new(), 0, *f),
                Entries::Indexed(..) => unreachable!("nonempty directory"),
                Entries::Full(v, ..) => *v = Vec::new(),
                Entries::Tiny(v, ..) => *v = Vec::new(),
                Entries::Short(v, ..) => *v = Vec::new(),
            }
        }
    }

    /// Backing storage only, excluding separately owned names.
    pub fn field_capacity_bytes(&self) -> usize {
        self.entries.capacity_bytes()
    }

    /// Keep the full descriptor charge across promotion. A later named key
    /// cannot require a second admission for previously accepted indices.
    pub fn bytes(&self) -> usize {
        self.entries.len() * size_of::<Field<V>>() + self.key_bytes
    }
    /// Fixed layouts borrow immutable UTF-16 keys from the engine image.
    /// Values and descriptors are always per object.
    pub fn static_bytes(count: usize) -> Option<usize> {
        count.checked_mul(size_of::<Field<V>>())
    }

    /// Create an ordinary record in insertion order with one allocation.
    /// Reject duplicate keys and array indices in a fixed string layout.
    pub fn from_static(
        fields: &[(&'static [u16], Data<V>)],
    ) -> Result<Option<Self>, alloc::collections::TryReserveError>
    where
        V: Copy,
    {
        let mut result = Self::default();
        let full = result.entries.reserve_full(fields.len())?;
        for &(key, data) in fields {
            if array_index(key).is_some() || full.iter().any(|e| e.key.text() == Some(key)) {
                return Ok(None);
            }
            full.push(Field {
                key: Name::Borrowed(key),
                data,
            });
        }
        Ok(Some(result))
    }
    pub fn field_cost(key: &[u16]) -> Option<usize> {
        size_of::<Field<V>>().checked_add(size_of_val(key))
    }
    // Numeric tables contain only distinct sorted indices below length.
    // Equal counts prove there are no holes, even after a delete and refill.
    // A full table may also contain names or symbols, invalidating this proof.
    #[inline]
    pub fn dense_length(&self) -> Option<usize> {
        match &self.entries {
            Entries::Dense(v, length, _) if v.len() == *length as usize => Some(v.len()),
            Entries::Numeric(v, length, _) if v.len() == *length as usize => Some(v.len()),
            _ => None,
        }
    }

    // An indexed tail proves there are no trailing names or symbols.
    // Sequential appends and sparse extensions can skip binary search.
    #[inline]
    fn index_bound(&self, n: u32) -> usize {
        // At most n distinct nonnegative indices can precede n.
        let end = self.entries.len().min(n as usize);
        if cfg!(feature = "disable-index-probes") {
            return self.entries.bound(end, n);
        }
        if let Some(len) = self.dense_length() {
            return len.min(n as usize);
        }
        if self
            .entries
            .index(self.entries.len().wrapping_sub(1))
            .is_some_and(|last| last < n)
        {
            return self.entries.len();
        }
        // The i-th distinct nonnegative index is at least i. A dense
        // predecessor proves the bound even with trailing names or symbols.
        if end == 0 || self.entries.index(end - 1) == Some(n - 1) {
            return end;
        }
        self.entries.bound(end, n)
    }

    /// Lower bound in the sorted prefix of canonical array indices.
    pub fn next_index(&self, first: u32) -> Option<u32> {
        let i = self.index_bound(first);
        self.entries.index(i)
    }

    /// Greatest canonical array index strictly below the exclusive bound.
    pub fn previous_index(&self, before: u32) -> Option<u32> {
        let end = self.index_bound(before);
        self.entries.index(end.checked_sub(1)?)
    }

    /// Canonical indices form a sorted prefix. A dense hit at offset n
    /// requires no search. A sparse hit still needs a key equality check.
    #[inline]
    fn numeric_position(&self, n: u32) -> Option<usize> {
        if cfg!(feature = "disable-index-probes") {
            let at = self.index_bound(n);
            return (self.entries.index(at) == Some(n)).then_some(at);
        }
        let i = n as usize;
        if let Some(len) = self.dense_length() {
            return (i < len).then_some(i);
        }
        // Named-only tables (especially prototypes) cannot contain a
        // numeric key after the first non-index. Avoid searching their names.
        if let Entries::Full(fields, ..) = &self.entries {
            fields.first()?.key.index()?;
        }
        if self.entries.index(i) == Some(n) {
            return Some(i);
        }
        let at = self.index_bound(n);
        (self.entries.index(at) == Some(n)).then_some(at)
    }
    #[inline]
    pub fn indexed(&self, n: u32) -> Option<&Data<V>> {
        self.entries.data(self.numeric_position(n)?)
    }
    /// A cursor is an untrusted position, even across reads of the same object.
    /// Verify the current key before borrowing the current descriptor.
    #[inline]
    pub fn indexed_cursor(&self, n: u32, cursor: &mut u32) -> Option<&Data<V>> {
        // Disable both dense offsets and speculative cursor neighbours.
        // The cursor is only a hint. Preserve it on misses.
        if cfg!(feature = "disable-index-cursor") {
            let at = self.entries.bound(self.entries.len(), n);
            if self.entries.index(at) != Some(n) {
                return None;
            }
            *cursor = at as u32;
            return self.entries.data(at);
        }
        if let Entries::Dense(v, ..) = &self.entries {
            return v.get(n as usize);
        }
        if let Entries::Numeric(values, length, _) = &self.entries
            && values.len() == *length as usize
        {
            return Some(&values.get(n as usize)?.data);
        }
        if self.entries.index(n as usize) == Some(n) {
            return self.entries.data(n as usize);
        }
        for at in [cursor.wrapping_add(1), cursor.wrapping_sub(1), *cursor] {
            if self.entries.index(at as usize) == Some(n) {
                *cursor = at;
                return self.entries.data(at as usize);
            }
        }
        let at = self.entries.bound(self.entries.len().min(n as usize), n);
        if self.entries.index(at) != Some(n) {
            return None;
        }
        *cursor = at as u32;
        self.entries.data(at)
    }
    /// Borrow the value only. An assignment never changes descriptor flags,
    /// array length, insertion order or key ownership.
    pub fn writable(&mut self, key: &[u16]) -> Option<&mut V> {
        let i = self.position(key)?;
        self.writable_at(i)
    }
    #[inline]
    pub fn writable_index(&mut self, n: u32) -> Option<&mut V> {
        let i = self.numeric_position(n)?;
        self.writable_at(i)
    }
    /// Use a physical position only while the table has not changed.
    #[inline]
    pub fn writable_at(&mut self, i: usize) -> Option<&mut V> {
        let data = self.entries.data_mut(i)?;
        data.attributes.writable.then_some(&mut data.value)
    }
    /// Update a writable slot or admit a new ordinary property after one probe.
    /// The caller checks inherited descriptors and quota only on a miss.
    pub fn assign_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: &[u16],
        hint: &mut u16,
        value: V,
        update: impl FnOnce(&mut V, V) -> bool,
        admit: impl FnOnce() -> Result<bool, E>,
    ) -> Result<bool, E> {
        if let Some(i) = self.hinted_position(key, hint) {
            return Ok(self.writable_at(i).is_some_and(|slot| update(slot, value)));
        }
        let flags = self.entries.flags();
        if !flags.extensible || flags.lexical() || flags.length_writable.is_some() || !admit()? {
            return Ok(false);
        }
        let index = array_index(key);
        let at = index.map_or_else(|| self.string_count(), |n| self.index_bound(n));
        self.insert_missing(
            Cow::Borrowed(key),
            Data::ordinary(value),
            Vacancy::Ordered { at, index },
        )
        .map_err(E::from)
    }

    #[inline]
    pub fn matches_hint(&self, key: &[u16], hint: u16) -> bool {
        self.entries.matches(usize::from(hint), key)
    }

    /// Positions can change after an insertion, deletion or descriptor
    /// replacement. A hint never proves key identity, presence or access rights.
    #[inline]
    pub fn hinted_position(&self, key: &[u16], hint: &mut u16) -> Option<usize> {
        // Disable speculative offsets while preserving the public hint output.
        if cfg!(feature = "disable-slot-hints") {
            let index = self.position(key)?;
            if let Ok(offset) = u16::try_from(index) {
                *hint = offset;
            }
            return Some(index);
        }
        // Numeric-only tables cannot shadow a named prototype method.
        // Preserve the hint for the subsequent prototype lookup.
        if matches!(self.entries, Entries::Numeric(..) | Entries::Dense(..))
            && !matches!(key.first(), Some(48..=57))
        {
            return None;
        }
        let i = usize::from(*hint);
        if self.entries.matches(i, key) {
            return Some(i);
        }
        self.refresh_position(key, hint)
    }

    #[inline(never)]
    fn refresh_position(&self, key: &[u16], hint: &mut u16) -> Option<usize> {
        // The candidate just failed against this same immutable table.
        // Scan only the remaining names for small records. Larger tables
        // retain their numeric prefix and namespace search strategies.
        let index = match &self.entries {
            Entries::Tiny(fields, ..) => {
                let previous = usize::from(*hint);
                fields
                    .iter()
                    .enumerate()
                    .find_map(|(i, f)| (i != previous && f.matches(key)).then_some(i))?
            }
            Entries::Short(fields, ..) => {
                let previous = usize::from(*hint);
                fields
                    .iter()
                    .enumerate()
                    .find_map(|(i, field)| (i != previous && field.matches(key)).then_some(i))?
            }
            Entries::Full(fields, ..) if fields.len() <= 4 => {
                let previous = usize::from(*hint);
                fields
                    .iter()
                    .enumerate()
                    .find_map(|(i, field)| (i != previous && field.key.matches(key)).then_some(i))?
            }
            _ => self.position(key)?,
        };
        if let Ok(offset) = u16::try_from(index) {
            *hint = offset;
        }
        Some(index)
    }

    /// Read only the current descriptor, even when the hint matches.
    #[inline]
    pub fn hinted(&self, key: &[u16], hint: &mut u16) -> Option<&Data<V>> {
        if !cfg!(feature = "disable-slot-hints")
            && let Entries::Shared(data, layout, removed, _) = &self.entries
        {
            // Resolve the logical offset once. No instance mutation can
            // invalidate the immutable spelling during this borrow.
            if let Some(slot) = layout.slot(*removed, usize::from(*hint))
                && layout.key(slot) == Some(key)
            {
                return data[slot].as_ref();
            }
            let i = layout.position(*removed, key)?;
            *hint = i as u16;
            return data[layout.slot(*removed, i)?].as_ref();
        }
        self.entries.data(self.hinted_position(key, hint)?)
    }

    /// The descriptor must still allow an ordinary data write.
    #[inline]
    pub fn writable_hinted(&mut self, key: &[u16], hint: &mut u16) -> Option<&mut V> {
        let i = self.hinted_position(key, hint)?;
        self.writable_at(i)
    }

    #[inline]
    pub fn position(&self, key: &[u16]) -> Option<usize> {
        // Small records can compare canonical names directly, including indices.
        // Larger records keep logarithmic lookup for the numeric prefix.
        if !cfg!(feature = "disable-small-scan") && self.entries.len() <= 4 {
            return (0..self.entries.len()).find(|&i| self.entries.matches(i, key));
        }
        self.search(key)
    }
    #[inline(never)]
    fn search(&self, key: &[u16]) -> Option<usize> {
        if !self.entries.flags().lexical()
            && let Some(n) = array_index(key)
        {
            return self.numeric_position(n);
        }
        self.named_position(key).ok()
    }

    #[inline]
    fn named_position(&self, key: &[u16]) -> Result<usize, Vacancy> {
        let vacant = |at| Vacancy::Ordered { at, index: None };
        if let Entries::Shared(_, layout, removed, _) = &self.entries {
            return layout
                .position(*removed, key)
                .ok_or_else(|| vacant(self.entries.len()));
        }
        if let Entries::Indexed(v, ..) = &self.entries {
            return v[0].probe(key).map_err(Vacancy::Directory);
        }
        if let Entries::Tiny(fields, ..) = &self.entries {
            return fields
                .iter()
                .position(|field| field.matches(key))
                .ok_or_else(|| vacant(fields.len()));
        }
        if let Entries::Short(fields, ..) = &self.entries {
            return fields
                .iter()
                .position(|field| field.matches(key))
                .ok_or_else(|| vacant(fields.len()));
        }
        let Entries::Full(v, ..) = &self.entries else {
            return Err(vacant(self.entries.len()));
        };
        if self.entries.flags().lexical() {
            return v[..self.string_count()]
                .binary_search_by(|f| f.key.text().expect("text prefix").cmp(key))
                .map_err(vacant);
        }
        if !cfg!(feature = "disable-name-filter")
            && let Entries::Full(_, bits, flags) = &self.entries
            && flags.length_writable.is_none()
            && *bits != 0
            && *bits & entries::name_bit(key) == 0
        {
            return Err(vacant(self.string_count()));
        }
        // Bracket the numeric prefix by its own size. Unrelated named
        // properties and symbols do not increase the boundary search.
        let mut offset = 0;
        let mut span = 1;
        while let Some(field) = v.get(offset + span - 1) {
            if field.key.index().is_none() {
                break;
            }
            offset += span;
            span *= 2;
        }
        let end = v.len().min(offset + span - 1);
        offset += v[offset..end].partition_point(|e| e.key.index().is_some());
        // The first symbol is also the insertion point for a missing name.
        for (i, field) in v[offset..].iter().enumerate() {
            let name = field.key.text().ok_or_else(|| vacant(offset + i))?;
            if name == key {
                return Ok(offset + i);
            }
        }
        Err(vacant(v.len()))
    }
    /// Canonical index at a physical position in the sorted prefix.
    pub fn index_at(&self, i: usize) -> Option<u32> {
        self.entries.index(i)
    }
    pub fn lexical_key(&self, i: usize) -> Option<&[u16]> {
        if let Entries::Shared(_, layout, removed, _) = &self.entries {
            return layout.key(layout.slot(*removed, i)?);
        }
        if let Entries::Tiny(v, ..) = &self.entries {
            return Some(v.get(i)?.name());
        }
        if let Entries::Short(v, ..) = &self.entries {
            return Some(v.get(i)?.name());
        }
        self.entries.full().get(i)?.key.text()
    }
    pub fn field(&self, i: usize) -> Option<(FieldName<'_>, &Data<V>)> {
        Some((self.entries.text(i)?, self.entries.data(i)?))
    }
    pub fn get(&self, key: &[u16]) -> Option<&Data<V>> {
        match &self.entries {
            Entries::Tiny(v, ..) => v.iter().find(|f| f.matches(key)).map(|f| &f.data),
            Entries::Short(v, ..) => v.iter().find(|f| f.matches(key)).map(|f| &f.data),
            _ => self.entries.data(self.position(key)?),
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = FieldName<'_>> {
        let split = self.length_position().unwrap_or(self.entries.len());
        (0..split)
            .filter_map(|i| self.entries.text(i))
            .chain(
                self.entries
                    .flags()
                    .length_writable
                    .map(|_| FieldName::borrowed(LENGTH)),
            )
            .chain((split..self.entries.len()).filter_map(|i| self.entries.text(i)))
    }
    /// The caller has preflighted the additional bytes. No partially changed
    /// descriptor can be observed if reservation fails.
    pub fn define(
        &mut self,
        key: Vec<u16>,
        next: Data<V>,
        same: impl FnOnce(&V, &V) -> bool,
    ) -> Result<bool, alloc::collections::TryReserveError> {
        self.define_checked(key, next, same, |_| Ok(()))
    }

    /// Append a short, non-index literal directly to a small ordinary record.
    /// Duplicate names still go through full descriptor validation.
    #[inline]
    pub fn define_literal_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: &[u16],
        value: V,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.define_literal_with_growth(key, value, 0, admit)
    }

    /// Replace a scratch property store with a fresh iterator result.
    /// The two names are distinct non-index keys with ordinary attributes.
    pub fn into_iterator_result(
        self,
        value: V,
        done: V,
    ) -> Result<Self, alloc::collections::TryReserveError> {
        let mut fields = match self.entries {
            Entries::Short(mut fields, ..) => {
                fields.clear();
                fields
            }
            _ => Vec::new(),
        };
        fields.try_reserve_exact(2)?;
        fields.push(entries::Short {
            units: b"value\0\0".map(u16::from),
            len: 5,
            data: Data::ordinary(value),
        });
        fields.push(entries::Short {
            units: b"done\0\0\0".map(u16::from),
            len: 4,
            data: Data::ordinary(done),
        });
        Ok(Self {
            entries: Entries::Short(fields, 0, Flags::ORDINARY),
            key_bytes: 9 * size_of::<u16>(),
        })
    }

    fn define_inline<const N: usize, E: From<alloc::collections::TryReserveError>>(
        v: &mut Vec<entries::Short<V, N>>,
        key_bytes: &mut usize,
        key: &[u16],
        value: V,
        initial: u8,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if let Some(field) = v.iter_mut().find(|f| f.matches(key)) {
            if !field.data.attributes.configurable {
                return Ok(false);
            }
            field.data = Data::ordinary(value);
            return Ok(true);
        }
        admit(key)?;
        if initial == 0 && v.capacity() == 0 && size_of::<entries::Short<V, N>>() >= 32 {
            // Bound the first unhinted allocation for wide descriptors.
            v.try_reserve_exact(2)?;
        } else if (1..=3).contains(&initial) && v.capacity() == 0 {
            v.try_reserve_exact(usize::from(initial))?;
        } else {
            v.try_reserve(1)?;
        }
        let mut units = [0; N];
        units[..key.len()].copy_from_slice(key);
        v.push(entries::Short {
            units,
            len: key.len() as u8,
            data: Data::ordinary(value),
        });
        *key_bytes += size_of_val(key);
        Ok(true)
    }
    /// Hints of one to three fields reduce unused capacity in small records.
    /// Later additions use the same geometric growth as ordinary fields.
    pub fn define_literal_with_growth<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: &[u16],
        value: V,
        initial: u8,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if usize::BITS >= 64
            && key.len() <= 7
            && !matches!(key.first(), Some(48..=57))
            && self.entries.flags().extensible
            && !self.entries.flags().lexical()
            && self.entries.flags().length_writable.is_none()
            // Keep the second geometric allocation compact. Large records
            // still promote to Full and retain the named lookup directory.
            && self.entries.len() < 8
        {
            if let Entries::Full(v, ..) = &self.entries
                && v.capacity() == 0
            {
                self.entries = if key.len() <= 3 && size_of::<V>() >= 16 {
                    Entries::Tiny(Vec::new(), 0, Flags::ORDINARY)
                } else {
                    Entries::Short(Vec::new(), 0, Flags::ORDINARY)
                };
            }
            if key.len() <= 3
                && let Entries::Tiny(v, ..) = &mut self.entries
            {
                return Self::define_inline(v, &mut self.key_bytes, key, value, initial, admit);
            }
            if let Entries::Tiny(v, length, flags) = &mut self.entries {
                // A wider name cannot duplicate a tiny field. Admit and reserve
                // before moving any live descriptor, including frozen fields.
                admit(key)?;
                let mut wide = Vec::new();
                wide.try_reserve_exact(v.capacity().max(v.len() + 1))?;
                for field in v.drain(..) {
                    let mut units = [0; 7];
                    units[..3].copy_from_slice(&field.units);
                    wide.push(entries::Short {
                        units,
                        len: field.len,
                        data: field.data,
                    });
                }
                let mut units = [0; 7];
                units[..key.len()].copy_from_slice(key);
                wide.push(entries::Short {
                    units,
                    len: key.len() as u8,
                    data: Data::ordinary(value),
                });
                self.entries = Entries::Short(wide, *length, *flags);
                self.key_bytes += size_of_val(key);
                return Ok(true);
            }
            if let Entries::Short(v, ..) = &mut self.entries {
                return Self::define_inline(v, &mut self.key_bytes, key, value, initial, admit);
            }
        }
        if key.len() <= INLINE_UNITS
            && self.entries.len() < 4
            && self.entries.flags().extensible
            && !self.entries.flags().lexical()
            && self.entries.flags().length_writable.is_none()
            && !matches!(key.first(), Some(48..=57))
            && let Entries::Full(entries, ..) = &mut self.entries
            && !matches!(entries.last().map(|e| &e.key), Some(Name::Symbol(_)))
        {
            if let Some(field) = entries.iter_mut().find(|field| field.key.matches(key)) {
                // Ordinary definitions always request configurable=true.
                if !field.data.attributes.configurable {
                    return Ok(false);
                }
                field.data = Data::ordinary(value);
                return Ok(true);
            }
            admit(key)?;
            if (1..=3).contains(&initial) && entries.capacity() == 0 {
                entries.try_reserve_exact(usize::from(initial))?;
            } else {
                entries.try_reserve(1)?;
            }
            let mut units = [0; INLINE_UNITS];
            units[..key.len()].copy_from_slice(key);
            entries.push(Field {
                key: Name::Inline(units, key.len() as u8),
                data: Data::ordinary(value),
            });
            self.key_bytes += size_of_val(key);
            return Ok(true);
        }
        self.define_checked(key, Data::ordinary(value), |_, _| false, admit)
    }

    // Definitions need both the occupied and vacant outcomes. Preserve
    // the lower bound on misses instead of repeating the key search.
    #[inline(never)]
    fn entry(&self, key: &[u16]) -> Result<usize, Vacancy> {
        if self.entries.flags().lexical() {
            return self.entries.full()[..self.string_count()]
                .binary_search_by(|f| f.key.text().expect("text prefix").cmp(key))
                .map_err(|at| Vacancy::Ordered { at, index: None });
        }
        if let Some(n) = array_index(key) {
            let at = self.index_bound(n);
            return if self.entries.index(at) == Some(n) {
                Ok(at)
            } else {
                Err(Vacancy::Ordered { at, index: Some(n) })
            };
        }
        self.named_position(key)
    }

    /// Install storage for a property already present in a virtual table.
    /// Object extensibility governs creation, not changes of representation.
    pub fn materialize_existing<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: Vec<u16>,
        next: Data<V>,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.insert_absent(Cow::Owned(key), next, admit)
    }

    /// Create a field only if absent. Reject duplicates before admission,
    /// including writable and configurable properties.
    pub fn initialize_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: Cow<'_, [u16]>,
        next: Data<V>,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if !self.entries.flags().extensible {
            return Ok(false);
        }
        self.insert_absent(key, next, admit)
    }

    fn insert_absent<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: Cow<'_, [u16]>,
        next: Data<V>,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        let Err(vacant) = self.entry(&key) else {
            return Ok(false);
        };
        admit(&key)?;
        self.insert_missing(key, next, vacant).map_err(E::from)
    }

    /// A budget check runs only for a new extensible field. Keep its lookup
    /// and mutation together so no index or absence proof can go stale.
    pub fn define_checked<'a, E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: impl Into<Cow<'a, [u16]>>,
        next: Data<V>,
        same: impl FnOnce(&V, &V) -> bool,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        let key = key.into();
        let i = match self.entry(&key) {
            Ok(i) => i,
            Err(vacant) => {
                if !self.entries.flags().extensible {
                    return Ok(false);
                }
                admit(&key)?;
                return self.insert_missing(key, next, vacant).map_err(E::from);
            }
        };
        let current = self.entries.data_mut(i).expect("existing field");
        if !current
            .attributes
            .allows(next.attributes, || same(&current.value, &next.value))
        {
            return Ok(false);
        }
        let fixed = !next.attributes.configurable;
        *current = next;
        if fixed {
            self.entries.note_fixed();
        }
        Ok(true)
    }

    // The equality predicate and quota callback are no longer needed.
    // Share insertion code across all descriptor policies for this V.
    #[inline(never)]
    fn insert_missing(
        &mut self,
        key: Cow<'_, [u16]>,
        next: Data<V>,
        vacant: Vacancy,
    ) -> Result<bool, alloc::collections::TryReserveError> {
        let index = vacant.index();
        if let Some(writable) = self.entries.flags().length_writable
            && (key == LENGTH || (!writable && index.is_some_and(|n| n >= self.entries.length())))
        {
            return Ok(false);
        }
        // Keep the logical UTF-16 charge independent of physical storage.
        let bytes = size_of_val(key.as_ref());
        self.insert_at(vacant, bytes, next, || Name::from_key(key, index))?;
        Ok(true)
    }

    // Numeric storage retains only an index. Construct a physical spelling
    // only for a layout that stores one. Charge the same logical bytes.
    #[inline]
    fn insert_at(
        &mut self,
        vacant: Vacancy,
        bytes: usize,
        next: Data<V>,
        spelling: impl FnOnce() -> Result<Name, alloc::collections::TryReserveError>,
    ) -> Result<(), alloc::collections::TryReserveError> {
        let index = vacant.index();
        if let Some(n) = index
            && bytes <= INDEX_UNITS * size_of::<u16>()
            && let Entries::Dense(v, length, flags) = &mut self.entries
        {
            if n as usize == v.len() {
                if cfg!(feature = "disable-index-spelling") {
                    spelling()?;
                }
                v.try_reserve(1)?;
                let fixed = !next.attributes.configurable;
                v.push(next);
                if flags.length_writable.is_some() {
                    *length = (*length).max(n + 1);
                }
                if fixed {
                    self.entries.note_fixed();
                }
                self.key_bytes += bytes;
                return Ok(());
            }
            self.entries.materialize_indices(1)?;
        }
        if let Vacancy::Ordered { at, index: Some(n) } = vacant
            && bytes <= INDEX_UNITS * size_of::<u16>()
            && let Entries::Numeric(fields, ..) = &mut self.entries
        {
            // Isolate spelling elision without changing the storage layout,
            // element budget or insertion order.
            let n = if cfg!(feature = "disable-index-spelling") {
                spelling()?.index().expect("numeric vacancy")
            } else {
                n
            };
            entries::Numeric::reserve_one(fields)?;
            let fixed = !next.attributes.configurable;
            fields.insert(
                at,
                entries::Numeric {
                    index: n,
                    data: next,
                },
            );
            if fixed {
                self.entries.note_fixed();
            }
        } else {
            self.entries.insert(vacant, spelling()?, next)?;
        }
        if let Some(n) = index.filter(|_| self.entries.flags().length_writable.is_some()) {
            self.entries.set_length(self.entries.length().max(n + 1));
        }
        self.key_bytes += bytes;
        Ok(())
    }
    /// Symbols form a separate insertion-ordered suffix. This also makes
    /// enumeration of strings independent of the symbol population.
    pub fn string_count(&self) -> usize {
        let Entries::Full(v, ..) = &self.entries else {
            return self.entries.len();
        };
        if cfg!(feature = "disable-symbol-tail")
            || v.last().is_some_and(|f| matches!(f.key, Name::Symbol(_)))
        {
            entries::lower_bound(v, |f| !matches!(f.key, Name::Symbol(_)))
        } else {
            v.len()
        }
    }
    pub fn physical_count(&self) -> usize {
        self.entries.len()
    }
    pub fn data_at(&self, i: usize) -> Option<&Data<V>> {
        self.entries.data(i)
    }
    pub fn symbol_at(&self, i: usize) -> Option<(Identity, &Data<V>)> {
        let f = self
            .entries
            .full()
            .get(self.string_count().checked_add(i)?)?;
        let Name::Symbol(id) = f.key else { return None };
        Some((id, &f.data))
    }
    fn symbol_position(&self, id: Identity) -> Option<usize> {
        let start = self.string_count();
        let Entries::Full(v, ..) = &self.entries else {
            return None;
        };
        v[start..]
            .iter()
            .position(|f| matches!(f.key, Name::Symbol(k) if k==id))
            .map(|i| start + i)
    }
    pub fn symbol(&self, id: Identity) -> Option<&Data<V>> {
        self.data_at(self.symbol_position(id)?)
    }
    pub fn define_symbol<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        id: Identity,
        data: Data<V>,
        same: impl FnOnce(&V, &V) -> bool,
        admit: impl FnOnce(usize) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.define_symbol_checked(id, data, |_, _| true, same, admit)
    }

    /// Check descriptor kinds and attributes at the same slot. A fixed
    /// descriptor may not switch between data and accessor semantics.
    pub fn define_symbol_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        id: Identity,
        data: Data<V>,
        same_kind: impl FnOnce(&V, &V) -> bool,
        same: impl FnOnce(&V, &V) -> bool,
        admit: impl FnOnce(usize) -> Result<(), E>,
    ) -> Result<bool, E> {
        if let Some(i) = self.symbol_position(id) {
            let current = self.entries.data_mut(i).expect("existing field");
            if !current.attributes.configurable && !same_kind(&current.value, &data.value) {
                return Ok(false);
            }
            if !current
                .attributes
                .allows(data.attributes, || same(&current.value, &data.value))
            {
                return Ok(false);
            }
            *current = data;
            return Ok(true);
        }
        if !self.entries.flags().extensible {
            return Ok(false);
        }
        admit(size_of::<Field<V>>())?;
        self.entries.reserve_full(1)?.push(Field {
            key: Name::Symbol(id),
            data,
        });
        Ok(true)
    }
    pub fn delete_symbol(&mut self, id: Identity) -> bool {
        let Some(i) = self.symbol_position(id) else {
            return true;
        };
        if !self
            .entries
            .data(i)
            .expect("existing field")
            .attributes
            .configurable
        {
            return false;
        }
        self.remove(i);
        true
    }
    pub fn delete(&mut self, key: &[u16]) -> bool {
        self.try_delete(key).unwrap_or(false)
    }
    pub fn try_delete(&mut self, key: &[u16]) -> Result<bool, alloc::collections::TryReserveError> {
        if self.entries.flags().length_writable.is_some() && key == LENGTH {
            return Ok(false);
        }
        let Some(i) = self.position(key) else {
            return Ok(true);
        };
        if !self
            .entries
            .data(i)
            .expect("existing field")
            .attributes
            .configurable
        {
            return Ok(false);
        }
        if i + 1 < self.entries.len() {
            self.entries.materialize_indices(0)?;
        }
        self.remove(i);
        Ok(true)
    }
    fn remove(&mut self, i: usize) {
        self.key_bytes -= self.entries.remove(i);
        if self.entries.len() <= 4 && self.entries.flags().length_writable.is_none() {
            self.entries.set_length(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(k: &str) -> Vec<u16> {
        k.encode_utf16().collect()
    }
    #[test]
    fn field_names_compare_exact_utf16_units() {
        let keys: &[&[u16]] = &[
            &[],
            &[0],
            &[97],
            &[97, 0],
            &[0, 97],
            &[0xd800],
            &[0xd800, 0xdc00],
            &[0xd800, 0xdc01],
            &[97, 0, 0],
        ];
        for &units in keys {
            let name = Name::from_key(Cow::Borrowed(units), None).unwrap();
            for &probe in keys {
                assert_eq!(name.matches(probe), units == probe);
            }
        }
    }

    #[test]
    fn recycled_iterator_result_has_fresh_ordered_fields() {
        let mut table = Properties::default().into_iterator_result(7, 0).unwrap();
        let capacity = table.field_capacity_bytes();
        let bytes = table.bytes();
        table.reset_small();
        assert_eq!(table.field_capacity_bytes(), capacity);
        let table = table.into_iterator_result(42, 1).unwrap();
        assert_eq!(table.field_capacity_bytes(), capacity);
        assert_eq!(table.bytes(), bytes);
        assert_eq!(table.keys().count(), 2);
        for (i, (name, value)) in [("value", 42), ("done", 1)].into_iter().enumerate() {
            let data = table.get(&key(name)).unwrap();
            assert_eq!(data, &Data::ordinary(value));
            assert_eq!(table.data_at(i), Some(data));
        }
    }

    #[test]
    fn transfer_exact_long_key_without_reallocation() {
        let mut units = Vec::new();
        units.try_reserve_exact(32).unwrap();
        units.resize(32, 0xd800);
        let ptr = units.as_ptr();
        let mut fields = Properties::default();
        assert!(
            fields
                .define(units, Data::ordinary(7), |_, _| false)
                .unwrap()
        );
        assert_eq!(fields.field(0).unwrap().0.as_ptr(), ptr);
    }

    #[test]
    fn bounds_match_order_with_every_small_hole_pattern() {
        for mask in 0..256u32 {
            let mut fields = Properties::array();
            for n in (0..8).rev() {
                if mask & (1 << n) != 0 {
                    fields
                        .define(alloc::vec![48 + n as u16], Data::ordinary(n), |_, _| false)
                        .unwrap();
                }
            }
            fields
                .define(key("label"), Data::ordinary(0), |_, _| false)
                .unwrap();
            for n in 0..=9 {
                let expected = (mask & (1 << n) != 0).then_some(n);
                for hint in [0, 1, n, u32::MAX] {
                    let mut cursor = hint;
                    assert_eq!(
                        fields.indexed_cursor(n, &mut cursor).map(|d| d.value),
                        expected
                    );
                    if expected.is_none() {
                        assert_eq!(cursor, hint);
                    } else if cfg!(feature = "disable-index-cursor") {
                        assert_eq!(cursor, (mask & ((1 << n) - 1)).count_ones());
                    }
                }
                assert_eq!(fields.next_index(n), (n..8).find(|i| mask & (1 << i) != 0));
                assert_eq!(
                    fields.previous_index(n),
                    (0..n).rev().find(|i| mask & (1 << i) != 0)
                );
            }
        }
    }

    #[test]
    fn lookup_survives_layout_changes_and_stale_offsets() {
        use alloc::collections::TryReserveError;
        let names = [
            "",
            "a",
            "ab",
            "abc",
            "abcd",
            "abcde",
            "abcdef",
            "abcdefg",
            "longField",
            "0",
            "17",
            "4294967294",
            "01",
            "4294967295",
        ]
        .map(key);
        let mut fields = Properties::default();
        let mut hint = u16::MAX;
        for (i, name) in names.iter().enumerate() {
            assert!(
                fields
                    .define_literal_checked::<TryReserveError>(name, i, |_| Ok(()))
                    .unwrap()
            );
            for (j, probe) in names.iter().enumerate().rev() {
                let expected = (j <= i).then_some(j);
                assert_eq!(fields.get(probe).map(|d| d.value), expected);
                assert_eq!(fields.hinted(probe, &mut hint).map(|d| d.value), expected);
            }
        }
        for (i, name) in names.iter().enumerate() {
            assert!(fields.delete(name));
            for (j, probe) in names.iter().enumerate() {
                let expected = (j > i).then_some(j);
                assert_eq!(fields.get(probe).map(|d| d.value), expected);
                assert_eq!(fields.hinted(probe, &mut hint).map(|d| d.value), expected);
            }
        }
    }

    #[test]
    fn literal_insertion_matches_descriptor_and_quota_rules() {
        use alloc::collections::TryReserveError;
        let mut fast = Properties::default();
        let mut ordinary = Properties::default();
        for (value, name) in ["", "a", "a", "x", "3", "largeFieldName", "1", "a"]
            .iter()
            .enumerate()
        {
            let units = key(name);
            let mut cost = 0;
            let before = fast.bytes();
            assert!(
                fast.define_literal_checked::<TryReserveError>(&units, value, |k| {
                    cost = Properties::<usize>::field_cost(k).unwrap();
                    Ok(())
                })
                .unwrap()
            );
            assert!(
                ordinary
                    .define(units.clone(), Data::ordinary(value), |_, _| false)
                    .unwrap()
            );
            assert_eq!(fast.bytes(), before + cost);
            assert_eq!(fast.bytes(), ordinary.bytes());
            assert!(fast.keys().eq(ordinary.keys()));
            assert_eq!(fast.get(&units), ordinary.get(&units));
        }
        let mut fixed = Properties::default();
        let mut descriptor = Data::ordinary(1);
        descriptor.attributes.configurable = false;
        assert!(fixed.define(key("a"), descriptor, |_, _| false).unwrap());
        assert!(
            !fixed
                .define_literal_checked::<TryReserveError>(&key("a"), 2, |_| panic!())
                .unwrap()
        );
        assert_eq!(fixed.get(&key("a")), Some(&descriptor));
    }

    #[test]
    fn inline_names_preserve_index_classification_and_field_size() {
        assert!(core::mem::size_of::<Name>() <= if usize::BITS == 64 { 24 } else { 16 });
        for (text, index) in [
            ("10000000", Some(10000000)),
            ("100000000", Some(100000000)),
            ("1000000000", Some(1000000000)),
            ("4294967294", Some(u32::MAX - 1)),
            ("4294967295", None),
            ("0123456789", None),
        ] {
            let units = key(text);
            let mut fields = Properties::default();
            fields
                .define(units.clone(), Data::ordinary(1), |_, _| false)
                .unwrap();
            let name = &fields.entries.full()[0].key;
            assert_eq!(name.index(), index);
            assert_eq!(name.text(), Some(units.as_slice()));
            let limit = if index.is_some() {
                INDEX_UNITS
            } else {
                INLINE_UNITS
            };
            assert_eq!(
                matches!(name, Name::Inline(..) | Name::Index(..)),
                units.len() <= limit
            );
        }
    }

    #[test]
    fn borrowed_keys_keep_exact_units_and_logical_charges() {
        for len in 0..=INLINE_UNITS + 1 {
            let mut units = alloc::vec![0xd800; len];
            let original = units.clone();
            let mut fields = Properties::<u32>::default();
            let expected = Properties::<u32>::field_cost(&units).unwrap();
            let accepted = fields
                .define_checked::<alloc::collections::TryReserveError>(
                    units.as_slice(),
                    Data::ordinary(1),
                    |_, _| false,
                    |_| Ok(()),
                )
                .unwrap();
            assert!(accepted);
            units.fill(0);
            assert_eq!(fields.bytes(), expected);
            assert_eq!(fields.get(&original).unwrap().value, 1);
            assert_eq!(
                matches!(fields.entries.full()[0].key, Name::Inline(..)),
                len <= INLINE_UNITS
            );
            assert!(
                fields
                    .define_checked::<alloc::collections::TryReserveError>(
                        original.as_slice(),
                        Data::ordinary(2),
                        |_, _| false,
                        |_| panic!("duplicate charge")
                    )
                    .unwrap()
            );
            assert_eq!(fields.get(&original).unwrap().value, 2);
            assert!(fields.delete(&original));
            assert_eq!(fields.bytes(), 0);
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn compact_records_keep_late_slots_until_promotion() {
        use alloc::collections::TryReserveError;
        let mut p = Properties::default();
        let define = |p: &mut Properties<u32>, unit: u16, value: u32| {
            p.define_literal_checked(&[unit], value, |_| Ok::<_, TryReserveError>(()))
                .unwrap()
        };
        for i in 0..8u16 {
            assert!(define(&mut p, 97 + i, u32::from(i)));
        }
        assert!(matches!(p.entries, Entries::Short(..)));
        let before = p.bytes();
        let mut hint = 0;
        assert_eq!(p.hinted_position(&[104], &mut hint), Some(7));
        assert_eq!(p.position(&[104]), Some(7));
        assert!(define(&mut p, 104, 42));
        assert_eq!(p.bytes(), before);
        assert_eq!(p.get(&[104]).unwrap().value, 42);
        assert!(define(&mut p, 105, 8));
        assert!(matches!(p.entries, Entries::Full(..)));
        assert_eq!(p.hinted_position(&[104], &mut hint), Some(7));
        assert_eq!(p.get(&[104]).unwrap().value, 42);
        assert_eq!(p.position(&[105]), Some(8));
        assert!(p.delete(&[97]));
        assert_eq!(p.hinted_position(&[104], &mut hint), Some(6));
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn widening_tiny_fields_is_transactional() {
        use alloc::collections::TryReserveError;
        let mut p = Properties::default();
        let admit = |_: &[u16]| Ok::<_, TryReserveError>(());
        p.define_literal_checked(&key("x"), [1u64; 3], admit)
            .unwrap();
        let bytes = p.bytes();
        let deny = alloc::vec::Vec::<u8>::new().try_reserve(usize::MAX);
        assert!(
            p.define_literal_checked(&key("width"), [2; 3], |_| deny)
                .is_err()
        );
        assert_eq!(bytes, p.bytes());
        assert!(matches!(p.entries, Entries::Tiny(..)));
        p.define_literal_checked(&key("width"), [2; 3], admit)
            .unwrap();
        assert!(matches!(p.entries, Entries::Short(..)));
        assert_eq!(p.get(&key("x")).unwrap().value, [1; 3]);
        assert_eq!(p.get(&key("width")).unwrap().value, [2; 3]);
    }

    #[test]
    fn short_names_promote_atomically_with_live_descriptors() {
        use alloc::collections::TryReserveError;
        for extra in ["9", "longer than inline", "last"] {
            let mut table = Properties::default();
            let names = [key(""), key("b"), alloc::vec![0xd800, 0]];
            for (n, name) in names[..3].iter().enumerate() {
                table
                    .define_literal_with_growth(name, n, 3, |_| Ok::<_, TryReserveError>(()))
                    .unwrap();
            }
            assert!(matches!(table.entries, Entries::Short(..)));
            let initial = table.bytes();
            let fixed = Data {
                value: 42,
                attributes: Attributes::FROZEN,
            };
            assert!(table.define(names[1].clone(), fixed, |_, _| false).unwrap());
            assert!(
                !table
                    .define_literal_checked(&names[1], 0, |_| Ok::<_, TryReserveError>(()))
                    .unwrap()
            );
            assert!(table.entries.reserve_full(isize::MAX as usize).is_err());
            assert!(table.entries.reserve_full(usize::MAX).is_err());
            assert_eq!(table.bytes(), initial);
            assert_eq!(table.lexical_key(2), Some(names[2].as_slice()));
            assert_eq!(table.get(&names[1]), Some(&fixed));
            assert!(
                table
                    .define(key(extra), Data::ordinary(7), |_, _| false)
                    .unwrap()
            );
            assert!(matches!(table.entries, Entries::Full(..)));
            assert_eq!(table.position(&names[0]), Some(usize::from(extra == "9")));
            assert_eq!(table.get(&names[1]), Some(&fixed));
            assert!(!table.delete(&names[1]));
            assert!(table.delete(&key(extra)));
            assert_eq!(table.bytes(), initial);
        }
    }

    #[test]
    fn every_small_record_hint_agrees_with_unhinted_lookup() {
        let names = [key("x"), key("10"), key(""), key("xy"), key("z")];
        for mut table in [Properties::default(), Properties::lexical()] {
            for n in 0..=names.len() {
                if n != 0 {
                    assert!(
                        table
                            .define(names[n - 1].clone(), Data::ordinary(n), |_, _| false)
                            .unwrap()
                    );
                }
                for name in &names {
                    let expected = table.position(name);
                    for previous in [0, 1, 2, 3, 4, u16::MAX] {
                        let mut hint = previous;
                        assert_eq!(table.hinted_position(name, &mut hint), expected);
                        assert_eq!(hint, expected.map_or(previous, |i| i as u16));
                    }
                }
            }
        }
    }

    #[test]
    fn field_offsets_never_substitute_for_live_own_descriptors() {
        let mut table = Properties::default();
        let name = key("rate");
        for (i, k) in ["size", "rate", "rare", "raw"].into_iter().enumerate() {
            assert!(
                table
                    .define(key(k), Data::ordinary(i), |_, _| false)
                    .unwrap()
            );
        }
        let mut offset = u16::MAX;
        assert_eq!(table.hinted(&name, &mut offset).unwrap().value, 1);
        assert_eq!(offset, 1);
        assert!(
            table
                .define(key("2"), Data::ordinary(90), |_, _| false)
                .unwrap()
        );
        *table.writable_hinted(&name, &mut offset).unwrap() = 42;
        assert_eq!(offset, 2);
        assert_eq!(table.get(&key("size")).unwrap().value, 0);
        assert!(table.delete(&key("size")));
        assert_eq!(table.hinted(&name, &mut offset).unwrap().value, 42);
        assert!(
            table
                .define(
                    name.clone(),
                    Data {
                        value: 3,
                        attributes: Attributes::FROZEN
                    },
                    |_, _| false
                )
                .unwrap()
        );
        assert!(table.writable_hinted(&name, &mut offset).is_none());
        assert_eq!(table.hinted(&name, &mut offset).unwrap().value, 3);
        let mut other = Properties::default();
        assert!(
            other
                .define(key("rare"), Data::ordinary(99), |_, _| false)
                .unwrap()
        );
        assert!(other.hinted(&name, &mut offset).is_none());
        assert!(other.writable_hinted(&name, &mut offset).is_none());
    }

    #[test]
    fn wide_records_and_shared_offsets_check_entire_utf16_keys() {
        let mut t = Properties::default();
        for n in 0..300u16 {
            assert!(
                t.define(alloc::vec![0xd800, n], Data::ordinary(n), |_, _| false)
                    .unwrap()
            );
        }
        let mut offset = 20;
        for n in [276, 20, 299, 0, 256, 255, 3] {
            let name = [0xd800, n];
            assert_eq!(t.hinted(&name, &mut offset).unwrap().value, n);
            assert_eq!(offset, n);
            *t.writable_hinted(&name, &mut offset).unwrap() = 42;
            assert_eq!(t.get(&name).unwrap().value, 42);
        }
        assert_eq!(t.get(&[0xd800, 21]).unwrap().value, 21);
        assert!(t.hinted(&[0xd801, 3], &mut offset).is_none());
    }

    #[test]
    fn cursor_rechecks_identity_after_mutation_and_receiver_changes() {
        let mut first = Properties::array();
        let mut other = Properties::array();
        let mut cursor = u32::MAX;
        for (name, value) in [("2", 2), ("6", 6), ("10", 10), ("label", 99)] {
            assert!(
                first
                    .define(key(name), Data::ordinary(value), |_, _| false)
                    .unwrap()
            );
        }
        assert!(
            other
                .define(key("6"), Data::ordinary(60), |_, _| false)
                .unwrap()
        );
        for n in [2, 6, 10, 6, 6, 1, u32::MAX] {
            assert_eq!(first.indexed_cursor(n, &mut cursor), first.indexed(n));
        }
        assert!(first.delete(&key("2")));
        assert_eq!(first.indexed_cursor(6, &mut cursor).unwrap().value, 6);
        assert_eq!(other.indexed_cursor(6, &mut cursor).unwrap().value, 60);
        assert_eq!(other.indexed_cursor(10, &mut cursor), None);
    }

    #[test]
    fn numeric_positions_survive_holes_and_named_properties() {
        let mut table = Properties::array();
        for (idx, k) in ["2", "0", "8", "other", "01", "4294967294", "4294967295"]
            .into_iter()
            .enumerate()
        {
            assert!(
                table
                    .define(key(k), Data::ordinary(idx), |_, _| false)
                    .unwrap()
            );
        }
        let bytes = table.bytes();
        table.prevent_extensions();
        assert_eq!(table.indexed(1), None);
        assert_eq!(table.indexed(u32::MAX), None);
        assert_eq!(table.writable_index(1), None);
        assert_eq!(table.writable(LENGTH), None);
        for i in [0, 2, 8, u32::MAX - 1] {
            use alloc::string::ToString;
            let k = key(&i.to_string());
            assert_eq!(table.indexed(i), table.get(&k));
            *table.writable_index(i).unwrap() = 42;
            assert_eq!(table.get(&k).unwrap().value, 42);
        }
        *table.writable(&key("other")).unwrap() = 42;
        assert_eq!(table.get(&key("other")).unwrap().value, 42);
        assert_eq!(table.get(&key("01")).unwrap().value, 4);
        assert_eq!(table.length().unwrap().value, u32::MAX);
        assert_eq!(table.bytes(), bytes);
    }
    #[test]
    fn admission_cannot_publish_an_unpaid_field_or_extend_an_array() {
        let mut p = Properties::array();
        let data = Data::ordinary(42);
        let deny = |_: &[u16]| -> Result<(), alloc::collections::TryReserveError> {
            Err(Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err())
        };
        assert!(
            p.define_checked(key("3"), data, |_, _| false, deny)
                .is_err()
        );
        assert_eq!(p.length().unwrap().value, 0);
        assert_eq!(p.bytes(), 0);
        assert!(p.get(&key("3")).is_none());
        assert!(p.define(key("3"), data, |_, _| false).unwrap());
        assert!(
            p.define_checked(key("3"), Data::ordinary(9), |_, _| false, deny)
                .unwrap()
        );
        assert_eq!(p.get(&key("3")).unwrap().value, 9);
        p.prevent_extensions();
        assert!(
            !p.define_checked(key("4"), data, |_, _| false, deny)
                .unwrap()
        );
        assert_eq!(p.length().unwrap().value, 4);
    }

    #[test]
    fn static_keys_mix_with_owned_keys_without_double_charging() {
        let data = Data::ordinary(1);
        assert!(
            Properties::from_static(&[(LENGTH, data), (LENGTH, data)])
                .unwrap()
                .is_none()
        );
        assert!(Properties::from_static(&[(&[49], data)]).unwrap().is_none());
        let mut p = Properties::from_static(&[(LENGTH, data)]).unwrap().unwrap();
        let field = Properties::<i32>::static_bytes(1).unwrap();
        assert_eq!(p.bytes(), field);
        assert!(
            p.define(key("length"), Data::ordinary(2), |_, _| false)
                .unwrap()
        );
        assert_eq!(p.get(LENGTH).unwrap().value, 2);
        assert_eq!(p.bytes(), field);
        assert!(p.define(key("2"), data, |_, _| false).unwrap());
        assert_eq!(p.field(1).unwrap().0, LENGTH);
        assert_eq!(p.bytes(), 2 * field + 2);
        assert!(p.delete(LENGTH));
        assert_eq!(p.bytes(), field + 2);
        assert!(p.define(key("length"), data, |_, _| false).unwrap());
        assert_eq!(p.bytes(), 2 * field + 14);
        assert!(p.delete(&[50]));
        assert!(p.delete(LENGTH));
        assert_eq!(p.bytes(), 0);
    }

    #[test]
    fn array_index_range_and_spelling() {
        for s in [
            "",
            "01",
            "+1",
            "-0",
            "1.0",
            "4294967295",
            "4294967296",
            "500000000000",
            "a",
            "１",
        ] {
            assert_eq!(array_index(&key(s)), None, "{s}");
        }
        for n in [0u32, 1, 42, u32::MAX - 1] {
            assert_eq!(array_index(&key(&alloc::format!("{n}"))), Some(n))
        }
    }
    #[test]
    fn lookup_handles_sparse_numeric_keys_and_named_tail() {
        let mut fields = Properties::default();
        for s in ["first", "03", "last"] {
            fields
                .define(key(s), Data::ordinary(7), |_, _| false)
                .unwrap();
        }
        for n in (0..4096).step_by(2).rev() {
            fields
                .define(key(&alloc::format!("{n}")), Data::ordinary(n), |_, _| false)
                .unwrap();
        }
        for n in 0..4096 {
            let k = key(&alloc::format!("{n}"));
            assert_eq!(fields.get(&k).map(|d| d.value), (n % 2 == 0).then_some(n));
            assert!(fields.delete(&k));
        }
        assert_eq!(fields.position(&key("03")), Some(1));
        assert_eq!(fields.position(&key("last")), Some(2));
    }
    #[test]
    fn indexed_records_preserve_order_and_descriptors_across_layout_changes() {
        for change in 0..3 {
            let mut p = Properties::default();
            let name = |i: u16| alloc::vec![0xd800, i, 97, 98];
            for i in 0..512u16 {
                assert!(p.define(name(i), Data::ordinary(i), |_, _| false).unwrap());
            }
            assert_eq!(
                matches!(p.entries, Entries::Indexed(..)),
                !cfg!(feature = "disable-name-directory")
            );
            let before = p.bytes();
            for i in (0..512u16).rev() {
                assert_eq!(p.position(&name(i)), Some(usize::from(i)));
                assert_eq!(p.field(usize::from(i)).unwrap().0, name(i).as_slice());
                assert_eq!(p.get(&name(i)).unwrap().value, i);
            }
            assert_eq!(p.get(&name(512)), None);
            assert!(
                p.define(
                    name(7),
                    Data {
                        value: 42,
                        attributes: Attributes::FROZEN
                    },
                    |_, _| false
                )
                .unwrap()
            );
            assert!(!p.delete(&name(7)));
            assert_eq!(p.bytes(), before);
            match change {
                0 => assert!(p.delete(&name(8))),
                1 => assert!(p.define(key("2"), Data::ordinary(2), |_, _| false).unwrap()),
                _ => assert!(
                    p.define_symbol(
                        [1, 2, 3],
                        Data::ordinary(5),
                        |_, _| false,
                        |_| Ok::<_, alloc::collections::TryReserveError>(())
                    )
                    .unwrap()
                ),
            }
            assert_eq!(p.get(&name(7)).unwrap().value, 42);
            assert_eq!(p.position(&name(511)), Some([510, 512, 511][change]));
            assert_eq!(p.get(&name(8)).is_some(), change != 0);
            assert_eq!(p.indexed(2).is_some(), change == 1);
            assert_eq!(p.symbol([1, 2, 3]).is_some(), change == 2);
        }
    }

    #[test]
    fn numeric_and_text_insertions_charge_and_order_equally() {
        use alloc::collections::TryReserveError;
        let mut numeric = Properties::array();
        let mut text = Properties::array();
        for n in [4, 0, 2, 10, 1, 123456789, u32::MAX - 1] {
            let spelling = key(&alloc::format!("{n}"));
            let mut cost = 0;
            assert!(
                numeric
                    .insert_index_charged::<TryReserveError>(n, n, |bytes| {
                        cost = bytes;
                        Ok(())
                    })
                    .unwrap()
            );
            assert_eq!(cost, Properties::<u32>::field_cost(&spelling).unwrap());
            assert!(
                text.define(spelling, Data::ordinary(n), |_, _| false)
                    .unwrap()
            );
            assert_eq!(numeric.bytes(), text.bytes());
            assert_eq!(numeric.length(), text.length());
            assert_eq!(numeric.physical_count(), text.physical_count());
            for i in 0..numeric.physical_count() {
                assert_eq!(numeric.index_at(i), text.index_at(i));
                assert_eq!(numeric.data_at(i), text.data_at(i));
            }
            assert!(
                !numeric
                    .insert_index_charged::<TryReserveError>(n, 0, |_| panic!())
                    .unwrap()
            );
        }
        assert_eq!(numeric.length().unwrap().value, u32::MAX);
    }

    #[test]
    fn lexical_vacancies_keep_numeric_spellings_in_text_order() {
        use alloc::collections::TryReserveError;
        let mut p = Properties::lexical();
        for name in ["2", "0", "9", "10", "01", "a"] {
            assert!(
                p.materialize_existing::<TryReserveError>(key(name), Data::ordinary(1), |_| Ok(()))
                    .unwrap()
            );
            assert!(
                !p.materialize_existing::<TryReserveError>(
                    key(name),
                    Data::ordinary(2),
                    |_| panic!()
                )
                .unwrap()
            );
        }
        for (i, name) in ["0", "01", "10", "2", "9", "a"].iter().enumerate() {
            assert_eq!(p.lexical_key(i), Some(key(name).as_slice()));
        }
    }

    #[test]
    fn symbol_suffix_survives_insertions_length_changes_and_redefinition() {
        let mut p = Properties::array();
        let a = [1, 2, 3];
        let b = [1, 2, 4];
        let admit = |_| Ok::<_, alloc::collections::TryReserveError>(());
        let eq = |left: &i32, right: &i32| left == right;
        for id in [a, b] {
            assert!(p.define_symbol(id, Data::ordinary(1), eq, admit).unwrap());
        }
        let before = p.bytes();
        for name in ["z", "3", "0", "01"] {
            assert!(p.define(key(name), Data::ordinary(2), eq).unwrap());
        }
        assert_eq!(p.length().unwrap().value, 4);
        assert_eq!(p.length_position(), Some(2));
        assert_eq!(p.string_count(), 4);
        assert_eq!(p.physical_count(), 6);
        assert_eq!(p.previous_index(8), Some(3));
        assert_eq!(p.resize_step(0, true), Resize::More);
        assert_eq!(p.resize_step(0, true), Resize::More);
        assert_eq!(p.resize_step(0, true), Resize::Complete(true));
        assert!(p.delete(&key("z")) && p.delete(&key("01")));
        assert_eq!(p.bytes(), before);
        assert_eq!(p.symbol_at(0).unwrap().0, a);
        assert!(p.delete_symbol(a));
        let frozen = Data {
            value: 42,
            attributes: Attributes::FROZEN,
        };
        assert!(p.define_symbol(a, frozen, eq, admit).unwrap());
        assert_eq!(p.symbol_at(0).unwrap().0, b);
        assert_eq!(p.symbol_at(1), Some((a, &frozen)));
        assert!(p.symbol_at(usize::MAX).is_none());
        assert!(!p.delete_symbol(a));
        assert!(!p.define_symbol(a, Data::ordinary(0), eq, admit).unwrap());
        p.prevent_extensions();
        assert!(p.define_symbol(a, frozen, eq, admit).unwrap());
        assert!(!p.define_symbol([2, 2, 2], frozen, eq, admit).unwrap());
        assert_eq!(p.bytes(), before);
    }

    #[test]
    fn lexical_names_keep_their_boundary_as_symbols_are_removed() {
        let eq = |a: &u32, b: &u32| a == b;
        let admit = |_| Ok::<_, alloc::collections::TryReserveError>(());
        for count in 0..=32u32 {
            let mut fields = Properties::lexical();
            for i in 0..32u32 {
                assert!(
                    fields
                        .define_symbol([1, i, 1], Data::ordinary(i), eq, admit)
                        .unwrap()
                );
            }
            for i in (0..count).rev() {
                assert!(
                    fields
                        .define(alloc::vec![i as u16], Data::ordinary(i), eq)
                        .unwrap()
                );
            }
            for i in 0..32u32 {
                assert_eq!(fields.string_count(), count as usize);
                assert_eq!(fields.symbol_at(0).unwrap().0, [1, i, 1]);
                assert!(fields.delete_symbol([1, i, 1]));
            }
            assert_eq!(fields.string_count(), count as usize);
            assert!(fields.symbol_at(0).is_none());
        }
    }

    #[test]
    fn mixed_keys_keep_offsets_and_order_after_interleaved_edits() {
        let mut fields = Properties::default();
        let eq = |a: &u32, b: &u32| a == b;
        let admit = |_| Ok::<_, alloc::collections::TryReserveError>(());
        let text = |i: u32| alloc::vec![0xd800, 0, i as u16];
        let symbol = |i: u32| [7, i, 3];
        let number = |i: u32| key(&alloc::format!("{}", i * 7));
        let mut names = Vec::new();
        let mut symbols = Vec::new();
        let mut indices = Vec::new();
        for i in 0..96 {
            assert!(fields.define(text(i), Data::ordinary(i), eq).unwrap());
            names.push(i);
        }
        for step in 0..384u32 {
            let i = (step * 41) % 97;
            let j = (step * 53) % 71;
            let k = (step * 67) % 83;
            if step % 3 == 0 {
                assert!(fields.delete(&text(i)));
                names.retain(|&n| n != i);
                assert_eq!(fields.get(&text(i)), None);
            } else if !names.contains(&i) {
                assert!(fields.define(text(i), Data::ordinary(i), eq).unwrap());
                names.push(i);
            }
            if let Some(pos) = symbols.iter().position(|&x| x == j) {
                assert!(fields.delete_symbol(symbol(j)));
                symbols.remove(pos);
                assert_eq!(fields.symbol(symbol(j)), None);
            } else {
                assert!(
                    fields
                        .define_symbol(symbol(j), Data::ordinary(j), eq, admit)
                        .unwrap()
                );
                symbols.push(j);
            }
            match indices.binary_search(&k) {
                Ok(pos) => {
                    assert!(fields.delete(&number(k)));
                    indices.remove(pos);
                    assert_eq!(fields.get(&number(k)), None);
                }
                Err(pos) => {
                    assert!(fields.define(number(k), Data::ordinary(k), eq).unwrap());
                    indices.insert(pos, k);
                }
            }
            assert_eq!(fields.string_count(), indices.len() + names.len());
            assert_eq!(
                fields.physical_count(),
                fields.string_count() + symbols.len()
            );
            for (at, &n) in indices.iter().enumerate() {
                assert_eq!(fields.position(&number(n)), Some(at));
                assert_eq!(fields.index_at(at), Some(n * 7));
            }
            for (at, &n) in names.iter().enumerate() {
                assert_eq!(fields.position(&text(n)), Some(indices.len() + at));
                assert_eq!(fields.get(&text(n)).unwrap().value, n);
            }
            for (at, &n) in symbols.iter().enumerate() {
                assert_eq!(fields.symbol_at(at).unwrap().0, symbol(n));
                assert_eq!(fields.symbol(symbol(n)).unwrap().value, n);
            }
        }
    }

    #[test]
    fn named_lookup_tracks_numeric_prefix_and_symbol_suffix() {
        let mut fields = Properties::default();
        let eq = |a: &i32, b: &i32| a == b;
        let admit = |_| Ok::<_, alloc::collections::TryReserveError>(());
        assert!(
            fields
                .define_symbol([1, 2, 3], Data::ordinary(8), eq, admit)
                .unwrap()
        );
        for name in ["first", "01", "last"] {
            assert!(fields.define(key(name), Data::ordinary(1), eq).unwrap());
        }
        let verify = |fields: &Properties<i32>, count: usize| {
            for (i, name) in ["first", "01", "last"].iter().enumerate() {
                assert_eq!(fields.position(&key(name)), Some(count + i));
            }
            assert_eq!(fields.position(&key("absent")), None);
            assert_eq!(fields.string_count(), count + 3);
            assert_eq!(fields.physical_count(), count + 4);
        };
        verify(&fields, 0);
        for i in 0..130 {
            let name = alloc::format!("{}", 4294967294u32 - i as u32);
            assert!(fields.define(key(&name), Data::ordinary(0), eq).unwrap());
            verify(&fields, i + 1);
        }
        for i in (0..130).rev() {
            let name = alloc::format!("{}", 4294967294u32 - i as u32);
            assert!(fields.delete(&key(&name)));
            verify(&fields, i);
        }
    }

    #[test]
    fn text_search_ends_at_the_symbol_boundary_after_mutations() {
        let mut fields = Properties::default();
        let admit = |_| Ok::<_, alloc::collections::TryReserveError>(());
        let eq = |a: &u32, b: &u32| a == b;
        for id in 0..256 {
            assert!(
                fields
                    .define_symbol([1, 2, id], Data::ordinary(id), eq, admit)
                    .unwrap()
            );
        }
        assert!(fields.get(&[]).is_none());
        for name in ["12", "", "012", "long property name"] {
            assert!(fields.define(key(name), Data::ordinary(7), eq).unwrap());
        }
        for id in (0..256).step_by(2) {
            assert!(fields.delete_symbol([1, 2, id]));
        }
        assert!(fields.delete(&key("012")));
        assert!(fields.get(&key("012")).is_none());
        assert_eq!(fields.get(&[]).unwrap().value, 7);
        assert_eq!(fields.get(&key("long property name")).unwrap().value, 7);
        assert_eq!(fields.symbol([1, 2, 255]).unwrap().value, 255);
        assert_eq!(fields.string_count(), 3);
    }

    #[test]
    fn index_bound_handles_holes_and_trailing_names() {
        let mut fields = Properties::default();
        for name in ["0", "1", "2", "3", "4", "12", "7", "4294967294", "5"] {
            assert!(
                fields
                    .define(key(name), Data::ordinary(1), |_, _| false)
                    .unwrap()
            );
        }
        assert_eq!(fields.index_bound(u32::MAX), 9);
        assert_eq!(fields.index_bound(12), 7);
        assert!(fields.delete(&key("4294967294")));
        assert!(
            fields
                .define(key("label"), Data::ordinary(2), |_, _| false)
                .unwrap()
        );
        assert!(
            fields
                .define(key("13"), Data::ordinary(3), |_, _| false)
                .unwrap()
        );
        assert_eq!(fields.position(&key("label")), Some(9));
        assert_eq!(fields.indexed(13).unwrap().value, 3);
        assert_eq!(fields.previous_index(u32::MAX), Some(13));
        assert_eq!(fields.next_index(14), None);
    }

    #[test]
    fn previous_index_uses_only_the_numeric_prefix() {
        let mut fields = Properties::default();
        for name in ["4294967295", "05", "x", "4294967294", "3", "0"] {
            fields
                .define(key(name), Data::ordinary(1), |_, _| false)
                .unwrap();
        }
        for (bound, expected) in [
            (0, None),
            (1, Some(0)),
            (3, Some(0)),
            (4, Some(3)),
            (u32::MAX - 1, Some(3)),
            (u32::MAX, Some(u32::MAX - 1)),
        ] {
            assert_eq!(fields.previous_index(bound), expected);
        }
        assert!(fields.delete(&key("3")));
        assert_eq!(fields.previous_index(6), Some(0));
    }

    #[test]
    fn key_order_and_removal() {
        let mut t = Properties::default();
        for s in ["z", "11", "0", "4294967295", "a", "2", "z", "01", "11"] {
            assert!(t.define(key(s), Data::ordinary(1), |_, _| false).unwrap());
        }
        assert!(t.delete(&key("z")));
        t.define(key("z"), Data::ordinary(42), |_, _| false)
            .unwrap();
        for (i, s) in ["0", "2", "11", "4294967295", "a", "01", "z"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(t.field(i).unwrap().0, key(s));
        }
        assert_eq!(t.get(&key("z")).unwrap().value, 42);
        for k in ["0", "2", "11", "4294967295", "a", "01", "z"] {
            assert!(t.delete(&key(k)))
        }
        assert_eq!(t.bytes(), 0);
    }
    #[test]
    fn nonconfigurable_values_and_nonextensibility() {
        let mut t = Properties::default();
        let frozen = |value| Data {
            value,
            attributes: Attributes::FROZEN,
        };
        assert!(t.define(key("a"), frozen(0), |_, _| false).unwrap());
        t.prevent_extensions();
        assert!(!t.define(key("b"), Data::ordinary(1), |_, _| true).unwrap());
        assert!(!t.define(key("a"), frozen(1), PartialEq::eq).unwrap());
        assert!(
            !t.define(key("a"), Data::ordinary(0), PartialEq::eq)
                .unwrap()
        );
        assert!(t.define(key("a"), frozen(0), PartialEq::eq).unwrap());
        assert!(!t.delete(&key("a")));
        assert_eq!(t.get(&key("a")).unwrap().value, 0);
    }
}
