//! Storage for unshared byte blocks, independent of object identity,
//! numeric conversion, the allocator of heap handles and the interpreter.
#![no_std]

extern crate alloc;

use alloc::vec::Vec;

mod view;
pub use view::{View, Width};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Detached,
    Fixed,
    Misaligned,
    OutOfBounds,
    Limit,
    Allocation,
}

/// The host owns the identity. Moving a block never invalidates a view
/// layout, which stores no address, slice or cached length.
#[derive(Debug)]
pub struct Block {
    data: Option<Vec<u8>>,
    maximum: Option<usize>,
}

impl Block {
    /// The limit counts backing capacity available to this block,
    /// including its current reservation. Allocator overhead is separate.
    pub fn new(len: usize, maximum: Option<usize>, limit: usize) -> Result<Self, Error> {
        let mut block = Self {
            data: Some(Vec::new()),
            maximum,
        };
        block.change(len, maximum, limit)?;
        Ok(block)
    }

    /// Transfer an owned byte vector into a fixed block without a second copy.
    pub fn from_bytes(bytes: Vec<u8>, limit: usize) -> Result<Self, Error> {
        if bytes.capacity() > limit || bytes.len() as u64 >= (1u64 << 53) {
            return Err(Error::Limit);
        }
        Ok(Self {
            data: Some(bytes),
            maximum: None,
        })
    }

    pub fn byte_length(&self) -> usize {
        self.data.as_ref().map_or(0, Vec::len)
    }

    /// Charge this many bytes while the backing reservation is live.
    pub fn reserved(&self) -> usize {
        self.data.as_ref().map_or(0, Vec::capacity)
    }

    pub fn max_byte_length(&self) -> usize {
        if self.detached() {
            0
        } else {
            self.maximum.unwrap_or_else(|| self.byte_length())
        }
    }

    pub fn resizable(&self) -> bool {
        self.maximum.is_some()
    }

    pub fn detached(&self) -> bool {
        self.data.is_none()
    }

    /// Distinguish released backing storage from an attached empty block.
    pub fn bytes(&self) -> Result<&[u8], Error> {
        self.data.as_deref().ok_or(Error::Detached)
    }

    pub fn bytes_mut(&mut self) -> Result<&mut [u8], Error> {
        self.data.as_deref_mut().ok_or(Error::Detached)
    }

    pub fn detach(&mut self) {
        self.data = None;
    }

    pub fn resize(&mut self, len: usize, limit: usize) -> Result<(), Error> {
        if !self.resizable() {
            return Err(Error::Fixed);
        }
        self.change(len, self.maximum, limit)
    }

    /// Detach only after the successor can be returned without allocation.
    /// A fixed successor can have a different maximum from its source.
    pub fn transfer(&mut self, len: usize, fixed: bool, limit: usize) -> Result<Self, Error> {
        let maximum = if fixed { None } else { self.maximum };
        self.change(len, maximum, limit)?;
        Ok(Self {
            data: self.data.take(),
            maximum,
        })
    }

    fn change(&mut self, len: usize, max: Option<usize>, limit: usize) -> Result<(), Error> {
        let data = self.data.as_mut().ok_or(Error::Detached)?;
        let maximum = max.unwrap_or(len);
        if len > maximum || maximum as u64 > (1u64 << 53) - 1 {
            return Err(Error::OutOfBounds);
        }
        if len > limit || len > isize::MAX as usize {
            return Err(Error::Limit);
        }
        if len == 0 {
            *data = Vec::new();
        } else if len > data.capacity() || data.capacity() > limit {
            // Keep the original reservation intact until all fallible
            // work succeeds. Account for both during the copy.
            let free = limit.checked_sub(data.capacity()).ok_or(Error::Limit)?;
            if len > free {
                return Err(Error::Limit);
            }
            let mut next = Vec::new();
            next.try_reserve_exact(len).map_err(|_| Error::Allocation)?;
            if next.capacity() > free {
                return Err(Error::Limit);
            }
            next.extend_from_slice(&data[..len.min(data.len())]);
            next.resize(len, 0);
            *data = next;
        } else {
            data.resize(len, 0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
