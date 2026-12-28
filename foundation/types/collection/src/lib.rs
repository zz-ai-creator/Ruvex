//! Insertion-ordered Map and Set storage. Separate chains for lookup and
//! iteration let a removed row be reused without changing enumeration order.
//! Iterators borrow the collection, so mutation during iteration belongs to
//! an enclosing runtime with its own cursor semantics.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use crate::{
    identity::{Domain, Error, Local, SLOTS},
    value::{Escapes, Layout, Scalar, Slot},
};
use ruvex_identity as identity;
use ruvex_memory::StdVec;
pub use ruvex_memory::{Balanced, Compact, Profile, Throughput};
use ruvex_value as value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Live entries. Each Set entry uses one column cell, each Map entry two.
    pub entries: u32,
    /// Numeric payloads that require storage outside a packed value.
    /// All keys use canonical NaNs, so only Map values can need this storage.
    pub escapes: u32,
}

/// Compare strings by their UTF-16 contents and integers by signed magnitude.
/// Distinct handles can denote equal data.
#[derive(Clone, Copy, Debug)]
pub enum Content<'d> {
    String(Local<'d>),
    BigInt { negative: bool, words: Local<'d> },
}

impl<'d> Content<'d> {
    fn from_scalar(value: Scalar<'d>) -> Result<Self, Error> {
        match value {
            Scalar::String(id) => Ok(Self::String(id)),
            Scalar::BigInt { negative, words } => Ok(Self::BigInt { negative, words }),
            _ => Err(Error::Invalid),
        }
    }
}

/// The owner checks family, owner and generation for each input reference
/// and every stored reference compared or returned. Keep contents and the
/// hash/equality rules stable for the lifetime of the collection. Equal
/// contents must hash alike. Hash collisions always require equality.
pub trait Context<'d> {
    fn validate(&self, reference: Scalar<'d>) -> Result<(), Error>;
    fn hash(&self, value: Content<'d>) -> Result<u64, Error>;
    fn equal(&self, left: Content<'d>, right: Content<'d>) -> Result<bool, Error>;
}

/// An owner for collections containing only non-reference scalars.
pub struct Primitives;

impl<'d> Context<'d> for Primitives {
    fn validate(&self, _: Scalar<'d>) -> Result<(), Error> {
        Err(Error::Invalid)
    }
    fn hash(&self, _: Content<'d>) -> Result<u64, Error> {
        Err(Error::Invalid)
    }
    fn equal(&self, _: Content<'d>, _: Content<'d>) -> Result<bool, Error> {
        Err(Error::Invalid)
    }
}

fn checked<'d>(ctx: &impl Context<'d>, value: Scalar<'d>) -> Result<Scalar<'d>, Error> {
    if value.reference().is_some() {
        ctx.validate(value)?;
    }
    Ok(value)
}

fn canonical(key: Scalar<'_>) -> Scalar<'_> {
    if let Scalar::Number(n) = key {
        if n.is_nan() {
            return Scalar::Number(f64::from_bits(0x7ff8_0000_0000_0000));
        }
        if n == 0.0 {
            return Scalar::Number(0.0);
        }
    }
    key
}

fn hash<'d>(ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<u64, Error> {
    use Scalar::*;
    let (kind, bits) = match checked(ctx, key)? {
        Undefined => (1, 0),
        Null => (2, 0),
        Bool(b) => (3, u64::from(b)),
        Number(n) => (4, n.to_bits()),
        Object(id) => (5, id.payload()),
        Symbol(id) => (6, id.payload()),
        String(_) => (7, ctx.hash(Content::from_scalar(key)?)?),
        BigInt { .. } => (8, ctx.hash(Content::from_scalar(key)?)?),
    };
    // Mix tag, exponent and owner bits into the bucket index.
    let mut x = bits ^ 0x9e3779b97f4a7c15_u64.wrapping_mul(kind);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    Ok(x ^ (x >> 31))
}

use ruvex_table::{OrderedIndex, ROW_BYTES};
// A collection has no scratch registers. Keep only its cells and
// the numeric payloads they own.
struct Cells<'d, C> {
    words: StdVec<C>,
    escapes: Escapes<'d>,
}

impl<'d, C: Slot<'d>> Cells<'d, C> {
    fn new(domain: &mut Domain<'d>, limit: u32, packed: bool) -> Result<Self, Error> {
        Ok(Self {
            words: StdVec::new(),
            escapes: Escapes::new(domain, limit, packed)?,
        })
    }

    fn retained_bytes(&self) -> usize {
        self.words.retained_bytes() + self.escapes.retained_bytes()
    }

    fn grow(&mut self, count: usize) -> Result<(), Error> {
        ruvex_memory::ensure_len(&mut self.words, count, C::EMPTY)
    }

    #[inline]
    fn get(&self, pos: usize) -> Result<Scalar<'d>, Error> {
        self.words
            .get(pos)
            .ok_or(Error::Invalid)?
            .read(&self.escapes)
    }

    #[inline]
    fn set(&mut self, pos: usize, value: Scalar<'d>) -> Result<(), Error> {
        self.words
            .get_mut(pos)
            .ok_or(Error::Invalid)?
            .put(value, &mut self.escapes)
    }

    fn refresh(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        let Some(remap) = self.escapes.rotate(domain)? else {
            return Ok(false);
        };
        for c in &mut self.words {
            c.remap_escape(&remap);
        }
        Ok(true)
    }

    fn visit_roots(&self, mut visit: impl FnMut(Scalar<'d>)) -> Result<usize, Error> {
        let mut count = 0;
        for slot in &self.words {
            if let Some((value, _)) = slot.rooted_value(&self.escapes)? {
                visit(value);
                count += 1;
            }
        }
        Ok(count)
    }
}
pub type Map<'d, L, P = Balanced> = Ordered<'d, L, true, P>;
pub type Set<'d, L, P = Balanced> = Ordered<'d, L, false, P>;

/// Shared storage for [Map] and [Set]. Indices are private to the table.
pub struct Ordered<'d, L: Layout<'d>, const PAIRS: bool, P: Profile = Balanced> {
    profile: core::marker::PhantomData<P>,
    cells: Cells<'d, L::Cell>,
    index: OrderedIndex,
    limit: usize,
}

impl<'d, L: Layout<'d>, const PAIRS: bool, P: Profile> Ordered<'d, L, PAIRS, P> {
    const STRIDE: usize = 1 + PAIRS as usize;

    pub fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        // Validate even unused budgets, then reserve an identity only for
        // collections that can actually hold a noncanonical NaN.
        if limits.escapes > SLOTS {
            return Err(Error::Limit);
        }
        let limit = usize::try_from(limits.entries).map_err(|_| Error::Limit)?;
        let escapes = if PAIRS && limit != 0 {
            limits.escapes
        } else {
            0
        };
        Ok(Self {
            profile: core::marker::PhantomData,
            cells: Cells::new(domain, escapes, L::Cell::PACKED || L::Register::PACKED)?,
            index: OrderedIndex::new(),
            limit,
        })
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn escapes(&self) -> usize {
        self.cells.escapes.len()
    }

    /// Recover retired numeric slots without changing entries or their order.
    /// See [`crate::value::Column::reclaim_escapes`] for the owner and liveness checks.
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.cells.escapes.reclaim(domain)
    }

    /// Rotate exhausted private generations without discarding live numbers.
    /// Returns false when no rotation was needed. A successful rotation
    /// consumes one owner and rewrites internal aliases in place. Failure
    /// leaves every value and reference intact.
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        self.cells.refresh(domain)
    }

    pub fn retained_bytes(&self) -> usize {
        self.cells.retained_bytes() + self.index.retained_bytes()
    }

    // Compute both vector sizes before reserving either. A large
    // budget still permits small tables. The final growth may be less than
    // a doubling when any one allocation reaches the platform byte limit.
    fn growth(rows: usize, limit: usize, max_bytes: usize) -> Result<(usize, usize), Error> {
        ruvex_memory::row_growth_for::<P, L::Cell>(
            rows,
            limit,
            max_bytes,
            ROW_BYTES,
            Self::STRIDE,
            P::choose(1, 1, 4),
        )
    }

    fn matches(
        cells: &Cells<'d, L::Cell>,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
        slot: u32,
    ) -> Result<bool, Error> {
        let old = checked(ctx, cells.get(slot as usize * Self::STRIDE)?)?;
        // Both stored and incoming keys have a single representation
        // for zero and NaN. Content keys still use the owner's comparison.
        use Scalar::*;
        let equal = match (old, key) {
            (Number(x), Number(y)) => x.to_bits() == y.to_bits(),
            (Undefined, Undefined) | (Null, Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Object(a), Object(b)) | (Symbol(a), Symbol(b)) => a == b,
            (String(_), String(_)) | (BigInt { .. }, BigInt { .. }) => {
                ctx.equal(Content::from_scalar(old)?, Content::from_scalar(key)?)?
            }
            _ => false,
        };

        Ok(equal)
    }
    fn find(
        &self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
        hash: u64,
    ) -> Result<Option<u32>, Error> {
        self.index
            .find(hash, |slot| Self::matches(&self.cells, ctx, key, slot))
    }
    pub fn has(&self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        let key = canonical(key);
        Ok(self.find(ctx, key, hash(ctx, key)?)?.is_some())
    }

    // Keep allocation, rehash and payload growth outside ordinary updates.
    #[inline(never)]
    fn grow_rows(&mut self) -> Result<(), Error> {
        let (target, cells) = Self::growth(self.index.len(), self.limit, isize::MAX as usize)?;
        self.cells.grow(
            cells.max(
                (P::choose(0, 32, 64) / size_of::<L::Cell>())
                    .min(self.limit.saturating_mul(Self::STRIDE)),
            ),
        )?;
        self.index
            .grow(target as u32)
            .map_err(|_| Error::Allocation)?;
        Ok(())
    }

    fn insert(
        &mut self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
        value: Scalar<'d>,
    ) -> Result<bool, Error> {
        let key = canonical(key);
        let hash = hash(ctx, key)?;
        if PAIRS {
            checked(ctx, value)?;
        }
        if let Some(slot) = self.find(ctx, key, hash)? {
            if PAIRS {
                self.cells.set(slot as usize * Self::STRIDE + 1, value)?;
            }
            return Ok(false);
        }

        if self.index.is_full() {
            self.grow_rows()?;
        }
        self.index
            .append(hash, |slot| {
                let base = slot as usize * Self::STRIDE;
                self.cells.set(base, key)?;
                if PAIRS && let Err(error) = self.cells.set(base + 1, value) {
                    self.cells.set(base, Scalar::Undefined)?;
                    return Err(error);
                }

                Ok::<_, Error>(())
            })?
            .ok_or(Error::Limit)?;
        Ok(true)
    }
    pub fn delete(&mut self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        let key = canonical(key);
        let hash = hash(ctx, key)?;

        self.index.remove(hash, |slot| {
            if !Self::matches(&self.cells, ctx, key, slot)? {
                return Ok(false);
            }
            for i in 0..Self::STRIDE {
                self.cells
                    .set(slot as usize * Self::STRIDE + i, Scalar::Undefined)?;
            }

            Ok(true)
        })
    }
    /// Release keys and values, retaining the allocated backing arrays.
    pub fn clear(&mut self) -> Result<(), Error> {
        // Release in physical order. The escape free list reuses the
        // last released slot first, so changing this order can change
        // which slot reaches its generation limit on the next write.

        for i in 0..self.index.extent() * Self::STRIDE {
            self.cells.set(i, Scalar::Undefined)?;
        }
        self.index.clear();
        Ok(())
    }
    fn offsets(&self) -> impl Iterator<Item = usize> + '_ {
        self.index.indices().map(|i| i * Self::STRIDE)
    }
    pub fn keys<'a>(
        &'a self,
        ctx: &'a impl Context<'d>,
    ) -> impl Iterator<Item = Result<Scalar<'d>, Error>> + 'a {
        self.offsets()
            .map(move |i| checked(ctx, self.cells.get(i)?))
    }

    /// Trace all reference-bearing cells, including duplicate handles.
    /// The owner validates each opaque reference before reclamation.
    pub fn visit_roots(&self, visit: impl FnMut(Scalar<'d>)) -> Result<usize, Error> {
        self.cells.visit_roots(visit)
    }
}

impl<'d, L: Layout<'d>, P: Profile> Ordered<'d, L, true, P> {
    /// True for a new key. An overwrite preserves the original key and order.
    pub fn set(
        &mut self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
        value: Scalar<'d>,
    ) -> Result<bool, Error> {
        self.insert(ctx, key, value)
    }

    pub fn get(
        &self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
    ) -> Result<Option<Scalar<'d>>, Error> {
        let key = canonical(key);
        self.find(ctx, key, hash(ctx, key)?)?
            .map(|slot| checked(ctx, self.cells.get(slot as usize * Self::STRIDE + 1)?))
            .transpose()
    }

    pub fn entries<'a>(
        &'a self,
        ctx: &'a impl Context<'d>,
    ) -> impl Iterator<Item = Result<(Scalar<'d>, Scalar<'d>), Error>> + 'a {
        self.offsets().map(move |i| {
            Ok((
                checked(ctx, self.cells.get(i)?)?,
                checked(ctx, self.cells.get(i + 1)?)?,
            ))
        })
    }
}

impl<'d, L: Layout<'d>, P: Profile> Ordered<'d, L, false, P> {
    /// True for a new key. Re-adding an existing key preserves its position.
    pub fn add(&mut self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        self.insert(ctx, key, Scalar::Undefined)
    }
}

/// Read-only Map session. An immutable borrow keeps the last index live.
/// Only immediate keys may bypass hashing. References always use the
/// owner's normal validation, hash and content comparison.
pub struct Reader<'a, 'd, L: Layout<'d>, P: Profile> {
    map: &'a Map<'d, L, P>,
    last: Option<u32>,
}
impl<'d, L: Layout<'d>, P: Profile> Ordered<'d, L, true, P> {
    pub fn reader(&self) -> Reader<'_, 'd, L, P> {
        Reader {
            map: self,
            last: None,
        }
    }
}
impl<'d, L: Layout<'d>, P: Profile> Reader<'_, 'd, L, P> {
    pub fn clear(&mut self) {
        self.last = None;
    }
    /// Return the value and whether this lookup skipped the hash table.
    #[inline]
    pub fn read(
        &mut self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
    ) -> Result<(Option<Scalar<'d>>, bool), Error> {
        let m = self.map;
        if key.reference().is_some() {
            return m.get(ctx, key).map(|v| (v, false));
        }
        let key = canonical(key);
        let (slot, hit) = if let Some(slot) = self.last
            && Map::<'d, L, P>::matches(&m.cells, ctx, key, slot)?
        {
            (slot, true)
        } else {
            let Some(slot) = m.find(ctx, key, hash(ctx, key)?)? else {
                return Ok((None, false));
            };
            self.last = Some(slot);
            (slot, false)
        };
        Ok((
            Some(checked(
                ctx,
                m.cells.get(slot as usize * Map::<'d, L, P>::STRIDE + 1)?,
            )?),
            hit,
        ))
    }
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    use crate::value::{Mixed, Packed, Wide};

    // Simulate the 32-bit allocation ceiling without reserving large vectors.
    const BYTES: usize = i32::MAX as usize;
    const ENTRIES: usize = u32::MAX as usize;

    #[test]
    fn both_cells_bound_the_last_wide_map_growth() {
        let last = BYTES / size_of::<Scalar>() / 2;
        assert_eq!(last, (1 << 26) - 1);
        assert_eq!(
            Map::<Wide>::growth(1 << 25, ENTRIES, BYTES),
            Ok((last, last * 2))
        );
        assert_eq!(Map::<Wide>::growth(last, ENTRIES, BYTES), Err(Error::Limit));
    }

    #[test]
    fn links_bound_packed_pairs_and_single_cells() {
        let last = BYTES / ROW_BYTES;
        assert_eq!(
            Map::<Packed>::growth(last - 1, ENTRIES, BYTES),
            Ok((last, last * 2))
        );
        assert_eq!(
            Set::<Wide>::growth(last - 1, ENTRIES, BYTES),
            Ok((last, last))
        );
        assert_eq!(
            Map::<Mixed>::growth(last, ENTRIES, BYTES),
            Err(Error::Limit)
        );
        assert_eq!(Set::<Packed>::growth(4, 5, BYTES), Ok((5, 5)));
        assert_eq!(Set::<Packed>::growth(5, 5, BYTES), Err(Error::Limit));
    }
}
