//! UTF-16 text values use opaque execution-local keys.
use super::{
    Handle, Heap, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;

pub fn text_charge(units: usize) -> Result<usize, StorageError> {
    units
        .checked_mul(size_of::<u16>())
        .and_then(|n| n.checked_add(size_of::<Entry>()))
        .ok_or(StorageError::Limit)
}

impl Heap {
    pub fn get(&self, key: Handle) -> Option<&[u16]> {
        match self.lookup(key)? {
            Payload::Text(t) => Some(t),
            _ => None,
        }
    }
    /// The caller must exclude register aliases. A live object can retain
    /// a flat string through any number of edges, so disable reclamation
    /// until a full trace confirms there are no such objects.
    pub fn take_overwritten(&mut self, h: Handle) -> Option<Vec<u16>> {
        let i = self.check(h).ok()?;
        if self.objects != 0
            || self.entries[i].roots != 0
            || !matches!(self.entries[i].payload, Some(Payload::Text(_)))
        {
            return None;
        }
        let Some(Payload::Text(mut units)) = self.reclaim(i) else {
            unreachable!()
        };
        units.clear();
        Some(units)
    }
    pub fn buffer(&self, units: usize) -> Result<Vec<u16>, StorageError> {
        if text_charge(units)? > self.available() {
            return Err(StorageError::Limit);
        }
        let mut text = Vec::new();
        text.try_reserve_exact(units)
            .map_err(|_| StorageError::Allocation)?;
        Ok(text)
    }
    pub fn insert(&mut self, text: Vec<u16>) -> Result<Handle, StorageError> {
        self.publish(Payload::Text(text), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn charges_are_checked_before_insertion() {
        let n = text_charge(1).unwrap();
        let mut t = Heap::new(n);
        assert_eq!(t.buffer(usize::MAX), Err(StorageError::Limit));
        assert_eq!(t.insert(vec![1, 2]), Err(StorageError::Limit));
        assert_eq!(t.used(), 0);
        let h = t.insert(vec![0xd800]).unwrap();
        assert_eq!(t.used(), n);
        assert!(t.insert(vec![]).is_err());
        assert_eq!(t.get(h), Some(&[0xd800][..]));
    }
}
