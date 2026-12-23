//! ObjectDefineProperties first gathers the complete list, then mutates
//! the target in order. Every observable read and every write can suspend.
use super::*;
use alloc::vec::Vec;

// Proxy replies have dedicated phases below the descriptor walk.
// Numeric coercion and resize own every phase starting at FIRST.
const DEFINED: u8 = 6;
const PROXY_LIST: u8 = 7;
const PROXY_DESC: u8 = 8;
const _: () = assert!(
    DEFINED < PROXY_LIST && FIELD as usize + FIELDS.len() < COMMIT as usize && COMMIT < FIRST
);
const KEYS: u8 = 9;
const CHECK: u8 = 10;
const FETCH: u8 = 11;
const FIELD: u8 = 12;
const COMMIT: u8 = 19;
// Only a private null-prototype snapshot sees this key. It is disjoint
// from the six descriptor attributes, even for a map with arbitrary keys.
const SOURCE: &[u16] = &[0];

fn copy(units: &[u16]) -> Result<Vec<u16>, Failure> {
    let mut key = Vec::new();
    key.try_reserve_exact(units.len())
        .map_err(|_| StorageError::Allocation)?;
    key.extend_from_slice(units);
    Ok(key)
}

fn record(c: &mut Invocation<'_>) -> Result<Handle, Failure> {
    let h = c.heap.object()?;
    c.heap.set_prototype(h, Prototype::Null)?;
    Ok(h)
}

fn advance(c: &mut Invocation<'_>, phase: u8) -> Step {
    c.cursor += 1;
    c.phase = phase;
    Ok(None)
}

pub(crate) fn many(c: &mut Invocation<'_>, target: Slot) -> Step {
    let Value::Object(h) = target else {
        return Err(TYPE);
    };
    let props = match c.argument(1)? {
        Value::Object(handle) => handle,
        Value::Null | Value::Undefined => return Err(TYPE),
        // Boxing a nonempty string exposes index zero, whose primitive
        // character cannot be a property descriptor. Other primitives
        // in this subset have no enumerable own properties.
        v if c.string_length(v).is_some_and(|n| n > 0) => return Err(TYPE),
        _ => return Ok(Some(target)),
    };
    if c.phase == 0 {
        c.saved = Some(target);
        c.output = Some(record(c)?);
        if c.heap.is_proxy(props)? {
            let f = standard::internal_method(c.heap, Method::ReflectOwnKeys)?;
            c.call_one(f, Value::Undefined, Value::Object(props));
            c.phase = PROXY_LIST;
        } else {
            c.phase = KEYS;
        }
        return Ok(None);
    }
    let map = c.output.ok_or(StorageError::Kind)?;
    if c.phase == PROXY_LIST {
        let Value::Object(list) = c.callback_result()? else {
            return Err(StorageError::Kind.into());
        };
        c.prototype = Some(list);
        c.phase = CHECK;
        return Ok(None);
    }
    if c.phase == PROXY_DESC {
        if let Value::Object(d) = c.callback_result()?
            && field(c, d, "enumerable")? == Some(Value::Boolean(true))
        {
            c.phase = FETCH;
            return Ok(None);
        }
        return advance(c, CHECK);
    }
    if c.phase == DEFINED {
        if c.callback_result()? != Value::Boolean(true) {
            return Err(TYPE);
        }
        return advance(c, COMMIT);
    }
    if c.phase == KEYS {
        // Own keys include non-enumerable entries, which can become
        // enumerable while a preceding getter is running.
        if c.protected_global(props) {
            if super::super::reflect::snapshot_global_key(c, props, map, true, true)? {
                return Ok(None);
            }
            c.length = 0;
        } else if let Some((key, _)) = c.heap.own_key_at(props, c.cursor)? {
            if !c
                .heap
                .define_key(map, key, Data::ordinary(Value::Undefined), false)?
            {
                return Err(StorageError::Kind.into());
            }
            return advance(c, KEYS);
        }
        c.cursor = 0;
        c.phase = CHECK;
        return Ok(None);
    }
    if c.phase >= RESIZE {
        return match resize(c, h)? {
            None => Ok(None),
            Some(_) => advance(c, COMMIT),
        };
    }
    // A trap may deliberately put numeric keys in a different order.
    // Keep its original list through both collection and definition.
    let entry = if let Some(list) = c.prototype {
        if let Some(k) = c.heap.direct_index(list, c.cursor as u32)? {
            if c.phase == CHECK {
                let f = standard::internal_method(c.heap, Method::ReflectGetOwnPropertyDescriptor)?;
                c.call_two(f, Value::Undefined, [Value::Object(props), k]);
                c.phase = PROXY_DESC;
                return Ok(None);
            }
            let key = proxy::key(c, k)?;
            let data = c
                .heap
                .observed_key(map, &key)?
                .unwrap_or(Data::ordinary(Member::Value(Value::Undefined)));
            Some((key, data))
        } else {
            None
        }
    } else {
        c.heap.own_key_at(map, c.cursor)?
    };
    let Some((key, item)) = entry else {
        if c.phase == COMMIT {
            return Ok(Some(target));
        }
        c.phase = COMMIT;
        c.cursor = 0;
        return Ok(None);
    };
    if c.phase == CHECK {
        let current = match &key {
            PropertyKey::Symbol(id) => c.heap.symbol_member(props, *id)?,
            PropertyKey::Text(name)
                if c.protected_global(props) && c.script_property(props, name)?.is_some() =>
            {
                Some(Data::ordinary(Member::Value(Value::Undefined)))
            }
            PropertyKey::Text(name) => c.heap.member(props, name)?,
        };
        if !current.is_some_and(|d| d.attributes.enumerable) {
            return advance(c, CHECK);
        }
        c.phase = FETCH;
        return Ok(None);
    }
    if c.phase == FETCH {
        let read = match &key {
            PropertyKey::Symbol(id) => c.symbol_field(props, Value::Object(props), *id)?,
            PropertyKey::Text(name) => c.property_field(props, name)?,
        };
        let Some(result) = read else {
            return Ok(None);
        };
        let Some(Value::Object(source)) = result else {
            return Err(TYPE);
        };
        let desc = record(c)?;
        c.heap
            .define_initial(desc, copy(SOURCE)?, Data::ordinary(Value::Object(source)))?;
        if !c
            .heap
            .define_key(map, key, Data::ordinary(Value::Object(desc)), false)?
        {
            return Err(StorageError::Kind.into());
        }
        c.phase = FIELD;
        return Ok(None);
    }
    let Member::Value(Value::Object(desc)) = item.value else {
        // Entry skipped at the enumerability check.
        return advance(c, COMMIT);
    };
    if c.phase < COMMIT {
        if let Some(&field) = FIELDS.get(usize::from(c.phase - FIELD)) {
            let Some(Data {
                value: Value::Object(source),
                ..
            }) = c.heap.own(desc, SOURCE)?
            else {
                return Err(StorageError::Kind.into());
            };
            if capture(c, source, desc, field)? {
                c.phase += 1;
            }
            return Ok(None);
        }
        validate(c, desc)?;
        c.heap.delete(desc, SOURCE)?;
        return advance(c, CHECK);
    }
    if c.heap.is_proxy(h)? {
        let name = proxy::key_value(c, key)?;
        let f = standard::internal_method(c.heap, Method::ReflectDefineProperty)?;
        c.call_three(f, Value::Undefined, [target, name, Value::Object(desc)]);
        c.phase = DEFINED;
        return Ok(None);
    }
    match apply(c, h, desc, key)? {
        None => Ok(None),
        Some(_) => advance(c, COMMIT),
    }
}
