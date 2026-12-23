//! Prefix matching for canonical, extension-free language identifiers.
//! The CLDR main inventory shares the Unicode license in this directory.
const DATA: &str = include_str!("locales.txt");

const fn count() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < DATA.len() {
        if DATA.as_bytes()[i] == b'\n' {
            n += 1;
        }
        i += 1;
    }
    n
}

// Compact byte offsets avoid a table of relocatable slice pointers.
static STARTS: [u16; count()] = {
    assert!(DATA.len() <= u16::MAX as usize);
    assert!(DATA.as_bytes()[DATA.len() - 1] == b'\n');
    let mut starts = [0; count()];
    let mut i = 0;
    let mut n = 0;
    while i < DATA.len() {
        if i == 0 || DATA.as_bytes()[i - 1] == b'\n' {
            starts[n] = i as u16;
            n += 1;
        }
        i += 1;
    }
    starts
};

fn entry(i: usize) -> &'static str {
    let end = STARTS.get(i + 1).map_or(DATA.len(), |&n| usize::from(n));
    DATA[usize::from(STARTS[i])..end].trim_end_matches(['\r', '\n'])
}

pub(super) fn prefix(mut base: &str) -> Option<&str> {
    loop {
        let mut lo = 0;
        let mut hi = STARTS.len();
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            match entry(mid).cmp(base) {
                core::cmp::Ordering::Equal => return Some(base),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        base = base.rsplit_once('-')?.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_entries_are_sorted_and_match_exactly() {
        let mut previous = "";
        for tag in DATA.lines() {
            assert!(previous < tag);
            assert_eq!(prefix(tag), Some(tag));
            previous = tag;
        }
        assert_eq!(prefix("ar-SA-abcde"), Some("ar-SA"));
        assert_eq!(prefix("de-XX"), Some("de"));
        assert_eq!(prefix("und-SA"), None);
        assert_eq!(prefix("qfz"), None);
    }
}
