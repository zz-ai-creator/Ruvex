//! The key list is stable for one pass. Every descriptor and value is
//! observed immediately before the corresponding test, copy or write.
use super::*;
use ruvex_heap::Prototype;
pub(in crate::library) fn collection(c: &mut Invocation<'_>, op: Method, input: Slot) -> Step {
    const EXTENSION: u8 = 1;
    const LIST: u8 = 2;
    const WALK: u8 = 3;
    const DESC: u8 = 4;
    const COMMIT: u8 = 5;
    const VALUE: u8 = 6;
    let testing = matches!(op, IsSealed | IsFrozen);
    if matches!(op, ProxyField | ProxyStrictSet | ProxyStrictDelete) {
        if c.phase != 0 {
            return match c.callback_result()? {
                Value::Boolean(true) => Ok(Some(input)),
                _ => Err(TYPE),
            };
        }
        if op == ProxyStrictDelete {
            let f = standard::internal_method(c.heap, ReflectDeleteProperty)?;
            c.call_two(f, Value::Undefined, [input, c.argument(1)?]);
            c.phase = COMMIT;
            return Ok(None);
        }
        if op == ProxyStrictSet {
            let f = standard::internal_method(c.heap, ReflectSet)?;
            c.call_three(f, Value::Undefined, [input, c.argument(1)?, c.argument(2)?]);
            c.phase = COMMIT;
            return Ok(None);
        }
        let d = c.heap.object()?;
        c.heap.set_prototype(d, Prototype::Null)?;
        put(c, d, "value", c.argument(2)?)?;
        for k in ["writable", "enumerable", "configurable"] {
            put(c, d, k, Value::Boolean(true))?
        }
        let f = standard::internal_method(c.heap, ReflectDefineProperty)?;
        c.call_three(
            f,
            Value::Undefined,
            [input, c.argument(1)?, Value::Object(d)],
        );
        c.phase = COMMIT;
        return Ok(None);
    }
    if c.phase == 0 {
        if matches!(op, Descriptors | ProxyCopy) {
            c.output = Some(if op == Descriptors {
                c.heap.object()?
            } else {
                object(c.argument(1)?)?
            });
        } else {
            let f = standard::internal_method(
                c.heap,
                if testing {
                    ReflectIsExtensible
                } else {
                    ReflectPreventExtensions
                },
            )?;
            c.call_one(f, Value::Undefined, input);
            c.phase = EXTENSION;
            return Ok(None);
        }
    }
    if c.phase == EXTENSION {
        let v = c.callback_result()?;
        if testing && v == Value::Boolean(true) {
            return Ok(Some(Value::Boolean(false)));
        }
        if !testing && v != Value::Boolean(true) {
            return Err(TYPE);
        }
    }
    if c.phase <= EXTENSION {
        let f = standard::internal_method(c.heap, ReflectOwnKeys)?;
        c.call_one(f, Value::Undefined, input);
        c.phase = LIST;
        return Ok(None);
    }
    if c.phase == LIST {
        c.saved = Some(c.callback_result()?);
        c.phase = WALK;
    }
    let list = object(c.saved.ok_or(StorageError::Kind)?)?;
    if c.cursor >= c.heap.length(list)?.ok_or(StorageError::Kind)?.value as usize {
        return Ok(Some(if testing {
            Value::Boolean(true)
        } else {
            c.output.map_or(input, Value::Object)
        }));
    }
    let k = c
        .heap
        .direct_index(list, c.cursor as u32)?
        .ok_or(StorageError::Kind)?;
    if c.phase == WALK {
        if op == ProxyCopy
            && let Value::Object(excluded) = c.argument(2)?
        {
            let name = key(c, k)?;
            if c.heap.observed_key(excluded, &name)?.is_some() {
                c.cursor += 1;
                return Ok(None);
            }
        }
        if op == ProxyCopy
            && let Value::Object(h) = input
            && c.protected_global(h)
            && let Some(name) = c.string_units(k)
        {
            if reflect::global_visibility(c, h, name)? == Some(true) {
                let f = standard::internal_method(c.heap, ReflectGet)?;
                c.call_two(f, Value::Undefined, [input, k]);
                c.phase = VALUE;
            } else {
                c.cursor += 1;
            }
            return Ok(None);
        }
        if op != Seal {
            let f = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
            c.call_two(f, Value::Undefined, [input, k]);
            c.phase = DESC;
            return Ok(None);
        }
    }
    match c.phase {
        COMMIT => {
            if c.callback_result()? != Value::Boolean(true) {
                return Err(TYPE);
            }
        }
        VALUE => {
            let value = c.callback_result()?;
            store(c, k, value)?
        }
        WALK | DESC => {
            let current = if op == Seal {
                None
            } else {
                let Value::Object(d) = c.callback_result()? else {
                    c.phase = WALK;
                    c.cursor += 1;
                    return Ok(None);
                };
                Some(d)
            };
            if let Some(d) = current
                && matches!(op, Descriptors | ProxyCopy)
            {
                if op == Descriptors {
                    store(c, k, Value::Object(d))?
                } else if descriptor::field(c, d, "enumerable")? == Some(Value::Boolean(true)) {
                    let f = standard::internal_method(c.heap, ReflectGet)?;
                    c.call_two(f, Value::Undefined, [input, k]);
                    c.phase = VALUE;
                    return Ok(None);
                }
            } else if testing {
                let d = current.ok_or(StorageError::Kind)?;
                if descriptor::field(c, d, "configurable")? == Some(Value::Boolean(true))
                    || (op == IsFrozen
                        && descriptor::field(c, d, "writable")? == Some(Value::Boolean(true)))
                {
                    return Ok(Some(Value::Boolean(false)));
                }
            } else {
                let desc = c.heap.object()?;
                c.heap.set_prototype(desc, Prototype::Null)?;
                put(c, desc, "configurable", Value::Boolean(false))?;
                if let Some(d) = current
                    && descriptor::field(c, d, "writable")?.is_some()
                {
                    put(c, desc, "writable", Value::Boolean(false))?
                }
                let f = standard::internal_method(c.heap, ReflectDefineProperty)?;
                c.call_three(f, Value::Undefined, [input, k, Value::Object(desc)]);
                c.phase = COMMIT;
                return Ok(None);
            }
        }
        _ => return Err(StorageError::Kind.into()),
    }
    c.phase = WALK;
    c.cursor += 1;
    Ok(None)
}
fn store(c: &mut Invocation<'_>, name: Slot, value: Slot) -> Result<(), Failure> {
    let k = key(c, name)?;
    if !c.heap.define_key(
        c.output.ok_or(StorageError::Kind)?,
        k,
        Data::ordinary(value),
        false,
    )? {
        return Err(TYPE);
    }
    Ok(())
}
