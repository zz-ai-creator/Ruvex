//! Internal storage for owners able to rewrite their complete set of handles.
//! No exports, imports or conversion to or from an ordinary heap.
use crate::{Domain, Error, Heap, Local};
pub struct RotatingHeap<'d, T>(Heap<'d, T>);
impl<'d, T> RotatingHeap<'d, T> {
    pub fn new(domain: &mut Domain<'d>, limit: u32) -> Result<Self, Error> {
        domain.heap(limit).map(Self)
    }
    pub fn rotate(
        &mut self,
        domain: &mut Domain<'d>,
    ) -> Result<Option<impl Fn(Local<'d>) -> Local<'d> + use<'d, T>>, Error> {
        self.0.rotate_private(domain)
    }
    pub fn retired(&self) -> u32 {
        self.0.retired()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn retained_bytes(&self) -> usize {
        self.0.retained_bytes()
    }
    pub fn rekey_empty(&mut self, d: &mut Domain<'d>) -> Result<(), Error> {
        self.0.rekey_empty(d)
    }
    pub fn get(&self, key: Local<'d>) -> Option<&T> {
        self.0.get(key)
    }
    pub fn get_mut(&mut self, key: Local<'d>) -> Option<&mut T> {
        self.0.get_mut(key)
    }
    pub fn insert(&mut self, value: T) -> Result<Local<'d>, Error> {
        self.0.insert(value)
    }
    pub fn renew(&mut self, key: Local<'d>, value: T) -> Result<Local<'d>, Error> {
        self.0.renew(key, value)
    }
    pub fn remove(&mut self, key: Local<'d>) -> Option<T> {
        self.0.remove(key)
    }
}
