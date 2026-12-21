//! URI operations use scalar UTF-8 sequences. Annex B escape and
//! unescape operate on individual UTF-16 code units, including surrogates.
use super::*;
use Method::*;
use ruvex_heap::PayloadKey;

const RESERVED: &[u8] = b";/?:@&=+$,#";
const HEX: &[u8] = b"0123456789ABCDEF";

fn hex(s: &[u16], n: usize) -> Option<u16> {
    let mut v = 0;
    for &unit in s.get(..n)? {
        let digit = char::from_u32(unit.into())?.to_digit(16)?;
        v = (v << 4) | digit as u16;
    }
    Some(v)
}
fn encode(s: &[u16], op: Method, mut emit: impl FnMut(u16)) -> Option<()> {
    let escaped = |n: u16, emit: &mut dyn FnMut(u16)| {
        emit(37);
        if n > 255 {
            emit(117);
            emit(HEX[(n >> 12) as usize].into());
            emit(HEX[((n >> 8) & 15) as usize].into());
        }
        emit(HEX[((n >> 4) & 15) as usize].into());
        emit(HEX[(n & 15) as usize].into());
    };
    if op == Escape {
        // Keep unescaped ASCII distinct from percent encoded bytes.
        for &u in s {
            if u <= 127 && ((u as u8).is_ascii_alphanumeric() || b"@*_+-./".contains(&(u as u8))) {
                emit(u)
            } else {
                escaped(u, &mut emit)
            }
        }
    } else {
        for scalar in char::decode_utf16(s.iter().copied()) {
            let c = scalar.ok()?;
            if c.is_ascii_alphanumeric()
                || (c.is_ascii()
                    && (b"-_.!~*'()".contains(&(c as u8))
                        || (op == EncodeUri && RESERVED.contains(&(c as u8)))))
            {
                emit(c as u16)
            } else {
                for b in c.encode_utf8(&mut [0; 4]).bytes() {
                    escaped(b.into(), &mut emit)
                }
            }
        }
    }
    Some(())
}

fn decode(mut s: &[u16], op: Method, mut emit: impl FnMut(u16)) -> Option<()> {
    while let Some((&unit, tail)) = s.split_first() {
        if unit != 37 {
            emit(unit);
            s = tail;
            continue;
        }
        if op == Unescape {
            let wide = tail.first() == Some(&117);
            let n = if wide { 5 } else { 2 };
            if let Some(v) = if wide {
                hex(&tail[1..], 4)
            } else {
                hex(tail, 2)
            } {
                emit(v);
                s = &tail[n..];
            } else {
                emit(unit);
                s = tail;
            }
            continue;
        }
        let lead = hex(tail, 2)? as u8;
        if lead < 128 {
            if op == DecodeUri && RESERVED.contains(&lead) {
                for &u in &s[..3] {
                    emit(u)
                }
            } else {
                emit(lead.into())
            }
            s = &tail[2..];
            continue;
        }
        let count = match lead {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return None,
        };
        let mut buf = [lead; 4];
        s = &tail[2..];
        for b in &mut buf[1..count] {
            if s.first() != Some(&37) {
                return None;
            }
            *b = hex(&s[1..], 2)? as u8;
            s = &s[3..];
        }
        for u in core::str::from_utf8(&buf[..count]).ok()?.encode_utf16() {
            emit(u)
        }
    }
    Some(())
}
fn transform(s: &[u16], op: Method, emit: impl FnMut(u16)) -> Option<()> {
    match op {
        EncodeUri | EncodeComponent | Escape => encode(s, op, emit),
        _ => decode(s, op, emit),
    }
}
pub(super) fn call(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let Some(v) = c.string_step(first)? else {
        return Ok(None);
    };
    let size = c.with_string_work(v, v, |s, _, work| {
        *work = work
            .checked_sub(2 * s.len() as u64)
            .ok_or(StorageError::Work)?;
        let mut size = 0u64;
        Ok(transform(s, op, |_| size += 1).map(|_| size))
    })?;
    let Some(size) = size else {
        let err = standard::error(c.heap, URIError, None)?;
        return Err(c.rethrow(Value::Object(err)));
    };
    let mut out = c
        .heap
        .buffer(usize::try_from(size).map_err(|_| StorageError::Limit)?)?;
    transform(c.string_units(v).ok_or(StorageError::Kind)?, op, |u| {
        out.push(u)
    })
    .ok_or(StorageError::Kind)?;
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(out)?,
    ))))
}
