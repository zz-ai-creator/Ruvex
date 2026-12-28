//! Independent numeric data-property control. Ordered pairs stay contiguous.
//! Large rows add a standard hash index. No descriptors or prototype dispatch.
use ruvex_kernel::{
    identity::{Domain, Error, Heap, Local},
    object::{Key, Limits},
    value::{CellRef, Escapes, Layout, Scalar, Slot},
};
use ruvex_sequence::StdVec;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Name<'d>(Key<'d>);
impl Hash for Name<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.handle().payload() | ((self.0.is_symbol() as u64) << 48));
    }
}

type Pair<'d, C> = Option<(Name<'d>, C)>;

struct Row<'d, C> {
    pairs: StdVec<Pair<'d, C>>,
    index: Option<HashMap<Name<'d>, usize>>,
}
impl<'d, C> Row<'d, C> {
    fn len(&self) -> usize {
        self.index.as_ref().map_or(self.pairs.len(), HashMap::len)
    }
    fn find(&self, key: Name<'d>) -> Option<usize> {
        if let Some(index) = &self.index {
            index.get(&key).copied()
        } else {
            self.pairs
                .iter()
                .position(|p| p.as_ref().is_some_and(|x| x.0 == key))
        }
    }
    fn prepare(&mut self) -> Result<(), Error> {
        // Promote once beyond two cache lines. A full, at least half-dead
        // log can compact without growing the index or changing order.
        if self.index.is_none() && self.pairs.len() >= 128 / size_of::<Pair<C>>() {
            let mut index = HashMap::new();
            index
                .try_reserve(self.pairs.len() + 1)
                .map_err(|_| Error::Allocation)?;
            for (i, (key, _)) in self.pairs.iter().flatten().enumerate() {
                index.insert(*key, i);
            }
            self.index = Some(index);
        }
        if let Some(index) = &mut self.index {
            index.try_reserve(1).map_err(|_| Error::Allocation)?;
            if self.pairs.len() == self.pairs.capacity() && index.len() <= self.pairs.len() / 2 {
                self.pairs.retain(Option::is_some);
                for (i, (key, _)) in self.pairs.iter().flatten().enumerate() {
                    *index.get_mut(key).unwrap() = i;
                }
            }
        }
        self.pairs.try_reserve(1).map_err(|_| Error::Allocation)
    }
}

struct Objects<'d, L: Layout<'d>> {
    rows: Heap<'d, Row<'d, L::Cell>>,
    escapes: Escapes<'d>,
    count: usize,
    limit: usize,
}

impl<'d, L: Layout<'d>> Objects<'d, L> {
    fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        Ok(Self {
            rows: domain.heap(limits.objects)?,
            escapes: Escapes::new(domain, limits.escapes, L::Cell::PACKED)?,
            count: 0,
            limit: limits.properties as usize,
        })
    }
    fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows.insert(Row {
            pairs: StdVec::new(),
            index: None,
        })
    }
    fn property_count(&self) -> usize {
        self.count
    }
    fn retained_bytes(&self) -> usize {
        // Capacity payload only. Hash control bytes and slack are excluded.
        self.rows.retained_bytes()
            + self.escapes.retained_bytes()
            + self
                .rows
                .iter()
                .map(|(_, r)| {
                    r.pairs.retained_bytes()
                        + r.index
                            .as_ref()
                            .map_or(0, |idx| idx.capacity() * size_of::<(Name, usize)>())
                })
                .sum::<usize>()
    }
    fn fields(&self, id: Local<'d>) -> Result<Fields<'_, 'd, L>, Error> {
        Ok(Fields {
            row: self.rows.get(id).ok_or(Error::Invalid)?,
            escapes: &self.escapes,
        })
    }
    fn keys(&self, id: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        Ok(self
            .rows
            .get(id)
            .ok_or(Error::Invalid)?
            .pairs
            .iter()
            .flatten()
            .map(|p| p.0.0))
    }
    fn set(&mut self, id: Local<'d>, key: Key<'d>, v: Scalar<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        let name = Name(key);
        if let Some(i) = row.find(name) {
            return row.pairs[i].as_mut().unwrap().1.put(v, &mut self.escapes);
        }
        if self.count == self.limit {
            return Err(Error::Limit);
        }
        row.prepare()?;
        let mut cell = L::Cell::EMPTY;
        cell.put(v, &mut self.escapes)?;
        if let Some(idx) = &mut row.index {
            idx.insert(name, row.pairs.len());
        }
        row.pairs.push_reserved(Some((name, cell)));
        self.count += 1;
        Ok(())
    }
    fn delete(&mut self, id: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        let Some(i) = row.find(Name(key)) else {
            return Ok(false);
        };
        row.pairs[i]
            .as_mut()
            .unwrap()
            .1
            .put(Scalar::Undefined, &mut self.escapes)?;
        if let Some(idx) = &mut row.index {
            idx.remove(&Name(key));
            row.pairs[i] = None;
        } else {
            row.pairs.remove(i);
        }
        self.count -= 1;
        Ok(true)
    }
}

struct Fields<'s, 'd, L: Layout<'d>> {
    row: &'s Row<'d, L::Cell>,
    escapes: &'s Escapes<'d>,
}
struct Exact<I>(I, usize);
impl<I: Iterator> Iterator for Exact<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.0.next()?;
        self.1 -= 1;
        Some(item)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.1, Some(self.1))
    }
}
impl<I: Iterator> ExactSizeIterator for Exact<I> {}
impl<'d, L: Layout<'d>> Fields<'_, 'd, L> {
    fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.row
            .find(Name(key))
            .map(|i| self.row.pairs[i].unwrap().1.read(self.escapes))
            .transpose()
    }
    fn entries(&self) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + '_ {
        Exact(
            self.row
                .pairs
                .iter()
                .flatten()
                .map(|(Name(k), v)| Ok((*k, v.read(self.escapes)?))),
            self.row.len(),
        )
    }
}

fn visit_scan<'d, L: Layout<'d>>(
    store: &mut Objects<'d, L>,
    rows: &[Local<'d>],
    atoms: &field_driver::Atoms<'d>,
    _: bool,
) -> u64 {
    use field_driver::fold;
    let mut total = 0;
    for &id in rows {
        let fields = store.fields(id).unwrap();
        let mut part = 0;
        for (Name(key), cell) in fields.row.pairs.iter().flatten() {
            let atom = field_driver::resolve_atom(*key, atoms).unwrap();
            let n = CellRef::new(cell, Some(fields.escapes))
                .number()
                .unwrap()
                .unwrap();
            part = fold(part, (n.to_bits() >> 24) + u64::from(*atom));
        }
        total = fold(total, part);
    }
    total
}
fn limits(objects: u32, properties: u32, shapes: u32, shape_keys: u32) -> Limits {
    Limits {
        objects,
        properties,
        shapes,
        shape_keys,
        escapes: 0,
    }
}

#[path = "field_driver.rs"]
mod field_driver;

use field_driver::replace_checked as replace;

fn reserve_properties<'d, L: ruvex_kernel::value::Layout<'d>>(_: &mut Objects<'d, L>, _: usize) {
    unreachable!("private dictionary option")
}

fn reserve_indices<'d, L: ruvex_kernel::value::Layout<'d>>(
    _: &mut Objects<'d, L>,
    _: &[ruvex_kernel::identity::Local<'d>],
    _: &[usize],
) {
    unreachable!("private dictionary option")
}

#[inline]
fn scan_rows<'d, L: ruvex_kernel::value::Layout<'d>, const N: usize>(
    _: &Objects<'d, L>,
    _: [ruvex_kernel::identity::Local<'d>; N],
    _: &field_driver::Atoms<'d>,
) -> [u64; N] {
    unreachable!("private dictionary option")
}

fn prepared_scan<'d, L: ruvex_kernel::value::Layout<'d>>(
    _: &mut Objects<'d, L>,
    _: &[ruvex_kernel::identity::Local<'d>],
    _: &field_driver::Atoms<'d>,
    _: Option<&str>,
    _: usize,
) -> (u64, usize) {
    unreachable!("private dictionary option")
}

fn main() -> Result<(), &'static str> {
    field_driver::run()
}
fn configure_growth<'d, L: ruvex_kernel::value::Layout<'d>>(_: &mut Objects<'d, L>, _: usize) {
    unreachable!("private dictionary option")
}

#[cfg(test)]
mod transition_tests {
    use super::*;
    use ruvex_kernel::{identity::with_domain, value::Mixed};
    use std::num::NonZeroU64;

    #[test]
    fn promotion_churn_and_full_store_keep_logical_order() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(32).unwrap();
            let keys: Vec<_> = (0..32)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            let mut table = Objects::<Mixed>::new(d, limits(1, 16, 0, 0)).unwrap();
            let id = table.create().unwrap();
            for &k in &keys[..16] {
                table.set(id, k, Scalar::Null).unwrap()
            }
            assert_eq!(
                table.set(id, keys[16], Scalar::Undefined),
                Err(Error::Limit)
            );
            let mut expected = keys[..16].to_vec();
            for i in 0..128 {
                let k = expected.remove((i * 7) % 16);
                assert!(table.delete(id, k).unwrap());
                assert!(!table.delete(id, k).unwrap());
                let next = if i % 2 == 0 { keys[16 + i % 16] } else { k };
                let next = if expected.contains(&next) { k } else { next };
                table.set(id, next, Scalar::Number(-0.)).unwrap();
                table.set(id, next, Scalar::Bool(true)).unwrap();
                expected.push(next);
                assert_eq!(table.keys(id).unwrap().collect::<Vec<_>>(), expected);
                let fields = table.fields(id).unwrap();
                assert_eq!(fields.entries().len(), 16);
                assert!(matches!(fields.get(next), Ok(Some(Scalar::Bool(true)))));
            }
        });
    }
}
