use crate::{Error, View};
use alloc::{boxed::Box, vec::Vec};
use core::{
    cmp::Ordering,
    hash::{Hash, Hasher},
    iter::FusedIterator,
    ops::Range,
};

/// Construction limits for a single result. The caller can supply its
/// remaining aggregate budget and charge [`Flat::retained_bytes`] on success.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Maximum number of code units, including inline storage.
    pub max_len: usize,
    /// Maximum heap payload in bytes, excluding the fixed-size owner.
    pub payload_bytes: usize,
}

impl Limits {
    fn check_payload<T>(self, len: usize) -> Result<(), Error> {
        let bytes = len.checked_mul(size_of::<T>()).ok_or(Error::Limit)?;
        if len > self.max_len || bytes > self.payload_bytes || bytes > isize::MAX as usize {
            return Err(Error::Limit);
        }
        Ok(())
    }
}

pub const TINY_LATIN1: usize = 22;
pub const TINY_UTF16: usize = 11;

// A byte for the tag and a byte for the inline length leave 22 payload
// bytes in the same space as a tagged fat pointer on a 64-bit target.
#[derive(Debug)]
#[repr(u8)]
enum Repr {
    TinyLatin1(u8, [u8; TINY_LATIN1]),
    TinyUtf16(u8, [u16; TINY_UTF16]),
    Latin1(Box<[u8]>),
    Utf16(Box<[u16]>),
}

/// Immutable text with a move-only owner. Use [`Self::view`] to read without
/// allocating. To keep a range beyond the borrow, copy it with [`Self::new`].
#[derive(Debug)]
pub struct Flat(Repr);
const _: () = assert!(size_of::<Flat>() == 24);

// Only slice iterators reach the output. Their exact element counts are
// checked against the remaining reservation before either kind of write.
enum Output<T, const N: usize> {
    Tiny([T; N]),
    Payload(Vec<T>),
}

impl<T: Copy + Default, const N: usize> Output<T, N> {
    fn new(len: usize, limits: Limits) -> Result<Self, Error> {
        if len <= N {
            return Ok(Self::Tiny([T::default(); N]));
        }
        limits.check_payload::<T>(len)?;
        let mut data = Vec::new();
        data.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
        // Exact capacity avoids a shrink allocation in into_boxed_slice.
        if data.capacity() != len {
            return Err(Error::Allocation);
        }
        Ok(Self::Payload(data))
    }

    #[inline]
    fn copy(&mut self, start: usize, source: &[T]) {
        match self {
            Self::Tiny(data) => data[start..start + source.len()].copy_from_slice(source),
            Self::Payload(data) => data.extend_from_slice(source),
        }
    }

    #[inline]
    fn convert<S: Copy>(&mut self, start: usize, source: &[S], map: impl Fn(S) -> T) {
        let units = source.iter().copied().map(map);
        match self {
            Self::Tiny(data) => {
                for (dst, unit) in data[start..start + source.len()].iter_mut().zip(units) {
                    *dst = unit;
                }
            }
            Self::Payload(data) => data.extend(units),
        }
    }
}

/// A cloned iterator can share state. Check the second traversal at each
/// chunk boundary and publish only after the reserved length is filled.
fn write_chunks<'a>(
    len: usize,
    chunks: impl Iterator<Item = View<'a>>,
    mut write: impl FnMut(usize, View<'a>) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut offset = 0;
    for chunk in chunks {
        if chunk.len() > len - offset {
            return Err(Error::Invalid);
        }
        write(offset, chunk)?;
        offset += chunk.len();
    }
    if offset != len {
        return Err(Error::Invalid);
    }
    Ok(())
}

impl Flat {
    /// Choose the narrowest representation that preserves every unit.
    #[inline]
    pub fn new(value: View<'_>, limits: Limits) -> Result<Self, Error> {
        Self::from_chunks(core::iter::once(value), limits)
    }

    pub fn from_latin1(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        Self::new(View::Latin1(bytes), limits)
    }

    pub fn from_utf16(units: &[u16], limits: Limits) -> Result<Self, Error> {
        Self::new(View::Utf16(units), limits)
    }

    pub fn join(left: View<'_>, right: View<'_>, limits: Limits) -> Result<Self, Error> {
        Self::concat(&[left, right], limits)
    }

    /// Assemble borrowed parts with at most one allocation.
    pub fn concat(parts: &[View<'_>], limits: Limits) -> Result<Self, Error> {
        Self::from_chunks(parts.iter().copied(), limits)
    }

    /// Flatten a repeatable traversal without collecting the chunks.
    /// The clone measures the required width and length. Inconsistent
    /// lengths or unexpected widening on the second pass return an error.
    pub fn from_chunks<'a>(
        chunks: impl Iterator<Item = View<'a>> + Clone,
        limits: Limits,
    ) -> Result<Self, Error> {
        let mut len = 0usize;
        let mut latin1 = true;
        for part in chunks.clone() {
            len = len
                .checked_add(part.len())
                .filter(|&n| n <= limits.max_len)
                .ok_or(Error::Limit)?;
            latin1 = latin1 && part.fits_latin1();
        }
        let repr = if latin1 {
            let mut output = Output::new(len, limits)?;
            write_chunks(len, chunks, |offset, chunk| {
                match chunk {
                    View::Latin1(bytes) => output.copy(offset, bytes),
                    View::Utf16(words) => {
                        // A changed iterator can introduce a wide unit after
                        // the first traversal. Never silently truncate it.
                        if !chunk.fits_latin1() {
                            return Err(Error::Invalid);
                        }
                        output.convert(offset, words, |unit| unit as u8);
                    }
                }
                Ok(())
            })?;
            match output {
                Output::Tiny(data) => Repr::TinyLatin1(len as u8, data),
                Output::Payload(data) => Repr::Latin1(data.into_boxed_slice()),
            }
        } else {
            let mut output = Output::new(len, limits)?;
            write_chunks(len, chunks, |offset, chunk| {
                match chunk {
                    View::Latin1(bytes) => output.convert(offset, bytes, u16::from),
                    View::Utf16(words) => output.copy(offset, words),
                }
                Ok(())
            })?;
            match output {
                Output::Tiny(data) => Repr::TinyUtf16(len as u8, data),
                Output::Payload(data) => Repr::Utf16(data.into_boxed_slice()),
            }
        };
        Ok(Self(repr))
    }

    /// Adopt an existing exact allocation. Small inputs move inline.
    pub fn adopt_latin1(bytes: Box<[u8]>, limits: Limits) -> Result<Self, Error> {
        if bytes.len() <= TINY_LATIN1 {
            return Self::from_latin1(&bytes, limits);
        }
        limits.check_payload::<u8>(bytes.len())?;
        Ok(Self(Repr::Latin1(bytes)))
    }

    /// Adopt an exact UTF-16 allocation at its current width, avoiding a
    /// narrowing scan or replacement allocation. Small inputs move inline.
    pub fn adopt_utf16(units: Box<[u16]>, limits: Limits) -> Result<Self, Error> {
        if units.len() <= TINY_UTF16 {
            if units.len() > limits.max_len {
                return Err(Error::Limit);
            }
            let mut data = [0; TINY_UTF16];
            data[..units.len()].copy_from_slice(&units);
            return Ok(Self(Repr::TinyUtf16(units.len() as u8, data)));
        }
        limits.check_payload::<u16>(units.len())?;
        Ok(Self(Repr::Utf16(units)))
    }

    #[inline]
    pub fn view(&self) -> View<'_> {
        match &self.0 {
            Repr::TinyLatin1(len, bytes) => View::Latin1(&bytes[..*len as usize]),
            Repr::TinyUtf16(len, words) => View::Utf16(&words[..*len as usize]),
            Repr::Latin1(bytes) => View::Latin1(bytes),
            Repr::Utf16(words) => View::Utf16(words),
        }
    }

    pub fn len(&self) -> usize {
        self.view().len()
    }

    pub fn is_empty(&self) -> bool {
        self.view().is_empty()
    }

    pub fn is_tiny(&self) -> bool {
        matches!(self.0, Repr::TinyLatin1(..) | Repr::TinyUtf16(..))
    }

    pub fn is_latin1(&self) -> bool {
        self.view().is_latin1()
    }

    pub fn retained_bytes(&self) -> usize {
        match &self.0 {
            Repr::TinyLatin1(..) | Repr::TinyUtf16(..) => 0,
            Repr::Latin1(bytes) => bytes.len(),
            Repr::Utf16(words) => core::mem::size_of_val(&words[..]),
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<u16> {
        self.view().get(index)
    }

    pub fn slice(&self, range: Range<usize>) -> Option<View<'_>> {
        self.view().slice(range)
    }

    pub fn units(
        &self,
    ) -> impl DoubleEndedIterator<Item = u16> + ExactSizeIterator + FusedIterator + Clone + '_ {
        self.view().units()
    }
}

impl<'a> From<&'a Flat> for View<'a> {
    fn from(value: &'a Flat) -> Self {
        value.view()
    }
}

impl PartialEq for Flat {
    fn eq(&self, other: &Self) -> bool {
        self.view() == other.view()
    }
}

impl PartialEq<View<'_>> for Flat {
    fn eq(&self, other: &View<'_>) -> bool {
        self.view() == *other
    }
}

impl PartialEq<Flat> for View<'_> {
    fn eq(&self, other: &Flat) -> bool {
        *self == other.view()
    }
}

impl Eq for Flat {}

impl PartialOrd for Flat {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Flat {
    fn cmp(&self, other: &Self) -> Ordering {
        self.view().cmp(&other.view())
    }
}

impl Hash for Flat {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.view().hash(state)
    }
}
