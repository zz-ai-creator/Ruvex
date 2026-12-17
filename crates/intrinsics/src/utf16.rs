//! Pure code-unit operations for ECMAScript Strings. No Unicode scalar conversion
//! is performed by search, indexing, trimming or splitting.
use alloc::vec::Vec;
use ruvex_heap::StorageError;

pub fn trim_bounds(units: &[u16], left: bool, right: bool) -> (usize, usize) {
    let mut start = 0;
    let mut end = units.len();
    if left {
        while start < end && ruvex_value::trim_char(units[start]) {
            start += 1;
        }
    }
    if right {
        while start < end && ruvex_value::trim_char(units[end - 1]) {
            end -= 1;
        }
    }
    (start, end)
}

pub fn first_unpaired(units: &[u16]) -> Option<usize> {
    let mut i = 0;
    while i < units.len() {
        match units[i] {
            0xd800..=0xdbff if matches!(units.get(i + 1), Some(0xdc00..=0xdfff)) => i += 2,
            0xd800..=0xdfff => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// Return a match in the supplied window, including overlaps for reverse
/// search. Small patterns need no scratch storage. Long patterns use a
/// bounded prefix table to avoid repeated rescans of a shared prefix.
pub fn locate(
    text: &[u16],
    pattern: &[u16],
    last: bool,
    available: usize,
) -> Result<Option<usize>, StorageError> {
    if pattern.is_empty() {
        return Ok(Some(if last { text.len() } else { 0 }));
    }
    if pattern.len() > text.len() {
        return Ok(None);
    }
    if pattern.len() <= 16 {
        let mut windows = text.windows(pattern.len());
        return Ok(if last {
            windows.rposition(|s| s == pattern)
        } else {
            windows.position(|s| s == pattern)
        });
    }
    if pattern.len() > available / size_of::<usize>() {
        return Err(StorageError::Limit);
    }
    let mut prefix = Vec::new();
    prefix
        .try_reserve_exact(pattern.len())
        .map_err(|_| StorageError::Allocation)?;
    prefix.push(0);
    let mut len = 0;
    for &unit in &pattern[1..] {
        while len != 0 && unit != pattern[len] {
            len = prefix[len - 1];
        }
        if unit == pattern[len] {
            len += 1;
        }
        prefix.push(len);
    }
    len = 0;
    let mut found = None;
    for (i, &unit) in text.iter().enumerate() {
        while len != 0 && unit != pattern[len] {
            len = prefix[len - 1];
        }
        if unit == pattern[len] {
            len += 1;
        }
        if len == pattern.len() {
            found = Some(i + 1 - len);
            if !last {
                break;
            }
            len = prefix[len - 1];
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_does_not_follow_rust_unicode_whitespace() {
        let mut count = 0;
        for c in 0..=u16::MAX {
            let trimmed = trim_bounds(&[c, 65, c], true, true) == (1, 2);
            let expected = char::from_u32(u32::from(c)).is_some_and(char::is_whitespace)
                && c != 0x85
                || c == 0xfeff;
            assert_eq!(trimmed, expected, "U+{c:04X}");
            count += usize::from(trimmed);
        }
        assert_eq!(count, 25);
        assert_eq!(trim_bounds(&[9, 10], true, true), (2, 2));
        assert_eq!(trim_bounds(&[9, 10], false, true), (0, 0));
    }

    #[test]
    fn surrogate_boundaries_are_preserved() {
        assert_eq!(first_unpaired(&[0xd800, 0xdc00, 0xdbff, 0xdfff]), None);
        assert_eq!(first_unpaired(&[1, 0xd800, 0xd800, 0xdc00]), Some(1));
        assert_eq!(first_unpaired(&[0xd800, 0xdc00, 0xdc00]), Some(2));
        assert_eq!(first_unpaired(&[1, 2, 0xdbff]), Some(2));
    }

    #[test]
    fn prefix_table_matches_independent_windows() {
        for n in [0usize, 1, 3, 16, 17, 19, 32, 47, 69] {
            for m in 0..=50 {
                for step in 1..=7 {
                    let s: Vec<u16> = (0..n).map(|i| (i % step) as u16).collect();
                    let p: Vec<u16> = (0..m).map(|i| ((i + 1) % step) as u16).collect();
                    let mut positions = (0..=n).filter(|&i| s[i..].starts_with(&p));
                    assert_eq!(
                        locate(&s, &p, false, 512).unwrap(),
                        positions.clone().next()
                    );
                    assert_eq!(locate(&s, &p, true, 512).unwrap(), positions.next_back());
                }
            }
        }
        assert_eq!(
            locate(&[1; 20], &[1; 17], false, 0),
            Err(StorageError::Limit)
        );
        assert_eq!(locate(&[1; 8], &[1; 17], false, 0), Ok(None));
    }
}
