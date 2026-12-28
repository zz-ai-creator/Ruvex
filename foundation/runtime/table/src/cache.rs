use crate::GrowError;
use ruvex_memory::StdVec;
struct Entry<K, V> {
    key: K,
    epoch: u64,
    value: V,
}
/// Direct-mapped cache. Supply a stable hash for each key. Always compare
/// full keys, including any owner domain. Clear before reusing an epoch.
/// Expired entries remain owned until replacement, invalidation or clear.
pub struct Cache<K, V> {
    entries: StdVec<Option<Entry<K, V>>>,
}
impl<K: Eq, V> Cache<K, V> {
    pub fn new(slots: usize) -> Result<Self, GrowError> {
        if !slots.is_power_of_two() {
            return Err(GrowError::Invalid);
        }
        let mut entries = StdVec::new();
        entries
            .try_reserve_exact(slots)
            .map_err(|_| GrowError::Allocation)?;
        entries.resize_with_reserved(slots, || None);
        Ok(Self { entries })
    }
    fn slot(&self, hash: u64) -> usize {
        hash as usize & (self.entries.len() - 1)
    }
    pub fn get(&self, hash: u64, key: &K, epoch: u64) -> Option<&V> {
        let e = self.entries[self.slot(hash)].as_ref()?;
        (e.epoch == epoch && e.key == *key).then_some(&e.value)
    }
    pub fn insert(&mut self, hash: u64, key: K, epoch: u64, value: V) -> Option<V> {
        let i = self.slot(hash);
        self.entries[i]
            .replace(Entry { key, epoch, value })
            .map(|old| old.value)
    }
    pub fn invalidate(&mut self, hash: u64, key: &K) -> Option<V> {
        let i = self.slot(hash);
        self.entries[i]
            .take_if(|e| e.key == *key)
            .map(|old| old.value)
    }
    pub fn clear(&mut self) {
        self.entries.fill_with(|| None)
    }
}
