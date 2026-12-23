//! Optional offset directory for named records. Enumeration
//! and descriptor storage stay in the original vector.
use super::{Field, TryReserveError, Vec};

pub(super) const THRESHOLD: usize = 48;

pub(crate) struct Directory<V> {
    pub(super) fields: Vec<Field<V>>,
    slots: Vec<u16>,
}

fn hash(key: &[u16]) -> usize {
    let mut h = key.len() as u32;
    for &unit in key {
        h = (h ^ u32::from(unit)).wrapping_mul(0x01000193);
    }
    (h ^ (h >> 16)) as usize
}

impl<V> Directory<V> {
    // A fallibly allocated single element keeps small records unchanged.
    pub(super) fn promote(fields: &mut Vec<Field<V>>) -> Option<Vec<Self>> {
        if fields
            .iter()
            .any(|f| f.key.index().is_some() || f.key.text().is_none())
        {
            return None;
        }
        let mut owner = Vec::new();
        owner.try_reserve_exact(1).ok()?;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(THRESHOLD.next_power_of_two() * 2)
            .ok()?;
        slots.resize(THRESHOLD.next_power_of_two() * 2, 0);
        let mut d = Self {
            fields: core::mem::take(fields),
            slots,
        };
        d.rebuild();
        owner.push(d);
        Some(owner)
    }

    pub(super) fn capacity_bytes(&self) -> usize {
        size_of::<Self>()
            + self.fields.capacity() * size_of::<Field<V>>()
            + self.slots.capacity() * size_of::<u16>()
    }

    pub(crate) fn position(&self, key: &[u16]) -> Option<usize> {
        let mask = self.slots.len() - 1;
        let mut at = hash(key) & mask;
        loop {
            let i = usize::from(self.slots[at]).checked_sub(1)?;
            if self.fields[i].key.matches(key) {
                return Some(i);
            }
            at = (at + 1) & mask;
        }
    }

    fn record(&mut self, i: usize) {
        let mask = self.slots.len() - 1;
        let mut at = hash(self.fields[i].key.text().expect("named field")) & mask;
        while self.slots[at] != 0 {
            at = (at + 1) & mask;
        }
        self.slots[at] = (i + 1) as u16;
    }

    fn rebuild(&mut self) {
        for i in 0..self.fields.len() {
            self.record(i);
        }
    }

    /// Close the probe cluster without tombstones. Move an entry only if
    /// the gap lies on its path from home, including across the wrap point.
    pub(super) fn remove(&mut self, index: usize) -> Field<V> {
        let mask = self.slots.len() - 1;
        let id = (index + 1) as u16;
        let mut gap = hash(self.fields[index].key.text().expect("named field")) & mask;
        while self.slots[gap] != id {
            gap = (gap + 1) & mask;
        }
        let mut at = (gap + 1) & mask;
        while let Some(i) = usize::from(self.slots[at]).checked_sub(1) {
            let home = hash(self.fields[i].key.text().expect("named field")) & mask;
            if (gap.wrapping_sub(home) & mask) < (at.wrapping_sub(home) & mask) {
                self.slots[gap] = self.slots[at];
                gap = at;
            }
            at = (at + 1) & mask;
        }
        self.slots[gap] = 0;
        let field = self.fields.remove(index);
        // Only a middle deletion changes the insertion-order offsets.
        if index < self.fields.len() {
            for slot in &mut self.slots {
                *slot -= u16::from(*slot > id);
            }
        }
        field
    }

    pub(super) fn prepare_append(&mut self) -> Result<bool, TryReserveError> {
        if self.fields.len() >= u16::MAX as usize {
            return Ok(false);
        }
        self.fields.try_reserve(1)?;
        if self.fields.len() * 3 >= self.slots.len() * 2 {
            let n = self.slots.len();
            if self.slots.try_reserve_exact(n).is_err() {
                return Ok(false);
            }
            self.slots.fill(0);
            self.slots.resize(2 * n, 0);
            self.rebuild();
        }
        Ok(true)
    }

    pub(super) fn append(&mut self, field: Field<V>) {
        self.fields.push(field);
        self.record(self.fields.len() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Data, Entries, Properties};

    #[test]
    fn deletion_closes_wrapped_clusters_and_keeps_enumeration_order() {
        let mut table = Properties::default();
        let mut names = Vec::new();
        for unit in 0..=u16::MAX {
            let key = alloc::vec![0xd800, unit, 0];
            if hash(&key) & 127 == 126 {
                assert!(
                    table
                        .define(key.clone(), Data::ordinary(unit), |_, _| false)
                        .unwrap()
                );
                names.push(key);
                if names.len() == 64 {
                    break;
                }
            }
        }
        assert_eq!(names.len(), 64);
        let charge = table.bytes();
        let capacity = table.field_capacity_bytes();
        for round in 0..128 {
            let at = [0, 63, 1, 31, 62, 3][round % 6];
            let key = names.remove(at);
            assert!(table.delete(&key));
            assert_eq!(table.position(&key), None);
            assert!(matches!(table.entries, Entries::Indexed(..)));
            assert_eq!(table.field_capacity_bytes(), capacity);
            for (i, name) in names.iter().enumerate() {
                assert_eq!(table.position(name), Some(i));
                assert_eq!(table.field(i).unwrap().0, name.as_slice());
                assert_eq!(table.get(name).unwrap().value, name[1]);
            }
            assert!(
                table
                    .define(key.clone(), Data::ordinary(key[1]), |_, _| false)
                    .unwrap()
            );
            names.push(key);
            assert_eq!(table.bytes(), charge);
        }
        while names.len() > THRESHOLD / 2 {
            assert!(table.delete(&names.remove(0)));
        }
        assert!(matches!(table.entries, Entries::Indexed(..)));
        assert!(table.delete(&names.remove(0)));
        assert!(matches!(table.entries, Entries::Full(..)));
        for (i, name) in names.iter().enumerate() {
            assert_eq!(table.position(name), Some(i));
        }
    }
}
