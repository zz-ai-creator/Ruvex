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
    offset: usize,
    fixed_bytes: Option<usize>,
    width: Width,
}

impl View {
    /// Omitted length tracks a resizable block. An explicit element count,
    /// including zero, always creates a fixed view.
    pub fn new(
        block: &Block,
        offset: usize,
        count: Option<usize>,
        width: Width,
    ) -> Result<Self, Error> {
        let size = width as usize;
        if offset % size != 0 {
            return Err(Error::Misaligned);
        }
        let remaining = block
            .bytes()?
            .len()
            .checked_sub(offset)
            .ok_or(Error::OutOfBounds)?;
        let fixed_bytes = match count {
            Some(n) if n > remaining / size => return Err(Error::OutOfBounds),
            Some(n) => Some(n * size),
            None if block.resizable() => None,
            None if remaining % size != 0 => return Err(Error::Misaligned),
            None => Some(remaining),
        };
        Ok(Self {
            offset,
            fixed_bytes,
            width,
        })
    }

    pub fn tracks_length(self) -> bool {
        self.fixed_bytes.is_none()
    }

    pub fn offset(self) -> usize {
        self.offset
    }

    pub fn width(self) -> Width {
        self.width
    }

    /// Recompute bounds after any operation that may run guest code.
    /// Empty views at the current end remain valid. An invalid fixed
    /// view can become valid again after regrowth.
    pub fn range(self, block: &Block) -> Result<Range<usize>, Error> {
        let remaining = block
            .bytes()?
            .len()
            .checked_sub(self.offset)
            .ok_or(Error::OutOfBounds)?;
        let len = self
            .fixed_bytes
            .unwrap_or_else(|| remaining - remaining % self.width as usize);
        if len > remaining {
            return Err(Error::OutOfBounds);
        }
        Ok(self.offset..self.offset + len)
    }

    pub fn count(self, block: &Block) -> Result<usize, Error> {
        Ok(self.range(block)?.len() / self.width as usize)
    }

    fn element(self, block: &Block, index: usize) -> Result<Range<usize>, Error> {
        if index >= self.count(block)? {
            return Err(Error::OutOfBounds);
        }
        let size = self.width as usize;
        let start = self.offset + index * size;
        Ok(start..start + size)
    }

    pub fn read(self, block: &Block, index: usize) -> Result<&[u8], Error> {
        let range = self.element(block, index)?;
        Ok(&block.bytes()?[range])
    }

    pub fn write(self, block: &mut Block, index: usize, value: &[u8]) -> Result<(), Error> {
        let range = self.element(block, index)?;
        if range.len() != value.len() {
            return Err(Error::OutOfBounds);
        }
        block.bytes_mut()?[range].copy_from_slice(value);
        Ok(())
    }
}
