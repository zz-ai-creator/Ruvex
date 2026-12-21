//! Strict JSON tokens over the original UTF-16 input. Keep the source
//! offsets independent of decoded length, including surrogate escapes.
use super::*;
use alloc::vec::Vec;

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

pub(super) fn string(s: &[u16], p: &mut usize, available: usize) -> Result<Vec<u16>, Failure> {
    if s.get(*p) != Some(&34) {
        return Err(SYNTAX);
    }
    *p += 1;
    let begin = *p;
    loop {
        let unit = *s.get(*p).ok_or(SYNTAX)?;
        *p += 1;
        match unit {
            34 => break,
            92 => {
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
    Ok(out)
}

pub(super) fn primitive(s: &[u16], p: &mut usize, available: usize) -> Result<Slot, Failure> {
    let start = *p;
    while s
        .get(*p)
        .is_some_and(|u| !matches!(u, 9 | 10 | 13 | 32 | 44 | 93 | 125))
    {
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
