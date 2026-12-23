//! Explicit persistent roots and unwind-safe local roots. The sorted UTF-16
//! atom index is weak. Symbol identity is independent of its description.
use super::{
    Handle, Heap, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;

#[must_use = "release persistent roots explicitly or use a scoped operation"]
#[derive(Debug)]
pub struct Root(Option<Handle>);
impl Root {
    fn key(&self) -> Result<Handle, StorageError> {
        self.0.ok_or(StorageError::InvalidHandle)
    }
    pub fn same(&self, other: &Self) -> bool {
        self.0.is_some() && self.0 == other.0
    }
}

pub struct RootScope<'a> {
    heap: &'a mut Heap,
    root: Root,
}
impl RootScope<'_> {
    pub fn retain(&mut self) -> Result<Root, StorageError> {
        self.heap.retain(&self.root)
    }
    pub fn link(&mut self, child: &Root) -> Result<(), StorageError> {
        self.heap.link(&self.root, child)
    }
    pub fn child(&mut self, index: usize) -> Result<Option<Root>, StorageError> {
        self.heap.child(&self.root, index)
    }
    pub fn collect(&mut self) -> Result<super::HeapStats, StorageError> {
        self.heap.collect(&[])
    }
}

impl Drop for RootScope<'_> {
    fn drop(&mut self) {
        self.heap.release(&mut self.root).expect("scoped root");
    }
}

impl Heap {
    fn root_index(&self, root: &Root) -> Result<usize, StorageError> {
        let index = self.check(root.key()?)?;
        if self.entries[index].roots == 0 {
            return Err(StorageError::InvalidHandle);
        }
        Ok(index)
    }
    fn pin(&mut self, key: Handle) -> Result<Root, StorageError> {
        let index = self.check(key)?;
        let slot = &mut self.entries[index];
        slot.roots = slot.roots.checked_add(1).ok_or(StorageError::Limit)?;
        Ok(Root(Some(key)))
    }

    pub fn retain(&mut self, root: &Root) -> Result<Root, StorageError> {
        self.root_index(root)?;
        self.pin(root.key()?)
    }
    pub fn release(&mut self, root: &mut Root) -> Result<(), StorageError> {
        let i = self.root_index(root)?;
        self.entries[i].roots -= 1;
        root.0 = None;
        Ok(())
    }
    pub fn record(&mut self) -> Result<Root, StorageError> {
        self.publish(Payload::Record(Vec::new()), true)
            .map(|h| Root(Some(h)))
    }
    pub fn with_record<T>(
        &mut self,
        op: impl FnOnce(&mut RootScope<'_>) -> T,
    ) -> Result<T, StorageError> {
        let root = self.record()?;
        let mut guard = RootScope { heap: self, root };
        Ok(op(&mut guard))
    }
    pub fn link(&mut self, record: &Root, child: &Root) -> Result<(), StorageError> {
        let i = self.root_index(record)?;
        self.root_index(child)?;
        if !matches!(self.entries[i].payload, Some(Payload::Record(_))) {
            return Err(StorageError::Kind);
        }
        let bytes = size_of::<Handle>();
        self.preflight(bytes)?;
        self.reservation()?;
        let Some(Payload::Record(fields)) = &mut self.entries[i].payload else {
            unreachable!()
        };
        fields
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        fields.push(child.key()?);
        self.charge(bytes);
        Ok(())
    }
    pub fn child(&mut self, record: &Root, index: usize) -> Result<Option<Root>, StorageError> {
        let i = self.root_index(record)?;
        let Some(Payload::Record(fields)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        fields.get(index).copied().map(|h| self.pin(h)).transpose()
    }
    pub fn atom(&mut self, units: &[u16]) -> Result<Root, StorageError> {
        let pos = match self.atoms.binary_search_by(|h| {
            let Some(Payload::Atom(s)) = self.lookup(*h) else {
                unreachable!("live atom index")
            };
            s.as_slice().cmp(units)
        }) {
            Ok(index) => return self.pin(self.atoms[index]),
            Err(index) => index,
        };
        let charge = size_of::<Entry>()
            .checked_add(size_of::<Handle>())
            .and_then(|n| n.checked_add(size_of_val(units)))
            .ok_or(StorageError::Limit)?;
        if charge > self.available() {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        self.atoms
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        self.reservation()?;
        let mut copy = Vec::new();
        copy.try_reserve_exact(units.len())
            .map_err(|_| StorageError::Allocation)?;
        copy.extend_from_slice(units);
        let key = self.publish(Payload::Atom(copy), true)?;
        self.atoms.insert(pos, key);
        Ok(Root(Some(key)))
    }
    pub fn atom_units(&self, atom: &Root) -> Result<&[u16], StorageError> {
        let index = self.root_index(atom)?;
        match &self.entries[index].payload {
            Some(Payload::Atom(text)) => Ok(text),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn symbol(&mut self, description: Option<&Root>) -> Result<Root, StorageError> {
        if let Some(d) = description {
            self.atom_units(d)?;
        }
        self.publish(
            Payload::Symbol(description.map(Root::key).transpose()?),
            true,
        )
        .map(|h| Root(Some(h)))
    }
    pub fn description(&mut self, symbol: &Root) -> Result<Option<Root>, StorageError> {
        let index = self.root_index(symbol)?;
        let Some(Payload::Symbol(d)) = self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        d.map(|h| self.pin(h)).transpose()
    }
    pub fn weak_table(&mut self) -> Result<Root, StorageError> {
        self.publish(Payload::Ephemerons(Vec::new()), true)
            .map(|h| Root(Some(h)))
    }
    pub fn associate(
        &mut self,
        table: &Root,
        key: &Root,
        value: &Root,
    ) -> Result<(), StorageError> {
        let i = self.root_index(table)?;
        let k = self.root_index(key)?;
        self.root_index(value)?;
        if matches!(
            self.entries[k].payload,
            Some(
                Payload::Atom(_)
                    | Payload::Text(_)
                    | Payload::InlineText(..)
                    | Payload::Prefix(..)
                    | Payload::Integer(_)
            )
        ) {
            return Err(StorageError::Kind);
        }
        let pair = (key.key()?, value.key()?);
        let Some(Payload::Ephemerons(v)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        if let Some(old) = v.iter_mut().find(|x| x.0 == pair.0) {
            *old = pair;
            return Ok(());
        }
        let bytes = size_of::<(Handle, Handle)>();
        self.preflight(bytes)?;
        self.reservation()?;
        let Some(Payload::Ephemerons(v)) = &mut self.entries[i].payload else {
            unreachable!()
        };
        v.try_reserve(1).map_err(|_| StorageError::Allocation)?;
        v.push(pair);
        self.charge(bytes);
        Ok(())
    }
    pub fn associated(&mut self, table: &Root, key: &Root) -> Result<Option<Root>, StorageError> {
        let i = self.root_index(table)?;
        self.root_index(key)?;
        let key = key.key()?;
        let Some(Payload::Ephemerons(v)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let found = v.iter().find_map(|(k, v)| (*k == key).then_some(*v));
        found.map(|h| self.pin(h)).transpose()
    }
}
