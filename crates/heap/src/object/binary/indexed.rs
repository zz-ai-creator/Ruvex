//! Virtual numeric elements for integer-indexed objects. An invalid
//! canonical index stops the prototype search even when detached.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NumericKey {
    Ordinary,
    Invalid,
    Element(u32),
}

impl Heap {
    pub fn indexed_bytes(
        &mut self,
        parent: Handle,
        buffer: Handle,
        offset: usize,
        len: Option<usize>,
    ) -> Result<Handle, StorageError> {
        self.indexed_view(parent, buffer, offset, len, Element::Uint8)
    }

    pub fn indexed_view(
        &mut self,
        parent: Handle,
        buffer: Handle,
        offset: usize,
        len: Option<usize>,
        element: Element,
    ) -> Result<Handle, StorageError> {
        self.byte_layout(parent, buffer, offset, len, Some(element))
    }

    pub fn element(&self, h: Handle) -> Result<Option<Element>, StorageError> {
        Ok(match self.memory(h)? {
            Some(Payload::View(v)) => v.indexed,
            _ => None,
        })
    }

    pub fn element_count(&self, h: Handle) -> Result<Option<usize>, StorageError> {
        let element = self.element(h)?.ok_or(StorageError::Kind)?;
        Ok(self
            .view_range(h)?
            .map(|range| range.len() / element.size()))
    }

    /// Subarray uses the original byte offset even if a resize has made
    /// the current observable byteOffset zero.
    pub fn indexed_layout(&self, h: Handle) -> Result<Option<(usize, bool)>, StorageError> {
        Ok(match self.memory(h)? {
            Some(Payload::View(v)) if v.indexed.is_some() => {
                Some((v.view().offset(), v.view().tracks_length()))
            }
            _ => None,
        })
    }

    pub fn is_indexed(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.element(h)?.is_some())
    }

    /// A fixed view of shared storage cannot lose indices when the
    /// backing store grows. Resizable non-shared storage can also shrink.
    pub fn variable_index_set(&self, h: Handle) -> Result<bool, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Ok(false);
        };
        if v.indexed.is_none() {
            return Ok(false);
        }
        let block = self.block(v.buffer)?.ok_or(StorageError::Kind)?;
        Ok(v.view().tracks_length() || (block.resizable() && !block.shared()))
    }

    pub fn numeric_key(&self, h: Handle, key: &[u16]) -> Result<NumericKey, StorageError> {
        if !self.is_indexed(h)? {
            return Ok(NumericKey::Ordinary);
        }
        Ok(if let Some(i) = ruvex_object::array_index(key) {
            NumericKey::Element(i)
        } else if ruvex_value::canonical_numeric_index(key).is_some() {
            // u32::MAX and larger indices exceed the indexed length limit.
            NumericKey::Invalid
        } else {
            NumericKey::Ordinary
        })
    }

    // Keep the integer-indexed rules shared across all descriptor
    // predicates. None forwards nonnumeric keys to ordinary storage.
    #[inline(never)]
    pub(in crate::object) fn install_element(
        &mut self,
        h: Handle,
        key: &[u16],
        next: &Data<Member>,
    ) -> Result<Option<bool>, StorageError> {
        match self.numeric_key(h, key)? {
            NumericKey::Ordinary => Ok(None),
            NumericKey::Invalid => Ok(Some(false)),
            NumericKey::Element(i) => {
                let Member::Value(value) = next.value else {
                    return Ok(Some(false));
                };
                let a = next.attributes;
                if !a.writable || !a.configurable || !a.enumerable || self.immutable_view(h)? {
                    return Ok(Some(false));
                }
                self.write_indexed(h, i, value).map(Some)
            }
        }
    }

    pub fn indexed_length(&self, h: Handle) -> Result<Option<u32>, StorageError> {
        if !self.is_indexed(h)? {
            return Ok(None);
        }
        let n = self.element_count(h)?.unwrap_or(0);
        Ok(Some(u32::try_from(n).map_err(|_| StorageError::Limit)?))
    }

    pub fn immutable_view(&self, h: Handle) -> Result<bool, StorageError> {
        let Some(buffer) = self.view_buffer(h)? else {
            return Ok(false);
        };
        Ok(self.block(buffer)?.ok_or(StorageError::Kind)?.immutable())
    }

    pub fn indexed_value(&self, h: Handle, i: u32) -> Result<Option<PropertyValue>, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Err(StorageError::Kind);
        };
        self.read_layout(v, i)
    }

    // A missing element of an integer-indexed view must not fall through
    // to the prototype. ArrayBuffer and DataView retain ordinary fields.
    #[inline]
    pub(in crate::object) fn read_memory_index(
        &self,
        id: Handle,
        i: u32,
    ) -> Result<Option<PropertyValue>, StorageError> {
        match self.lookup(id).ok_or(StorageError::InvalidHandle)? {
            Payload::View(v) if v.indexed.is_some() => {
                Ok(Some(self.read_layout(v, i)?.unwrap_or(Value::Undefined)))
            }
            _ => Ok(None),
        }
    }

    #[inline]
    fn read_layout(&self, layout: &Layout, i: u32) -> Result<Option<PropertyValue>, StorageError> {
        let element = layout.indexed.ok_or(StorageError::Kind)?;
        let block = self.block(layout.buffer)?.ok_or(StorageError::Kind)?;
        Ok(layout
            .view()
            .read_bits(block, i as usize)
            .ok()
            .map(|bits| element.decode(bits)))
    }

    /// The access is revalidated after all guest conversions. One CAS loop
    /// performs the update even if a peer changes an adjacent integer.
    pub fn update_indexed(
        &mut self,
        h: Handle,
        i: u32,
        op: crate::Update,
    ) -> Result<Option<PropertyValue>, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Err(StorageError::Kind);
        };
        let layout = *v;
        let kind = layout.indexed.ok_or(StorageError::Kind)?;
        if matches!(
            kind,
            Element::Uint8Clamped | Element::Float16 | Element::Float32 | Element::Float64
        ) {
            return Err(StorageError::Kind);
        }
        let block = self.block_mut(layout.buffer)?;
        let Ok(range) = layout.view().range(block) else {
            return Ok(None);
        };
        if i as usize >= range.len() / kind.size() {
            return Ok(None);
        }
        let bits = block
            .update(range.start + i as usize * kind.size(), kind.width(), op)
            .map_err(storage)?;
        Ok(Some(kind.decode(bits)))
    }

    pub fn indexed_number(&self, h: Handle, i: u32) -> Result<Option<f64>, StorageError> {
        match self.indexed_value(h, i)? {
            Some(Value::Number(n)) => Ok(Some(n)),
            None => Ok(None),
            _ => Err(StorageError::Kind),
        }
    }

    pub fn write_indexed_number(
        &mut self,
        h: Handle,
        i: u32,
        n: f64,
    ) -> Result<bool, StorageError> {
        self.write_indexed(h, i, Value::Number(n))
    }

    /// Called after the observable conversion, including for invalid indices.
    pub fn write_indexed(
        &mut self,
        h: Handle,
        i: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Err(StorageError::Kind);
        };
        let layout = v;
        let element = layout.indexed.ok_or(StorageError::Kind)?;
        self.write_layout(*layout, element, i, element.bits(value)?)
    }

    /// Try an existing field, a guarded array append or a numeric view store.
    /// The reducer reads immutable BigInt limbs only for a matching view.
    /// Returning false requests the observable conversion or setter path.
    #[inline]
    pub fn store_index_direct(
        &mut self,
        h: Handle,
        i: u32,
        value: PropertyValue,
        reduce: impl FnOnce(&Self) -> u64,
    ) -> Result<bool, StorageError> {
        if !matches!(value, Value::Number(_)) {
            self.validate_member(value)?;
        }
        let head = self.header_mut(h)?;
        let Identity::Memory(id) = head.identity else {
            // An array cannot have an own element at or beyond its length.
            // Check the prototype chain before attempting to extend it.
            if head.fields.length().is_some_and(|l| l.value <= i) {
                return self.append_assignment(h, i, value);
            }
            return Ok(Self::replace_value(head.fields.writable_index(i), value));
        };
        let layout = match self.lookup(id).ok_or(StorageError::InvalidHandle)? {
            Payload::View(v) if v.indexed.is_some() => *v,
            _ => return self.replace_index(h, i, value),
        };
        if self
            .block(layout.buffer)?
            .ok_or(StorageError::Kind)?
            .immutable()
        {
            return Ok(false);
        }
        let element = layout.indexed.ok_or(StorageError::Kind)?;
        let bits = match value {
            Value::Number(n) if !element.bigint() => element.number_bits(n)?,
            Value::BigInt { .. } if element.bigint() => reduce(self),
            _ => return Ok(false),
        };
        // An out-of-bounds numeric store succeeds without writing.
        self.write_layout(layout, element, i, bits)?;
        Ok(true)
    }

    #[inline]
    fn write_layout(
        &mut self,
        layout: Layout,
        element: Element,
        i: u32,
        bits: u64,
    ) -> Result<bool, StorageError> {
        let bytes = bits.to_le_bytes();
        let (view, buffer) = (layout.view(), layout.buffer);
        match view.write(
            self.block_mut(buffer)?,
            i as usize,
            &bytes[..element.size()],
        ) {
            Ok(()) => Ok(true),
            Err(Error::Detached | Error::OutOfBounds) => Ok(false),
            Err(e) => Err(storage(e)),
        }
    }
}

#[cfg(test)]
mod indexed_tests {
    use super::*;
    use alloc::vec;

    fn key(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn direct_stores_observe_live_ranges_and_preserve_ordinary_fields() {
        let mut heap = Heap::new(1 << 18);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 8, Some(16)).unwrap();
        let v = heap.data_view(p, b, 0, Some(8)).unwrap();
        let h = heap.indexed_bytes(p, b, 1, Some(3)).unwrap();
        let big = heap
            .indexed_view(p, b, 0, None, Element::BigUint64)
            .unwrap();
        let number = Value::Number(298.9);
        let integer = Value::BigInt {
            negative: true,
            words: PayloadKey::Small([1, 0]),
        };
        let never = |_: &Heap| -> u64 { panic!("unexpected conversion") };
        for obj in [v, b, p] {
            assert!(!heap.store_index_direct(obj, 0, number, never).unwrap());
            heap.create_data_property(obj, key("0"), Value::Null)
                .unwrap();
            assert!(heap.store_index_direct(obj, 0, number, never).unwrap());
            assert_eq!(heap.load_index(obj, 0), Ok(Some(number)));
        }
        assert!(!heap.store_index_direct(h, 1, integer, never).unwrap());
        assert!(!heap.store_index_direct(big, 0, number, never).unwrap());
        assert!(
            !heap
                .store_index_direct(h, 1, Value::Object(p), never)
                .unwrap()
        );
        assert!(
            heap.store_index_direct(big, 0, integer, |_| u64::MAX)
                .unwrap()
        );
        assert_eq!(heap.load_index(h, 1), Ok(Some(Value::Number(255.))));
        heap.resize_buffer(b, 3).unwrap();
        assert!(heap.store_index_direct(h, 1, number, never).unwrap());
        assert_eq!(heap.load_index(h, 1), Ok(Some(Value::Undefined)));
        heap.resize_buffer(b, 8).unwrap();
        assert_eq!(heap.load_index(h, 1), Ok(Some(Value::Number(255.))));
        assert!(heap.store_index_direct(h, 1, number, never).unwrap());
        assert_eq!(heap.load_index(h, 1), Ok(Some(Value::Number(42.))));
        heap.transfer_buffer(b, p, 8, true).unwrap();
        assert!(heap.store_index_direct(h, 1, number, never).unwrap());
        assert_eq!(heap.load_index(h, 1), Ok(Some(Value::Undefined)));
        heap.collect(&[h]).unwrap();
        assert_eq!(heap.load_index(big, 0), Err(StorageError::InvalidHandle));
        assert_eq!(
            heap.store_index_direct(big, 0, integer, never),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn integer_view_bits_match_remainders_across_exponents() {
        for exponent in 0..=2047u64 {
            for sign in [0, 1u64 << 63] {
                for fraction in [0, 1, 0x123456789abcd, (1 << 52) - 1] {
                    let x = f64::from_bits(sign | (exponent << 52) | fraction);
                    for (kind, width) in [
                        (Element::Uint8, 8),
                        (Element::Int8, 8),
                        (Element::Uint16, 16),
                        (Element::Int16, 16),
                        (Element::Uint32, 32),
                        (Element::Int32, 32),
                    ] {
                        let modulus = 1u64 << width;
                        let expected = (x % modulus as f64) as i64 as u64 & (modulus - 1);
                        assert_eq!(kind.number_bits(x), Ok(expected));
                    }
                }
            }
        }
    }

    #[test]
    fn bytes_are_virtual_and_ordered_before_other_fields() {
        let mut heap = Heap::new(1 << 18);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 4, None).unwrap();
        let h = heap.indexed_bytes(p, b, 1, Some(2)).unwrap();
        let v = heap.data_view(p, b, 1, Some(2)).unwrap();
        let before = heap.used();
        assert!(
            heap.create_data_property(h, key("0"), Value::Number(-214.))
                .unwrap()
        );
        assert_eq!(heap.used(), before);
        assert_eq!(
            heap.block(b).unwrap().unwrap().bytes().unwrap(),
            &[0, 42, 0, 0]
        );
        assert_eq!(
            heap.own(h, &key("0")).unwrap(),
            Some(Data::ordinary(Value::Number(42.)))
        );
        assert!(!heap.delete(h, &key("0")).unwrap());
        for s in ["-0", "NaN", "-1", "1.5", "Infinity", "2", "4294967295"] {
            assert!(
                !heap
                    .create_data_property(h, key(s), Value::Number(9.))
                    .unwrap()
            );
            assert_eq!(heap.own(h, &key(s)).unwrap(), None);
            assert!(heap.delete(h, &key(s)).unwrap());
        }
        assert!(
            heap.create_data_property(v, key("0"), Value::Number(9.))
                .unwrap()
        );
        assert_eq!(heap.indexed_number(h, 0).unwrap(), Some(42.));
        assert!(
            heap.create_data_property(h, key("01"), Value::Number(7.))
                .unwrap()
        );
        assert_eq!(
            heap.keys(h)
                .unwrap()
                .map(|k| k.to_vec())
                .collect::<Vec<_>>(),
            vec![key("0"), key("1"), key("01")]
        );
        let mut restricted = Data::ordinary(Value::Number(99.));
        restricted.attributes.configurable = false;
        assert!(!heap.define(h, key("0"), restricted, |_, _| false).unwrap());
        assert_eq!(
            heap.field(h, 0).unwrap().unwrap().1,
            Data::ordinary(Member::Value(Value::Number(42.)))
        );
        assert_eq!(&*heap.field(h, 2).unwrap().unwrap().0, key("01"));
    }

    #[test]
    fn detached_typed_view_retains_its_owner_and_ordinary_keys() {
        let mut heap = Heap::new(1 << 18);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 4, Some(8)).unwrap();
        let h = heap.indexed_bytes(p, b, 1, None).unwrap();
        let fixed = heap.indexed_bytes(p, b, 1, Some(3)).unwrap();
        heap.create_data_property(h, key("x"), Value::Boolean(true))
            .unwrap();
        heap.resize_buffer(b, 2).unwrap();
        assert_eq!(heap.indexed_length(h), Ok(Some(1)));
        assert_eq!(heap.indexed_length(fixed), Ok(Some(0)));
        assert!(!heap.write_indexed_number(fixed, 0, 2.).unwrap());
        heap.resize_buffer(b, 6).unwrap();
        assert!(heap.write_indexed_number(h, 2, 298.9).unwrap());
        assert_eq!(heap.indexed_number(fixed, 2), Ok(Some(42.)));
        let n = heap.transfer_buffer(b, p, 4, true).unwrap();
        assert_eq!(heap.indexed_length(h), Ok(Some(0)));
        assert_eq!(heap.keys(h).unwrap().count(), 1);
        assert_eq!(heap.indexed_number(h, 2), Ok(None));
        assert!(!heap.write_indexed_number(h, 2, 0.).unwrap());
        assert_eq!(heap.block(n).unwrap().unwrap().bytes().unwrap()[3], 42);
        heap.collect(&[h]).unwrap();
        assert_eq!(heap.view_buffer(h), Ok(Some(b)));
        assert!(heap.block(b).unwrap().unwrap().detached());
    }
}
