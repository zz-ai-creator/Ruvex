//! The private cursor holds the iterated object strongly until exhaustion.
//! Seven bytes cover every integer in the ToLength range without aligning
//! each object header to u64.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Iteration {
    Keys,
    Values,
    Entries,
    Text,
    Wrapped,
    Helper,
    Map,
    Set,
}

// Three high bits are spare above the largest safe integer. Keep the
// kind there so ordinary objects still fit the original header size.
const POSITION: u64 = (1 << 53) - 1;
type Cursor = (Iteration, Option<Handle>, u64);

fn pack(kind: Iteration, n: u64) -> [u8; 7] {
    let mut b = [0; 7];
    b.copy_from_slice(&(n | ((kind as u64) << 53)).to_le_bytes()[..7]);
    b
}
fn unpack(b: [u8; 7]) -> (Iteration, u64) {
    let mut raw = [0; 8];
    raw[..7].copy_from_slice(&b);
    let v = u64::from_le_bytes(raw);
    let kind = [
        Iteration::Keys,
        Iteration::Values,
        Iteration::Entries,
        Iteration::Text,
        Iteration::Wrapped,
        Iteration::Helper,
        Iteration::Map,
        Iteration::Set,
    ][(v >> 53) as usize];
    (kind, v & POSITION)
}

impl Heap {
    /// Advance only when neither length nor element access can call guest code.
    /// Commit the cursor after allocation so a collection retry is safe.
    pub fn try_array_iterator_step(&mut self, it: Handle) -> Result<Option<Handle>, StorageError> {
        let Some((kind @ (Iteration::Keys | Iteration::Values), owner, index)) =
            self.iterator_state(it)?
        else {
            return Ok(None);
        };
        if let Some(owner) = owner {
            let Some(length) = self.length(owner)? else {
                return Ok(None);
            };
            if index < u64::from(length.value) {
                let value = if kind == Iteration::Keys {
                    Value::Number(index as f64)
                } else if let Some(value) = self.direct_index(owner, index as u32)? {
                    value
                } else {
                    return Ok(None);
                };
                let result = self.iterator_result(value, false)?;
                self.advance_iterator(it, Some(index + 1))?;
                return Ok(Some(result));
            }
        }
        let result = self.iterator_result(Value::Undefined, true)?;
        if owner.is_some() {
            self.advance_iterator(it, None)?;
        }
        Ok(Some(result))
    }

    /// Create a fresh, ordinary iterator result with the specified key order.
    /// Complete both fields before publication and never share a mutable result.
    pub fn iterator_result(
        &mut self,
        value: PropertyValue,
        done: bool,
    ) -> Result<Handle, StorageError> {
        self.validate_member(value)?;
        let keys: [&[u16]; 2] = [&b"value".map(u16::from), &b"done".map(u16::from)];
        let mut bytes = size_of::<Entry>() + size_of::<Header>();
        for key in keys {
            bytes += Properties::<Member>::field_cost(key).ok_or(StorageError::Limit)?;
        }
        // No partial result escapes into the arena if either field fails.
        self.preflight(bytes)?;
        let mut object = self.prepare_object(Properties::default())?;
        let fields = &mut object.0[0].fields;
        self.reservation()?;
        self.reservation()?;
        if cfg!(feature = "disable-iterator-result") {
            for (key, item) in keys.into_iter().zip([value, Value::Boolean(done)]) {
                if !fields.define_checked(
                    key,
                    Data::ordinary(Member::Value(item)),
                    |_, _| false,
                    |_| Ok::<_, StorageError>(()),
                )? {
                    return Err(StorageError::Kind);
                }
            }
        } else {
            *fields = core::mem::take(fields)
                .into_iterator_result(Member::Value(value), Member::Value(Value::Boolean(done)))?;
        }
        self.publish(Payload::Object(object), false)
    }

    /// This iterator stores a matcher record, not a numeric collection cursor.
    pub fn regexp_iterator(
        &mut self,
        record: Handle,
        proto: Handle,
    ) -> Result<Handle, StorageError> {
        self.header(record)?;
        self.header(proto)?;
        let h = self.object()?;
        let header = self.header_mut(h)?;
        header.set_parent(h, Prototype::Link(proto))?;
        header.identity = Identity::RegExpIterator(record);
        Ok(h)
    }
    pub fn regexp_iteration(&self, h: Handle) -> Result<Option<Option<Handle>>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::RegExpIterator(record) => Some(Some(record)),
            Identity::RegExpIteratorDone => Some(None),
            _ => None,
        })
    }
    pub fn finish_regexp_iteration(&mut self, h: Handle) -> Result<(), StorageError> {
        if self.regexp_iteration(h)?.is_none() {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::RegExpIteratorDone;
        Ok(())
    }

    pub fn iterator(
        &mut self,
        owner: Handle,
        proto: Handle,
        kind: Iteration,
    ) -> Result<Handle, StorageError> {
        self.header(owner)?;
        self.header(proto)?;
        let h = self.object()?;
        let header = self.header_mut(h)?;
        header.set_parent(h, Prototype::Link(proto))?;
        header.identity = Identity::Iterating(owner.index, owner.generation, pack(kind, 0));
        Ok(h)
    }
    pub fn iterator_state(&self, h: Handle) -> Result<Option<Cursor>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Iterating(index, generation, b) => {
                let owner = Handle {
                    owner: self.owner,
                    index,
                    generation,
                };
                let (kind, index) = unpack(b);
                Some((kind, Some(owner), index))
            }
            Identity::Exhausted(kind) => Some((kind, None, 0)),
            _ => None,
        })
    }
    pub fn advance_iterator(
        &mut self,
        h: Handle,
        position: Option<u64>,
    ) -> Result<(), StorageError> {
        let head = self.header_mut(h)?;
        let Identity::Iterating(_, _, ref mut cursor) = head.identity else {
            return Err(StorageError::Kind);
        };
        let (kind, _) = unpack(*cursor);
        if let Some(n) = position {
            if n >= 1 << 53 {
                return Err(StorageError::Limit);
            }
            *cursor = pack(kind, n);
        } else {
            head.identity = Identity::Exhausted(kind)
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iterator_result_is_atomic_at_each_reservation_and_quota_boundary() {
        let mut control = Heap::new(8192);
        let value = Value::Number(42.);
        control.iterator_result(value, false).unwrap();
        let cost = control.used();
        let mut short = Heap::new(cost - 1);
        assert_eq!(
            short.iterator_result(value, false),
            Err(StorageError::Limit)
        );
        assert_eq!(short.used(), 0);
        for reservation in 0..4 {
            let mut heap = Heap::new(cost);
            heap.fail_at = Some(reservation);
            assert_eq!(
                heap.iterator_result(value, false),
                Err(StorageError::Allocation)
            );
            assert_eq!(heap.used(), 0);
            heap.fail_at = None;
            let result = heap.iterator_result(value, true).unwrap();
            assert_eq!(heap.used(), cost);
            assert_eq!(heap.collect(&[result]).unwrap().live_entries, 1);
        }
    }

    #[test]
    fn regexp_cursor_keeps_its_brand_after_releasing_the_matcher() {
        let mut heap = Heap::new(8192);
        let record = heap.object().unwrap();
        let proto = heap.object().unwrap();
        let it = heap.regexp_iterator(record, proto).unwrap();
        assert_eq!(heap.collect(&[it]).unwrap().live_entries, 3);
        assert_eq!(heap.regexp_iteration(it).unwrap(), Some(Some(record)));
        assert_eq!(heap.iterator_state(it).unwrap(), None);
        assert_eq!(heap.regexp_iteration(proto).unwrap(), None);
        assert_eq!(heap.finish_regexp_iteration(proto), Err(StorageError::Kind));
        heap.finish_regexp_iteration(it).unwrap();
        assert_eq!(heap.collect(&[it]).unwrap().live_entries, 2);
        assert_eq!(heap.regexp_iteration(it).unwrap(), Some(None));
        assert_eq!(
            heap.regexp_iterator(record, proto),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn cursor_preserves_safe_integers_and_drops_owner_at_exhaustion() {
        for kind in [
            Iteration::Keys,
            Iteration::Values,
            Iteration::Entries,
            Iteration::Text,
            Iteration::Wrapped,
            Iteration::Helper,
        ] {
            let mut heap = Heap::new(8192);
            let owner = heap.object().unwrap();
            let proto = heap.object().unwrap();
            let it = heap.iterator(owner, proto, kind).unwrap();
            for i in [0, u32::MAX as u64 + 1, POSITION] {
                heap.advance_iterator(it, Some(i)).unwrap();
                assert_eq!(heap.collect(&[it]).unwrap().live_entries, 3);
                assert_eq!(
                    heap.iterator_state(it).unwrap(),
                    Some((kind, Some(owner), i))
                );
            }
            assert_eq!(
                heap.advance_iterator(it, Some(POSITION + 1)),
                Err(StorageError::Limit)
            );
            assert_eq!(
                heap.iterator_state(it).unwrap(),
                Some((kind, Some(owner), POSITION))
            );
            heap.advance_iterator(it, None).unwrap();
            assert_eq!(heap.collect(&[it]).unwrap().live_entries, 2);
            assert_eq!(heap.iterator_state(it).unwrap(), Some((kind, None, 0)));
            assert_eq!(
                heap.iterator(owner, proto, kind),
                Err(StorageError::InvalidHandle)
            );
        }
    }
}
