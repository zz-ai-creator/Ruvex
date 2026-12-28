//! Only immutable own data layouts can issue these positions.
use super::feedback::{Access, Feedback};
use super::{Error, Key, Layout, Local, Objects, PhantomData, Record, Scalar, Shape};

/// A position is a shape ordinal, never an index into another object's values.
/// The owner and shape numbers are never recycled in their domain.
#[derive(Default)]
pub struct Site<'d, const W: usize = 1>(Feedback<(Shape<'d>, Key<'d>), W>);

impl<const W: usize> Site<'_, W> {
    pub fn clear(&mut self) {
        self.0.clear()
    }
}

impl<'d, L: Layout<'d>> Objects<'d, L> {
    #[inline]
    fn guarded_slot<const W: usize>(
        &self,
        row: &Record,
        key: Key<'d>,
        site: &mut Site<'d, W>,
    ) -> Option<Access<usize>> {
        let guard = (
            Shape {
                owner: self.owner,
                id: row.shape,
                domain: PhantomData,
            },
            key,
        );
        let cached = site.0.probe(guard);
        let pos = match cached {
            Some(p) => p,
            None => {
                let layout = &self.layouts.shapes[row.shape as usize];
                let p = self.layouts.paths[layout.path as usize]
                    .find_prefix(key, layout.len as usize)? as u32;
                site.0.record_miss(guard, p);
                p
            }
        };
        Some(Access {
            value: row.slots[pos as usize] as usize,
            hit: cached.is_some(),
        })
    }

    /// Check the receiver generation even on hits. A missing key is never cached.
    #[inline]
    pub fn read_site<const W: usize>(
        &self,
        id: Local<'d>,
        key: Key<'d>,
        site: &mut Site<'d, W>,
    ) -> Result<Access<Option<Scalar<'d>>>, Error> {
        let Some(slot) = self.guarded_slot(self.record(id)?, key, site) else {
            return Ok(Access {
                value: None,
                hit: false,
            });
        };
        Ok(Access {
            value: Some(self.values.get(slot.value)?),
            hit: slot.hit,
        })
    }

    /// Additions go through the ordinary transition and reservation path.
    /// Existing slots always use the column's checked value replacement.
    #[inline]
    pub fn write_site<const W: usize>(
        &mut self,
        id: Local<'d>,
        key: Key<'d>,
        value: Scalar<'d>,
        site: &mut Site<'d, W>,
    ) -> Result<bool, Error> {
        if let Some(slot) = self.guarded_slot(self.record(id)?, key, site) {
            self.values.set(slot.value, value)?;
            Ok(slot.hit)
        } else {
            self.set(id, key, value)?;
            Ok(false)
        }
    }
}
