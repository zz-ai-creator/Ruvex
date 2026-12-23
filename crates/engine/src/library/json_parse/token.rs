//! Strict JSON tokens over the original UTF-16 input. Keep the source
//! offsets independent of decoded length, including surrogate escapes.
use super::*;
use alloc::{borrow::Cow, vec::Vec};

pub(super) fn skip(s: &[u16], p: &mut usize) {
    while matches!(s.get(*p), Some(9 | 10 | 13 | 32)) {
        *p += 1
    }
}

fn hex(u: u16) -> Result<u16, Failure> {
    match u {
        48..=57 => Ok(u - 48),
        65..=70 => Ok(u - 55),
        97..=102 => Ok(u - 87),
        _ => Err(SYNTAX),
    }
}

pub(super) const SHORT_NAME: usize = 32;

/// Validate a bounded, unescaped key without allocating a temporary string.
/// The saved input remains rooted while the value is parsed.
pub(super) fn short_name(s: &[u16], start: usize) -> Option<&[u16]> {
    let [34, tail @ ..] = s.get(start..)? else {
        return None;
    };
    let end = tail
        .iter()
        .take(SHORT_NAME + 1)
        .position(|u| matches!(*u, 0..=31 | 34 | 92))?;
    (tail[end] == 34).then_some(&tail[..end])
}

pub(super) fn string<'a>(
    s: &'a [u16],
    p: &mut usize,
    available: usize,
) -> Result<Cow<'a, [u16]>, Failure> {
    if s.get(*p) != Some(&34) {
        return Err(SYNTAX);
    }
    *p += 1;
    let begin = *p;
    let mut escaped = false;
    loop {
        let unit = *s.get(*p).ok_or(SYNTAX)?;
        *p += 1;
        match unit {
            34 => break,
            92 => {
                escaped = true;
                s.get(*p).ok_or(SYNTAX)?;
                *p += 1;
            }
            0..=31 => return Err(SYNTAX),
            _ => (),
        }
    }
    let raw = &s[begin..*p - 1];
    if raw.len() > available / 2 {
        return Err(StorageError::Limit.into());
    }
    if !escaped {
        return Ok(Cow::Borrowed(raw));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(raw.len())
        .map_err(|_| StorageError::Allocation)?;
    let mut units = raw.iter().copied();
    while let Some(u) = units.next() {
        let v = if u == 92 {
            match units.next().ok_or(SYNTAX)? {
                x @ (34 | 47 | 92) => x,
                98 => 8,
                102 => 12,
                110 => 10,
                114 => 13,
                116 => 9,
                117 => {
                    let mut n = 0;
                    for _ in 0..4 {
                        n = (n << 4) | hex(units.next().ok_or(SYNTAX)?)?
                    }
                    n
                }
                _ => return Err(SYNTAX),
            }
        } else {
            u
        };
        out.push(v);
    }
    Ok(Cow::Owned(out))
}

fn delimiter(unit: Option<&u16>) -> bool {
    matches!(unit, None | Some(9 | 10 | 13 | 32 | 44 | 93 | 125))
}

pub(super) fn primitive(s: &[u16], p: &mut usize, available: usize) -> Result<Slot, Failure> {
    let start = *p;
    // Up to fifteen decimal digits fit exactly in binary64. Leave longer
    // numbers, fractions and exponents to the correctly rounded parser.
    let negative = s.get(start) == Some(&45);
    let digits = start + usize::from(negative);
    if let Some(&first @ 48..=57) = s.get(digits) {
        let mut n = u64::from(first - 48);
        *p = digits + 1;
        while let Some(&ch @ 48..=57) = s.get(*p) {
            if first == 48 {
                return Err(SYNTAX);
            }
            if *p - digits == 15 {
                break;
            }
            n = n * 10 + u64::from(ch - 48);
            *p += 1;
        }
        if delimiter(s.get(*p)) {
            if *p - start > available {
                return Err(StorageError::Limit.into());
            }
            let value = n as f64;
            return Ok(Value::Number(if negative { -value } else { value }));
        }
    }
    while !delimiter(s.get(*p)) {
        *p += 1;
    }
    let token = &s[start..*p];
    Ok(match token {
        [116, 114, 117, 101] => Value::Boolean(true),
        [102, 97, 108, 115, 101] => Value::Boolean(false),
        [110, 117, 108, 108] => Value::Null,
        [45 | 48..=57, ..] if standard::valid_raw_json(token) => {
            if token.len() > available {
                return Err(StorageError::Limit.into());
            }
            if token.len() <= 64 {
                let mut scratch = [0; 64];
                return Ok(Value::Number(
                    ruvex_value::parse_number(token, &mut scratch[..token.len()])
                        .ok_or(StorageError::Kind)?,
                ));
            }
            let mut scratch = Vec::new();
            scratch
                .try_reserve_exact(token.len())
                .map_err(|_| StorageError::Allocation)?;
            scratch.resize(token.len(), 0);
            Value::Number(ruvex_value::parse_number(token, &mut scratch).ok_or(StorageError::Kind)?)
        }
        _ => return Err(SYNTAX),
    })
}
