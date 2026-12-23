//! Unicode CLDR 48 display names. See UNICODE-LICENSE.txt.
//! Little-endian dictionary indexes reference a shared NUL-terminated UTF-8 pool.
use super::affixes;
use alloc::{borrow::Cow, string::String};

const DATA: &[u8] = include_bytes!("names.dat");
fn offset(bytes: &[u8]) -> usize {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]) as usize
}
fn text(pool: &'static [u8], index: &[u8]) -> Option<&'static str> {
    let bytes = pool.get(offset(index)..)?;
    core::str::from_utf8(&bytes[..bytes.iter().position(|&x| x == 0)?]).ok()
}

struct Index {
    tags: &'static [[u8; 6]],
    codes: &'static [[u8; 3]],
    records: &'static [[u8; 5]],
    pool: &'static [u8],
}
impl Index {
    fn load() -> Self {
        let tags = u16::from_le_bytes([DATA[0], DATA[1]]) as usize;
        let codes = u16::from_le_bytes([DATA[2], DATA[3]]) as usize;
        let rows = u32::from_le_bytes([DATA[4], DATA[5], DATA[6], DATA[7]]) as usize;
        let (tags, rest) = DATA[8..].split_at(6 * tags);
        let (codes, rest) = rest.split_at(3 * codes);
        let (records, pool) = rest.split_at(5 * rows);
        Self {
            tags: tags.as_chunks().0,
            codes: codes.as_chunks().0,
            records: records.as_chunks().0,
            pool,
        }
    }
    fn lookup(&self, mut tag: &str, key: &str) -> Option<&'static str> {
        let code = self
            .codes
            .binary_search_by(|row| text(self.pool, row).unwrap_or("").cmp(key))
            .ok()? as u16;
        loop {
            if let Ok(i) = self
                .tags
                .binary_search_by(|row| text(self.pool, row).unwrap_or("").cmp(tag))
            {
                let start = offset(&self.tags[i][3..]);
                let end = self
                    .tags
                    .get(i + 1)
                    .map_or(self.records.len(), |r| offset(&r[3..]));
                let block = self.records.get(start..end)?;
                if let Ok(j) =
                    block.binary_search_by_key(&code, |r| u16::from_le_bytes([r[0], r[1]]))
                {
                    return text(self.pool, &block[j][2..]);
                }
            }
            if tag == "root" {
                return None;
            }
            tag = affixes::parent(tag);
        }
    }
    fn name(&self, tag: &str, prefix: u8, code: &str, width: &str) -> Option<&'static str> {
        let mut buf = [0; 64];
        buf[0] = prefix;
        let n = code.len() + 1;
        buf.get_mut(1..n)?.copy_from_slice(code.as_bytes());
        for suffix in match width {
            "narrow" => &[":narrow", ":short", ""][..],
            "short" => &[":short", ""][..],
            _ => &[""][..],
        } {
            let end = n + suffix.len();
            buf.get_mut(n..end)?.copy_from_slice(suffix.as_bytes());
            if let Some(v) = self.lookup(tag, core::str::from_utf8(&buf[..end]).ok()?) {
                return Some(v);
            }
        }
        None
    }
}

pub(super) fn display(
    locale: &str,
    kind: &str,
    code: &str,
    style: &str,
    dialect: bool,
) -> Option<Cow<'static, str>> {
    let data = Index::load();
    let tag = super::lists::data_tag(locale);
    let prefix = match kind {
        "language" => b'l',
        "region" => b'r',
        "script" => b's',
        "calendar" => b'c',
        "currency" => b'm',
        "dateTimeField" => b'f',
        _ => return None,
    };
    if kind != "language" || !code.contains('-') || dialect {
        if let Some(v) = data.name(tag, prefix, code, style) {
            return Some(Cow::Borrowed(v));
        }
        if kind != "language" {
            return None;
        }
    }
    let (language, qualifiers) = code.split_once('-')?;
    let base = data.name(tag, b'l', language, style)?;
    let separator = data.lookup(tag, "localeSeparator").unwrap_or("{0}, {1}");
    let pattern = data.lookup(tag, "localePattern").unwrap_or("{0} ({1})");
    let mut details = String::new();
    for part in qualifiers.split('-') {
        let key = match part.len() {
            2 | 3 => b'r',
            4 if part.as_bytes()[0].is_ascii_alphabetic() => b's',
            _ => b'v',
        };
        let name = data.name(tag, key, part, style)?;
        if !details.is_empty() {
            details.push_str(separator.strip_prefix("{0}")?.strip_suffix("{1}")?)
        }
        details.push_str(name);
        if details.len() > 4096 {
            return None;
        }
    }
    Some(Cow::Owned(
        pattern.replace("{0}", base).replace("{1}", &details),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_dictionary_is_sorted_and_addressable() {
        let data = Index::load();
        assert_eq!(offset(&data.tags[0][3..]), 0);
        for pair in data.tags.windows(2) {
            assert!(text(data.pool, &pair[0]).unwrap() < text(data.pool, &pair[1]).unwrap());
        }
        for pair in data.codes.windows(2) {
            assert!(text(data.pool, &pair[0]).unwrap() < text(data.pool, &pair[1]).unwrap());
        }
        for (i, tag) in data.tags.iter().enumerate() {
            let start = offset(&tag[3..]);
            let end = data
                .tags
                .get(i + 1)
                .map_or(data.records.len(), |r| offset(&r[3..]));
            assert!(start < end);
            let mut previous = None;
            for record in &data.records[start..end] {
                let code = u16::from_le_bytes([record[0], record[1]]) as usize;
                assert!(previous.is_none_or(|p| p < code) && code < data.codes.len());
                previous = Some(code);
                assert!(!text(data.pool, &record[2..]).unwrap().is_empty());
            }
        }
    }
}
