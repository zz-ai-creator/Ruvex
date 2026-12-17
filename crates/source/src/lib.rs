//! Source positions use UTF-8 byte offsets in the initial text entry.
#![no_std]

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: u32, end: u32) -> Option<Self> {
        (start <= end).then_some(Self { start, end })
    }
    pub fn in_text(self, s: &str) -> Option<&str> {
        s.get(self.start as usize..self.end as usize)
    }
    pub fn utf16_range(self, s: &str) -> Option<(usize, usize)> {
        let start = s.get(..self.start as usize)?.encode_utf16().count();
        let end = start + self.in_text(s)?.encode_utf16().count();
        Some((start, end))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offsets_respect_boundaries() {
        let s = "ab🌲c";
        assert_eq!(Span::new(2, 6).unwrap().utf16_range(s), Some((2, 4)));
        assert_eq!(Span::new(3, 6).unwrap().in_text(s), None);
        assert!(Span::new(2, 1).is_none());
    }
}
