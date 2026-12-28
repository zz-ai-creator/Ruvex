//! Stable slot ordering for deletions and restorations over a fixed prefix.
use ruvex_memory::StdVec;
use ruvex_memory::{Error, bytes};
fn reserve(v: &mut StdVec<u32>, n: usize) -> Result<(), Error> {
    ruvex_memory::reserve_to(v, n, usize::MAX)
}
// Keep a short list of moved slots followed by absent slots. This pays
// only for edits, independently of the number of shared keys. If the list
// spills, use the first width words as inverse ranks, followed by an order
// log. Deleted log entries are gaps, distinct from a live undefined value.
pub const GAP: u32 = u32::MAX;
pub const LOCAL_EDITS: usize = 4;

pub enum Sequence {
    Recent { slots: [u32; LOCAL_EDITS], used: u8 },
    Indexed(StdVec<u32>),
}

pub struct Order {
    sequence: Sequence,
    gaps: u32,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            sequence: Sequence::Recent {
                slots: [0; LOCAL_EDITS],
                used: 0,
            },
            gaps: 0,
        }
    }
}

impl Order {
    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }
    pub fn gaps(&self) -> u32 {
        self.gaps
    }
    pub fn linearize(&mut self, width: usize) {
        if let Sequence::Indexed(words) = &mut self.sequence
            && words.len() != width * 2 - self.gaps as usize
        {
            Self::pack(words, width);
        }
    }

    #[inline]
    pub fn original(&self) -> bool {
        matches!(&self.sequence, Sequence::Recent { used: 0, .. })
    }

    pub fn retained_bytes(&self) -> usize {
        match &self.sequence {
            Sequence::Indexed(words) => bytes(words),
            _ => 0,
        }
    }

    #[inline]
    pub fn visible(&self, slot: usize) -> bool {
        if self.gaps == 0 {
            return true;
        }
        match &self.sequence {
            Sequence::Recent { slots, used } => {
                !slots[*used as usize - self.gaps as usize..*used as usize].contains(&(slot as u32))
            }
            Sequence::Indexed(words) => words[slot] != GAP,
        }
    }

    #[inline(never)]
    fn promote(&mut self, width: usize) -> Result<(), Error> {
        let Sequence::Recent { slots, used } = self.sequence else {
            unreachable!()
        };
        let mut words = StdVec::new();
        let slack = width.div_ceil(4).max(LOCAL_EDITS);
        reserve(
            &mut words,
            width
                .checked_mul(2)
                .and_then(|w| w.checked_add(slack))
                .ok_or(Error::Limit)?,
        )?;
        words.extend_reserved(0..width as u32);
        words.extend_reserved(0..width as u32);
        for &i in &slots[..used as usize] {
            words[i as usize] = GAP;
            words[width + i as usize] = GAP;
        }
        // The first half is also the reverse map for restored slots.
        for &i in &slots[..used as usize - self.gaps as usize] {
            words[i as usize] = (words.len() - width) as u32;
            words.push_reserved(i);
        }
        self.sequence = Sequence::Indexed(words);
        Ok(())
    }

    #[inline]
    pub fn prepare_hide(&mut self, width: usize, slot: usize) -> Result<(), Error> {
        if let Sequence::Recent { slots, used } = &self.sequence
            && *used as usize == LOCAL_EDITS
            && !slots.contains(&(slot as u32))
        {
            self.promote(width)?;
        }
        Ok(())
    }

    #[inline]
    pub fn hide(&mut self, width: usize, slot: usize) {
        if let Sequence::Recent { slots, used } = &mut self.sequence {
            let n = *used as usize;
            let moved = n - self.gaps as usize;
            if let Some(i) = slots[..moved].iter().position(|&s| s as usize == slot) {
                slots.copy_within(i + 1..moved, i);
                slots[moved - 1] = slot as u32;
                self.gaps += 1;
                return;
            }
            if n < LOCAL_EDITS {
                slots[n] = slot as u32;
                *used += 1;
                self.gaps += 1;
                return;
            }
        }
        let Sequence::Indexed(indices) = &mut self.sequence else {
            unreachable!()
        };
        let i = core::mem::replace(&mut indices[slot], GAP);
        indices[width + i as usize] = GAP;
        self.gaps += 1;
    }

    #[inline]
    pub fn restore(&mut self, width: usize, slot: usize) {
        match &mut self.sequence {
            Sequence::Recent { slots, used } => {
                let i = *used as usize - self.gaps as usize;
                if slots[i] != slot as u32 {
                    let j = slots[i..*used as usize]
                        .iter()
                        .position(|&s| s as usize == slot)
                        .expect("absent key");
                    slots.swap(i, i + j);
                }
            }
            Sequence::Indexed(indices) => {
                if indices.len() == indices.capacity() || indices.len() - width >= GAP as usize {
                    Self::pack(indices, width);
                }
                indices[slot] = (indices.len() - width) as u32;
                indices.push_reserved(slot as u32);
            }
        }
        self.gaps -= 1;
    }

    #[inline(never)]
    fn pack(indices: &mut StdVec<u32>, width: usize) {
        let (ranks, log) = indices.split_at_mut(width);
        let mut used = 0;
        for i in 0..log.len() {
            let slot = log[i];
            if slot != GAP {
                ranks[slot as usize] = used as u32;
                log[used] = slot;
                used += 1;
            }
        }
        indices.truncate(width + used);
    }
}
