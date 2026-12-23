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

pub fn quote_json(units: &[u16], available: usize) -> Result<Vec<u16>, StorageError> {
    let mut size = 2usize;
    for i in 0..units.len() {
        let width = match escape(units, i) {
            None => 1,
            Some(b'u') => 6,
            Some(_) => 2,
        };
        size = size.checked_add(width).ok_or(StorageError::Limit)?;
    }
    if text_charge(size)? > available {
        return Err(StorageError::Limit);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(size)
        .map_err(|_| StorageError::Allocation)?;
    output.push(34);
    // Every escape expands at least one unit. Equal size therefore proves
    // the original spelling can be copied without a second escape scan.
    if size - 2 == units.len() {
        output.extend_from_slice(units);
        output.push(34);
        return Ok(output);
    }
    for (i, &ch) in units.iter().enumerate() {
        if let Some(code) = escape(units, i) {
            output.push(92);
            output.push(u16::from(code));
            if code == b'u' {
                for shift in [12, 8, 4, 0] {
                    let digit = (ch >> shift) & 15;
                    output.push(b"0123456789abcdef"[digit as usize].into());
                }
            }
        } else {
            output.push(ch);
        }
    }
    output.push(34);
    debug_assert_eq!(output.len(), size);
    Ok(output)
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
            assert_eq!(quote_json(units, space), Ok(expected));
            assert_eq!(quote_json(units, space - 1), Err(StorageError::Limit));
        }
    }
}
