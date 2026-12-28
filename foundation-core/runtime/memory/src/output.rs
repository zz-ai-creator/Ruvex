use super::Error;
use crate::StdVec;

/// Complete, initialized result of a bounded sequential write.
#[derive(Debug, PartialEq, Eq)]
pub enum OutputData<T, const N: usize> {
    Tiny([T; N]),
    Payload(StdVec<T>),
}

/// The payload budget covers heap data. A tiny output consumes no budget.
/// A second traversal must write exactly the length from the sizing pass.
pub struct Output<T, const N: usize> {
    data: OutputData<T, N>,
    len: usize,
    written: usize,
}

impl<T: Copy + Default, const N: usize> Output<T, N> {
    pub fn new(len: usize, budget: usize) -> Result<Self, Error> {
        let data = if len <= N {
            OutputData::Tiny([T::default(); N])
        } else {
            OutputData::Payload(super::exact(len, budget)?)
        };
        Ok(Self {
            data,
            len,
            written: 0,
        })
    }

    #[inline]
    pub fn copy(&mut self, source: &[T]) -> Result<(), Error> {
        self.write(
            source.len(),
            |dst| dst.copy_from_slice(source),
            |dst| dst.copy_reserved(source),
        )
    }

    #[inline]
    pub fn convert<S: Copy>(&mut self, source: &[S], map: impl Fn(S) -> T) -> Result<(), Error> {
        let units = || source.iter().copied().map(&map);
        self.write(
            source.len(),
            |dst| {
                for (dst, unit) in dst.iter_mut().zip(units()) {
                    *dst = unit;
                }
            },
            |dst| dst.extend_reserved(units()),
        )
    }

    #[inline]
    fn write(
        &mut self,
        count: usize,
        tiny: impl FnOnce(&mut [T]),
        append: impl FnOnce(&mut StdVec<T>),
    ) -> Result<(), Error> {
        if count > self.len - self.written {
            return Err(Error::Invalid);
        }
        let end = self.written + count;
        match &mut self.data {
            OutputData::Tiny(data) => tiny(&mut data[self.written..end]),
            OutputData::Payload(data) => {
                // A conversion that unwound may have appended a partial chunk.
                data.truncate(self.written);
                append(data);
            }
        }
        self.written = end;
        Ok(())
    }

    pub fn finish(self) -> Result<OutputData<T, N>, Error> {
        if self.written != self.len {
            return Err(Error::Invalid);
        }
        Ok(self.data)
    }
}

/// Bounded, reusable snapshot for overlapping transfers. A failed request
/// leaves the previous allocation intact. No hidden global retention.
#[derive(Debug)]
pub struct Snapshot {
    bytes: StdVec<u8>,
    limit: usize,
}
impl Snapshot {
    pub const fn new(limit: usize) -> Self {
        Self {
            bytes: StdVec::new(),
            limit,
        }
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes.capacity()
    }
    pub fn trim(&mut self) {
        self.bytes = StdVec::new()
    }
    pub fn capture(&mut self, src: &[u8]) -> Result<&[u8], Error> {
        if src.len() > self.bytes.capacity() {
            self.bytes = super::exact(src.len(), self.limit)?;
        }
        self.bytes.clear();
        self.bytes.copy_reserved(src);
        Ok(&self.bytes)
    }
}
