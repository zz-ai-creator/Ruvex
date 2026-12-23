//! Map and Set use live sequence cursors. Construction shares the regular
//! iterator consumer and captures the adder before requesting the iterator.
use super::*;
use ruvex_heap::CollectionKind;

const ADDER: u8 = 1;
const KEY: u8 = 2;
const VALUE_FIELD: u8 = 3;
const INSERTED: u8 = 4;

fn pair(c: &mut Invocation<'_>, a: Slot, b: Slot) -> Result<Handle, Failure> {
    let h = c.heap.array()?;
    standard::append(c.heap, h, a)?;
    standard::append(c.heap, h, b)?;
    Ok(h)
}
fn field(c: &Invocation<'_>, h: Handle, k: u32) -> Result<Slot, Failure> {
    Ok(c.heap.direct_index(h, k)?.ok_or(StorageError::Kind)?)
}
fn next_entry(c: &mut Invocation<'_>, method: Method) -> Step {
    let it = object(c.receiver)?;
    let (kind, record, pos) = c.heap.iterator_state(it)?.ok_or(TYPE)?;
    if kind
        != if method == MapNext {
            Iteration::Map
        } else {
            Iteration::Set
        }
    {
        return Err(TYPE);
    }
    let Some(record) = record else {
        return result(c, Value::Undefined, true);
    };
    let h = object(field(c, record, 0)?)?;
    let Some((id, k, v)) = c.heap.collection_next(h, pos)? else {
        return done(c, it);
    };
    c.heap.advance_iterator(it, Some(id))?;
    let item = match field(c, record, 1)? {
        Value::Number(0.) => k,
        Value::Number(1.) => v,
        _ => Value::Object(pair(c, k, v)?),
    };
    result(c, item, false)
}

pub(in crate::library) fn collection(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    if method == MapGroupBy {
        return group(c, first);
    }
    if matches!(method, MapCtor | SetCtor | WeakMapCtor | WeakSetCtor) {
        return construct(c, method, first);
    }
    if matches!(method, MapNext | SetNext) {
        return next_entry(c, method);
    }
    let owner = object(c.receiver)?;
    let (kind, size) = c.heap.collection_info(owner)?.ok_or(TYPE)?;
    let method = match (kind, method) {
        (CollectionKind::WeakMap, WeakMapGet) => MapGet,
        (CollectionKind::WeakMap, WeakMapSet) => MapSet,
        (CollectionKind::WeakMap, WeakMapDelete) => MapDelete,
        (CollectionKind::WeakMap, WeakMapHas) => MapHas,
        (CollectionKind::WeakMap, WeakMapGetOrInsert) => MapGetOrInsert,
        (CollectionKind::WeakMap, WeakMapGetOrInsertComputed) => MapGetOrInsertComputed,
        (CollectionKind::WeakSet, WeakSetHas) => SetHas,
        (CollectionKind::WeakSet, WeakSetAdd) => SetAdd,
        (CollectionKind::WeakSet, WeakSetDelete) => SetDelete,
        (CollectionKind::WeakMap | CollectionKind::WeakSet, _) => return Err(TYPE),
        (
            _,
            WeakMapGet
            | WeakMapSet
            | WeakMapDelete
            | WeakMapHas
            | WeakMapGetOrInsert
            | WeakMapGetOrInsertComputed
            | WeakSetHas
            | WeakSetAdd
            | WeakSetDelete,
        ) => return Err(TYPE),
        _ => method,
    };
    if kind.weak() {
        let eligible = match first {
            Value::Object(_) => true,
            Value::Symbol(_) => matches!(
                symbols::call(c, first, SymbolKeyFor)?,
                Some(Value::Undefined)
            ),
            _ => false,
        };
        if !eligible {
            return match method {
                MapGet => Ok(Some(Value::Undefined)),
                MapHas | SetHas | MapDelete | SetDelete => Ok(Some(Value::Boolean(false))),
                _ => Err(TYPE),
            };
        }
    }
    let map = matches!(kind, CollectionKind::Map | CollectionKind::WeakMap);
    if map
        != matches!(
            method,
            MapSize
                | MapGetOrInsert
                | MapGetOrInsertComputed
                | MapClear
                | MapDelete
                | MapHas
                | MapGet
                | MapSet
                | MapKeys
                | MapValues
                | MapEntries
                | MapForEach
        )
    {
        return Err(TYPE);
    }
    if sets::operation(method) {
        return sets::step(c, method, owner, first);
    }
    Ok(Some(match method {
        MapGetOrInsert | MapGetOrInsertComputed => {
            let arg = c.argument(1)?;
            let value = if c.phase == 0 {
                if method == MapGetOrInsertComputed {
                    callable(c, arg)?;
                }
                if let Some(value) = c.keyed_get(owner, first)? {
                    return Ok(Some(value));
                }
                if method == MapGetOrInsertComputed {
                    let key = if matches!(first,Value::Number(n) if n==0.) {
                        Value::Number(0.)
                    } else {
                        first
                    };
                    c.call_one(object(arg)?, Value::Undefined, key);
                    c.phase = 1;
                    return Ok(None);
                }
                arg
            } else {
                c.callback_result()?
            };
            c.keyed_put(owner, first, value)?;
            value
        }
        MapSize | SetSize => Value::Number(size as f64),
        MapClear | SetClear => {
            c.heap.collection_clear(owner)?;
            Value::Undefined
        }
        MapGet => c.keyed_get(owner, first)?.unwrap_or(Value::Undefined),
        MapHas | SetHas => Value::Boolean(c.keyed_get(owner, first)?.is_some()),
        MapDelete | SetDelete => Value::Boolean(c.keyed_delete(owner, first)?),
        MapSet | SetAdd => {
            c.keyed_put(owner, first, c.argument(1)?)?;
            c.receiver
        }
        MapKeys | MapValues | SetValues | MapEntries | SetEntries => {
            let mode = match method {
                MapKeys => 0.,
                MapValues | SetValues => 1.,
                _ => 2.,
            };
            let record = pair(c, c.receiver, Value::Number(mode))?;
            let proto = standard::collection_iterator(c.heap, map)?;
            Value::Object(c.heap.iterator(
                record,
                proto,
                if map { Iteration::Map } else { Iteration::Set },
            )?)
        }
        MapForEach | SetForEach => {
            let cb = callable(c, first)?;
            if c.phase != 0 {
                c.callback_result()?;
            }
            if let Some((id, k, v)) = c.heap.collection_next(owner, c.length)? {
                c.length = id;
                c.phase = 1;
                c.call_three(cb, c.argument(1)?, [v, k, c.receiver]);
                return Ok(None);
            }
            Value::Undefined
        }
        _ => return Err(UNKNOWN),
    }))
}
fn construct(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    let map = matches!(op, MapCtor | WeakMapCtor);
    let weak = matches!(op, WeakMapCtor | WeakSetCtor);
    if c.phase == 0 {
        if !c.construct {
            return Err(TYPE);
        }
        // An inherited constructor must expose the derived prototype before
        // reading the adder. A prototype getter can suspend or throw.
        let custom = if let Some(target) = c.alternate_target {
            let Some(value) = c.property_field(target, &b"prototype".map(u16::from))? else {
                return Ok(None);
            };
            value
        } else {
            None
        };
        let proto = match custom {
            Some(Value::Object(proto)) => proto,
            _ if weak => in_target_realm(c, |heap| standard::weak_family(heap, map))?.1,
            _ => in_target_realm(c, |heap| standard::collection_family(heap, map))?.1,
        };
        let h = c.heap.collection(
            match (weak, map) {
                (true, true) => CollectionKind::WeakMap,
                (true, false) => CollectionKind::WeakSet,
                (false, true) => CollectionKind::Map,
                (false, false) => CollectionKind::Set,
            },
            proto,
        )?;
        if matches!(source, Value::Null | Value::Undefined) {
            return Ok(Some(Value::Object(h)));
        }
        c.output = Some(h);
        c.phase = ADDER;
    }
    if c.phase == ADDER {
        let h = c.output.ok_or(StorageError::Kind)?;
        let Some(v) = c.descriptor_field(h, if map { "set" } else { "add" })? else {
            return Ok(None);
        };
        let f = callable(c, v.unwrap_or(Value::Undefined))?;
        c.output = Some(pair(c, Value::Object(h), Value::Object(f))?);
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        c.phase = SOURCE;
    }
    if !matches!(c.phase, KEY | VALUE_FIELD | INSERTED) {
        return run(c, op, source);
    }
    let owner = object(slot(c, OWNER)?)?;
    if let Some(e) = c.callback_throw() {
        return close_throw(c, owner, e);
    }
    match entry(c) {
        Ok(None) => {
            c.catch_if_pending();
            Ok(None)
        }
        Err(Failure::Thrown(kind)) => error(c, owner, kind),
        other => other,
    }
}
pub(super) fn complete(c: &mut Invocation<'_>) -> Step {
    Ok(Some(field(c, c.output.ok_or(StorageError::Kind)?, 0)?))
}
pub(super) fn accept(c: &mut Invocation<'_>, owner: Handle, op: Method, v: Slot) -> Step {
    if op == MapGroupBy {
        save(c, CURRENT, v)?;
        c.call_two(
            object(c.argument(1)?)?,
            Value::Undefined,
            [v, Value::Number(c.length as f64)],
        );
        c.catch_callback();
        c.phase = INSERTED;
    } else if matches!(op, SetCtor | WeakSetCtor) {
        let record = c.output.ok_or(StorageError::Kind)?;
        c.call_one(object(field(c, record, 1)?)?, field(c, record, 0)?, v);
        c.catch_callback();
        c.phase = INSERTED;
    } else if matches!(v, Value::Object(_)) {
        save(c, CURRENT, v)?;
        c.phase = KEY;
    } else {
        return error(c, owner, Exception::TypeError);
    }
    Ok(None)
}
fn entry(c: &mut Invocation<'_>) -> Step {
    if c.phase == INSERTED {
        c.callback_result()?;
        c.phase = ADVANCE;
        return Ok(None);
    }
    let Some(v) = c.read_from(slot(c, CURRENT)?, Some(u64::from(c.phase == VALUE_FIELD)))? else {
        return Ok(None);
    };
    if c.phase == KEY {
        save(c, ACC, v)?;
        c.phase = VALUE_FIELD;
    } else {
        let record = c.output.ok_or(StorageError::Kind)?;
        c.call_two(
            object(field(c, record, 1)?)?,
            field(c, record, 0)?,
            [slot(c, ACC)?, v],
        );
        c.phase = INSERTED;
    }
    Ok(None)
}

fn group(c: &mut Invocation<'_>, source: Slot) -> Step {
    if c.phase == 0 {
        if matches!(source, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        callable(c, c.argument(1)?)?;
        let (_, proto) = standard::collection_family(c.heap, true)?;
        c.output = Some(c.heap.collection(CollectionKind::Map, proto)?);
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        c.phase = SOURCE;
    }
    if c.phase != INSERTED {
        return run(c, MapGroupBy, source);
    }
    if let Some(e) = c.callback_throw() {
        return close_throw(c, object(slot(c, OWNER)?)?, e);
    }
    let k = c.callback_result()?;
    let out = c.output.ok_or(StorageError::Kind)?;
    let group = if let Some(v) = c.keyed_get(out, k)? {
        object(v)?
    } else {
        let list = c.heap.array()?;
        c.keyed_put(out, k, Value::Object(list))?;
        list
    };
    standard::append(c.heap, group, slot(c, CURRENT)?)?;
    c.length += 1;
    c.phase = ADVANCE;
    Ok(None)
}
