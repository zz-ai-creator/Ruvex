//! UTF-16 input and output for the byte array codecs. A syntax error
//! preserves the prefix written by complete chunks.
use alloc::vec::Vec;
use ruvex_heap::StorageError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Last {
    Loose,
    Strict,
    Stop,
}
#[derive(Debug)]
pub struct Decoded {
    pub bytes: Vec<u8>,
    pub read: usize,
    pub invalid: bool,
}
const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const HEX: &[u8; 16] = b"0123456789abcdef";

fn space(unit: u16) -> bool {
    matches!(unit, 9 | 10 | 12 | 13 | 32)
}
fn sextet(unit: u16, url: bool) -> Option<u8> {
    Some(match u8::try_from(unit).ok()? {
        x @ b'A'..=b'Z' => x - b'A',
        x @ b'a'..=b'z' => x - b'a' + 26,
        x @ b'0'..=b'9' => x - b'0' + 52,
        b'+' if !url => 62,
        b'-' if url => 62,
        b'/' if !url => 63,
        b'_' if url => 63,
        _ => return None,
    })
}

impl Decoded {
    fn push(&mut self, bytes: &[u8], budget: usize) -> Result<(), StorageError> {
        let wanted = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .ok_or(StorageError::Limit)?;
        if wanted > budget {
            return Err(StorageError::Limit);
        }
        if wanted > self.bytes.capacity() {
            let next = wanted.max(self.bytes.capacity().saturating_mul(2).max(16).min(budget));
            self.bytes.try_reserve_exact(next - self.bytes.len())?;
            if self.bytes.capacity() > budget {
                return Err(StorageError::Limit);
            }
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn fail(mut self) -> Self {
        self.invalid = true;
        self
    }
}

fn empty() -> Decoded {
    Decoded {
        bytes: Vec::new(),
        read: 0,
        invalid: false,
    }
}

pub fn decode_hex(input: &[u16], max: usize, budget: usize) -> Result<Decoded, StorageError> {
    let mut out = empty();
    if !input.len().is_multiple_of(2) {
        return Ok(out.fail());
    }
    for pair in input.chunks_exact(2).take(max) {
        let digit = |v: u16| char::from_u32(v.into()).and_then(|c| c.to_digit(16));
        let (Some(a), Some(b)) = (digit(pair[0]), digit(pair[1])) else {
            return Ok(out.fail());
        };
        out.push(&[(a * 16 + b) as u8], budget)?;
        out.read += 2;
    }
    Ok(out)
}

pub fn decode(
    input: &[u16],
    url: bool,
    last: Last,
    max: usize,
    budget: usize,
) -> Result<Decoded, StorageError> {
    let mut out = empty();
    let mut chunk = 0u32;
    let mut count = 0;
    let mut pos = 0;
    while out.bytes.len() < max {
        while pos < input.len() && space(input[pos]) {
            pos += 1
        }
        if pos == input.len() || input[pos] == b'=' as u16 {
            if pos == input.len() {
                if count != 0 && last == Last::Stop {
                    break;
                }
                if count == 1 || (last == Last::Strict && count != 0) {
                    return Ok(out.fail());
                }
            } else {
                if count < 2 {
                    return Ok(out.fail());
                }
                pos += 1;
                while pos < input.len() && space(input[pos]) {
                    pos += 1
                }
                if count == 2 {
                    if pos == input.len() && last == Last::Stop {
                        break;
                    }
                    if input.get(pos) != Some(&(b'=' as u16)) {
                        return Ok(out.fail());
                    }
                    pos += 1;
                    while pos < input.len() && space(input[pos]) {
                        pos += 1
                    }
                }
                if pos != input.len() {
                    return Ok(out.fail());
                }
            }
            if count != 0 {
                let unused = if count == 2 { 4 } else { 2 };
                if last == Last::Strict && chunk & ((1 << unused) - 1) != 0 {
                    return Ok(out.fail());
                }
                let tail = (chunk >> unused).to_be_bytes();
                out.push(&tail[5 - count..], budget)?;
            }
            out.read = input.len();
            break;
        }
        let Some(value) = sextet(input[pos], url) else {
            return Ok(out.fail());
        };
        if count > max - out.bytes.len() {
            break;
        }
        pos += 1;
        chunk = (chunk << 6) | u32::from(value);
        count += 1;
        if count == 4 {
            out.push(&chunk.to_be_bytes()[1..], budget)?;
            out.read = pos;
            count = 0;
            chunk = 0;
        }
    }
    Ok(out)
}

pub fn encode(
    bytes: &[u8],
    hex: bool,
    url: bool,
    omit: bool,
    budget: usize,
) -> Result<Vec<u16>, StorageError> {
    let n = bytes.len();
    let length = if hex {
        n.checked_mul(2)
    } else if omit {
        n.checked_mul(4).map(|x| x.div_ceil(3))
    } else {
        n.div_ceil(3).checked_mul(4)
    }
    .ok_or(StorageError::Limit)?;
    if length > budget / 2 {
        return Err(StorageError::Limit);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(length)?;
    if out.capacity() > budget / 2 {
        return Err(StorageError::Limit);
    }
    if hex {
        for &b in bytes {
            out.extend([
                u16::from(HEX[(b >> 4) as usize]),
                u16::from(HEX[(b & 15) as usize]),
            ]);
        }
    } else {
        let alphabet = if url { URL } else { STD };
        for part in bytes.chunks(3) {
            let mut word = [0u8; 4];
            word[1..=part.len()].copy_from_slice(part);
            let v = u32::from_be_bytes(word);
            for i in 0..=part.len() {
                out.push(u16::from(alphabet[((v >> (18 - 6 * i)) & 63) as usize]));
            }
        }
        out.resize(length, u16::from(b'='));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn all_byte_values_and_tails_round_trip() {
        let source: Vec<_> = (0u8..=255).collect();
        for n in 0..=source.len() {
            let data = &source[..n];
            let text = encode(data, true, false, false, 2048).unwrap();
            let d = decode_hex(&text, 512, 512).unwrap();
            assert_eq!(d.bytes, data);
            assert_eq!(d.read, text.len());
            assert!(!d.invalid);
            for url in [false, true] {
                for omit in [false, true] {
                    let text = encode(data, false, url, omit, 2048).unwrap();
                    let d = decode(
                        &text,
                        url,
                        if omit { Last::Loose } else { Last::Strict },
                        512,
                        512,
                    )
                    .unwrap();
                    assert_eq!(d.bytes, data);
                    assert_eq!(d.read, text.len());
                    assert!(!d.invalid)
                }
            }
        }
    }
    #[test]
    fn boundaries_padding_truncated_chunks_and_storage_limits() {
        for (text, last, limit, read, n, invalid) in [
            ("A", Last::Loose, 4, 0, 0, true),
            ("AB==", Last::Strict, 1, 0, 0, true),
            ("AB==", Last::Loose, 1, 4, 1, false),
            ("AB=", Last::Stop, 2, 0, 0, false),
            ("AAAA AA", Last::Stop, 4, 4, 3, false),
            ("AAAA AA", Last::Strict, 4, 4, 3, true),
            ("AAAA  ", Last::Loose, 3, 4, 3, false),
            ("AAAA  ", Last::Loose, 4, 6, 3, false),
            ("  AA = =", Last::Strict, 2, 8, 1, false),
            ("AA%", Last::Loose, 1, 0, 0, true),
            ("AAA", Last::Loose, 1, 0, 0, false),
            ("AA==!", Last::Stop, 3, 0, 0, true),
            ("!", Last::Strict, 0, 0, 0, false),
        ] {
            let d = decode(&units(text), false, last, limit, 64).unwrap();
            assert_eq!(
                (d.read, d.bytes.len(), d.invalid),
                (read, n, invalid),
                "{text}"
            );
        }
        assert!(decode_hex(&units("A"), 0, 0).unwrap().invalid);
        assert_eq!(
            decode_hex(&units("FF"), 1, 0).unwrap_err(),
            StorageError::Limit
        );
        assert_eq!(
            encode(&[0], false, false, false, 7),
            Err(StorageError::Limit)
        );
    }
}
