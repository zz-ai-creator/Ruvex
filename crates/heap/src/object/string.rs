//! String exotic objects store one immutable text handle. Index names and
//! descriptors are virtual, and never allocate a table of character objects.
use super::*;
use crate::Attributes;
use core::ops::Deref;

#[derive(Debug)]
pub struct FieldName<'a>(Name<'a>);
#[derive(Debug)]
enum Name<'a> {
    Borrowed(&'a [u16]),
    Decimal([u16; 10], u8),
}
impl Deref for FieldName<'_> {
    type Target = [u16];
    fn deref(&self) -> &Self::Target {
        match &self.0 {
            Name::Borrowed(key) => key,
            Name::Decimal(units, at) => &units[*at as usize..],
        }
    }
}
impl PartialEq<&[u16]> for FieldName<'_> {
    fn eq(&self, other: &&[u16]) -> bool {
        &**self == *other
    }
}
impl<'a> FieldName<'a> {
    pub(super) fn borrowed(k: &'a [u16]) -> Self {
        Self(Name::Borrowed(k))
    }
    pub(super) fn index(mut n: u32) -> Self {
        let mut units = [0; 10];
        let mut at = 10;
        loop {
            at -= 1;
            units[at] = 48 + (n % 10) as u16;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        Self(Name::Decimal(units, at as u8))
    }
}

pub(super) fn character(id: Handle, i: u32) -> Data<Member> {
    Data {
        value: Member::Value(Value::String(PayloadKey::Unit(id, i))),
        attributes: Attributes {
            writable: false,
            enumerable: true,
            configurable: false,
        },
    }
}

impl Heap {
    pub fn string_data(&self, h: Handle) -> Result<Option<PayloadKey>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Text(Some(id)) => Some(PayloadKey::Dynamic(id)),
            Identity::Text(None) => Some(PayloadKey::Empty),
            _ => None,
        })
    }
    pub fn string_object(
        &mut self,
        text: Option<Handle>,
        parent: Handle,
    ) -> Result<Handle, StorageError> {
        self.header(parent)?;
        let len = if let Some(id) = text {
            let len = self.get(id).ok_or(StorageError::InvalidHandle)?.len();
            u32::try_from(len).map_err(|_| StorageError::Limit)?
        } else {
            0
        };
        let h = self.object()?;
        let head = self.header_mut(h)?;
        head.parent = Prototype::Link(parent);
        head.identity = Identity::Text(text);
        let mut key = Vec::new();
        key.try_reserve_exact(LENGTH.len())
            .map_err(|_| StorageError::Allocation)?;
        key.extend_from_slice(LENGTH);
        self.define_initial(
            h,
            key,
            Data {
                value: Value::Number(f64::from(len)),
                attributes: Attributes {
                    writable: false,
                    enumerable: false,
                    configurable: false,
                },
            },
        )?;
        Ok(h)
    }

    #[inline]
    pub(super) fn character_at(&self, head: &Header, key: &[u16]) -> Option<Data<Member>> {
        match head.identity {
            Identity::Text(Some(id)) => self.text_index(id, key),
            _ => None,
        }
    }

    // Keep decimal parsing and text lookup out of ordinary object operations.
    #[inline(never)]
    fn text_index(&self, id: Handle, key: &[u16]) -> Option<Data<Member>> {
        let i = ruvex_object::array_index(key)?;
        (self.get(id)?.len() > i as usize).then(|| character(id, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_views_do_not_grow_the_register_or_expand_the_text() {
        assert!(size_of::<PropertyValue>() <= 24);
        let mut heap = Heap::new(1 << 18);
        let parent = heap.object().unwrap();
        let text = heap.insert(alloc::vec![0xd800;64000]).unwrap();
        let before = heap.used();
        let h = heap.string_object(Some(text), parent).unwrap();
        assert!(heap.used() - before < 1024);
        let (name, unit) = heap.field(h, 63999).unwrap().unwrap();
        assert_eq!(&*name, &[54, 51, 57, 57, 57]);
        assert_eq!(unit, character(text, 63999));
        assert_eq!(heap.keys(h).unwrap().count(), 64001);
        let key = &[48];
        assert!(!heap.delete(h, key).unwrap());
        assert!(heap.member(h, &[48, 48]).unwrap().is_none());
        assert_eq!(heap.collect(&[h]).unwrap().live_entries, 3);
        let first = Value::String(PayloadKey::Unit(text, 0));
        heap.define_initial(parent, alloc::vec![49], Data::ordinary(first))
            .unwrap();
        assert_eq!(heap.collect(&[parent]).unwrap().live_entries, 2);
        assert_eq!(heap.get(text).unwrap()[0], 0xd800);
        assert!(
            heap.validate_member(Value::String(PayloadKey::Unit(text, 64000)))
                .is_err()
        );
        assert_eq!(heap.collect(&[]).unwrap().live_entries, 0);
    }
}
