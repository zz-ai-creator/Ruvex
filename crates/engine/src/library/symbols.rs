//! Task-local symbol registry. Only registered symbols are strong roots.
use super::*;
use ruvex_heap::{Data, Handle, PayloadKey, Prototype, Scalar, Symbol};

fn registry(c: &mut Invocation<'_>, create: bool) -> Result<Option<Handle>, Failure> {
    let root = c.heap.realm().ok_or(StorageError::Kind)?.registry;
    let key = b"globalSymbolRegistry".map(u16::from);
    if let Some(d) = c.heap.own(root, &key)? {
        let Value::Object(h) = d.value else {
            return Err(StorageError::Kind.into());
        };
        return Ok(Some(h));
    }
    if !create {
        return Ok(None);
    }
    let table = c.heap.object()?;
    c.heap.set_prototype(table, Prototype::Null)?;
    let mut owned = c.heap.buffer(key.len())?;
    owned.extend_from_slice(&key);
    c.heap
        .define_initial(root, owned, Data::ordinary(Value::Object(table)))?;
    Ok(Some(table))
}

fn description(c: &Invocation<'_>, id: Symbol) -> Result<Slot, Failure> {
    Ok(c.heap
        .symbol_description(id)?
        .map_or(Value::Undefined, |h| Value::String(PayloadKey::Dynamic(h))))
}

pub(super) fn show(c: &mut Invocation<'_>, id: Symbol) -> Step {
    let text = c.string_units(description(c, id)?).unwrap_or_default();
    let n = text.len().checked_add(8).ok_or(StorageError::Limit)?;
    let mut out = c.heap.buffer(n)?;
    out.extend("Symbol(".encode_utf16());
    out.extend_from_slice(text);
    out.push(u16::from(b')'));
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(out)?,
    ))))
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    match method {
        Method::Symbol if matches!(first, Value::Undefined) => {
            Ok(Some(Value::Symbol(c.heap.new_symbol(None)?)))
        }
        Method::Symbol | Method::SymbolFor => {
            let Some(key) = c.key_step(first)? else {
                return Ok(None);
            };
            let table = if method == Method::SymbolFor {
                registry(c, true)?
            } else {
                None
            };
            if let Some(h) = table {
                if let Some(data) = c.heap.own(h, &key)? {
                    return Ok(Some(data.value));
                }
            }
            let mut original = Some(key);
            let text = if table.is_some() {
                let name = original.as_ref().ok_or(StorageError::Kind)?;
                let mut copy = c.heap.buffer(name.len())?;
                copy.extend_from_slice(name);
                c.heap.insert(copy)?
            } else {
                c.heap.insert(original.take().ok_or(StorageError::Kind)?)?
            };
            let value = Value::Symbol(c.heap.new_symbol(Some(text))?);
            if let (Some(h), Some(name)) = (table, original) {
                c.heap.define_initial(h, name, Data::ordinary(value))?;
            }
            Ok(Some(value))
        }
        Method::SymbolKeyFor => {
            let Value::Symbol(id) = first else {
                return Err(TYPE);
            };
            let d = description(c, id)?;
            if let Some(h) = registry(c, false)? {
                if let Some(s) = c.string_units(d) {
                    if c.heap.own(h, s)?.is_some_and(|entry| entry.value == first) {
                        return Ok(Some(d));
                    }
                }
            }
            Ok(Some(Value::Undefined))
        }
        _ => {
            let id = match c.receiver {
                Value::Symbol(id) => id,
                Value::Object(h) => match c.heap.scalar_data(h)? {
                    Some(Scalar::Symbol(id)) => id,
                    _ => return Err(TYPE),
                },
                _ => return Err(TYPE),
            };
            match method {
                Method::SymbolValue | Method::SymbolPrimitive => Ok(Some(Value::Symbol(id))),
                Method::SymbolDescription => Ok(Some(description(c, id)?)),
                Method::SymbolToString => show(c, id),
                _ => Err(UNKNOWN),
            }
        }
    }
}
