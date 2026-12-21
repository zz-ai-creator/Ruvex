//! Ordinary own string and symbol properties. The caller owns identity, tracing and budgets.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
mod array;
mod layout;
pub use array::{LENGTH, Resize};
pub use layout::StaticLayout;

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

enum Name {
    Borrowed(&'static [u16]),
    Owned(Vec<u16>),
    Symbol(Identity),
}

impl Name {
    #[inline]
    fn matches(&self, key: &[u16]) -> bool {
        match (self.text(), key) {
            (Some([a]), [b]) => a == b,
            (Some([a, b]), [x, y]) => a == x && b == y,
            (Some(name), _) => name == key,
            _ => false,
        }
    }

    fn text(&self) -> Option<&[u16]> {
        match self {
            Self::Owned(s) => Some(s),
            Self::Borrowed(s) => Some(s),
            Self::Symbol(_) => None,
        }
    }
}

struct Field<V> {
    key: Name,
    index: Option<u32>,
    data: Data<V>,
}

pub struct Properties<V> {
    entries: Vec<Field<V>>,
    key_bytes: usize,
    extensible: bool,
    lexical: bool,
    // None for ordinary records. An array owns a virtual length descriptor.
    length_writable: Option<bool>,
    length: u32,
}

pub fn array_index(key: &[u16]) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key[0] == b'0' as u16 && key.len() != 1) {
        return None;
    }
    let mut n = 0u32;
    for &unit in key {
        let digit = u32::from(unit.checked_sub(b'0' as u16)?);
        if digit > 9 {
            return None;
        }
        n = n.checked_mul(10)?.checked_add(digit)?;
    }
    (n != u32::MAX).then_some(n)
}

impl<V> Default for Properties<V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            key_bytes: 0,
            extensible: true,
            lexical: false,
            length_writable: None,
            length: 0,
        }
    }
}

impl<V> Properties<V> {
    /// Namespace strings follow UTF-16 order even for canonical decimal keys.
    pub fn lexical() -> Self {
        Self {
            lexical: true,
            ..Self::default()
        }
    }
    pub fn prevent_extensions(&mut self) {
        self.extensible = false;
    }
    pub fn extensible(&self) -> bool {
        self.extensible
    }
    pub fn bytes(&self) -> usize {
        size_of_val(self.entries.as_slice()) + self.key_bytes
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
        result.entries.try_reserve_exact(fields.len())?;
        for &(key, data) in fields {
            if array_index(key).is_some()
                || result.entries.iter().any(|e| e.key.text() == Some(key))
            {
                return Ok(None);
            }
            result.entries.push(Field {
                key: Name::Borrowed(key),
                index: None,
                data,
            });
        }
        Ok(Some(result))
    }
    pub fn field_cost(key: &[u16]) -> Option<usize> {
        size_of::<Field<V>>().checked_add(size_of_val(key))
    }
    /// Lower bound in the sorted prefix of canonical array indices.
    pub fn next_index(&self, first: u32) -> Option<u32> {
        let i = self
            .entries
            .partition_point(|e| e.index.is_some_and(|n| n < first));
        self.entries.get(i)?.index
    }

    /// Greatest canonical array index strictly below the exclusive bound.
    pub fn previous_index(&self, before: u32) -> Option<u32> {
        let end = self
            .entries
            .partition_point(|e| e.index.is_some_and(|n| n < before));
        self.entries.get(end.checked_sub(1)?)?.index
    }

    /// Canonical indices form a sorted prefix. A dense hit at offset n
    /// requires no search. A sparse hit still needs a key equality check.
    #[inline]
    fn numeric_position(&self, n: u32) -> Option<usize> {
        let i = n as usize;
        if self.entries.get(i).is_some_and(|e| e.index == Some(n)) {
            return Some(i);
        }
        let at = self
            .entries
            .partition_point(|e| e.index.is_some_and(|k| k < n));
        self.entries
            .get(at)
            .filter(|e| e.index == Some(n))
            .map(|_| at)
    }
    #[inline]
    pub fn indexed(&self, n: u32) -> Option<&Data<V>> {
        Some(&self.entries[self.numeric_position(n)?].data)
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
    fn writable_at(&mut self, i: usize) -> Option<&mut V> {
        let data = &mut self.entries[i].data;
        data.attributes.writable.then_some(&mut data.value)
    }
    // Positions can change after an insertion, deletion or descriptor
    // replacement. A hint never proves key identity, presence or access rights.
    #[inline]
    fn hinted_position(&self, key: &[u16], hint: &mut u8) -> Option<usize> {
        let i = usize::from(*hint);
        if let Some(field) = self.entries.get(i) {
            if field.key.matches(key) {
                return Some(i);
            }
        }
        self.refresh_position(key, hint)
    }

    #[inline(never)]
    fn refresh_position(&self, key: &[u16], hint: &mut u8) -> Option<usize> {
        let index = self.position(key)?;
        if let Ok(offset) = u8::try_from(index) {
            *hint = offset;
        }
        Some(index)
    }

    /// Read only the current descriptor, even when the hint matches.
    #[inline]
    pub fn hinted(&self, key: &[u16], hint: &mut u8) -> Option<&Data<V>> {
        self.data_at(self.hinted_position(key, hint)?)
    }

    /// The descriptor must still allow an ordinary data write.
    #[inline]
    pub fn writable_hinted(&mut self, key: &[u16], hint: &mut u8) -> Option<&mut V> {
        let i = self.hinted_position(key, hint)?;
        self.writable_at(i)
    }

    #[inline]
    pub fn position(&self, key: &[u16]) -> Option<usize> {
        // Small records can compare canonical names directly, including indices.
        // Larger records keep logarithmic lookup for the numeric prefix.
        if self.entries.len() <= 4 {
            return self.entries.iter().position(|e| e.key.matches(key));
        }
        self.search(key)
    }
    #[inline(never)]
    fn search(&self, key: &[u16]) -> Option<usize> {
        if self.lexical {
            return self.entries[..self.string_count()]
                .binary_search_by(|f| f.key.text().expect("text prefix").cmp(key))
                .ok();
        }
        if let Some(n) = array_index(key) {
            return self.numeric_position(n);
        }
        let offset = self.entries.partition_point(|e| e.index.is_some());
        self.entries[offset..]
            .iter()
            .position(|e| e.key.text() == Some(key))
            .map(|i| i + offset)
    }
    pub fn field(&self, i: usize) -> Option<(&[u16], &Data<V>)> {
        let f = self.entries.get(i)?;
        Some((f.key.text()?, &f.data))
    }
    pub fn get(&self, key: &[u16]) -> Option<&Data<V>> {
        Some(&self.entries[self.position(key)?].data)
    }
    pub fn keys(&self) -> impl Iterator<Item = &[u16]> {
        let split = self.length_position().unwrap_or(self.entries.len());
        self.entries[..split]
            .iter()
            .filter_map(|f| f.key.text())
            .chain(self.length_writable.map(|_| LENGTH))
            .chain(self.entries[split..].iter().filter_map(|f| f.key.text()))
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

    /// A budget check runs only for a new extensible field. Keep its lookup
    /// and mutation together so no index or absence proof can go stale.
    pub fn define_checked<E: From<alloc::collections::TryReserveError>>(
        &mut self,
        key: Vec<u16>,
        next: Data<V>,
        same: impl FnOnce(&V, &V) -> bool,
        admit: impl FnOnce(&[u16]) -> Result<(), E>,
    ) -> Result<bool, E> {
        if let Some(i) = self.position(&key) {
            let current = &mut self.entries[i].data;
            if !current
                .attributes
                .allows(next.attributes, || same(&current.value, &next.value))
            {
                return Ok(false);
            }
            *current = next;
            return Ok(true);
        }
        if !self.extensible {
            return Ok(false);
        }
        admit(&key)?;
        self.insert_missing(key, next).map_err(E::from)
    }

    // The equality predicate and quota callback are no longer needed.
    // Share insertion code across all descriptor policies for this V.
    #[inline(never)]
    fn insert_missing(
        &mut self,
        key: Vec<u16>,
        next: Data<V>,
    ) -> Result<bool, alloc::collections::TryReserveError> {
        let index = if self.lexical {
            None
        } else {
            array_index(&key)
        };
        if let Some(writable) = self.length_writable {
            if key == LENGTH || (!writable && index.is_some_and(|n| n >= self.length)) {
                return Ok(false);
            }
        }
        let at = match index {
            Some(n) => self
                .entries
                .partition_point(|e| e.index.is_some_and(|m| m < n)),
            None if self.lexical => self.entries[..self.string_count()]
                .partition_point(|f| f.key.text().expect("text prefix") < key.as_slice()),
            None => self.string_count(),
        };
        self.entries.try_reserve(1)?;
        if let Some(n) = index.filter(|_| self.length_writable.is_some()) {
            self.length = self.length.max(n + 1);
        }
        self.key_bytes += size_of_val(key.as_slice());
        self.entries.insert(
            at,
            Field {
                key: Name::Owned(key),
                index,
                data: next,
            },
        );
        Ok(true)
    }
    /// Symbols form a separate insertion-ordered suffix. This also makes
    /// enumeration of strings independent of the symbol population.
    pub fn string_count(&self) -> usize {
        if self
            .entries
            .last()
            .is_some_and(|f| matches!(f.key, Name::Symbol(_)))
        {
            self.entries
                .partition_point(|f| !matches!(f.key, Name::Symbol(_)))
        } else {
            self.entries.len()
        }
    }
    pub fn physical_count(&self) -> usize {
        self.entries.len()
    }
    pub fn data_at(&self, i: usize) -> Option<&Data<V>> {
        self.entries.get(i).map(|f| &f.data)
    }
    pub fn symbol_at(&self, i: usize) -> Option<(Identity, &Data<V>)> {
        let f = self.entries.get(self.string_count().checked_add(i)?)?;
        let Name::Symbol(id) = f.key else { return None };
        Some((id, &f.data))
    }
    fn symbol_position(&self, id: Identity) -> Option<usize> {
        let start = self.string_count();
        self.entries[start..]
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
        if let Some(i) = self.symbol_position(id) {
            let current = &mut self.entries[i].data;
            if !current
                .attributes
                .allows(data.attributes, || same(&current.value, &data.value))
            {
                return Ok(false);
            }
            *current = data;
            return Ok(true);
        }
        if !self.extensible {
            return Ok(false);
        }
        admit(size_of::<Field<V>>())?;
        self.entries.try_reserve(1)?;
        self.entries.push(Field {
            key: Name::Symbol(id),
            index: None,
            data,
        });
        Ok(true)
    }
    pub fn delete_symbol(&mut self, id: Identity) -> bool {
        let Some(i) = self.symbol_position(id) else {
            return true;
        };
        if !self.entries[i].data.attributes.configurable {
            return false;
        }
        self.remove(i);
        true
    }
    pub fn delete(&mut self, key: &[u16]) -> bool {
        if self.length_writable.is_some() && key == LENGTH {
            return false;
        }
        let Some(i) = self.position(key) else {
            return true;
        };
        if !self.entries[i].data.attributes.configurable {
            return false;
        }
        self.remove(i);
        true
    }
    fn remove(&mut self, i: usize) {
        let old = self.entries.remove(i);
        if let Name::Owned(key) = old.key {
            self.key_bytes -= size_of_val(key.as_slice());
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
        let mut offset = u8::MAX;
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
            *t.writable_hinted(&name, &mut offset).unwrap() = 42;
            assert_eq!(t.get(&name).unwrap().value, 42);
        }
        assert_eq!(t.get(&[0xd800, 21]).unwrap().value, 21);
        assert!(t.hinted(&[0xd801, 3], &mut offset).is_none());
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
