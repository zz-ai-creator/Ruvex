use core::{
    cmp::Ordering,
    hash::{Hash, Hasher},
    iter::FusedIterator,
    ops::Range,
};
use ruvex_sequence::{Inline, Storage};

/// A borrowed range of code units. Slicing never scans for character
/// boundaries, changes width, or allocates.
#[derive(Debug, Clone, Copy)]
pub enum View<'a> {
    Latin1(&'a [u8]),
    Utf16(&'a [u16]),
}

impl<'a> View<'a> {
    #[inline]
    pub const fn len(self) -> usize {
        match self {
            Self::Latin1(bytes) => bytes.len(),
            Self::Utf16(words) => words.len(),
        }
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Storage width. UTF-16 slices can also contain only Latin-1 values.
    pub const fn is_latin1(self) -> bool {
        matches!(self, Self::Latin1(_))
    }

    #[inline]
    pub fn fits_latin1(self) -> bool {
        match self {
            Self::Latin1(_) => true,
            Self::Utf16(words) => {
                // An OR reduction checks the high bytes together. Stop at
                // the first wide block instead of traversing the entire input.
                let (blocks, tail) = words.as_chunks::<8>();
                blocks.iter().all(|block| {
                    block.iter().fold(0u16, |bits, &word| bits | word) <= u8::MAX as u16
                }) && tail.iter().all(|&word| word <= u8::MAX as u16)
            }
        }
    }

    #[inline]
    pub fn get(self, index: usize) -> Option<u16> {
        match self {
            Self::Latin1(bytes) => bytes.get(index).copied().map(u16::from),
            Self::Utf16(words) => words.get(index).copied(),
        }
    }

    /// ECMAScript codePointAt with a UTF-16 code unit index. Only a leading
    /// surrogate followed by a trailing surrogate inside this view combines.
    /// At a trailing or unpaired surrogate, return the code unit itself.
    #[inline]
    pub fn code_point_at(self, index: usize) -> Option<u32> {
        match self {
            Self::Latin1(bytes) => bytes.get(index).copied().map(u32::from),
            Self::Utf16(words) => {
                let first = *words.get(index)?;
                if (0xd800..=0xdbff).contains(&first)
                    && let Some(&second) = words.get(index + 1)
                    && (0xdc00..=0xdfff).contains(&second)
                {
                    let high = u32::from(first - 0xd800);
                    let low = u32::from(second - 0xdc00);
                    return Some(0x10000 + (high << 10) + low);
                }
                Some(u32::from(first))
            }
        }
    }

    pub fn slice(self, range: Range<usize>) -> Option<Self> {
        match self {
            Self::Latin1(bytes) => Some(Self::Latin1(bytes.get(range)?)),
            Self::Utf16(words) => Some(Self::Utf16(words.get(range)?)),
        }
    }

    pub fn units(
        self,
    ) -> impl DoubleEndedIterator<Item = u16> + ExactSizeIterator + FusedIterator + Clone + 'a {
        (0..self.len()).map(move |i| match self {
            Self::Latin1(bytes) => u16::from(bytes[i]),
            Self::Utf16(words) => words[i],
        })
    }
}

impl PartialEq for View<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Latin1(a), Self::Latin1(b)) => a == b,
            (Self::Utf16(a), Self::Utf16(b)) => a == b,
            (Self::Latin1(bytes), Self::Utf16(words))
            | (Self::Utf16(words), Self::Latin1(bytes)) => {
                bytes.len() == words.len() && compare_mixed(bytes, words).is_eq()
            }
        }
    }
}

impl Eq for View<'_> {}

impl PartialOrd for View<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for View<'_> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        match (*self, *other) {
            (Self::Latin1(a), Self::Latin1(b)) => {
                if a.len().min(b.len()) <= 32 {
                    compare_latin(a, b)
                } else {
                    a.cmp(b)
                }
            }
            (Self::Utf16(a), Self::Utf16(b)) => {
                if a.len().min(b.len()) < 16 {
                    a.cmp(b)
                } else {
                    compare_wide(a, b)
                }
            }
            (Self::Latin1(bytes), Self::Utf16(words)) => compare_mixed(bytes, words),
            (Self::Utf16(words), Self::Latin1(bytes)) => compare_mixed(bytes, words).reverse(),
        }
    }
}

#[inline(never)]
fn compare_latin(a: &[u8], b: &[u8]) -> Ordering {
    // Big-endian integer order matches byte order. The final block can
    // overlap the equal prefix but never extends past the shorter input.
    let n = a.len().min(b.len());
    if n >= 8 {
        let mut i = 0;
        while i + 8 < n {
            let x = u64::from_be_bytes(*a[i..].first_chunk().unwrap());
            let y = u64::from_be_bytes(*b[i..].first_chunk().unwrap());
            if x != y {
                return x.cmp(&y);
            }
            i += 8;
        }
        let x = u64::from_be_bytes(*a[..n].last_chunk().unwrap());
        let y = u64::from_be_bytes(*b[..n].last_chunk().unwrap());
        return x.cmp(&y).then(a.len().cmp(&b.len()));
    }
    if n >= 4 {
        let x = u32::from_be_bytes(*a.first_chunk().unwrap());
        let y = u32::from_be_bytes(*b.first_chunk().unwrap());
        let u = u32::from_be_bytes(*a[..n].last_chunk().unwrap());
        let v = u32::from_be_bytes(*b[..n].last_chunk().unwrap());
        return x.cmp(&y).then(u.cmp(&v)).then(a.len().cmp(&b.len()));
    }
    a.cmp(b)
}

#[inline(never)]
fn compare_wide(a: &[u16], b: &[u16]) -> Ordering {
    let n = a.len().min(b.len());
    let end = n & !7;
    let (x, xt) = a.split_at(end);
    let (y, yt) = b.split_at(end);
    for (u, v) in x.as_chunks::<8>().0.iter().zip(y.as_chunks::<8>().0) {
        if u != v {
            return u.cmp(v);
        }
    }
    xt.cmp(yt)
}

#[inline]
fn compare_mixed(bytes: &[u8], words: &[u16]) -> Ordering {
    let n = bytes.len().min(words.len());
    if n >= 16 {
        return compare_blocks(bytes, words);
    }
    for i in 0..n {
        let x = u16::from(bytes[i]);
        if x != words[i] {
            return x.cmp(&words[i]);
        }
    }
    bytes.len().cmp(&words.len())
}

// Skip equal prefixes without allocating a widened string. Only the first
// differing block needs a lexicographic comparison in code-unit order.
#[inline(never)]
fn compare_blocks(bytes: &[u8], words: &[u16]) -> Ordering {
    let end = bytes.len().min(words.len()) & !15;
    let (a, rest_a) = bytes.split_at(end);
    let (b, rest_b) = words.split_at(end);
    for (x, y) in a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0) {
        let expanded = x.map(u16::from);
        if expanded != *y {
            return differing_block(x, y);
        }
    }
    rest_a
        .iter()
        .copied()
        .map(u16::from)
        .cmp(rest_b.iter().copied())
}

#[inline(never)]
fn differing_block(x: &[u8; 16], y: &[u16; 16]) -> Ordering {
    for i in 0..16 {
        let c = u16::from(x[i]);
        if c != y[i] {
            return c.cmp(&y[i]);
        }
    }
    Ordering::Equal
}

impl Hash for View<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // The length makes the sequence prefix-free. Always feed identical
        // integer widths and calls to the caller's hasher across both layouts.
        self.len().hash(state);
        for unit in self.units() {
            unit.hash(state);
        }
    }
}

impl<'a> From<&'a [u8]> for View<'a> {
    fn from(value: &'a [u8]) -> Self {
        Self::Latin1(value)
    }
}

impl<'a> From<&'a [u16]> for View<'a> {
    fn from(value: &'a [u16]) -> Self {
        Self::Utf16(value)
    }
}

impl<'a, const N: usize, B: Storage<u8>> From<&'a Inline<'_, u8, N, B>> for View<'a> {
    fn from(value: &'a Inline<'_, u8, N, B>) -> Self {
        Self::Latin1(value.as_slice())
    }
}

impl<'a, const N: usize, B: Storage<u16>> From<&'a Inline<'_, u16, N, B>> for View<'a> {
    fn from(value: &'a Inline<'_, u16, N, B>) -> Self {
        Self::Utf16(value.as_slice())
    }
}
