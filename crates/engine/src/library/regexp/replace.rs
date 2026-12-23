//! RegExp @@replace. Gather matches first, then observe each result in order.
//! The private record and its arrays are traced across all guest calls.
use super::*;

const INPUT: u16 = 1;
const TEMPLATE: u16 = 2;
const MATCHES: u16 = 3;
const UNICODE: u16 = 4;
const ARGS: u16 = 5;
const POS: u16 = 6;
const GROUPS: u16 = 7;
const PARTS: u16 = 8;
const END: u16 = 9;
const OFFSET: u16 = 10;
const NEXT: u16 = 11;
const KEEP: u16 = 12;
const LAST_CLOSE: u16 = 13;

use super::record::*;
fn slice(c: &mut Invocation<'_>, key: u16, start: usize, end: usize) -> Result<(), Failure> {
    if start >= end || !c.truthy(get(c, KEEP)?) {
        return Ok(());
    }
    let mut out = c.heap.buffer(end - start)?;
    out.extend_from_slice(units(c, key)?.get(start..end).ok_or(UNKNOWN)?);
    let v = Value::String(PayloadKey::Dynamic(c.heap.insert(out)?));
    push(c, PARTS, v)
}
fn finish(c: &mut Invocation<'_>) -> Step {
    let input = get(c, INPUT)?;
    let end = number(c, END)?;
    let count = len(c, PARTS)?;
    let tail = c.string_length(input).ok_or(UNKNOWN)?.saturating_sub(end);
    if count == 0 && end == 0 {
        return Ok(Some(input));
    }
    let part = |i| c.string_units(at(c, PARTS, i)?).ok_or(UNKNOWN);
    let mut n = tail;
    for i in 0..count {
        n = n.checked_add(part(i)?.len()).ok_or(StorageError::Limit)?;
    }
    let mut out = c.heap.buffer(n)?;
    for i in 0..count {
        out.extend_from_slice(part(i)?);
    }
    out.extend_from_slice(units(c, INPUT)?.get(end..).unwrap_or_default());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(out)?,
    ))))
}
pub(in crate::library) fn call_replace(c: &mut Invocation<'_>, first: Slot) -> Step {
    let h = object(c.receiver)?;
    let replacement = c.argument(1)?;
    let functional = matches!(replacement,Value::Object(f) if c.heap.is_callable(f)?);
    loop {
        match c.phase {
            0 => {
                let Some(input) = c.string_step(first)? else {
                    return Ok(None);
                };
                c.output = Some(c.heap.object()?);
                put(c, INPUT, input)?;
                new_list(c, MATCHES)?;
                c.phase = 1;
            }
            1 => {
                if !functional {
                    let Some(t) = c.string_step(replacement)? else {
                        return Ok(None);
                    };
                    // Bound failed named-capture lookahead even for repeated "$<".
                    let last = c
                        .string_units(t)
                        .ok_or(UNKNOWN)?
                        .iter()
                        .rposition(|&u| u == 62)
                        .unwrap_or(0);
                    put(c, LAST_CLOSE, Value::Number(last as f64))?;
                    put(c, TEMPLATE, t)?;
                }
                c.phase = 2;
            }
            2 => {
                if !read(c, h, "flags", 3)? {
                    return Ok(None);
                }
            }
            3 => {
                let Some(flags) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let s = c.string_units(flags).ok_or(UNKNOWN)?;
                let global = s.contains(&103);
                let unicode = s.contains(&117) || s.contains(&118);
                put(c, UNICODE, Value::Boolean(unicode))?;
                c.length = u64::from(global);
                c.phase = 5;
                if global {
                    c.phase = 4;
                    c.write_named("lastIndex", Value::Number(0.0))?;
                    return Ok(None);
                }
            }
            4 => {
                c.discard_setter_result();
                c.phase = 5;
            }
            5 => {
                let Some(exec) = c.descriptor_field(h, "exec")? else {
                    return Ok(None);
                };
                let input = get(c, INPUT)?;
                // The built-in executor can use the existing continuation. Resolve
                // exec on every iteration so getters and overrides remain observable.
                if let Some(Value::Object(f)) = exec
                    && c.heap.is_callable(f)?
                    && (c.heap.native(f)?.and_then(Method::resolve) != Some(Method::RegExpExec)
                        || c.heap.realm_of(f)?.map(|r| r.registry)
                            != c.heap.realm().map(|r| r.registry))
                {
                    c.phase = 6;
                    c.call_one(f, c.receiver, input);
                    return Ok(None);
                }
                c.saved = Some(input);
                c.phase = 7;
            }
            6 | 7 => {
                let v = if c.phase == 6 {
                    c.callback_result()?
                } else {
                    let Some(v) = call(c, Method::RegExpExec, first)? else {
                        return Ok(None);
                    };
                    v
                };
                if matches!(v, Value::Null) {
                    c.phase = 12;
                    continue;
                }
                let m = object(v)?;
                push(c, MATCHES, v)?;
                c.prototype = Some(m);
                c.phase = if c.length == 0 { 12 } else { 8 };
            }
            8 => {
                if !read(c, c.prototype.ok_or(UNKNOWN)?, "0", 9)? {
                    return Ok(None);
                }
            }
            9 => {
                let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                c.phase = if c.string_length(v) == Some(0) { 10 } else { 5 };
                return Ok(None);
            }
            10 => {
                if !read(c, h, "lastIndex", 11)? {
                    return Ok(None);
                }
            }
            11 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let i = (n as u64).min(9_007_199_254_740_991);
                let input = units(c, INPUT)?;
                let pair = c.truthy(get(c, UNICODE)?)
                    && i < input.len() as u64
                    && matches!(
                        input.get(i as usize..),
                        Some([0xd800..=0xdbff, 0xdc00..=0xdfff, ..])
                    );
                c.phase = 4;
                c.write_named("lastIndex", Value::Number((i + 1 + u64::from(pair)) as f64))?;
                return Ok(None);
            }
            12 => {
                if len(c, MATCHES)? == 0 {
                    return Ok(Some(get(c, INPUT)?));
                }
                new_list(c, PARTS)?;
                put(c, END, Value::Number(0.0))?;
                c.cursor = 0;
                c.phase = 13;
            }
            13 => {
                if c.cursor == len(c, MATCHES)? as usize {
                    return finish(c);
                }
                let m = object(at(c, MATCHES, c.cursor as u32)?)?;
                c.prototype = Some(m);
                if !read(c, m, "length", 14)? {
                    return Ok(None);
                }
            }
            14 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                c.length = (n as u64).max(1);
                new_list(c, ARGS)?;
                c.phase = 15;
            }
            15 => {
                if !read(c, c.prototype.ok_or(UNKNOWN)?, "0", 16)? {
                    return Ok(None);
                }
            }
            16 => {
                let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                push(c, ARGS, v)?;
                c.phase = 17;
            }
            17 => {
                if !read(c, c.prototype.ok_or(UNKNOWN)?, "index", 18)? {
                    return Ok(None);
                }
            }
            18 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let pos = (n as usize).min(units(c, INPUT)?.len());
                put(c, POS, Value::Number(pos as f64))?;
                c.phase = 19;
            }
            19 => {
                let i = len(c, ARGS)?;
                let m = c.prototype.ok_or(UNKNOWN)?;
                if u64::from(i) == c.length {
                    if !read(c, m, "groups", 21)? {
                        return Ok(None);
                    }
                } else {
                    let Some(v) = c.element_field(m, u64::from(i))? else {
                        return Ok(None);
                    };
                    c.saved = Some(v.unwrap_or(Value::Undefined));
                    c.phase = 20;
                }
            }
            20 => {
                let mut v = c.saved.ok_or(UNKNOWN)?;
                if !matches!(v, Value::Undefined) {
                    let Some(text) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    v = text;
                }
                push(c, ARGS, v)?;
                c.phase = 19;
                return Ok(None);
            }
            21 => {
                let groups = c.saved.ok_or(UNKNOWN)?;
                let pos = number(c, POS)?;
                let end = number(c, END)?;
                put(c, KEEP, Value::Boolean(pos >= end))?;
                slice(c, INPUT, end, pos)?;
                if functional {
                    if matches!(groups, Value::Undefined) && c.length == 1 {
                        // No captures: the callback takes exactly match, offset and input.
                        let args = [at(c, ARGS, 0)?, get(c, POS)?, get(c, INPUT)?];
                        c.phase = 22;
                        c.call_three(object(replacement)?, Value::Undefined, args);
                        return Ok(None);
                    }
                    push(c, ARGS, get(c, POS)?)?;
                    push(c, ARGS, get(c, INPUT)?)?;
                    if !matches!(groups, Value::Undefined) {
                        push(c, ARGS, groups)?;
                    }
                    let apply = standard::internal_method(c.heap, Method::Apply)?;
                    c.phase = 22;
                    c.call_two(apply, replacement, [Value::Undefined, get(c, ARGS)?]);
                    return Ok(None);
                }
                let groups = match groups {
                    Value::Undefined | Value::Object(_) => groups,
                    Value::Null => return Err(TYPE),
                    _ => wrappers::wrap(c, groups)?.ok_or(TYPE)?,
                };
                put(c, GROUPS, groups)?;
                let template = get(c, TEMPLATE)?;
                c.with_string_work(template, template, |s, _, work| {
                    *work = work.checked_sub(s.len() as u64).ok_or(StorageError::Work)?;
                    Ok(())
                })?;
                put(c, OFFSET, Value::Number(0.))?;
                c.phase = 24;
            }
            22 => {
                c.saved = Some(c.callback_result()?);
                c.phase = 23;
            }
            23 => {
                let Some(s) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                if c.truthy(get(c, KEEP)?) {
                    push(c, PARTS, s)?;
                }
                c.phase = 27;
            }
            24 => {
                template(c)?;
                return Ok(None);
            }
            25 => {
                let start = number(c, OFFSET)? + 2;
                let end = number(c, NEXT)? - 1;
                let mut name = c.heap.buffer(end - start)?;
                name.extend_from_slice(&units(c, TEMPLATE)?[start..end]);
                let Some(v) = c.property_field(list(c, GROUPS)?, &name)? else {
                    return Ok(None);
                };
                c.saved = Some(v.unwrap_or(Value::Undefined));
                c.phase = 26;
            }
            26 => {
                let v = c.saved.ok_or(UNKNOWN)?;
                if !matches!(v, Value::Undefined) {
                    let Some(s) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    if c.truthy(get(c, KEEP)?) {
                        push(c, PARTS, s)?;
                    }
                }
                put(c, OFFSET, get(c, NEXT)?)?;
                c.phase = 24;
            }
            27 => {
                if c.truthy(get(c, KEEP)?) {
                    let end = number(c, POS)?
                        .checked_add(c.string_length(at(c, ARGS, 0)?).ok_or(UNKNOWN)?)
                        .ok_or(StorageError::Limit)?;
                    put(c, END, Value::Number(end as f64))?;
                }
                c.cursor += 1;
                if c.cursor == len(c, MATCHES)? as usize {
                    return finish(c);
                }
                c.phase = 13;
                return Ok(None);
            }
            _ => return Err(UNKNOWN),
        }
    }
}

fn template(c: &mut Invocation<'_>) -> Result<(), Failure> {
    let start = number(c, OFFSET)?;
    let t = units(c, TEMPLATE)?;
    let Some(i) = t[start..].iter().position(|&u| u == 36).map(|i| start + i) else {
        slice(c, TEMPLATE, start, t.len())?;
        c.phase = 27;
        return Ok(());
    };
    let token = t.get(i + 1).copied();
    let second = t.get(i + 2).copied();
    let close = if token == Some(60)
        && i + 2 <= number(c, LAST_CLOSE)?
        && matches!(get(c, GROUPS)?, Value::Object(_))
    {
        t[i + 2..].iter().position(|&u| u == 62).map(|j| i + 3 + j)
    } else {
        None
    };
    slice(c, TEMPLATE, start, i)?;
    let mut next = i + 2;
    let mut capture = None;
    match token {
        Some(36) => slice(c, TEMPLATE, i, i + 1)?,
        Some(38) => capture = Some(0),
        Some(96) => slice(c, INPUT, 0, number(c, POS)?)?,
        Some(39) => {
            let tail =
                number(c, POS)?.saturating_add(c.string_length(at(c, ARGS, 0)?).ok_or(UNKNOWN)?);
            slice(c, INPUT, tail, units(c, INPUT)?.len())?;
        }
        Some(d @ 48..=57) => {
            let n = u32::from(d - 48);
            let bound = len(c, ARGS)?;
            if let Some(b @ 48..=57) = second
                && let double = n * 10 + u32::from(b - 48)
                && (1..bound).contains(&double)
            {
                next += 1;
                capture = Some(double);
            } else if (1..bound).contains(&n) {
                capture = Some(n);
            } else {
                slice(c, TEMPLATE, i, i + 1)?;
                next = i + 1;
            }
        }
        _ => {
            if let Some(end) = close {
                put(c, OFFSET, Value::Number(i as f64))?;
                put(c, NEXT, Value::Number(end as f64))?;
                c.phase = 25;
                return Ok(());
            }
            slice(c, TEMPLATE, i, i + 1)?;
            next = i + 1;
        }
    }
    if let Some(n) = capture
        && c.truthy(get(c, KEEP)?)
    {
        let v = at(c, ARGS, n)?;
        if !matches!(v, Value::Undefined) {
            push(c, PARTS, v)?;
        }
    }
    put(c, OFFSET, Value::Number(next as f64))?;
    Ok(())
}
