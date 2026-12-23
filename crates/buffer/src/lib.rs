//! Storage for byte blocks, independent of object identity,
//! numeric conversion, the allocator of heap handles and the interpreter.
#![no_std]

extern crate alloc;

use alloc::vec::Vec;

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
mod shared;
#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
pub use shared::{SharedBlock, Ticket};

#[derive(Clone, Copy, Debug)]
pub enum Update {
    Exchange(u64),
    Add(u64),
    Sub(u64),
    And(u64),
    Or(u64),
    Xor(u64),
    CompareExchange(u64, u64),
}
impl Update {
    fn apply(self, old: u64) -> Option<u64> {
        Some(match self {
            Self::Exchange(v) => v,
            Self::Add(v) => old.wrapping_add(v),
            Self::Sub(v) => old.wrapping_sub(v),
            Self::And(v) => old & v,
            Self::Or(v) => old | v,
            Self::Xor(v) => old ^ v,
            Self::CompareExchange(expected, v) if old == expected => v,
            Self::CompareExchange(..) => return None,
        })
    }
}
mod view;
pub use view::{Bounds, View, Width};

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
    shared: bool,
    immutable: bool,
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    external: Option<SharedBlock>,
}

impl Block {
    /// The limit counts backing capacity available to this block,
    /// including its current reservation. Allocator overhead is separate.
    pub fn new(len: usize, maximum: Option<usize>, limit: usize) -> Result<Self, Error> {
        let mut block = Self {
            data: Some(Vec::new()),
            shared: false,
            immutable: false,
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            external: None,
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
            shared: false,
            immutable: false,
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            external: None,
            maximum: None,
        })
    }

    pub fn byte_length(&self) -> usize {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return e.byte_length();
        }
        self.data.as_ref().map_or(0, Vec::len)
    }

    /// Charge this many bytes while the backing reservation is live.
    pub fn reserved(&self) -> usize {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return e.reserved();
        }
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
        !self.shared && self.data.is_none()
    }

    /// Distinguish released backing storage from an attached empty block.
    pub fn bytes(&self) -> Result<&[u8], Error> {
        self.data.as_deref().ok_or(Error::Detached)
    }

    pub fn immutable(&self) -> bool {
        self.immutable
    }

    /// Seal a fixed, attached, private allocation without copying the bytes.
    pub fn seal(&mut self) -> Result<(), Error> {
        if self.shared || self.resizable() {
            return Err(Error::Fixed);
        }
        self.attached_len()?;
        self.immutable = true;
        Ok(())
    }

    pub fn bytes_mut(&mut self) -> Result<&mut [u8], Error> {
        if self.immutable {
            return Err(Error::Fixed);
        }
        self.data.as_deref_mut().ok_or(Error::Detached)
    }

    pub fn attached_len(&self) -> Result<usize, Error> {
        if self.detached() {
            Err(Error::Detached)
        } else {
            Ok(self.byte_length())
        }
    }
    pub fn external(&self) -> bool {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if self.external.is_some() {
            return true;
        }
        false
    }
    pub fn read_into(&self, pos: usize, out: &mut [u8]) -> Result<(), Error> {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return e.read(pos, out);
        }
        let src = self
            .bytes()?
            .get(pos..)
            .and_then(|x| x.get(..out.len()))
            .ok_or(Error::OutOfBounds)?;
        out.copy_from_slice(src);
        Ok(())
    }
    pub fn write_at(&mut self, pos: usize, src: &[u8]) -> Result<(), Error> {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return e.write(pos, src);
        }
        let dst = self
            .bytes_mut()?
            .get_mut(pos..)
            .and_then(|x| x.get_mut(..src.len()))
            .ok_or(Error::OutOfBounds)?;
        dst.copy_from_slice(src);
        Ok(())
    }
    pub fn update(&mut self, pos: usize, width: Width, op: Update) -> Result<u64, Error> {
        if self.immutable {
            return Err(Error::Fixed);
        }
        let n = width as usize;
        if !pos.is_multiple_of(n) {
            return Err(Error::Misaligned);
        }
        if pos
            .checked_add(n)
            .is_none_or(|end| end > self.byte_length())
        {
            return Err(Error::OutOfBounds);
        }
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return Ok(e.update(pos, n, op));
        }
        let mut bytes = [0; 8];
        self.read_into(pos, &mut bytes[..n])?;
        let old = u64::from_le_bytes(bytes);
        if let Some(new) = op.apply(old) {
            self.write_at(pos, &new.to_le_bytes()[..n])?
        }
        Ok(old)
    }

    pub fn new_shared(len: usize, maximum: Option<usize>, limit: usize) -> Result<Self, Error> {
        let mut b = Self::new(len, maximum, limit)?;
        b.shared = true;
        Ok(b)
    }
    pub fn shared(&self) -> bool {
        self.shared
    }
    pub fn grow(&mut self, len: usize, limit: usize) -> Result<(), Error> {
        if !self.shared || !self.resizable() {
            return Err(Error::Fixed);
        }
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(e) = &self.external {
            return e.grow(len);
        }
        if len < self.byte_length() {
            return Err(Error::OutOfBounds);
        }
        self.change(len, self.maximum, limit)
    }
    pub fn detach(&mut self) {
        if self.shared || self.immutable {
            return;
        }
        self.data = None;
    }

    pub fn resize(&mut self, len: usize, limit: usize) -> Result<(), Error> {
        if self.shared || !self.resizable() {
            return Err(Error::Fixed);
        }
        self.change(len, self.maximum, limit)
    }

    /// Detach only after the successor can be returned without allocation.
    /// A fixed successor can have a different maximum from its source.
    pub fn transfer(&mut self, len: usize, fixed: bool, limit: usize) -> Result<Self, Error> {
        if self.shared || self.immutable {
            return Err(Error::Fixed);
        }
        let maximum = if fixed { None } else { self.maximum };
        self.change(len, maximum, limit)?;
        Ok(Self {
            data: self.data.take(),
            shared: false,
            immutable: false,
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            external: None,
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
