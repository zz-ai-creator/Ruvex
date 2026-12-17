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
    ][(v >> 53) as usize];
    (kind, v & POSITION)
}

impl Heap {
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
        header.parent = Prototype::Link(proto);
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
