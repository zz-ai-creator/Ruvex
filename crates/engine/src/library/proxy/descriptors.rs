//! Snapshot a trap's descriptor before calling any getter on its result.
//! The caller receives a fresh object, never the private snapshots.
use super::*;
use descriptor::field;
use ruvex_heap::{Member, Prototype};

pub(super) fn empty(c: &mut Invocation<'_>) -> Result<Handle, Failure> {
    let h = c.heap.object()?;
    c.heap.set_prototype(h, Prototype::Null)?;
    Ok(h)
}
pub(super) fn capture(c: &mut Invocation<'_>, source: Handle) -> Result<bool, Failure> {
    if c.output.is_none() {
        c.output = Some(empty(c)?)
    }
    let out = c.output.ok_or(StorageError::Kind)?;
    if let Some(&name) = descriptor::FIELDS.get(c.cursor) {
        if descriptor::capture(c, source, out, name)? {
            c.cursor += 1;
        }
        return Ok(false);
    }
    descriptor::validate(c, out)?;
    Ok(true)
}

// FromPropertyDescriptor, with completion only for a get-own trap.
pub(super) fn public(
    c: &mut Invocation<'_>,
    desc: Handle,
    complete: bool,
) -> Result<Handle, Failure> {
    let h = c.heap.object()?;
    let accessor = field(c, desc, "get")?.is_some() || field(c, desc, "set")?.is_some();
    for name in [
        "value",
        "writable",
        "get",
        "set",
        "enumerable",
        "configurable",
    ] {
        let v = match field(c, desc, name)? {
            Some(v) => v,
            None if complete
                && match name {
                    "get" | "set" => accessor,
                    "value" | "writable" => !accessor,
                    _ => true,
                } =>
            {
                Value::Undefined
            }
            None => continue,
        };
        let value = if matches!(name, "writable" | "enumerable" | "configurable") {
            Value::Boolean(c.truthy(v))
        } else {
            v
        };
        put(c, h, name, value)?;
    }
    Ok(h)
}

fn snapshot(c: &mut Invocation<'_>, d: Data<Member>) -> Result<Handle, Failure> {
    let h = object(reflect::reflect(c, Value::Undefined, d)?)?;
    c.heap.set_prototype(h, Prototype::Null)?;
    Ok(h)
}

pub(super) fn begin(
    c: &mut Invocation<'_>,
    target: Handle,
    result: Slot,
    original: Method,
) -> Step {
    if !matches!(result, Value::Object(_) | Value::Undefined) {
        return Err(TYPE);
    }
    let old = own(c, target)?;
    let extensible = c.heap.extensible(target)?;
    if matches!(result, Value::Undefined) {
        if old.is_some_and(|d| !d.attributes.configurable || !extensible) {
            return Err(TYPE);
        }
        return Ok(Some(if original == HasOwn {
            Value::Boolean(false)
        } else {
            Value::Undefined
        }));
    }
    let out = empty(c)?;
    if let Some(d) = old {
        let before = snapshot(c, d)?;
        put(c, out, "before", Value::Object(before))?;
    }
    c.output = Some(out);
    c.saved = Some(result);
    c.length = u64::from(extensible);
    c.phase = DESCRIPTOR;
    Ok(None)
}

pub(super) fn resume(c: &mut Invocation<'_>, original: Method) -> Step {
    let source = object(c.saved.ok_or(StorageError::Kind)?)?;
    if !capture(c, source)? {
        return Ok(None);
    }
    let desc = c.output.ok_or(StorageError::Kind)?;
    let before = field(c, desc, "before")?.map(object).transpose()?;
    check(c, before, desc, c.length != 0, true)?;
    Ok(Some(if original == HasOwn {
        Value::Boolean(true)
    } else {
        Value::Object(public(c, desc, true)?)
    }))
}

pub(super) fn compatible(
    c: &mut Invocation<'_>,
    current: Option<Data<Member>>,
    desc: Handle,
    extensible: bool,
) -> Result<(), Failure> {
    let before = current.map(|d| snapshot(c, d)).transpose()?;
    check(c, before, desc, extensible, false)
}

pub(super) fn check(
    c: &Invocation<'_>,
    before: Option<Handle>,
    desc: Handle,
    extensible: bool,
    complete: bool,
) -> Result<(), Failure> {
    let flag = |h, k| -> Result<Option<bool>, Failure> { Ok(field(c, h, k)?.map(|v| c.truthy(v))) };
    let requested =
        |k| -> Result<Option<bool>, Failure> { Ok(flag(desc, k)?.or(complete.then_some(false))) };
    let config = requested("configurable")?;
    let Some(old) = before else {
        return if !extensible || config == Some(false) {
            Err(TYPE)
        } else {
            Ok(())
        };
    };
    if flag(old, "configurable")? == Some(true) {
        return if config == Some(false) {
            Err(TYPE)
        } else {
            Ok(())
        };
    }
    let prior_enum = flag(old, "enumerable")?;
    if config == Some(true) || requested("enumerable")?.is_some_and(|v| Some(v) != prior_enum) {
        return Err(TYPE);
    }
    let accessor = field(c, desc, "get")?.is_some() || field(c, desc, "set")?.is_some();
    let data = !accessor
        && (complete || field(c, desc, "value")?.is_some() || flag(desc, "writable")?.is_some());
    if !accessor && !data {
        return Ok(());
    }
    if accessor != field(c, old, "get")?.is_some() {
        return Err(TYPE);
    }
    let identical = |name| -> Result<bool, Failure> {
        let value = field(c, desc, name)?.or(complete.then_some(Value::Undefined));
        let prior = field(c, old, name)?.ok_or(StorageError::Kind)?;
        Ok(value.is_none_or(|v| c.same(v, prior)))
    };
    if accessor {
        if !identical("get")? || !identical("set")? {
            return Err(TYPE);
        }
    } else {
        let writable = flag(old, "writable")? == Some(true);
        if requested("writable")?.is_some_and(|v| v != writable)
            || (!writable && !identical("value")?)
        {
            return Err(TYPE);
        }
    }
    Ok(())
}
