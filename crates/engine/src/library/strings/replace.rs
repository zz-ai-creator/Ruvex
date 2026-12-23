//! String replacement. Collect callback results in a traced private array
//! and measure output before a single final allocation.
use super::*;
use ruvex_heap::{Data, Handle};

fn next(s: &[u16], p: &[u16], start: usize, available: usize) -> Result<Option<usize>, Failure> {
    let Some(tail) = s.get(start..) else {
        return Ok(None);
    };
    Ok(utf16::locate(tail, p, false, available)?.map(|i| i + start))
}

// No capture groups exist on a string match. Leave numeric and named
// capture notation intact, including a dollar followed by an unknown token.
fn substitute(
    s: &[u16],
    p: &[u16],
    pos: usize,
    template: &[u16],
    emit: &mut impl FnMut(&[u16]) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let mut i = 0;
    let mut start = 0;
    while i + 1 < template.len() {
        if template[i] == 36 {
            let part = match template[i + 1] {
                36 => &template[i..i + 1],
                38 => p,
                96 => &s[..pos],
                39 => &s[pos + p.len()..],
                _ => {
                    i += 1;
                    continue;
                }
            };
            emit(&template[start..i])?;
            emit(part)?;
            i += 2;
            start = i;
        } else {
            i += 1;
        }
    }
    emit(&template[start..])
}

fn render(
    c: &Invocation<'_>,
    source: Slot,
    needle: Slot,
    all: bool,
    template: Option<Slot>,
    mut emit: impl FnMut(&[u16]) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let s = units(c, source)?;
    let p = units(c, needle)?;
    let mut start = 0;
    let mut end = 0;
    let mut index = 0;
    while let Some(pos) = next(s, p, start, c.heap.available())? {
        emit(&s[end..pos])?;
        if let Some(v) = template {
            substitute(s, p, pos, units(c, v)?, &mut emit)?;
        } else {
            let v = c
                .heap
                .load_index(c.output.ok_or(UNKNOWN)?, index)?
                .ok_or(UNKNOWN)?;
            emit(units(c, v)?)?;
            index += 1;
        }
        end = pos + p.len();
        if !all {
            break;
        }
        start = pos + p.len().max(1);
    }
    emit(&s[end..])
}

fn finish(
    c: &mut Invocation<'_>,
    source: Slot,
    needle: Slot,
    all: bool,
    template: Option<Slot>,
) -> Step {
    let available = c.heap.available();
    let cost = template
        .map(|v| units(c, v).map(|s| s.len()))
        .transpose()?
        .unwrap_or(0);
    // A one-unit literal has no substitution tokens, including a lone
    // dollar. Preserve the work debit for each match, then map in one pass.
    if all && cost == 1 && units(c, needle)?.len() == 1 {
        let replacement = units(c, template.ok_or(UNKNOWN)?)?[0];
        let needle = units(c, needle)?[0];
        let len = c.with_string_work(source, source, |s, _, work| {
            *work = work.checked_sub(s.len() as u64).ok_or(StorageError::Work)?;
            let mut matched = false;
            for &unit in s {
                if unit == needle {
                    *work = work.checked_sub(2).ok_or(StorageError::Work)?;
                    matched = true;
                }
            }
            Ok(if matched { s.len() } else { 0 })
        })?;
        if len == 0 {
            return Ok(Some(source));
        }
        if len > available / 2 {
            return Err(StorageError::Limit.into());
        }
        let mut out = c.heap.buffer(len)?;
        out.extend(
            units(c, source)?
                .iter()
                .map(|&x| if x == needle { replacement } else { x }),
        );
        return result(c, out);
    }
    let mut first = None;
    let found = c.with_string_work(source, needle, |s, p, work| {
        *work = work.checked_sub(s.len() as u64).ok_or(StorageError::Work)?;
        let mut start = 0;
        let mut found = false;
        while let Some(pos) = next(s, p, start, available)? {
            found = true;
            first.get_or_insert(pos);
            *work = work
                .checked_sub(2 * cost as u64)
                .ok_or(StorageError::Work)?;
            if !all || cost == 0 {
                break;
            }
            start = pos + p.len().max(1);
        }
        Ok(found)
    })?;
    if !found {
        return Ok(Some(source));
    }
    // For literal replacement reuse the search already paid for.
    // Templates with substitution tokens follow the general renderer.
    if !all
        && let (Some(pos), Some(v)) = (first, template)
        && !units(c, v)?.contains(&36)
    {
        let width = units(c, needle)?.len();
        let len = (units(c, source)?.len() - width)
            .checked_add(cost)
            .ok_or(StorageError::Limit)?;
        if len > available / 2 {
            return Err(StorageError::Limit.into());
        }
        let mut out = c.heap.buffer(len)?;
        let s = units(c, source)?;
        out.extend_from_slice(&s[..pos]);
        out.extend_from_slice(units(c, v)?);
        out.extend_from_slice(&s[pos + width..]);
        return result(c, out);
    }
    let mut size = 0usize;
    render(c, source, needle, all, template, |part| {
        size = size.checked_add(part.len()).ok_or(StorageError::Limit)?;
        if size > available / 2 {
            return Err(StorageError::Limit.into());
        }
        Ok(())
    })?;
    let mut out = c.heap.buffer(size)?;
    render(c, source, needle, all, template, |part| {
        out.extend_from_slice(part);
        Ok(())
    })?;
    result(c, out)
}

fn pair(c: &Invocation<'_>, h: Handle) -> Result<(Slot, Slot), Failure> {
    let read = |i| c.heap.own(h, &[i])?.map(|d| d.value).ok_or(UNKNOWN);
    Ok((read(48)?, read(49)?))
}

pub(in crate::library) fn call(c: &mut Invocation<'_>, all: bool) -> Step {
    if matches!(c.receiver, Value::Null | Value::Undefined) {
        return Err(TYPE);
    }
    let pattern = c.argument(0)?;
    let replacement = c.argument(1)?;
    // Primitive strings require no coercion callbacks. The invocation
    // already roots all three values, so no temporary pair is needed.
    if c.phase == 0
        && matches!(
            (c.receiver, pattern, replacement),
            (Value::String(_), Value::String(_), Value::String(_))
        )
    {
        return finish(c, c.receiver, pattern, all, Some(replacement));
    }
    loop {
        match c.phase {
            0 => {
                if let Value::Object(h) = pattern {
                    standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
                    if all {
                        let sym = c
                            .heap
                            .well_known(&b"match".map(u16::from))?
                            .ok_or(UNKNOWN)?;
                        let Some(m) = c.symbol_field(h, pattern, sym)? else {
                            return Ok(None);
                        };
                        let re = match m {
                            None | Some(Value::Undefined) => c.heap.regexp_source(h)?.is_some(),
                            Some(v) => c.truthy(v),
                        };
                        if re {
                            c.phase = 1;
                            continue;
                        }
                    }
                }
                c.phase = 3;
            }
            1 => {
                let Value::Object(h) = pattern else {
                    return Err(TYPE);
                };
                let Some(flags) = c.descriptor_field(h, "flags")? else {
                    return Ok(None);
                };
                let Some(flags) = flags else { return Err(TYPE) };
                if matches!(flags, Value::Null | Value::Undefined) {
                    return Err(TYPE);
                }
                c.saved = Some(flags);
                c.phase = 2;
            }
            2 => {
                let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                if !units(c, v)?.contains(&103) {
                    return Err(TYPE);
                }
                c.saved = None;
                c.phase = 3;
            }
            3 => {
                if let Value::Object(h) = pattern {
                    let sym = c
                        .heap
                        .well_known(&b"replace".map(u16::from))?
                        .ok_or(UNKNOWN)?;
                    let Some(method) = c.symbol_field(h, pattern, sym)? else {
                        return Ok(None);
                    };
                    match method {
                        None | Some(Value::Undefined | Value::Null) => {}
                        Some(Value::Object(f)) if c.heap.is_callable(f)? => {
                            c.phase = 4;
                            c.call_two(f, pattern, [c.receiver, replacement]);
                            return Ok(None);
                        }
                        _ => return Err(TYPE),
                    }
                }
                c.phase = 5;
            }
            4 => return c.callback_result().map(Some),
            5 => {
                let Some(source) = c.string_step(c.receiver)? else {
                    return Ok(None);
                };
                c.saved = Some(source);
                c.phase = 6;
            }
            6 => {
                let Some(p) = c.string_step(pattern)? else {
                    return Ok(None);
                };
                let h = c.heap.object()?;
                for (i, v) in [c.saved.ok_or(UNKNOWN)?, p].into_iter().enumerate() {
                    c.heap
                        .define_initial(h, standard::decimal(i)?, Data::ordinary(v))?;
                }
                c.prototype = Some(h);
                c.saved = None;
                c.phase = 7;
            }
            7 => {
                let (source, needle) = pair(c, c.prototype.ok_or(UNKNOWN)?)?;
                if let Value::Object(f) = replacement
                    && c.heap.is_callable(f)?
                {
                    let s = units(c, source)?;
                    let p = units(c, needle)?;
                    if let Some(pos) = next(s, p, c.cursor, c.heap.available())? {
                        c.cursor = if all {
                            pos + p.len().max(1)
                        } else {
                            s.len() + 1
                        };
                        c.phase = 8;
                        c.call_three(
                            f,
                            Value::Undefined,
                            [needle, Value::Number(pos as f64), source],
                        );
                        return Ok(None);
                    }
                    return finish(c, source, needle, all, None);
                }
                let Some(template) = c.string_step(replacement)? else {
                    return Ok(None);
                };
                return finish(c, source, needle, all, Some(template));
            }
            8 => {
                c.saved = Some(c.callback_result()?);
                c.phase = 9;
            }
            9 => {
                let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                if c.output.is_none() {
                    c.output = Some(c.heap.array()?);
                }
                standard::append(c.heap, c.output.ok_or(UNKNOWN)?, v)?;
                c.saved = None;
                c.phase = 7;
                return Ok(None);
            }
            _ => return Err(UNKNOWN),
        }
    }
}
