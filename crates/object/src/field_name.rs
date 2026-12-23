//! Borrow stored keys and format virtual indices without allocation.
use core::ops::Deref;

#[derive(Debug)]
pub struct FieldName<'a>(Name<'a>);
#[derive(Debug)]
enum Name<'a> {
    Borrowed(&'a [u16]),
    Decimal([u16; 10], u8),
}
impl Deref for FieldName<'_> {
    type Target = [u16];
    fn deref(&self) -> &Self::Target {
        match &self.0 {
            Name::Borrowed(key) => key,
            Name::Decimal(units, at) => &units[*at as usize..],
        }
    }
}
impl PartialEq<&[u16]> for FieldName<'_> {
    fn eq(&self, other: &&[u16]) -> bool {
        &**self == *other
    }
}
impl<'a> FieldName<'a> {
    pub fn borrowed(k: &'a [u16]) -> Self {
        Self(Name::Borrowed(k))
    }
    pub fn index(mut n: u32) -> Self {
        let mut units = [0; 10];
        let mut at = 10;
        loop {
            at -= 1;
            let q = ((u64::from(n) * 0xcccc_cccd) >> 35) as u32;
            units[at] = 48 + (n - q * 10) as u16;
            n = q;
            if n == 0 {
                break;
            }
        }
        Self(Name::Decimal(units, at as u8))
    }
}

impl PartialEq for FieldName<'_> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}
#[cfg(test)]
impl PartialEq<alloc::vec::Vec<u16>> for FieldName<'_> {
    fn eq(&self, other: &alloc::vec::Vec<u16>) -> bool {
        &**self == other.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn decimal_keys_match_borrowed_spellings_at_all_widths() {
        for n in (0..=100_001).chain([
            999_999,
            1_000_000,
            9_999_999,
            10_000_000,
            99_999_999,
            100_000_000,
            999_999_999,
            1_000_000_000,
            u32::MAX - 1,
            u32::MAX,
        ]) {
            let key = n.to_string().encode_utf16().collect::<alloc::vec::Vec<_>>();
            assert_eq!(FieldName::index(n), FieldName::borrowed(&key));
        }
    }
}
