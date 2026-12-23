//! ECMAScript Canonicalize equivalence classes. Each cycle covers all
//! spellings, including classes with more than two members.
use super::{Scoped, cycles, word};

fn next(cp: u32, unicode: bool) -> u32 {
    let table = if unicode {
        cycles::SIMPLE
    } else {
        cycles::LEGACY
    };
    let i = table.partition_point(|&(_, hi, _)| hi < cp);
    match table.get(i) {
        Some(&(lo, _, target)) if lo <= cp => {
            let offset = cp - lo;
            if target == 0 {
                lo + (offset ^ 1)
            } else {
                target + offset
            }
        }
        _ => cp,
    }
}

impl Scoped<'_> {
    pub(super) fn in_range(&self, cp: u32, lo: u32, hi: u32) -> bool {
        if (lo..=hi).contains(&cp) {
            return true;
        }
        if !self.ignore_case {
            return false;
        }
        if cp < 128 && hi < 128 {
            return (cp as u8).is_ascii_alphabetic() && (lo..=hi).contains(&(cp ^ 32));
        }
        let mut member = next(cp, self.unicode);
        while member != cp {
            if (lo..=hi).contains(&member) {
                return true;
            }
            member = next(member, self.unicode);
        }
        false
    }
    // Under /u, complement the property before case closure. An outer
    // negated bracket class still negates the resulting union afterwards.
    pub(super) fn property(&self, cp: u32, start: u16, end: u16, negative: bool) -> bool {
        let ranges = &super::sets::RANGES[start as usize..end as usize];
        let mut member = cp;
        loop {
            let i = ranges.partition_point(|&(_, hi)| hi < member);
            if ranges.get(i).is_some_and(|&(lo, _)| lo <= member) != negative {
                return true;
            }
            if !self.ignore_case {
                return false;
            }
            member = next(member, true);
            if member == cp {
                return false;
            }
        }
    }
    pub(super) fn is_word(&self, cp: u32) -> bool {
        word(cp)
            || self.unicode
                && self.ignore_case
                && cp >= 128
                && (self.in_range(cp, 65, 90) || self.in_range(cp, 97, 122))
    }
    pub(super) fn same_text(&self, left: &[u16], right: &[u16]) -> bool {
        if left == right {
            return true;
        }
        if !self.ignore_case || left.len() != right.len() {
            return false;
        }
        // Both equivalence tables preserve UTF-16 width.
        let mut i = 0;
        while i < left.len() {
            let (Some((a, n)), Some((b, m))) = (self.read(left, i), self.read(right, i)) else {
                return false;
            };
            if n != m || !self.in_range(a, b, b) {
                return false;
            }
            i += n;
        }
        true
    }
}

pub(super) fn representative(cp: u32) -> u32 {
    let mut key = cp;
    let mut other = next(cp, true);
    while other != cp {
        key = key.min(other);
        other = next(other, true);
    }
    key
}
