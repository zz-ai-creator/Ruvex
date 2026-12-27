use super::{Error, Pooled, View};
use alloc::vec::Vec;

/// A read-only index for repeated positional scans. Borrows payloads in
/// place. Dropping the index releases its descriptors and permits recycling.
pub struct ReadBatch<'a>(Rows<'a>);

enum Rows<'a> {
    Bytes(Vec<&'a [u8]>),
    Words(Vec<&'a [u16]>),
    Mixed(Vec<View<'a>>),
}

fn collect<T>(items: impl ExactSizeIterator<Item = T>, budget: usize) -> Result<Vec<T>, Error> {
    let bytes = items
        .len()
        .checked_mul(size_of::<T>())
        .ok_or(Error::Limit)?;
    if bytes > budget {
        return Err(Error::Limit);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(items.len())
        .map_err(|_| Error::Allocation)?;
    rows.extend(items);
    Ok(rows)
}

impl<'a> ReadBatch<'a> {
    /// Limit requested descriptor bytes. No character data is copied.
    pub fn new(owners: &'a [Pooled<'_, '_>], budget: usize) -> Result<Self, Error> {
        let bytes =
            |v: &Pooled<'_, '_>| matches!(v.0, super::Repr::Bytes(..) | super::Repr::Latin1(_));
        let views = owners.iter().map(Pooled::view);
        Ok(Self(if owners.iter().all(bytes) {
            Rows::Bytes(collect(
                views.map(|v| match v {
                    View::Latin1(s) => s,
                    _ => unreachable!(),
                }),
                budget,
            )?)
        } else if !owners.iter().any(bytes) {
            Rows::Words(collect(
                views.map(|v| match v {
                    View::Utf16(s) => s,
                    _ => unreachable!(),
                }),
                budget,
            )?)
        } else {
            Rows::Mixed(collect(views, budget)?)
        }))
    }

    pub fn retained_bytes(&self) -> usize {
        match &self.0 {
            Rows::Bytes(v) => v.capacity() * size_of::<&[u8]>(),
            Rows::Words(v) => v.capacity() * size_of::<&[u16]>(),
            Rows::Mixed(v) => v.capacity() * size_of::<View<'_>>(),
        }
    }

    /// Visit every owner in input order, including missing positions.
    #[inline]
    pub fn fold_at<A>(
        &self,
        index: usize,
        initial: A,
        mut f: impl FnMut(A, Option<u16>) -> A,
    ) -> A {
        match &self.0 {
            Rows::Bytes(v) => v
                .iter()
                .fold(initial, |a, s| f(a, s.get(index).copied().map(u16::from))),
            Rows::Words(v) => v.iter().fold(initial, |a, s| f(a, s.get(index).copied())),
            Rows::Mixed(v) => v.iter().fold(initial, |a, s| f(a, s.get(index))),
        }
    }
}
