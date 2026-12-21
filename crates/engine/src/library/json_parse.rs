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

pub(super) fn parse(c: &mut Invocation<'_>, first: Slot) -> Step {
    match c.cursor {
        START => {
            let Some(input) = c.string_step(first)? else {
                return Ok(None);
            };
            let records = if matches!(c.argument(1)?,Value::Object(f) if c.heap.is_callable(f)?) {
                map(c)?
            } else {
                Value::Undefined
            };
            let root = c.heap.object()?;
            descend(c, root, input, records)?;
            save(c, NAME, Value::String(PayloadKey::Empty))?;
            c.cursor = VALUE;
            Ok(None)
        }
        FIRST | AFTER | VALUE => {
            let mut position = usize::try_from(c.length).map_err(|_| StorageError::Limit)?;
            let input = slot(c, INPUT)?;
            let s = c.string_units(input).ok_or(StorageError::Kind)?;
            token::skip(s, &mut position);
            let result = if c.cursor == VALUE {
                value(c, input, &mut position)
            } else {
                next(c, input, &mut position)
            }?;
            c.length = position as u64;
            Ok(result)
        }
        _ => revive::step(c),
    }
}

fn next(c: &mut Invocation<'_>, input: Slot, p: &mut usize) -> Step {
    let holder = object(slot(c, HOLDER)?)?;
    let parent = slot(c, PARENT)?;
    let s = c.string_units(input).ok_or(StorageError::Kind)?;
    if parent == Value::Null {
        if *p != s.len() {
            return Err(SYNTAX);
        }
        if slot(c, RECORDS)? == Value::Undefined {
            return Ok(Some(
                c.heap.own(holder, &[])?.ok_or(StorageError::Kind)?.value,
            ));
        }
        c.cursor = revive::GET;
        return Ok(None);
    }
    let array = c.heap.length(holder)?;
    let end = if array.is_some() { 93 } else { 125 };
    if s.get(*p) == Some(&end) {
        *p += 1;
        c.saved = Some(parent);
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
    let key = if let Some(len) = array {
        standard::decimal(len.value as usize)?
    } else {
        let name = token::string(s, p, c.heap.available())?;
        token::skip(s, p);
        if s.get(*p) != Some(&58) {
            return Err(SYNTAX);
        }
        *p += 1;
        name
    };
    let name = string(c, key)?;
    save(c, NAME, name)?;
    c.cursor = VALUE;
    Ok(None)
}

fn value(c: &mut Invocation<'_>, input: Slot, p: &mut usize) -> Step {
    let start = *p;
    let s = c.string_units(input).ok_or(StorageError::Kind)?;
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
            let units = token::string(s, p, c.heap.available())?;
            string(c, units)?
        }
        _ => token::primitive(s, p, c.heap.available())?,
    };
    let holder = object(slot(c, HOLDER)?)?;
    let key = slot(c, NAME)?;
    let name = c.property_key(key)?;
    if !c.heap.create_data_property(holder, name, v)? {
        return Err(StorageError::Kind.into());
    }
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
