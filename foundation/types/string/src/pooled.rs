//! Scoped immutable owners. Latin-1 and UTF-16 have separate direct block
//! pools. A view borrows only its owner, so other values can be recycled
//! while that view is in use.
use crate::{Error, TINY_LATIN1, TINY_UTF16, View};
use ruvex_sequence::{Direct, Inline, Limits, Pool as Blocks, Writer};

/// Payload ceilings cover live and idle blocks at their full capacities.
/// Inline values consume no blocks. The two slot limits apply to each width
/// independently. Spare handle arrays are counted by [`Pool::retained_bytes`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    pub max_len: usize,
    pub latin1_bytes: usize,
    pub utf16_bytes: usize,
    pub live_per_width: usize,
    pub idle_per_width: usize,
}

pub struct Pool<'p, 'latin, 'wide> {
    latin: &'p mut Blocks<'latin, u8>,
    wide: &'p mut Blocks<'wide, u16>,
    max_len: usize,
}

use ruvex_sequence::{Overflow, Parts};
#[repr(u8)]
enum Repr<'l, 'w> {
    Bytes(u8, [u8; TINY_LATIN1]),
    Words(u8, [u16; TINY_UTF16]),
    Latin1(Overflow<'l, u8>),
    Utf16(Overflow<'w, u16>),
}
impl<'l, 'w> Repr<'l, 'w> {
    #[inline]
    fn latin(b: Inline<'l, u8, TINY_LATIN1>) -> Self {
        match b.into_parts() {
            Parts::Local(n, a) => Self::Bytes(n, a),
            Parts::Block(v) => Self::Latin1(v),
        }
    }
    #[inline]
    fn wide(b: Inline<'w, u16, TINY_UTF16>) -> Self {
        match b.into_parts() {
            Parts::Local(n, a) => Self::Words(n, a),
            Parts::Block(v) => Self::Utf16(v),
        }
    }
}

/// A move-only text. Call [`Pool::recycle`] when done. Dropping a spilled
/// owner instead frees its block but keeps the reservation charged for the
/// rest of the scope.
#[must_use = "Recycle the text into its pool when finished"]
pub struct Pooled<'latin, 'wide>(Repr<'latin, 'wide>);

fn error(e: ruvex_sequence::Error) -> Error {
    match e {
        ruvex_sequence::Error::Limit => Error::Limit,
        ruvex_sequence::Error::Invalid => Error::Invalid,
        ruvex_sequence::Error::Allocation => Error::Allocation,
    }
}

/// Start empty, allocating blocks and spare handles only on demand. Each
/// scope has unique brands, so an owner cannot escape or change pools.
///
/// ```compile_fail
/// use ruvex_text::{View, pooled::{Budget, with_pool}};
/// let budget = Budget {
///     max_len: 64, latin1_bytes: 64, utf16_bytes: 128,
///     live_per_width: 1, idle_per_width: 1,
/// };
/// with_pool(budget, |mut first| {
///     let text = first.copy(View::Latin1(&[1; 64])).unwrap();
///     with_pool(budget, |mut second| second.recycle(text)).unwrap();
/// }).unwrap();
/// ```
pub fn with_pool<R>(
    budget: Budget,
    run: impl for<'p, 'latin, 'wide> FnOnce(Pool<'p, 'latin, 'wide>) -> R,
) -> Result<R, Error> {
    let limits = |payload_bytes| Limits {
        live_spills: budget.live_per_width,
        max_len: budget.max_len,
        payload_bytes,
        idle_slots: budget.idle_per_width,
        empty_descriptors: 0,
    };
    ruvex_sequence::with_pool::<u8, Direct<u8>, _>(limits(budget.latin1_bytes), |latin| {
        ruvex_sequence::with_pool::<u16, Direct<u16>, _>(limits(budget.utf16_bytes), |wide| {
            run(Pool {
                latin,
                wide,
                max_len: budget.max_len,
            })
        })
    })
    .map_err(error)?
    .map_err(error)
}

impl<'latin, 'wide> Pool<'_, 'latin, 'wide> {
    /// Choose the narrowest lossless width. Unpaired surrogates remain
    /// ordinary UTF-16 units. Failed writes never publish a partial owner.
    #[inline]
    pub fn copy(&mut self, input: View<'_>) -> Result<Pooled<'latin, 'wide>, Error> {
        self.copy_with_width::<false>(input)
    }

    /// Preserve the input encoding without testing for Latin-1 eligibility.
    /// UTF-16 inputs always use the wide budget when they spill.
    #[inline]
    pub fn copy_preserving_width(
        &mut self,
        input: View<'_>,
    ) -> Result<Pooled<'latin, 'wide>, Error> {
        self.copy_with_width::<true>(input)
    }

    #[inline]
    fn copy_with_width<const KEEP: bool>(
        &mut self,
        input: View<'_>,
    ) -> Result<Pooled<'latin, 'wide>, Error> {
        if input.len() > self.max_len {
            return Err(Error::Limit);
        }
        let repr = match input {
            View::Latin1(bytes) if bytes.len() > TINY_LATIN1 => {
                Repr::Latin1(self.latin.copy_block(bytes).map_err(error)?)
            }
            View::Latin1(bytes) => {
                Repr::latin(Inline::join(bytes, &[], self.latin).map_err(error)?)
            }
            View::Utf16(words) if !KEEP && input.fits_latin1() => {
                Repr::latin(Inline::map_slice(words, |v| v as u8, self.latin).map_err(error)?)
            }
            View::Utf16(words) if words.len() > TINY_UTF16 => {
                Repr::Utf16(self.wide.copy_block(words).map_err(error)?)
            }
            View::Utf16(words) => Repr::wide(Inline::join(words, &[], self.wide).map_err(error)?),
        };
        Ok(Pooled(repr))
    }

    #[inline]
    pub fn from_latin1_iter(
        &mut self,
        units: impl IntoIterator<Item = u8>,
    ) -> Result<Pooled<'latin, 'wide>, Error> {
        let mut writer = Writer::new(self.latin);
        for unit in units {
            writer.push(unit).map_err(error)?;
        }
        Ok(Pooled(Repr::latin(writer.finish())))
    }

    #[inline]
    pub fn recycle(&mut self, text: Pooled<'latin, 'wide>) {
        match text.0 {
            Repr::Bytes(..) | Repr::Words(..) => (),
            Repr::Latin1(bytes) => bytes.recycle(self.latin),
            Repr::Utf16(words) => words.recycle(self.wide),
        }
    }

    /// Reserved payload bytes, including any unrecycled drops.
    pub fn live_bytes(&self) -> usize {
        self.latin
            .live_bytes()
            .saturating_add(self.wide.live_bytes())
    }

    pub fn idle_bytes(&self) -> usize {
        self.latin
            .idle_bytes()
            .saturating_add(self.wide.idle_bytes())
    }

    pub fn active(&self) -> usize {
        self.latin.active().saturating_add(self.wide.active())
    }

    pub fn idle_slots(&self) -> usize {
        self.latin
            .idle_slots()
            .saturating_add(self.wide.idle_slots())
    }

    /// Total heap reservations including live blocks, idle blocks and
    /// spare handle arrays. The caller owns the fixed-size text cells.
    pub fn retained_bytes(&self) -> usize {
        self.latin
            .retained_bytes()
            .saturating_add(self.wide.retained_bytes())
    }

    /// Release idle blocks. Any remaining handle capacity stays counted.
    pub fn trim(&mut self) {
        self.latin.trim();
        self.wide.trim();
    }
}

impl Pooled<'_, '_> {
    #[inline]
    pub fn view(&self) -> View<'_> {
        match &self.0 {
            Repr::Bytes(n, a) => View::Latin1(&a[..*n as usize]),
            Repr::Words(n, a) => View::Utf16(&a[..*n as usize]),
            Repr::Latin1(bytes) => View::Latin1(bytes.as_slice()),
            Repr::Utf16(words) => View::Utf16(words.as_slice()),
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<u16> {
        self.view().get(index)
    }

    // Across ragged rows the logical end varies, but the physical index
    // into each initialized inline array is shared by the whole scan.
    #[inline]
    fn scan_unit(&self, index: usize) -> Option<u16> {
        match &self.0 {
            Repr::Bytes(n, a) => {
                (index < usize::from(*n)).then_some(u16::from(a[index.min(TINY_LATIN1 - 1)]))
            }
            Repr::Words(n, a) => (index < usize::from(*n)).then_some(a[index.min(TINY_UTF16 - 1)]),
            Repr::Latin1(b) => b.as_slice().get(index).copied().map(u16::from),
            Repr::Utf16(b) => b.as_slice().get(index).copied(),
        }
    }

    pub fn len(&self) -> usize {
        self.view().len()
    }

    pub fn is_empty(&self) -> bool {
        self.view().is_empty()
    }

    pub fn is_latin1(&self) -> bool {
        self.view().is_latin1()
    }

    pub fn is_tiny(&self) -> bool {
        matches!(self.0, Repr::Bytes(..) | Repr::Words(..))
    }
}

mod batch;
pub use batch::ReadBatch;

/// Fold checked code units in input order without allocating an index.
#[inline]
pub fn fold_at<A>(
    owners: &[Pooled<'_, '_>],
    index: usize,
    mut state: A,
    mut visit: impl FnMut(A, Option<u16>) -> A,
) -> A {
    let (groups, rest) = owners.as_chunks::<2>();
    for group in groups {
        let [a, b] = group;
        state = visit(state, a.scan_unit(index));
        state = visit(state, b.scan_unit(index));
    }
    for owner in rest {
        state = visit(state, owner.get(index));
    }
    state
}
