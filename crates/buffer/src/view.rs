//! Views are immutable layouts. The heap binds each layout to one
//! traced buffer identity and supplies that block for every access.
use crate::{Block, Error};
use core::ops::Range;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub enum Width {
    Byte = 1,
    Two = 2,
    Four = 4,
    Eight = 8,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct View {
    bounds: Bounds,
    width: Width,
}

/// Validated byte bounds for owners which already store the element kind.
/// Zero-length fixed views must remain distinct from tracking views.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Bounds {
    offset: usize,
    fixed: Option<core::num::NonZeroUsize>,
}

impl Bounds {
    #[inline]
    pub fn view(self, width: Width) -> Result<View, Error> {
        let mask = width as usize - 1;
        if self.offset & mask != 0 || self.fixed.is_some_and(|n| (n.get() - 1) & mask != 0) {
            return Err(Error::Misaligned);
        }
        Ok(View {
            bounds: self,
            width,
        })
    }
}

impl View {
    pub fn bounds(self) -> Bounds {
        self.bounds
    }

    /// Omitted length tracks a resizable block. An explicit element count,
    /// including zero, always creates a fixed view.
    pub fn new(
        block: &Block,
        offset: usize,
        count: Option<usize>,
        width: Width,
    ) -> Result<Self, Error> {
        let size = width as usize;
        if offset & (size - 1) != 0 {
            return Err(Error::Misaligned);
        }
        let remaining = block
            .attached_len()?
            .checked_sub(offset)
            .ok_or(Error::OutOfBounds)?;
        let fixed_bytes = match count {
            Some(n) if n > remaining >> size.trailing_zeros() => return Err(Error::OutOfBounds),
            Some(n) => Some(n * size),
            None if block.resizable() => None,
            None if remaining & (size - 1) != 0 => return Err(Error::Misaligned),
            None => Some(remaining),
        };
        Ok(Self {
            bounds: Bounds {
                offset,
                // Attached byte slices cannot exceed isize::MAX.
                fixed: fixed_bytes.map(|n| core::num::NonZeroUsize::new(n + 1).unwrap()),
            },
            width,
        })
    }

    pub fn tracks_length(self) -> bool {
        self.bounds.fixed.is_none()
    }

    pub fn offset(self) -> usize {
        self.bounds.offset
    }

    pub fn width(self) -> Width {
        self.width
    }

    /// Recompute bounds after any operation that may run guest code.
    /// Empty views at the current end remain valid. An invalid fixed
    /// view can become valid again after regrowth.
    #[inline]
    pub fn range(self, block: &Block) -> Result<Range<usize>, Error> {
        let remaining = block
            .attached_len()?
            .checked_sub(self.bounds.offset)
            .ok_or(Error::OutOfBounds)?;
        let len = self
            .bounds
            .fixed
            .map(|n| n.get() - 1)
            .unwrap_or_else(|| remaining & !(self.width as usize - 1));
        if len > remaining {
            return Err(Error::OutOfBounds);
        }
        Ok(self.bounds.offset..self.bounds.offset + len)
    }

    #[inline]
    pub fn count(self, block: &Block) -> Result<usize, Error> {
        Ok(self.range(block)?.len() >> (self.width as usize).trailing_zeros())
    }

    #[inline]
    fn element(self, block: &Block, index: usize) -> Result<Range<usize>, Error> {
        if index >= self.count(block)? {
            return Err(Error::OutOfBounds);
        }
        let size = self.width as usize;
        let start = self.bounds.offset + index * size;
        Ok(start..start + size)
    }

    #[inline]
    pub fn read_bits(self, block: &Block, index: usize) -> Result<u64, Error> {
        let range = self.element(block, index)?;
        let mut bytes = [0; 8];
        block.read_into(range.start, &mut bytes[..range.len()])?;
        Ok(u64::from_le_bytes(bytes))
    }

    pub fn read(self, block: &Block, index: usize) -> Result<&[u8], Error> {
        let range = self.element(block, index)?;
        Ok(&block.bytes()?[range])
    }

    #[inline]
    pub fn write(self, block: &mut Block, index: usize, value: &[u8]) -> Result<(), Error> {
        let range = self.element(block, index)?;
        if range.len() != value.len() {
            return Err(Error::OutOfBounds);
        }
        block.write_at(range.start, value)
    }
}
