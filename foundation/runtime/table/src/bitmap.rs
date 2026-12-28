use crate::GrowError;
use ruvex_memory::StdVec;

/// Bounded membership over a fixed universe. Padding bits are always zero.
pub struct Bitmap {
    words: StdVec<u64>,
    bits: usize,
}
impl Bitmap {
    pub fn new(bits: usize) -> Result<Self, GrowError> {
        let len = bits.div_ceil(64);
        let mut words = StdVec::new();
        words
            .try_reserve_exact(len)
            .map_err(|_| GrowError::Allocation)?;
        words.resize_reserved(len, 0);
        Ok(Self { words, bits })
    }
    pub fn contains(&self, i: usize) -> bool {
        i < self.bits && self.words[i >> 6] & (1 << (i & 63)) != 0
    }
    /// Returns the previous value. An invalid index leaves the bitmap intact.
    pub fn set(&mut self, i: usize, value: bool) -> Result<bool, GrowError> {
        if i >= self.bits {
            return Err(GrowError::Invalid);
        }
        let word = &mut self.words[i >> 6];
        let mask = 1 << (i & 63);
        let old = *word & mask != 0;
        if value {
            *word |= mask
        } else {
            *word &= !mask
        }
        Ok(old)
    }
    pub fn clear(&mut self) {
        self.words.fill(0)
    }
    pub fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &w)| {
            let mut remaining = w;
            core::iter::from_fn(move || {
                if remaining == 0 {
                    return None;
                }
                let index = (i << 6) + remaining.trailing_zeros() as usize;
                remaining &= remaining - 1;
                Some(index)
            })
        })
    }
}
