//! Species construction and RegExpExec shared by split and matchAll.
use super::{record::*, *};
const INPUT: u16 = 1;
const MATCHER: u16 = 2;
const UNICODE: u16 = 3;
const GLOBAL: u16 = 4;
const RESULT: u16 = 5;
const END: u16 = 6;
const LIMIT: u16 = 7;
const CAPTURE: u16 = 8;

fn advance(c: &Invocation<'_>, index: u64) -> Result<u64, Failure> {
    let s = units(c, INPUT)?;
    let pair = c.truthy(get(c, UNICODE)?)
        && index < s.len() as u64
        && matches!(
            s.get(index as usize..),
            Some([0xd800..=0xdbff, 0xdc00..=0xdfff, ..])
        );
    Ok(index + 1 + u64::from(pair))
}
fn start_exec(c: &mut Invocation<'_>, callback: u8) -> Result<bool, Failure> {
    let matcher = list(c, MATCHER)?;
    let Some(exec) = c.descriptor_field(matcher, "exec")? else {
        return Ok(false);
    };
    let s = get(c, INPUT)?;
    if let Some(Value::Object(f)) = exec
        && c.heap.is_callable(f)?
    {
        c.phase = callback;
        c.call_one(f, Value::Object(matcher), s);
        return Ok(false);
    }
    c.prototype = None;
    c.phase = callback + 1;
    c.saved = Some(s);
    Ok(true)
}
fn execution(c: &mut Invocation<'_>, callback: u8) -> Step {
    let result = if c.phase == callback {
        c.callback_result()?
    } else {
        let receiver = c.receiver;
        c.receiver = get(c, MATCHER)?;
        let v = call(c, Method::RegExpExec, get(c, INPUT)?);
        c.receiver = receiver;
        let Some(v) = v? else { return Ok(None) };
        v
    };
    if matches!(result, Value::Null | Value::Object(_)) {
        Ok(Some(result))
    } else {
        Err(TYPE)
    }
}

pub(in crate::library) fn create(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let h = object(c.receiver)?;
    loop {
        match c.phase {
            0 => {
                let Some(s) = c.string_step(first)? else {
                    return Ok(None);
                };
                c.output = Some(c.heap.object()?);
                put(c, INPUT, s)?;
                c.phase = 1;
            }
            1 => {
                let Some(ctor) = c.descriptor_field(h, "constructor")? else {
                    return Ok(None);
                };
                match ctor {
                    None | Some(Value::Undefined) => c.phase = 3,
                    Some(Value::Object(f)) => {
                        c.prototype = Some(f);
                        c.phase = 2;
                    }
                    _ => return Err(TYPE),
                }
            }
            2 => {
                let ctor = c.prototype.ok_or(UNKNOWN)?;
                let key = standard::species_key(c.heap)?;
                let Some(v) = c.symbol_field(ctor, Value::Object(ctor), key)? else {
                    return Ok(None);
                };
                c.prototype = match v {
                    None | Some(Value::Null | Value::Undefined) => None,
                    Some(Value::Object(f)) if c.is_constructor(f)? => Some(f),
                    _ => return Err(TYPE),
                };
                c.phase = 3;
            }
            3 => {
                if c.prototype.is_none() {
                    standard::install_global(c.heap, &b"RegExp".map(u16::from))?;
                    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
                    c.prototype = Some(object(
                        c.heap
                            .own(registry, &b"RegExpConstructor".map(u16::from))?
                            .ok_or(UNKNOWN)?
                            .value,
                    )?);
                }
                if !read(c, h, "flags", 4)? {
                    return Ok(None);
                }
            }
            4 => {
                let Some(mut flags) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let text = c.string_units(flags).ok_or(UNKNOWN)?;
                let unicode = text.contains(&117) || text.contains(&118);
                let global = text.contains(&103);
                if split && !text.contains(&121) {
                    let mut buf = c.heap.buffer(text.len() + 1)?;
                    buf.extend_from_slice(c.string_units(flags).ok_or(UNKNOWN)?);
                    buf.push(121);
                    flags = Value::String(PayloadKey::Dynamic(c.heap.insert(buf)?));
                }
                put(c, UNICODE, Value::Boolean(unicode))?;
                put(c, GLOBAL, Value::Boolean(global))?;
                let args = c.heap.array()?;
                standard::append(c.heap, args, c.receiver)?;
                standard::append(c.heap, args, flags)?;
                let construct = standard::internal_method(c.heap, Method::ReflectConstruct)?;
                c.phase = 5;
                c.call_two(
                    construct,
                    Value::Undefined,
                    [
                        Value::Object(c.prototype.ok_or(UNKNOWN)?),
                        Value::Object(args),
                    ],
                );
                return Ok(None);
            }
            5 => {
                let matcher = c.callback_result()?;
                object(matcher)?;
                put(c, MATCHER, matcher)?;
                c.prototype = None;
                c.phase = if split { 10 } else { 6 };
            }
            6 => {
                if !read(c, h, "lastIndex", 7)? {
                    return Ok(None);
                }
            }
            7 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                c.phase = 8;
                c.write_named_to(
                    list(c, MATCHER)?,
                    "lastIndex",
                    Value::Number((n as u64).min(9_007_199_254_740_991) as f64),
                )?;
                return Ok(None);
            }
            8 => {
                c.discard_setter_result();
                let proto = standard::regexp_iterator_prototype(c.heap)?;
                return Ok(Some(Value::Object(
                    c.heap.regexp_iterator(c.output.ok_or(UNKNOWN)?, proto)?,
                )));
            }
            _ => return split_step(c),
        }
    }
}

pub(in crate::library) fn next(c: &mut Invocation<'_>) -> Step {
    let it = object(c.receiver)?;
    if c.phase == 0 {
        let Some(record) = c.heap.regexp_iteration(it)?.ok_or(TYPE)? else {
            return iterators::result(c, Value::Undefined, true);
        };
        c.output = Some(record);
        c.phase = 1;
    }
    let matcher = list(c, MATCHER)?;
    loop {
        match c.phase {
            1 => {
                if !start_exec(c, 2)? {
                    return Ok(None);
                }
            }
            2 | 3 => {
                let Some(v) = execution(c, 2)? else {
                    return Ok(None);
                };
                if matches!(v, Value::Null) {
                    c.heap.finish_regexp_iteration(it)?;
                    return iterators::result(c, Value::Undefined, true);
                }
                c.prototype = Some(object(v)?);
                if !c.truthy(get(c, GLOBAL)?) {
                    c.heap.finish_regexp_iteration(it)?;
                    return iterators::result(c, v, false);
                }
                c.phase = 4;
            }
            4 => {
                if !read(c, c.prototype.ok_or(UNKNOWN)?, "0", 5)? {
                    return Ok(None);
                }
            }
            5 => {
                let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                c.phase = if c.string_length(v) == Some(0) { 6 } else { 9 };
            }
            6 => {
                if !read(c, matcher, "lastIndex", 7)? {
                    return Ok(None);
                }
            }
            7 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let pos = advance(c, (n as u64).min(9_007_199_254_740_991))?;
                c.phase = 8;
                c.write_named_to(matcher, "lastIndex", Value::Number(pos as f64))?;
                return Ok(None);
            }
            8 => {
                c.discard_setter_result();
                c.phase = 9;
            }
            9 => return iterators::result(c, Value::Object(c.prototype.ok_or(UNKNOWN)?), false),
            _ => return Err(UNKNOWN),
        }
    }
}

fn slice(c: &mut Invocation<'_>, end: usize) -> Result<(), Failure> {
    let start = number(c, END)?;
    let s = units(c, INPUT)?;
    let v = if end <= start {
        Value::String(PayloadKey::Empty)
    } else {
        let mut buf = c.heap.buffer(end - start)?;
        buf.extend_from_slice(s.get(start..end).ok_or(UNKNOWN)?);
        Value::String(PayloadKey::Dynamic(c.heap.insert(buf)?))
    };
    push(c, RESULT, v)
}

fn split_step(c: &mut Invocation<'_>) -> Step {
    let matcher = list(c, MATCHER)?;
    let size = units(c, INPUT)?.len();
    loop {
        match c.phase {
            10 => {
                let limit = c.argument(1)?;
                let bound = if matches!(limit, Value::Undefined) {
                    u32::MAX
                } else {
                    let Some(n) = c.uint32_step(limit)? else {
                        return Ok(None);
                    };
                    n
                };
                new_list(c, RESULT)?;
                if bound == 0 {
                    return Ok(Some(get(c, RESULT)?));
                }
                put(c, LIMIT, Value::Number(f64::from(bound)))?;
                put(c, END, Value::Number(0.0))?;
                c.phase = if size == 0 { 12 } else { 11 };
            }
            11 => {
                if c.cursor >= size {
                    slice(c, size)?;
                    return Ok(Some(get(c, RESULT)?));
                }
                c.phase = 21;
                c.write_named_to(matcher, "lastIndex", Value::Number(c.cursor as f64))?;
                return Ok(None);
            }
            21 => {
                c.discard_setter_result();
                c.phase = 12;
            }
            12 => {
                if !start_exec(c, 13)? {
                    return Ok(None);
                }
            }
            13 | 14 => {
                let Some(v) = execution(c, 13)? else {
                    return Ok(None);
                };
                if size == 0 {
                    if matches!(v, Value::Null) {
                        push(c, RESULT, get(c, INPUT)?)?;
                    }
                    return Ok(Some(get(c, RESULT)?));
                }
                if matches!(v, Value::Null) {
                    c.cursor = advance(c, c.cursor as u64)? as usize;
                    c.phase = 11;
                } else {
                    c.prototype = Some(object(v)?);
                    c.phase = 15;
                }
            }
            15 => {
                if !read(c, matcher, "lastIndex", 16)? {
                    return Ok(None);
                }
            }
            16 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                let end = (n as usize).min(size);
                if end == number(c, END)? {
                    c.cursor = advance(c, c.cursor as u64)? as usize;
                    c.phase = 11;
                    continue;
                }
                slice(c, c.cursor)?;
                if len(c, RESULT)? as usize == number(c, LIMIT)? {
                    return Ok(Some(get(c, RESULT)?));
                }
                put(c, END, Value::Number(end as f64))?;
                c.cursor = end;
                c.phase = 17;
            }
            17 => {
                if !read(c, c.prototype.ok_or(UNKNOWN)?, "length", 18)? {
                    return Ok(None);
                }
            }
            18 => {
                let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
                    return Ok(None);
                };
                c.length = n as u64;
                put(c, CAPTURE, Value::Number(1.0))?;
                c.phase = 19;
            }
            19 => {
                let i = number(c, CAPTURE)? as u64;
                if i >= c.length {
                    c.phase = 11;
                    continue;
                }
                let Some(v) = c.element_field(c.prototype.ok_or(UNKNOWN)?, i)? else {
                    return Ok(None);
                };
                push(c, RESULT, v.unwrap_or(Value::Undefined))?;
                if len(c, RESULT)? as usize == number(c, LIMIT)? {
                    return Ok(Some(get(c, RESULT)?));
                }
                put(c, CAPTURE, Value::Number((i + 1) as f64))?;
                return Ok(None);
            }
            _ => return Err(UNKNOWN),
        }
    }
}
