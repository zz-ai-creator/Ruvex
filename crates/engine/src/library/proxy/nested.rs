//! Invariants for an exotic target. Never unwrap a target proxy to read
//! its heap header. Each query below can invoke guest code, including a
//! handler that revokes either proxy or mutates a previously read field.
use super::*;
use descriptor::field;
use ruvex_heap::Prototype;

fn query_extensible(c: &mut Invocation<'_>, target: Handle) -> Step {
    let f = standard::internal_method(c.heap, ReflectIsExtensible)?;
    c.call_one(f, Value::Undefined, Value::Object(target));
    c.phase = TARGET_EXTENSIBLE;
    Ok(None)
}

pub(super) fn start(c: &mut Invocation<'_>, target: Handle, op: Method, result: Slot) -> Step {
    let key = c.saved.replace(result);
    match op {
        ReflectGetPrototypeOf if !matches!(result, Value::Object(_) | Value::Null) => Err(TYPE),
        ReflectGetOwnPropertyDescriptor
            if !matches!(result, Value::Object(_) | Value::Undefined) =>
        {
            Err(TYPE)
        }
        ReflectGet
        | ReflectSet
        | ReflectHas
        | ReflectDeleteProperty
        | ReflectGetOwnPropertyDescriptor
        | ReflectDefineProperty => {
            let f = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
            c.call_two(
                f,
                Value::Undefined,
                [Value::Object(target), key.ok_or(StorageError::Kind)?],
            );
            c.phase = TARGET_DESC;
            Ok(None)
        }
        ReflectGetPrototypeOf
        | ReflectSetPrototypeOf
        | ReflectIsExtensible
        | ReflectPreventExtensions => query_extensible(c, target),
        _ => Err(StorageError::Kind.into()),
    }
}

// The internal Reflect call returns a fresh, complete descriptor. Isolate
// absent fields from Object.prototype before retaining this snapshot.
fn prior(c: &mut Invocation<'_>) -> Result<Option<Handle>, Failure> {
    match c.callback_result()? {
        Value::Undefined => Ok(None),
        Value::Object(h) => {
            if !c.heap.set_prototype(h, Prototype::Null)? {
                return Err(StorageError::Kind.into());
            }
            Ok(Some(h))
        }
        _ => Err(StorageError::Kind.into()),
    }
}

fn check_access(c: &Invocation<'_>, op: Method, result: Slot, old: Handle) -> Result<(), Failure> {
    let input = if op == ReflectGet {
        result
    } else {
        c.argument(2)?
    };
    if let Some(value) = field(c, old, "value")? {
        if field(c, old, "writable")? == Some(Value::Boolean(false)) && !c.same(input, value) {
            return Err(TYPE);
        }
    } else if op == ReflectGet {
        if field(c, old, "get")? == Some(Value::Undefined) && !matches!(input, Value::Undefined) {
            return Err(TYPE);
        }
    } else if field(c, old, "set")? == Some(Value::Undefined) {
        return Err(TYPE);
    }
    Ok(())
}

fn after_descriptor(
    c: &mut Invocation<'_>,
    target: Handle,
    proxy: Handle,
    op: Method,
    original: Method,
    result: Slot,
) -> Step {
    let previous = prior(c)?;
    let fixed =
        matches!(previous,Some(d) if field(c,d,"configurable")?==Some(Value::Boolean(false)));
    if matches!(op, ReflectGet | ReflectSet) {
        if fixed {
            check_access(c, op, result, previous.ok_or(StorageError::Kind)?)?;
        }
        return finish(
            proxy,
            original,
            if op == ReflectGet {
                result
            } else {
                Value::Boolean(true)
            },
        );
    }
    if matches!(op, ReflectHas | ReflectDeleteProperty)
        || (op == ReflectGetOwnPropertyDescriptor && result == Value::Undefined)
    {
        if fixed {
            return Err(TYPE);
        }
        if previous.is_none() {
            return finish_absent(proxy, op, original);
        }
    } else {
        // Keep the target snapshot separate from the trap's descriptor.
        // Read the latter only after the extensibility query has returned.
        let out = if op == ReflectDefineProperty {
            c.output.ok_or(StorageError::Kind)?
        } else {
            let h = descriptors::empty(c)?;
            c.output = Some(h);
            h
        };
        if let Some(d) = previous {
            put(c, out, "before", Value::Object(d))?;
        }
    }
    query_extensible(c, target)
}

fn finish_absent(proxy: Handle, op: Method, original: Method) -> Step {
    let value = match op {
        ReflectGetOwnPropertyDescriptor => Value::Undefined,
        ReflectHas => Value::Boolean(false),
        ReflectDeleteProperty => Value::Boolean(true),
        _ => return Err(StorageError::Kind.into()),
    };
    finish(proxy, original, value)
}

pub(super) fn resume(
    c: &mut Invocation<'_>,
    target: Handle,
    proxy: Handle,
    op: Method,
    original: Method,
) -> Step {
    let result = c.saved.ok_or(StorageError::Kind)?;
    if c.phase == TARGET_DESC {
        return after_descriptor(c, target, proxy, op, original, result);
    }
    if c.phase == TARGET_PARENT {
        let expected = if op == ReflectGetPrototypeOf {
            result
        } else {
            c.argument(1)?
        };
        if c.callback_result()? != expected {
            return Err(TYPE);
        }
        return finish(
            proxy,
            original,
            if op == ReflectGetPrototypeOf {
                result
            } else {
                Value::Boolean(true)
            },
        );
    }
    let Value::Boolean(extensible) = c.callback_result()? else {
        return Err(StorageError::Kind.into());
    };
    match op {
        ReflectHas | ReflectDeleteProperty | ReflectGetOwnPropertyDescriptor
            if op != ReflectGetOwnPropertyDescriptor || result == Value::Undefined =>
        {
            if !extensible {
                return Err(TYPE);
            }
            finish_absent(proxy, op, original)
        }
        ReflectGetOwnPropertyDescriptor => {
            c.length = u64::from(extensible);
            c.cursor = 0;
            c.phase = DESCRIPTOR;
            Ok(None)
        }
        ReflectDefineProperty => {
            let d = c.output.ok_or(StorageError::Kind)?;
            let before = field(c, d, "before")?.map(object).transpose()?;
            descriptors::check(c, before, d, extensible, false)?;
            finish(proxy, original, Value::Boolean(true))
        }
        ReflectIsExtensible | ReflectPreventExtensions => {
            let expected = c.truthy(result);
            if (op == ReflectIsExtensible && extensible != expected)
                || (op == ReflectPreventExtensions && extensible)
            {
                return Err(TYPE);
            }
            finish(proxy, original, Value::Boolean(expected))
        }
        ReflectGetPrototypeOf | ReflectSetPrototypeOf => {
            if !extensible {
                let f = standard::internal_method(c.heap, ReflectGetPrototypeOf)?;
                c.call_one(f, Value::Undefined, Value::Object(target));
                c.phase = TARGET_PARENT;
                return Ok(None);
            }
            finish(
                proxy,
                original,
                if op == ReflectGetPrototypeOf {
                    result
                } else {
                    Value::Boolean(true)
                },
            )
        }
        _ => Err(StorageError::Kind.into()),
    }
}
