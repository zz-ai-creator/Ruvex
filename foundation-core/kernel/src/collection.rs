//! Insertion-ordered Map and Set storage. Separate chains for lookup and
//! iteration let a removed row be reused without changing enumeration order.
//! Iterators borrow the collection, so mutation during iteration belongs to
//! an enclosing runtime with its own cursor semantics.
use crate::{
    identity::{Domain, Error, Local, SLOTS},
    value::{Escapes, Layout, Scalar, Slot},
};
use alloc::vec::Vec;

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

// The entry budget fits u32. Multiply-high also handles partial
// final capacities without rounding the caller's limit.
#[inline]
fn bucket(hash: u32, count: usize) -> usize {
    debug_assert!(count != 0 && u32::try_from(count).is_ok());
    ((u64::from(hash) * count as u64) >> 32) as usize
}

const END: u32 = u32::MAX;

// Row i holds the head of bucket i independently of its entry.
// A vacant row may still anchor a nonempty bucket.
#[derive(Clone, Copy)]
struct Link {
    head: u32,
    hash: u64,
    // Hash bucket successor while occupied, free list successor otherwise.
    chain: u32,
    previous: u32,
    next: u32,
}

impl Link {
    const EMPTY: Self = Self {
        head: END,
        hash: u64::MAX,
        chain: END,
        previous: END,
        next: END,
    };
}

const _: () = assert!(size_of::<Link>() == 24);

// A collection has no scratch registers. Keep only its cells and
// the numeric payloads they own.
struct Cells<'d, C> {
    words: Vec<C>,
    escapes: Escapes<'d>,
}

impl<'d, C: Slot<'d>> Cells<'d, C> {
    fn new(domain: &mut Domain<'d>, limit: u32, packed: bool) -> Result<Self, Error> {
        Ok(Self {
            words: Vec::new(),
            escapes: Escapes::new(domain, limit, packed)?,
        })
    }

    fn retained_bytes(&self) -> usize {
        self.words.capacity() * size_of::<C>() + self.escapes.retained_bytes()
    }

    fn grow(&mut self, count: usize) -> Result<(), Error> {
        if count > self.words.len() {
            self.words
                .try_reserve_exact(count - self.words.len())
                .map_err(|_| Error::Allocation)?;
            self.words.resize(count, C::EMPTY);
        }
        Ok(())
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
pub type Map<'d, L> = Ordered<'d, L, true>;
pub type Set<'d, L> = Ordered<'d, L, false>;

/// Shared storage for [Map] and [Set]. Indices are private to the table.
pub struct Ordered<'d, L: Layout<'d>, const PAIRS: bool> {
    cells: Cells<'d, L::Cell>,
    // One initialized row per bucket, including unused positions.
    links: Vec<Link>,
    limit: usize,
    len: usize,
    free: u32,
    first: u32,
    last: u32,
    // Lower bound on the initial run whose insertion positions match
    // their row numbers. Reusing the last free row does not prove order.
    prefix: u32,
}

impl<'d, L: Layout<'d>, const PAIRS: bool> Ordered<'d, L, PAIRS> {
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
            cells: Cells::new(domain, escapes, L::Cell::PACKED || L::Register::PACKED)?,
            links: Vec::new(),
            limit,
            len: 0,
            free: END,
            first: END,
            last: END,
            prefix: 0,
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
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
        self.cells.retained_bytes() + self.links.capacity() * size_of::<Link>()
    }

    // Compute both vector sizes before reserving either. A large
    // budget still permits small tables. The final growth may be less than
    // a doubling when any one allocation reaches the platform byte limit.
    fn growth(rows: usize, limit: usize, max_bytes: usize) -> Result<(usize, usize), Error> {
        let ceiling = limit
            .min(max_bytes / size_of::<Link>())
            .min(max_bytes / size_of::<L::Cell>() / Self::STRIDE);
        if rows >= ceiling {
            return Err(Error::Limit);
        }
        let target = rows.saturating_mul(2).max(1).min(ceiling);
        let cells = target.checked_mul(Self::STRIDE).ok_or(Error::Limit)?;
        Ok((target, cells))
    }

    fn vacant(&mut self) -> Result<u32, Error> {
        if self.free != END {
            return Ok(self.free);
        }
        // With no free list the live rows are exactly 0..len, even
        // when their iteration order has changed.
        let n = self.len;
        if n == self.links.len() {
            let (target, cells) = Self::growth(n, self.limit, isize::MAX as usize)?;
            self.links
                .try_reserve_exact(target - n)
                .map_err(|_| Error::Allocation)?;
            self.cells.grow(
                cells.max((32 / size_of::<L::Cell>()).min(self.limit.saturating_mul(Self::STRIDE))),
            )?;
            // Only rebuild after all fallible growth is complete.
            for row in &mut self.links {
                row.head = END;
            }
            self.links.resize(target, Link::EMPTY);
            for slot in 0..n {
                let index = bucket(self.links[slot].hash as u32, target);
                self.links[slot].chain = self.links[index].head;
                self.links[index].head = slot as u32;
            }
        }
        Ok(n as u32)
    }

    // Return the matching row and its predecessor in the bucket chain.
    fn find(
        &self,
        ctx: &impl Context<'d>,
        key: Scalar<'d>,
        hash: u64,
    ) -> Result<Option<(u32, u32)>, Error> {
        if self.is_empty() {
            return Ok(None);
        }
        let mut slot = self.links[bucket(hash as u32, self.links.len())].head;
        let mut previous = END;
        while slot != END {
            let link = &self.links[slot as usize];
            if link.hash == hash {
                let old = checked(ctx, self.cells.get(slot as usize * Self::STRIDE)?)?;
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
                if equal {
                    return Ok(Some((slot, previous)));
                }
            }
            previous = slot;
            slot = link.chain;
        }
        Ok(None)
    }

    pub fn has(&self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        let key = canonical(key);
        Ok(self.find(ctx, key, hash(ctx, key)?)?.is_some())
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
        if let Some((slot, _)) = self.find(ctx, key, hash)? {
            if PAIRS {
                self.cells.set(slot as usize * Self::STRIDE + 1, value)?;
            }
            return Ok(false);
        }
        let slot = self.vacant()?;
        let base = slot as usize * Self::STRIDE;
        self.cells.set(base, key)?;
        if PAIRS && let Err(error) = self.cells.set(base + 1, value) {
            self.cells.set(base, Scalar::Undefined)?;
            return Err(error);
        }
        // No links are published until all required cells are committed.
        let bucket = bucket(hash as u32, self.links.len());
        // Read the old head before publishing: the row may itself own
        // this bucket or the head of a completely unrelated chain.
        let head = self.links[bucket].head;
        let row = &mut self.links[slot as usize];
        if self.free != END {
            self.free = row.chain;
        }
        row.hash = hash;
        row.chain = head;
        row.previous = self.last;
        row.next = END;
        self.links[bucket].head = slot;
        if self.last == END {
            self.first = slot;
        } else {
            self.links[self.last as usize].next = slot;
        }
        self.last = slot;
        if self.len == self.prefix as usize && slot == self.prefix {
            self.prefix += 1;
        }
        self.len += 1;
        Ok(true)
    }

    pub fn delete(&mut self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        let key = canonical(key);
        let hash = hash(ctx, key)?;
        let Some((slot, predecessor)) = self.find(ctx, key, hash)? else {
            return Ok(false);
        };
        for i in 0..Self::STRIDE {
            self.cells
                .set(slot as usize * Self::STRIDE + i, Scalar::Undefined)?;
        }
        let Link {
            chain,
            previous,
            next,
            ..
        } = self.links[slot as usize];
        if predecessor == END {
            let bucket = bucket(hash as u32, self.links.len());
            self.links[bucket].head = chain;
        } else {
            self.links[predecessor as usize].chain = chain;
        }
        if previous == END {
            self.first = next;
        } else {
            self.links[previous as usize].next = next;
        }
        if next == END {
            self.last = previous;
        } else {
            self.links[next as usize].previous = previous;
        }
        self.links[slot as usize].chain = self.free;
        self.free = slot;
        // All earlier prefix positions remain valid. Later positions
        // may shift even when the next insertion reuses this same row.
        self.prefix = self.prefix.min(slot);
        self.len -= 1;
        Ok(true)
    }

    /// Release keys and values, retaining the allocated backing arrays.
    pub fn clear(&mut self) -> Result<(), Error> {
        // Release in physical order. The escape free list reuses the
        // last released slot first, so changing this order can change
        // which slot reaches its generation limit on the next write.
        let rows = if self.free == END {
            self.len
        } else {
            self.links.len()
        };
        for i in 0..rows * Self::STRIDE {
            self.cells.set(i, Scalar::Undefined)?;
        }
        for row in &mut self.links {
            row.head = END;
        }
        self.first = END;
        self.last = END;
        self.free = END;
        self.prefix = 0;
        self.len = 0;
        Ok(())
    }

    fn offsets(&self) -> impl Iterator<Item = usize> + '_ {
        let n = self.prefix as usize;
        let mut slot = if n == self.len {
            END
        } else if n == 0 {
            self.first
        } else {
            self.links[n - 1].next
        };
        (0..n)
            .map(|i| i * Self::STRIDE)
            .chain(core::iter::from_fn(move || {
                if slot == END {
                    return None;
                }
                let index = slot as usize;
                slot = self.links[index].next;
                Some(index * Self::STRIDE)
            }))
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

impl<'d, L: Layout<'d>> Ordered<'d, L, true> {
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
            .map(|(slot, _)| checked(ctx, self.cells.get(slot as usize * Self::STRIDE + 1)?))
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

impl<'d, L: Layout<'d>> Ordered<'d, L, false> {
    /// True for a new key. Re-adding an existing key preserves its position.
    pub fn add(&mut self, ctx: &impl Context<'d>, key: Scalar<'d>) -> Result<bool, Error> {
        self.insert(ctx, key, Scalar::Undefined)
    }
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    use crate::value::{Mixed, Packed, Wide};

    #[test]
    fn bucket_endpoints_cover_arbitrary_entry_budgets() {
        for count in [1, 2, 3, 7, 33, 4093, u32::MAX as usize] {
            assert_eq!(bucket(0, count), 0);
            assert_eq!(bucket(u32::MAX, count), count - 1);
            assert_eq!(bucket(1 << 31, count), count >> 1);
        }
    }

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
        let last = BYTES / size_of::<Link>();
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
