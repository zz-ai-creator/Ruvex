//! Parse into ordinary data properties without evaluating source code.
//! Each step consumes one value or advances one enclosing container.
//! Revivers run only after the entire text has been validated.
use super::*;
use ruvex_heap::{Handle, PayloadKey, Prototype};
use scratch::{save, slot};

mod revive;
mod token;

const SYNTAX: Failure = Failure::Thrown(Exception::SyntaxError);
const HOLDER: u8 = 0;
const PARENT: u8 = 1;
const NAME: u8 = 2;
const INPUT: u8 = 3;
const RECORDS: u8 = 4;

const START: usize = 0;
const VALUE: usize = 1;
const FIRST: usize = 2;
const AFTER: usize = 3;

fn object(value: Slot) -> Result<Handle, Failure> {
    match value {
        Value::Object(h) => Ok(h),
        _ => Err(StorageError::Kind.into()),
    }
}

fn map(c: &mut Invocation<'_>) -> Result<Slot, Failure> {
    let h = c.heap.object()?;
    c.heap.set_prototype(h, Prototype::Null)?;
    Ok(Value::Object(h))
}

fn string(c: &mut Invocation<'_>, units: alloc::vec::Vec<u16>) -> Result<Slot, Failure> {
    Ok(Value::String(PayloadKey::Dynamic(c.heap.insert(units)?)))
}

// Cheap rejection for compact, equal-width sequences. A different
// final unit rules out the same spelling. Other spellings may still
// share storage when the decoded comparison below succeeds.
fn possible_repeat(prefix: &[u16], token: &[u16], count: u32) -> bool {
    let [.., last, 34] = token else { return true };
    let [.., prev, 34, 44] = prefix else {
        return true;
    };
    if last == prev {
        return true;
    }
    if count == 1 {
        return false;
    }
    let Some(before) = prefix.len().checked_sub(token.len() + 1) else {
        return true;
    };
    !matches!(&prefix[..before], [.., other, 34, 44] if other != last)
}

// Detach before publishing into the arena. Short unescaped values fit in
// the entry itself. Escaped values transfer their existing decode buffer.
fn parsed_string(
    c: &mut Invocation<'_>,
    input: Slot,
    p: &mut usize,
    previous: Option<(Handle, u32)>,
) -> Result<Slot, Failure> {
    use alloc::borrow::Cow;
    let source = c.string_units(input).ok_or(StorageError::Kind)?;
    let start = *p;
    let decoded = token::string(source, p, c.heap.available())?;
    // Probe a bounded suffix rooted by the current array. Compare decoded
    // UTF-16, including unpaired surrogates, without retaining extra roots.
    if let Some((holder, end)) = previous
        && possible_repeat(&source[..start], &source[start..*p], end)
        && let Some(values) = c
            .heap
            .dense_elements(holder, end.saturating_sub(2) as usize..end as usize)
    {
        for value in values.rev().flatten() {
            if matches!(value, Value::String(_)) && c.string_units(value) == Some(decoded.as_ref())
            {
                return Ok(value);
            }
        }
    }
    match decoded {
        Cow::Borrowed(raw) => {
            let text = c.heap.copied_text(raw)?;
            Ok(Value::String(PayloadKey::Dynamic(text.publish(c.heap)?)))
        }
        Cow::Owned(units) => string(c, units),
    }
}

fn descend(
    c: &mut Invocation<'_>,
    holder: Handle,
    input: Slot,
    records: Slot,
) -> Result<(), Failure> {
    let parent = c.saved.unwrap_or(Value::Null);
    scratch::begin(c, holder)?;
    save(c, PARENT, parent)?;
    save(c, INPUT, input)?;
    save(c, RECORDS, records)
}

// Without a reviver the root needs only input and result. Each subsequent
// pair stores a container and its pending key. The GC traces the buffer
// through output, and the saved offset survives suspension and retries.
const WIDTH: u8 = 2;
fn frame(c: &Invocation<'_>) -> Option<(Handle, usize)> {
    match (c.output, c.saved) {
        (Some(buffer), Some(Value::Number(base))) => Some((buffer, base as usize)),
        _ => None,
    }
}

pub(super) fn parse(c: &mut Invocation<'_>, first: Slot) -> Step {
    match c.cursor {
        START => {
            let Some(input) = c.string_step(first)? else {
                return Ok(None);
            };
            if matches!(c.argument(1)?,Value::Object(f) if c.heap.is_callable(f)?) {
                let records = map(c)?;
                let root = c.heap.object()?;
                descend(c, root, input, records)?;
                save(c, NAME, Value::String(PayloadKey::Empty))?;
            } else {
                let buffer = c.heap.dense_with_slots(WIDTH)?;
                c.heap.dense_store(buffer, 0, input)?;
                c.output = Some(buffer);
                c.saved = Some(Value::Number(0.));
            }
            c.cursor = VALUE;
            Ok(None)
        }
        FIRST | AFTER | VALUE => {
            let mut position = usize::try_from(c.length).map_err(|_| StorageError::Limit)?;
            let current = frame(c);
            let input = match current {
                Some((buffer, _)) => c.heap.dense_get(buffer, 0)?,
                None => slot(c, INPUT)?,
            };
            let mut result = parse_step(c, input, &mut position)?;
            // Only the private dense frame path can advance without a
            // reviver. Each successful step commits its own source offset.
            if current.is_some() {
                for _ in 1..32 {
                    if result.is_some() {
                        break;
                    }
                    let Some(next) = c.private_step(|c| parse_step(c, input, &mut position))?
                    else {
                        break;
                    };
                    result = next;
                }
            }
            Ok(result)
        }
        _ => revive::step(c),
    }
}

#[inline]
fn parse_step(c: &mut Invocation<'_>, input: Slot, position: &mut usize) -> Step {
    let result = if c.cursor == VALUE {
        value(c, input, position)
    } else {
        next(c, input, position)
    }?;
    c.length = *position as u64;
    Ok(result)
}

// The first separator is already paid. Each additional element needs
// another separator and value step. Speculation never publishes a partial run.
fn scalar_run(
    c: &mut Invocation<'_>,
    input: Slot,
    holder: Handle,
    index: u32,
    start: usize,
) -> Option<usize> {
    use ruvex_heap::Member;
    const MAX: usize = 16;
    const SCRATCH: usize = 64;
    let limit = MAX.min((c.private_allowance() + 1) >> 1);
    if limit < 2 {
        return None;
    }
    let source = c.string_units(input)?;
    let mut values = [Member::Value(Value::Null); MAX];
    let mut end = start;
    let mut count = 0;
    for slot in &mut values[..limit] {
        let mut pos = end;
        if count != 0 {
            token::skip(source, &mut pos);
            if source.get(pos) != Some(&44) {
                break;
            }
            pos += 1;
            token::skip(source, &mut pos);
        }
        if !matches!(source.get(pos), Some(45 | 48..=57 | 102 | 110 | 116)) {
            break;
        }
        let Ok(value) = token::primitive(source, &mut pos, SCRATCH) else {
            break;
        };
        *slot = Member::Value(value);
        end = pos;
        count += 1;
    }
    if count < 2
        || !c
            .heap
            .append_scalar_run(holder, index, &values[..count], SCRATCH)
    {
        return None;
    }
    let paid = c.debit_private_chunks(count * 2 - 1);
    debug_assert_eq!(paid, count * 2 - 1);
    Some(end)
}

// Speculate only inside the private parser, with the preceding sibling
// rooted by the parent array. Leave the closing brace to the normal step.
// REVIEW: short record pairs can regress while longer runs benefit.
// Isolate layout construction costs before changing parser batching.
fn sibling_record(
    c: &mut Invocation<'_>,
    input: Slot,
    holder: Handle,
    buffer: Handle,
    base: usize,
    start: usize,
) -> Option<usize> {
    const SOURCES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let limit = SOURCES.len().min((c.private_allowance() + 1) >> 1);
    if limit < 4 || base <= usize::from(WIDTH) {
        return None;
    }
    let parent = object(c.heap.dense_get(buffer, base - usize::from(WIDTH)).ok()?).ok()?;
    let previous = c.heap.length(parent).ok()??.value.checked_sub(2)?;
    let Value::Object(other) = c.heap.direct_index(parent, previous).ok()?? else {
        return None;
    };
    if !c.heap.layout_candidate(other, previous == 0) {
        return None;
    }
    let mut names = [&[][..]; SOURCES.len()];
    let mut values = [Value::Null; SOURCES.len()];
    let source = c.string_units(input)?;
    let mut pos = start;
    let mut count = 0;
    loop {
        if count == limit {
            return None;
        }
        let name = token::short_name(source, pos)?;
        if name.len() > 7 || matches!(name.first(), Some(48..=57)) {
            return None;
        }
        names[count] = name;
        pos += name.len() + 2;
        token::skip(source, &mut pos);
        if source.get(pos) != Some(&58) {
            return None;
        }
        pos += 1;
        token::skip(source, &mut pos);
        if !matches!(source.get(pos), Some(45 | 48..=57 | 102 | 110 | 116)) {
            return None;
        }
        values[count] = token::primitive(source, &mut pos, 64).ok()?;
        count += 1;
        token::skip(source, &mut pos);
        match source.get(pos) {
            Some(125) => break,
            Some(44) => {
                pos += 1;
                token::skip(source, &mut pos);
            }
            _ => return None,
        }
    }
    if count < 4 {
        return None;
    }
    let layout = c.heap.matching_layout(other, &names[..count])?;
    if c.heap
        .available()
        .saturating_sub(layout.cost::<ruvex_heap::Member>())
        < 64
        || !c
            .heap
            .initialize_literal_from_slots(holder, &layout, &values, &SOURCES[..count])
            .ok()?
    {
        return None;
    }
    let paid = c.debit_private_chunks(count * 2 - 1);
    debug_assert_eq!(paid, count * 2 - 1);
    Some(pos)
}

fn next(c: &mut Invocation<'_>, input: Slot, p: &mut usize) -> Step {
    let current = frame(c);
    let s = c.string_units(input).ok_or(StorageError::Kind)?;
    token::skip(s, p);
    let holder = match current {
        Some((buffer, 0)) => {
            if *p != s.len() {
                return Err(SYNTAX);
            }
            return Ok(Some(c.heap.dense_get(buffer, 1)?));
        }
        Some((buffer, base)) => object(c.heap.dense_get(buffer, base)?)?,
        None => {
            if slot(c, PARENT)? == Value::Null {
                if *p != s.len() {
                    return Err(SYNTAX);
                }
                c.cursor = revive::GET;
                return Ok(None);
            }
            object(slot(c, HOLDER)?)?
        }
    };
    let array = c.heap.length(holder)?;
    let end = if array.is_some() { 93 } else { 125 };
    if s.get(*p) == Some(&end) {
        *p += 1;
        if let Some((buffer, base)) = current {
            c.heap.dense_reset_frame(buffer, base, WIDTH)?;
            c.saved = Some(Value::Number((base - usize::from(WIDTH)) as f64));
        } else {
            c.saved = Some(slot(c, PARENT)?);
        }
        c.cursor = AFTER;
        return Ok(None);
    }
    if c.cursor == AFTER {
        if s.get(*p) != Some(&44) {
            return Err(SYNTAX);
        }
        *p += 1;
        token::skip(s, p);
    }
    let plain = current.is_some();
    let name = if let Some(len) = array {
        if plain {
            // Preserve the exact destination across a retry after child allocation.
            Value::Number(f64::from(len.value))
        } else {
            string(c, standard::decimal(len.value as usize)?)?
        }
    } else {
        if c.cursor == FIRST
            && let Some((buffer, base)) = current
            && !cfg!(feature = "disable-json-batching")
            && let Some(end) = sibling_record(c, input, holder, buffer, base, *p)
        {
            *p = end;
            c.cursor = AFTER;
            return Ok(None);
        }
        let s = c.string_units(input).ok_or(StorageError::Kind)?;
        let start = *p;
        let name = if plain
            && (start as u64) < (1 << 47)
            && let Some(key) = token::short_name(s, start)
        {
            *p += key.len() + 2;
            // Keep the checked span in the private frame across a yield.
            // Six length bits plus 47 offset bits fit exactly in binary64.
            Value::Number((((start as u64) << 6) | key.len() as u64) as f64)
        } else {
            parsed_string(c, input, p, None)?
        };
        let s = c.string_units(input).ok_or(StorageError::Kind)?;
        token::skip(s, p);
        if s.get(*p) != Some(&58) {
            return Err(SYNTAX);
        }
        *p += 1;
        name
    };
    if let Some((buffer, base)) = current {
        // A numeric key is either an array index or a checked source span.
        // The private step cannot collect between publishing a string and
        // storing it. A failed store leaves that string unreachable.
        // Keep the pending key and original offset on a yield or quota retry.
        if let Value::Number(index) = name {
            let mut end = *p;
            let source = c.string_units(input).ok_or(StorageError::Kind)?;
            token::skip(source, &mut end);
            let first = source.get(end).copied();
            if array.is_some()
                && matches!(first, Some(45 | 48..=57 | 102 | 110 | 116))
                && !cfg!(feature = "disable-json-batching")
                && let Some(stop) = scalar_run(c, input, holder, index as u32, end)
            {
                *p = stop;
                c.cursor = AFTER;
                return Ok(None);
            }
            if matches!(first, Some(34 | 45 | 48..=57 | 102 | 110 | 116))
                && c.private_step(|c| {
                    let v = if first == Some(34) {
                        let previous = if array.is_some() && index > 0. {
                            Some((holder, index as u32))
                        } else {
                            None
                        };
                        parsed_string(c, input, &mut end, previous)?
                    } else {
                        let source = c.string_units(input).ok_or(StorageError::Kind)?;
                        token::primitive(source, &mut end, c.heap.available())?
                    };
                    if array.is_some() {
                        if !c.heap.store_array_slot(holder, index as u32, v)? {
                            return Err(StorageError::Kind.into());
                        }
                    } else {
                        define(c, input, holder, name, v)?;
                    }
                    Ok(())
                })?
                .is_some()
            {
                *p = end;
                c.cursor = AFTER;
                return Ok(None);
            }
        }
        c.heap.dense_store(buffer, base + 1, name)?;
    } else {
        save(c, NAME, name)?;
    }
    c.cursor = VALUE;
    Ok(None)
}

fn value(c: &mut Invocation<'_>, input: Slot, p: &mut usize) -> Step {
    let s = c.string_units(input).ok_or(StorageError::Kind)?;
    token::skip(s, p);
    let start = *p;
    let v = match s.get(*p).ok_or(SYNTAX)? {
        123 => {
            *p += 1;
            Value::Object(c.heap.object()?)
        }
        91 => {
            *p += 1;
            Value::Object(c.heap.array()?)
        }
        34 => {
            // A yield between the separator and value must preserve sharing.
            let previous = if let Some((buffer, base)) = frame(c)
                && base != 0
                && let Value::Object(holder) = c.heap.dense_get(buffer, base)?
                && let Some(length) = c.heap.length(holder)?
                && length.value != 0
            {
                Some((holder, length.value))
            } else {
                None
            };
            parsed_string(c, input, p, previous)?
        }
        _ => token::primitive(s, p, c.heap.available())?,
    };
    if let Some((buffer, base)) = frame(c) {
        let child = base
            .checked_add(usize::from(WIDTH))
            .ok_or(StorageError::Limit)?;
        if matches!(v, Value::Object(_)) {
            // Reserve before publishing the child into the result.
            c.heap.dense_reset_frame(buffer, child, WIDTH)?;
        }
        if base == 0 {
            c.heap.dense_store(buffer, 1, v)?;
        } else {
            let holder = object(c.heap.dense_get(buffer, base)?)?;
            let key = c.heap.dense_get(buffer, base + 1)?;
            define(c, input, holder, key, v)?;
            c.heap.dense_store(buffer, base + 1, Value::Undefined)?;
        }
        if matches!(v, Value::Object(_)) {
            c.heap.dense_store(buffer, child, v)?;
            c.saved = Some(Value::Number(child as f64));
            c.cursor = FIRST;
        } else {
            c.cursor = AFTER;
        }
        return Ok(None);
    }
    let holder = object(slot(c, HOLDER)?)?;
    let key = slot(c, NAME)?;
    define(c, input, holder, key, v)?;
    let mut children = Value::Undefined;
    if let Value::Object(entries) = slot(c, RECORDS)? {
        // A later duplicate replaces both the value and its source record.
        let metadata = if matches!(v, Value::Object(_)) {
            children = map(c)?;
            children
        } else {
            let mut raw = c.heap.buffer(*p - start)?;
            raw.extend_from_slice(&c.string_units(input).ok_or(StorageError::Kind)?[start..*p]);
            string(c, raw)?
        };
        let record = c.heap.array()?;
        standard::append(c.heap, record, v)?;
        standard::append(c.heap, record, metadata)?;
        let name = c.property_key(key)?;
        if !c
            .heap
            .create_data_property(entries, name, Value::Object(record))?
        {
            return Err(StorageError::Kind.into());
        }
    }
    if let Value::Object(h) = v {
        descend(c, h, input, children)?;
        c.cursor = FIRST;
    } else {
        c.cursor = AFTER
    }
    Ok(None)
}

fn define(
    c: &mut Invocation<'_>,
    input: Slot,
    holder: Handle,
    key: Slot,
    v: Slot,
) -> Result<(), Failure> {
    let defined = if let Value::Number(position) = key {
        if c.heap.length(holder)?.is_some() {
            c.heap.store_array_slot(holder, position as u32, v)?
        } else {
            let source = c.string_units(input).ok_or(StorageError::Kind)?;
            let span = position as u64;
            let start = (span >> 6) as usize + 1;
            let len = (span & 63) as usize;
            let name = source.get(start..start + len).ok_or(StorageError::Kind)?;
            let mut local = [0; token::SHORT_NAME];
            let key = &mut local[..name.len()];
            key.copy_from_slice(name);
            c.heap.create_literal_property(holder, key, v)?
        }
    } else {
        let name = c.property_key(key)?;
        c.heap.create_data_property(holder, name, v)?
    };
    if !defined {
        return Err(StorageError::Kind.into());
    }
    Ok(())
}
