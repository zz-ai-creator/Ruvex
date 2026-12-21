use crate::{Handle, Heap, PayloadKey};
use core::ops::Range;

/// Last successful match in this realm. The writable input alias can
/// diverge from the immutable string backing the saved capture spans.
pub struct RegExpStatics {
    pub input: PayloadKey,
    pub subject: PayloadKey,
    pub span: Range<usize>,
    pub captures: [Range<usize>; 9],
    pub last: Range<usize>,
}
impl Default for RegExpStatics {
    fn default() -> Self {
        Self {
            input: PayloadKey::Empty,
            subject: PayloadKey::Empty,
            span: 0..0,
            captures: Default::default(),
            last: 0..0,
        }
    }
}
impl RegExpStatics {
    pub(crate) fn roots(&self) -> [Option<Handle>; 2] {
        [self.input, self.subject].map(|k| match k {
            PayloadKey::Dynamic(h) | PayloadKey::Unit(h, _) => Some(h),
            _ => None,
        })
    }
}
impl Heap {
    pub fn regexp_statics(&mut self) -> &mut RegExpStatics {
        &mut self.regexp_statics
    }
}
