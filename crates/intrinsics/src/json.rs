//! QuoteJSONString keeps valid UTF-16 pairs and escapes each unpaired unit.
use alloc::vec::Vec;
use ruvex_heap::{StorageError, text_charge};

fn escape(units: &[u16], index: usize) -> Option<u8> {
    Some(match units[index] {
        8 => b'b',
        9 => b't',
        10 => b'n',
        12 => b'f',
        13 => b'r',
        34 => b'"',
        92 => b'\\',
        0xd800..=0xdbff if matches!(units.get(index + 1), Some(0xdc00..=0xdfff)) => return None,
        0xdc00..=0xdfff if index > 0 && matches!(units[index - 1], 0xd800..=0xdbff) => return None,
        0..=31 | 0xd800..=0xdfff => b'u',
        _ => return None,
    })
}

// Reduce independent lanes so the compiler can vectorize the common case.
// Surrogate pairs crossing a block boundary go through the scalar encoder.
fn plain_text(units: &[u16]) -> bool {
    // Both output forms must use scalar escaping in the general build.
    if cfg!(feature = "disable-json-plain-text") {
        return false;
    }
    fn special(ch: u16) -> bool {
        (ch < 32) | (ch == 34) | (ch == 92) | ((ch & 0xf800) == 0xd800)
    }
    let mut blocks = units.chunks_exact(8);
    for block in &mut blocks {
        if block.iter().fold(false, |any, &ch| any | special(ch)) {
            return false;
        }
    }
    !blocks.remainder().iter().copied().any(special)
}

pub fn quote_json(units: &[u16], available: usize) -> Result<Vec<u16>, StorageError> {
    let plain = units.len() >= 16 && plain_text(units);
    let mut size = 2usize;
    if plain {
        size = size.checked_add(units.len()).ok_or(StorageError::Limit)?;
    } else {
        for i in 0..units.len() {
            let width = match escape(units, i) {
                None => 1,
                Some(b'u') => 6,
                Some(_) => 2,
            };
            size = size.checked_add(width).ok_or(StorageError::Limit)?;
        }
    }
    if text_charge(size)? > available {
        return Err(StorageError::Limit);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(size)
        .map_err(|_| StorageError::Allocation)?;
    if plain {
        output.push(34);
        output.extend_from_slice(units);
        output.push(34);
        return Ok(output);
    }
    write_quoted(units, |unit| {
        output.push(unit);
        Some(())
    })
    .ok_or(StorageError::Kind)?;
    debug_assert_eq!(output.len(), size);
    Ok(output)
}

/// Write into private scratch space. Only a successful prefix may be
/// published. Insufficient space leaves the destination unspecified.
pub fn quote_json_into(units: &[u16], dst: &mut [u16]) -> Option<usize> {
    if units.len() > dst.len().checked_sub(2)? {
        return None;
    }
    if units.len() >= 16 && plain_text(units) {
        let end = units.len() + 1;
        dst[0] = 34;
        dst[1..end].copy_from_slice(units);
        dst[end] = 34;
        return Some(end + 1);
    }
    let mut used = 0;
    write_quoted(units, |unit| {
        *dst.get_mut(used)? = unit;
        used += 1;
        Some(())
    })?;
    Some(used)
}

fn write_quoted(units: &[u16], mut put: impl FnMut(u16) -> Option<()>) -> Option<()> {
    put(34)?;
    for (i, &ch) in units.iter().enumerate() {
        if let Some(code) = escape(units, i) {
            put(92)?;
            put(u16::from(code))?;
            if code == b'u' {
                for shift in [12, 8, 4, 0] {
                    let digit = (ch >> shift) & 15;
                    put(b"0123456789abcdef"[digit as usize].into())?;
                }
            }
        } else {
            put(ch)?;
        }
    }
    put(34)?;
    Some(())
}

/// Validate one JSON primitive without converting the number or decoding
/// strings. Leading and trailing JSON whitespace are forbidden for raw text.
pub fn valid_raw_json(units: &[u16]) -> bool {
    match units {
        [110, 117, 108, 108] | [116, 114, 117, 101] | [102, 97, 108, 115, 101] => true,
        [34, body @ .., 34] => {
            let mut iter = body.iter().copied();
            while let Some(ch) = iter.next() {
                match ch {
                    0..=31 | 34 => return false,
                    92 => match iter.next() {
                        Some(34 | 47 | 92 | 98 | 102 | 110 | 114 | 116) => {}
                        Some(117) => {
                            for _ in 0..4 {
                                if !matches!(iter.next(), Some(48..=57 | 65..=70 | 97..=102)) {
                                    return false;
                                }
                            }
                        }
                        _ => return false,
                    },
                    _ => {}
                }
            }
            true
        }
        _ => number(units),
    }
}
fn number(units: &[u16]) -> bool {
    let mut text = units.strip_prefix(&[45]).unwrap_or(units);
    fn digits(text: &mut &[u16]) -> bool {
        let size = text.iter().take_while(|&&u| (48..=57).contains(&u)).count();
        *text = &text[size..];
        size != 0
    }
    if let Some(rest) = text.strip_prefix(&[48]) {
        text = rest
    } else if !digits(&mut text) {
        return false;
    }
    if let Some(rest) = text.strip_prefix(&[46]) {
        text = rest;
        if !digits(&mut text) {
            return false;
        }
    }
    if let [69 | 101, rest @ ..] = text {
        text = if let [43 | 45, x @ ..] = rest {
            x
        } else {
            rest
        };
        if !digits(&mut text) {
            return false;
        }
    }
    text.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_text_preserves_spelling_but_rejects_incomplete_tokens() {
        for s in [
            "null",
            "true",
            "false",
            "-0",
            "0.02e-07",
            "1E+9",
            "1e900",
            r#""""#,
            r#""\"\\\/\b\f\n\r\t\uD800""#,
        ] {
            assert!(valid_raw_json(&s.encode_utf16().collect::<Vec<_>>()), "{s}");
        }
        assert!(valid_raw_json(&[34, 0xd800, 34]));
        for s in [
            "",
            " ",
            " null",
            "true ",
            "01",
            "-.1",
            "+1",
            "-",
            "0.",
            "-01",
            "1e",
            "0e-",
            "0x20",
            "1e2.0",
            "false\n",
            "NaN",
            "[]",
            "{}",
            r#""\x00""#,
            r#""\u2""#,
            r#""\u000z""#,
            "\"a\n\"",
            "\"a\"\"",
            "\"\\\"",
        ] {
            assert!(
                !valid_raw_json(&s.encode_utf16().collect::<Vec<_>>()),
                "{s}"
            );
        }
    }

    #[test]
    fn plain_blocks_match_scalar_quoting_at_boundaries() {
        for len in [15, 16, 17, 23, 24, 25, 65] {
            for i in 0..len {
                for ch in [
                    0, 31, 32, 34, 92, 0x4e00, 0xd7ff, 0xd800, 0xdfff, 0xe000, 0xffff,
                ] {
                    let mut input = alloc::vec![97; len];
                    input[i] = ch;
                    let mut expected = Vec::new();
                    write_quoted(&input, |u| {
                        expected.push(u);
                        Some(())
                    })
                    .unwrap();
                    let size = expected.len();
                    let budget = text_charge(size).unwrap();
                    let mut dst = alloc::vec![42; size + 1];
                    assert_eq!(quote_json_into(&input, &mut dst), Some(size));
                    assert_eq!(dst[size], 42);
                    assert_eq!(&dst[..size], expected);
                    assert_eq!(quote_json_into(&input, &mut dst[..size - 1]), None);
                    assert_eq!(quote_json(&input, budget), Ok(expected));
                    assert_eq!(quote_json(&input, budget - 1), Err(StorageError::Limit));
                }
            }
        }
    }

    #[test]
    fn string_controls_and_surrogates_fit_exactly() {
        for (units, want) in [
            (
                &[0, 8, 9, 10, 12, 13, 27, 34, 47, 92][..],
                r#""\u0000\b\t\n\f\r\u001b\"/\\""#,
            ),
            (
                &[0xd800, 0xd83d, 0xde42, 0xdfff][..],
                "\"\\ud800\u{1f642}\\udfff\"",
            ),
            (&[0xdfff, 0xd800][..], r#""\udfff\ud800""#),
        ] {
            let expected = want.encode_utf16().collect::<Vec<_>>();
            let space = text_charge(expected.len()).unwrap();
            let mut scratch = alloc::vec![0; expected.len()];
            assert_eq!(quote_json_into(units, &mut scratch), Some(expected.len()));
            assert_eq!(scratch, expected);
            scratch.pop();
            assert_eq!(quote_json_into(units, &mut scratch), None);
            assert_eq!(quote_json(units, space), Ok(expected));
            assert_eq!(quote_json(units, space - 1), Err(StorageError::Limit));
        }
    }
}
