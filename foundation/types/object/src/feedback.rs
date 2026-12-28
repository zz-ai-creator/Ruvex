//! Caller-owned offsets. No receiver, slot pointer, value or allocation
//! survives a call. Zero ways is the disabled control.
#[derive(Debug)]
pub struct Feedback<G, const W: usize> {
    entries: [Option<(G, u32)>; W],
    cursor: usize,
}

impl<G: Copy + Eq, const W: usize> Default for Feedback<G, W> {
    fn default() -> Self {
        Self {
            entries: [None; W],
            cursor: 0,
        }
    }
}

impl<G: Copy + Eq, const W: usize> Feedback<G, W> {
    #[inline]
    pub fn probe(&self, guard: G) -> Option<u32> {
        self.entries
            .iter()
            .flatten()
            .find(|(g, _)| *g == guard)
            .map(|e| e.1)
    }

    /// Use after a miss. Guards must identify immutable mappings. Eviction
    /// is bounded round-robin even if every receiver has a new layout.
    #[inline]
    pub fn record_miss(&mut self, guard: G, position: u32) {
        if W != 0 {
            self.entries[self.cursor] = Some((guard, position));
            self.cursor += 1;
            if self.cursor == W {
                self.cursor = 0;
            }
        }
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Consumers can count hits separately without writes in the lookup kernel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Access<T> {
    pub value: T,
    pub hit: bool,
}
