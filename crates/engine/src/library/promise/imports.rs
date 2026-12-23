//! ImportCall evaluates both arguments before this intrinsic is called.
//! Conversion and attribute errors are caught by the outer promise boundary.
use super::*;
use ruvex_heap::{Attributes, Data, Member, PayloadKey, Prototype};
use ruvex_vm::ExportValue;

const OPTIONS: u8 = 1;
const ENTRIES: u8 = 2;
const ATTRIBUTES: u8 = 7;
const READ: u8 = 3;
const LOOKUP: u8 = 4;
const EXPORT: u8 = 5;
const READY: u8 = 6;
const JSON_LOOKUP: u8 = 8;
const UNKNOWN_ATTRIBUTES: u8 = 9;

pub(super) fn step(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    if op == ImportResolve {
        return resolve_module(c, first);
    }
    if c.phase == 0 {
        let (_, proto) = standard::promise_family(c.heap)?;
        let p = c.heap.promise(proto)?;
        let f = standard::internal_method(c.heap, ImportResolve)?;
        c.output = Some(p);
        c.phase = 1;
        c.call_two(f, Value::Undefined, [first, c.argument(1)?]);
        c.catch_callback();
        return Ok(None);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    if c.phase == 1 {
        if let Some(e) = c.callback_throw() {
            let err = reason(c, e)?;
            c.heap.settle(p, Rejected(err))?;
        } else {
            let v = c.callback_result()?;
            let (yes, no) = resolvers(c, p)?;
            // A linked unit that has not completed returns its private
            // readiness signal. Attach directly without exposing its then.
            if let Value::Object(source) = v
                && c.heap.is_promise(source)?
            {
                let reaction = c.heap.array()?;
                for item in [
                    Value::Object(yes),
                    Value::Object(no),
                    Value::Undefined,
                    Value::Undefined,
                ] {
                    standard::append(c.heap, reaction, item)?;
                }
                c.heap.react(source, reaction)?;
                return Ok(Some(Value::Object(p)));
            }
            c.phase = 2;
            c.call_one(yes, Value::Undefined, v);
            return Ok(None);
        }
    }
    Ok(Some(Value::Object(p)))
}
fn resolve_module(c: &mut Invocation<'_>, first: Slot) -> Step {
    match c.phase {
        0 => {
            let Some(name) = c.string_step(first)? else {
                return Ok(None);
            };
            c.saved = Some(name);
            c.phase = OPTIONS;
        }
        OPTIONS => {
            let options = c.argument(1)?;
            match options {
                Value::Undefined => c.phase = LOOKUP,
                Value::Object(_) => {
                    let get = standard::internal_method(c.heap, ReflectGet)?;
                    let key = text(c, "with")?;
                    c.call_two(get, Value::Undefined, [options, key]);
                    c.phase = ATTRIBUTES;
                }
                _ => return Err(TYPE),
            }
        }
        ATTRIBUTES => match c.callback_result()? {
            Value::Undefined => c.phase = LOOKUP,
            attrs @ Value::Object(_) => {
                let entries = standard::internal_method(c.heap, ObjectEntries)?;
                c.call_one(entries, Value::Undefined, attrs);
                c.phase = ENTRIES;
            }
            _ => return Err(TYPE),
        },
        ENTRIES => {
            let Value::Object(entries) = c.callback_result()? else {
                return Err(UNKNOWN);
            };
            c.output = Some(entries);
            c.length = u64::from(c.heap.length(entries)?.ok_or(UNKNOWN)?.value);
            c.phase = READ;
        }
        READ => {
            if c.cursor as u64 == c.length {
                c.phase = if c.length == 0 {
                    LOOKUP
                } else {
                    UNKNOWN_ATTRIBUTES
                };
                return Ok(None);
            }
            let Some(Value::Object(pair)) = c
                .heap
                .direct_index(c.output.ok_or(UNKNOWN)?, c.cursor as u32)?
            else {
                return Err(UNKNOWN);
            };
            let Some(value @ Value::String(_)) = c.heap.direct_index(pair, 1)? else {
                return Err(TYPE);
            };
            if c.length == 1
                && c.string_units(value) == Some(&b"json".map(u16::from))
                && let Some(key) = c.heap.direct_index(pair, 0)?
                && c.string_units(key) == Some(&b"type".map(u16::from))
            {
                c.phase = JSON_LOOKUP;
                return Ok(None);
            }
            c.cursor += 1;
        }
        LOOKUP | JSON_LOOKUP | UNKNOWN_ATTRIBUTES => {
            let name = c.string_units(c.saved.ok_or(UNKNOWN)?).ok_or(UNKNOWN)?;
            let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
            // Linked specifiers are bounded to 1024 UTF-8 bytes. A longer
            // UTF-16 request cannot match and must not allocate a copy.
            if name.len() <= 1024 {
                let key = c.heap.source_module_key(name)?;
                if let Some(entry) = c.heap.own(registry, &key)? {
                    if c.phase == UNKNOWN_ATTRIBUTES
                        || name.ends_with(&b".json".map(u16::from)) != (c.phase == JSON_LOOKUP)
                    {
                        return Err(TYPE);
                    }
                    if entry.value == Value::Undefined {
                        return Err(Failure::Unsupported(Feature::HostBinding));
                    }
                    if entry.value == Value::Null {
                        return Err(Failure::Thrown(Exception::SyntaxError));
                    }
                    if let Value::Object(f) = entry.value
                        && c.heap.is_callable(f)?
                    {
                        // Replace the initializer before the first evaluation job.
                        // Concurrent and recursive requests share its settlement.
                        let (_, proto) = standard::promise_family(c.heap)?;
                        let start = c.heap.promise(proto)?;
                        c.heap.settle(start, Fulfilled(Value::Undefined))?;
                        let pending = chain(c, start, f)?;
                        if !c
                            .heap
                            .replace_data(registry, &key, Value::Object(pending))?
                        {
                            return Err(UNKNOWN);
                        }
                        return Ok(Some(Value::Object(pending)));
                    }
                    if let Value::Object(record) = entry.value
                        && c.heap.length(record)?.is_some()
                    {
                        return start_ring(c, registry, record);
                    }
                    return Ok(Some(entry.value));
                }
            }
            if c.phase != LOOKUP {
                c.imports
                    .ok_or(Failure::Unsupported(Feature::HostBinding))?;
                return Err(TYPE);
            }
            let entries = c
                .imports
                .ok_or(Failure::Unsupported(Feature::HostBinding))?;
            let Some(index) = entries
                .iter()
                .position(|m| name.iter().copied().eq(m.specifier.encode_utf16()))
            else {
                return Err(TYPE);
            };
            if let Some(entry) = c.heap.own(registry, &[0, 0, index as u16])? {
                return Ok(Some(entry.value));
            }
            let namespace = c.heap.object()?;
            c.heap.set_prototype(namespace, Prototype::Null)?;
            c.output = Some(namespace);
            c.length = index as u64;
            c.cursor = 0;
            c.phase = EXPORT;
        }
        EXPORT => {
            let module = &c.imports.ok_or(UNKNOWN)?[c.length as usize];
            let Some(&(name, value)) = module.exports.get(c.cursor) else {
                c.phase = READY;
                return Ok(None);
            };
            let v = match value {
                ExportValue::Null => Value::Null,
                ExportValue::Number(n) => Value::Number(n),
                ExportValue::Boolean(b) => Value::Boolean(b),
                ExportValue::Text(s) => text(c, s)?,
            };
            let mut key = c.heap.buffer(name.len())?;
            key.extend(name.encode_utf16());
            c.heap.define_initial(
                c.output.ok_or(UNKNOWN)?,
                key,
                Data {
                    value: v,
                    attributes: Attributes {
                        enumerable: true,
                        configurable: false,
                        writable: false,
                    },
                },
            )?;
            c.cursor += 1;
        }
        READY => {
            let h = c.output.ok_or(UNKNOWN)?;
            let r = c.heap.realm().ok_or(UNKNOWN)?;
            standard::expose_symbols(c.heap, r.array)?;
            let tag = c
                .heap
                .well_known(&b"toStringTag".map(u16::from))?
                .ok_or(UNKNOWN)?;
            let name = text(c, "Module")?;
            let mut key = c.heap.buffer(3)?;
            key.extend([0, 0, c.length as u16]);
            if !c.heap.define_symbol(
                h,
                tag,
                Data {
                    value: Member::Value(name),
                    attributes: Attributes {
                        enumerable: false,
                        configurable: false,
                        writable: false,
                    },
                },
                true,
            )? {
                return Err(UNKNOWN);
            }
            c.heap.prevent_extensions(h)?;
            c.heap
                .define_initial(r.registry, key, Data::ordinary(Value::Object(h)))?;
            return Ok(Some(Value::Object(h)));
        }
        _ => return Err(UNKNOWN),
    }
    Ok(None)
}

fn text(c: &mut Invocation<'_>, s: &str) -> Result<Slot, Failure> {
    let mut t = c.heap.buffer(s.len())?;
    t.extend(s.encode_utf16());
    Ok(Value::String(PayloadKey::Dynamic(c.heap.insert(t)?)))
}

// Side-effect rings have no bindings to exchange before evaluation. Walk
// once from the first requested member and evaluate in DFS postorder.
fn start_ring(c: &mut Invocation<'_>, registry: Handle, root: Handle) -> Step {
    let mut members = alloc::vec::Vec::new();
    let mut name = c.saved.ok_or(UNKNOWN)?;
    loop {
        let units = c.string_units(name).ok_or(UNKNOWN)?;
        if units.len() > 1024 {
            return Err(UNKNOWN);
        }
        let key = c.heap.source_module_key(units)?;
        let Value::Object(h) = c.heap.own(registry, &key)?.ok_or(UNKNOWN)?.value else {
            return Err(UNKNOWN);
        };
        if !members.is_empty() && h == root {
            break;
        }
        if members.len() >= 256 {
            return Err(UNKNOWN);
        }
        let Some(Value::Object(init)) = c.heap.direct_index(h, 0)? else {
            return Err(UNKNOWN);
        };
        name = c.heap.direct_index(h, 1)?.ok_or(UNKNOWN)?;
        members
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        members.push((key, init));
    }
    let (_, proto) = standard::promise_family(c.heap)?;
    let mut tail = c.heap.promise(proto)?;
    c.heap.settle(tail, Fulfilled(Value::Undefined))?;
    for (_, init) in members.iter_mut().rev() {
        tail = chain(c, tail, *init)?;
        *init = tail;
    }
    // Each request waits for the root, then receives its own namespace.
    // A root rejection propagates unchanged even to completed members.
    for (key, member) in members {
        let ready = if member == tail {
            tail
        } else {
            let identity = standard::internal_method(c.heap, ObjectValue)?;
            let (get, _) = c.heap.begin_binding(identity, Value::Object(member))?;
            chain(c, tail, get)?
        };
        if !c.heap.replace_data(registry, &key, Value::Object(ready))? {
            return Err(UNKNOWN);
        }
    }
    Ok(Some(Value::Object(tail)))
}
fn chain(c: &mut Invocation<'_>, source: Handle, callback: Handle) -> Result<Handle, Failure> {
    let (_, proto) = standard::promise_family(c.heap)?;
    let target = c.heap.promise(proto)?;
    let (yes, no) = resolvers(c, target)?;
    let reaction = c.heap.array()?;
    for item in [
        Value::Object(yes),
        Value::Object(no),
        Value::Object(callback),
        Value::Undefined,
    ] {
        standard::append(c.heap, reaction, item)?;
    }
    c.heap.react(source, reaction)?;
    Ok(target)
}
