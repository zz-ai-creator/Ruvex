//! Primitive String operations use UTF-16 offsets, including lone surrogates.
use super::*;
mod casing;
mod normalization;
use alloc::vec::Vec;
use ruvex_heap::{PayloadKey, text_charge};

fn result(c: &mut Invocation<'_>, units: Vec<u16>) -> Step {
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}
pub(super) fn copy(c: &mut Invocation<'_>, v: Slot, start: usize, end: usize) -> Step {
    if end == start {
        return Ok(Some(Value::String(PayloadKey::Empty)));
    }
    if start == 0 && c.string_length(v) == Some(end) {
        return Ok(Some(v));
    }
    let units = &c.string_units(v).ok_or(StorageError::Kind)?[start..end];
    let text = c.heap.copied_text(units)?;
    Ok(Some(Value::String(PayloadKey::Dynamic(
        text.publish(c.heap)?,
    ))))
}

fn code(n: f64, points: bool) -> Result<u32, Failure> {
    if points {
        let cp = n as u32;
        if cp > 0x10ffff || f64::from(cp) != n {
            return Err(Failure::Thrown(Exception::RangeError));
        }
        Ok(cp)
    } else {
        Ok(u32::from(ruvex_value::to_uint32(n) as u16))
    }
}

fn push(units: &mut Vec<u16>, cp: u32) {
    if cp < 0x10000 {
        units.push(cp as u16);
    } else {
        let offset = cp - 0x10000;
        units.push(0xd800 + (offset >> 10) as u16);
        units.push(0xdc00 + (offset & 1023) as u16);
    }
}

fn dense_codes(c: &Invocation<'_>, points: bool) -> Result<Option<Vec<u16>>, Failure> {
    let Some(values) = c.dense_argument_numbers() else {
        return Ok(None);
    };
    // Encode small argument lists while validating, before charging the
    // exact output. A non-number still resumes ordinary coercion in order.
    const LOCAL: usize = 256;
    if points && c.count <= LOCAL as u32 {
        let mut scratch = [0u16; LOCAL * 2];
        let mut len = 0;
        for value in values {
            let Some(n) = value else { return Ok(None) };
            let cp = code(n, true)?;
            if cp < 0x10000 {
                scratch[len] = cp as u16;
                len += 1;
            } else {
                let offset = cp - 0x10000;
                scratch[len] = 0xd800 + (offset >> 10) as u16;
                scratch[len + 1] = 0xdc00 + (offset & 1023) as u16;
                len += 2;
            }
        }
        let mut out = c.heap.buffer(len)?;
        out.extend_from_slice(&scratch[..len]);
        return Ok(Some(out));
    }
    let mut units = c.count as usize;
    for value in values.clone() {
        let Some(n) = value else { return Ok(None) };
        // Validate the numeric prefix before reserving output. On a non-number
        // the general path still performs all observable conversions in order.
        if points && code(n, true)? >= 0x10000 {
            units = units.checked_add(1).ok_or(StorageError::Limit)?;
        }
    }
    let mut out = c.heap.buffer(units)?;
    for value in values {
        let n = value.expect("immutable numeric arguments");
        if points {
            push(&mut out, n as u32);
        } else {
            out.push(ruvex_value::to_uint32(n) as u16);
        }
    }
    Ok(Some(out))
}

fn from_codes(c: &mut Invocation<'_>, points: bool) -> Step {
    if !cfg!(feature = "disable-dense-codes")
        && c.output.is_none()
        && c.count >= 8
        && let Some(units) = dense_codes(c, points)?
    {
        return result(c, units);
    }
    // Primitive-only calls require just one output buffer. A conversion that
    // may call the guest keeps completed codes in a private traced array.
    // Count supplementary units during the existing object scan. Never
    // coerce arguments here: conversions and errors must stay in order.
    let mut numeric = true;
    let mut units = c.count as usize;
    if c.output.is_none() {
        for i in 0..c.count {
            match c.argument(i)? {
                Value::Object(_) => {
                    c.output = Some(c.heap.array()?);
                    break;
                }
                Value::Number(n) => {
                    // Validate an all-numeric prefix before reserving space.
                    // An earlier coercion must retain exception priority.
                    if points && numeric {
                        code(n, true)?;
                    }
                    if points && (65536.0..=1114111.0).contains(&n) {
                        units = units.checked_add(1).ok_or(StorageError::Limit)?;
                    }
                }
                _ => numeric = false,
            }
        }
    }
    if let Some(parts) = c.output {
        if c.cursor < c.count as usize {
            let Some(n) = c.number_step(c.argument(c.cursor as u32)?)? else {
                return Ok(None);
            };
            let cp = code(n, points)?;
            c.length += if cp >= 0x10000 { 2 } else { 1 };
            standard::append(c.heap, parts, Value::Number(f64::from(cp)))?;
            c.cursor += 1;
            c.phase = 0;
            return Ok(None);
        }
        let mut out = c
            .heap
            .buffer(usize::try_from(c.length).map_err(|_| StorageError::Limit)?)?;
        for i in 0..c.cursor {
            let Value::Number(cp) = build::part(c, parts, i)? else {
                return Err(StorageError::Kind.into());
            };
            push(&mut out, cp as u32);
        }
        return result(c, out);
    }
    if numeric {
        let mut out = c.heap.buffer(units)?;
        for i in 0..c.count {
            let Value::Number(n) = c.argument(i)? else {
                return Err(StorageError::Kind.into());
            };
            push(&mut out, code(n, points)?);
        }
        return result(c, out);
    }
    let mut out = c.heap.buffer(c.count as usize)?;
    for i in 0..c.count {
        let n = match c.argument(i)? {
            Value::Number(n) => n,
            other => c.number(other)?,
        };
        let cp = code(n, points)?;
        if cp >= 0x10000 && text_charge(out.len() + 2)? > c.heap.available() {
            return Err(StorageError::Limit.into());
        }
        out.try_reserve(if cp >= 0x10000 { 2 } else { 1 })
            .map_err(|_| StorageError::Allocation)?;
        push(&mut out, cp);
    }
    result(c, out)
}

mod build;
pub(super) mod replace;
mod search;
use standard::utf16;

fn units<'a>(c: &'a Invocation<'_>, value: Slot) -> Result<&'a [u16], Failure> {
    c.string_units(value).ok_or(StorageError::Kind.into())
}

pub(super) fn call(c: &mut Invocation<'_>, method: Method) -> Step {
    use Method::*;
    if method == StringRaw {
        return build::raw(c);
    }
    if matches!(method, FromCharCode | FromCodePoint) {
        return from_codes(c, method == FromCodePoint);
    }
    if matches!(method, StringValue | StringToString) {
        return match c.receiver {
            v @ Value::String(_) => Ok(Some(v)),
            Value::Object(h) => Ok(Some(Value::String(c.heap.string_data(h)?.ok_or(TYPE)?))),
            _ => Err(TYPE),
        };
    }
    if matches!(c.receiver, Value::Null | Value::Undefined) {
        return Err(TYPE);
    }
    #[cfg(feature = "intl")]
    if method == LocaleCompare && c.locale_provider.is_some() {
        return intl::services::dispatch(c, method, c.argument(1)?);
    }
    #[cfg(feature = "intl")]
    if matches!(method, LocaleLower | LocaleUpper) && c.locale_provider.is_some() {
        return casing::localized(c, method == LocaleUpper);
    }
    if method == Split && c.saved.is_none() {
        if c.phase == 9 {
            return Ok(Some(c.callback_result()?));
        }
        if c.phase != 10 {
            let sep = c.argument(0)?;
            if matches!(sep, Value::Object(_)) {
                standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            }
            if let Value::Object(base) = sep
                && let Some(key) = c.heap.well_known(&b"split".map(u16::from))?
            {
                let Some(method) = c.symbol_field(base, sep, key)? else {
                    return Ok(None);
                };
                c.output = None;
                match method {
                    Some(Value::Object(f)) if c.heap.is_callable(f)? => {
                        c.phase = 9;
                        c.call_two(f, sep, [c.receiver, c.argument(1)?]);
                        return Ok(None);
                    }
                    Some(Value::Null | Value::Undefined) | None => {}
                    _ => return Err(TYPE),
                }
            }
            if let Value::Object(h) = c.argument(0)?
                && c.heap.regexp_source(h)?.is_some()
                && c.heap.well_known(&b"split".map(u16::from))?.is_none()
            {
                return Err(UNKNOWN);
            }
            c.phase = 10;
        }
    }
    if method == Split && c.phase == search::EMIT {
        return search::emit(c);
    }
    // The receiver and the arguments use independent ToPrimitive sequences.
    // Pin each converted value before advancing to a potentially observable step.
    let value = if let Some(v) = c.saved {
        v
    } else {
        let Some(v) = c.string_step(c.receiver)? else {
            return Ok(None);
        };
        c.saved = Some(v);
        c.phase = 0;
        v
    };
    match method {
        LowerCase | UpperCase | LocaleLower | LocaleUpper => {
            casing::call(c, value, matches!(method, UpperCase | LocaleUpper))
        }
        Normalize => normalization::call(c, value),
        LocaleCompare => normalization::compare(c, value),
        Trim | TrimStart | TrimEnd => {
            let (start, end) =
                utf16::trim_bounds(units(c, value)?, method != TrimEnd, method != TrimStart);
            copy(c, value, start, end)
        }
        IsWellFormed | ToWellFormed => well_formed(c, value, method == IsWellFormed),
        IndexOf | LastIndexOf | StartsWith | EndsWith | Includes => search::find(c, value, method),
        Split => search::split(c, value),
        Repeat | PadStart | PadEnd => build::fill(c, value, method),
        HtmlAnchor => build::html(c, value, "a", Some("name")),
        HtmlBig => build::html(c, value, "big", None),
        HtmlBlink => build::html(c, value, "blink", None),
        HtmlBold => build::html(c, value, "b", None),
        HtmlFontcolor => build::html(c, value, "font", Some("color")),
        HtmlFontsize => build::html(c, value, "font", Some("size")),
        HtmlFixed => build::html(c, value, "tt", None),
        HtmlItalics => build::html(c, value, "i", None),
        HtmlLink => build::html(c, value, "a", Some("href")),
        HtmlSmall => build::html(c, value, "small", None),
        HtmlStrike => build::html(c, value, "strike", None),
        HtmlSub => build::html(c, value, "sub", None),
        HtmlSup => build::html(c, value, "sup", None),
        Concat => build::concat(c, value),
        CharAt | At | CharCodeAt | CodePointAt | Slice | Substring | Substr => {
            indexed(c, value, method)
        }
        _ => Err(UNKNOWN),
    }
}

fn well_formed(c: &mut Invocation<'_>, value: Slot, test: bool) -> Step {
    let s = units(c, value)?;
    let first = utf16::first_unpaired(s);
    if test {
        return Ok(Some(Value::Boolean(first.is_none())));
    }
    let Some(mut i) = first else {
        return Ok(Some(value));
    };
    let mut fixed = c.heap.buffer(s.len())?;
    fixed.extend_from_slice(s);
    loop {
        fixed[i] = 0xfffd;
        let Some(skip) = utf16::first_unpaired(&s[i + 1..]) else {
            break;
        };
        i += skip + 1;
    }
    result(c, fixed)
}

fn position(n: i64, len: usize, relative: bool) -> usize {
    if relative && n < 0 {
        len.saturating_sub(n.unsigned_abs().min(len as u64) as usize)
    } else {
        n.clamp(0, len as i64) as usize
    }
}

fn indexed(c: &mut Invocation<'_>, value: Slot, method: Method) -> Step {
    use Method::*;
    let len = units(c, value)?.len();
    if c.cursor == 0 {
        let Some(first) = c.number_step(c.argument(0)?)? else {
            return Ok(None);
        };
        c.length = (first as i64) as u64;
        c.phase = 0;
        c.cursor = 1;
    }
    let first = c.length as i64;
    if matches!(method, Slice | Substring | Substr) {
        let bound = c.argument(1)?;
        let last = if matches!(bound, Value::Undefined) {
            len as i64
        } else {
            let Some(n) = c.number_step(bound)? else {
                return Ok(None);
            };
            n as i64
        };
        let mut a = position(first, len, method != Substring);
        let mut b = if method == Substr {
            a + position(last, len - a, false)
        } else {
            position(last, len, method == Slice)
        };
        if method == Substring && a > b {
            core::mem::swap(&mut a, &mut b);
        }
        return copy(c, value, a, b.max(a));
    }
    let pos = if method == At && first < 0 {
        len as i64 + first
    } else {
        first
    };
    if matches!(method, CharCodeAt | CodePointAt) {
        return Ok(Some(code_at(method, units(c, value)?, pos)));
    }
    if !(0..len as i64).contains(&pos) {
        return Ok(Some(if method == CharAt {
            Value::String(PayloadKey::Empty)
        } else {
            Value::Undefined
        }));
    }
    let i = pos as usize;
    copy(c, value, i, i + 1)
}

pub(super) fn code_at(method: Method, s: &[u16], pos: i64) -> Slot {
    use Method::*;
    if !(0..s.len() as i64).contains(&pos) {
        return if method == CharCodeAt {
            Value::Number(f64::NAN)
        } else {
            Value::Undefined
        };
    }
    let i = pos as usize;
    let a = s[i];
    if method == CodePointAt
        && (0xd800..=0xdbff).contains(&a)
        && let Some(&b @ 0xdc00..=0xdfff) = s.get(i + 1)
    {
        let cp = 0x10000 + (u32::from(a - 0xd800) << 10) + u32::from(b - 0xdc00);
        return Value::Number(f64::from(cp));
    }
    Value::Number(f64::from(a))
}
