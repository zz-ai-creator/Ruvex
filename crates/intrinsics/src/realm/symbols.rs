//! Symbol identities live for the lifetime of the installed realm. Only
//! the binding is replaceable. The intrinsic constructor retains its keys.
use super::*;
use ruvex_heap::{Member, Symbol};

pub(super) fn install_family(heap: &mut Heap) -> Result<Handle, StorageError> {
    if let Some(p) = heap.symbol_prototype() {
        return Ok(p);
    }
    let r = heap.realm().ok_or(StorageError::Kind)?;
    let ctor = callable(heap, "Symbol", 0, Method::Symbol)?;
    let proto = heap.object()?;
    heap.set_prototype(proto, Prototype::Link(r.object))?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    declare(heap, ctor, "for", 1, Method::SymbolFor)?;
    declare(heap, ctor, "keyFor", 1, Method::SymbolKeyFor)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    declare(heap, proto, "toString", 0, Method::SymbolToString)?;
    declare(heap, proto, "valueOf", 0, Method::SymbolValue)?;
    let desc = callable(heap, "get description", 0, Method::SymbolDescription)?;
    if !heap.define_accessor(proto, text("description")?, Some(desc), None, INFO)? {
        return Err(StorageError::Kind);
    }
    for name in [
        "asyncIterator",
        "hasInstance",
        "isConcatSpreadable",
        "iterator",
        "match",
        "matchAll",
        "replace",
        "search",
        "species",
        "split",
        "toPrimitive",
        "toStringTag",
        "unscopables",
        "dispose",
        "asyncDispose",
    ] {
        let sym = identity(heap, r.registry, name)?;
        put(heap, ctor, name, Value::Symbol(sym), FIXED)?;
        match name {
            "toPrimitive" => {
                let f = callable(heap, "[Symbol.toPrimitive]", 1, Method::SymbolPrimitive)?;
                symbol_data(heap, proto, sym, Value::Object(f))?;
            }
            "toStringTag" => {
                let tag = heap.insert(text("Symbol")?)?;
                symbol_data(heap, proto, sym, Value::String(PayloadKey::Dynamic(tag)))?;
            }
            _ => {}
        }
    }
    // Retain the hint values even during a collection while entering a callback.
    for key in ["string", "number", "default"] {
        if heap.own(r.registry, &text(key)?)?.is_none() {
            let id = heap.insert(text(key)?)?;
            put(
                heap,
                r.registry,
                key,
                Value::String(PayloadKey::Dynamic(id)),
                FIXED,
            )?;
        }
    }
    install_defaults(heap, r.registry, r.array, r.function, r.string)?;
    heap.publish_symbols(proto, ctor, text("Symbol")?, METHOD)?;
    Ok(proto)
}
fn symbol_data(
    heap: &mut Heap,
    owner: Handle,
    key: Symbol,
    v: PropertyValue,
) -> Result<(), StorageError> {
    if heap.define_symbol(
        owner,
        key,
        Data {
            value: Member::Value(v),
            attributes: INFO,
        },
        false,
    )? {
        Ok(())
    } else {
        Err(StorageError::Kind)
    }
}

fn identity(heap: &mut Heap, registry: Handle, name: &str) -> Result<Symbol, StorageError> {
    let mut key = heap.buffer(7 + name.len())?;
    key.extend("Symbol.".encode_utf16().chain(name.encode_utf16()));
    if let Some(data) = heap.own(registry, &key)? {
        let Value::Symbol(s) = data.value else {
            return Err(StorageError::Kind);
        };
        return Ok(s);
    }
    let mut label = heap.buffer(key.len())?;
    label.extend_from_slice(&key);
    let id = heap.insert(label)?;
    let sym = heap.new_symbol(Some(id))?;
    heap.define_initial(
        registry,
        key,
        Data {
            value: Value::Symbol(sym),
            attributes: FIXED,
        },
    )?;
    Ok(sym)
}
pub(super) fn tag(
    heap: &mut Heap,
    registry: Handle,
    owner: Handle,
    name: &str,
) -> Result<(), StorageError> {
    let key = identity(heap, registry, "toStringTag")?;
    let tag = heap.insert(text(name)?)?;
    symbol_data(heap, owner, key, Value::String(PayloadKey::Dynamic(tag)))
}
fn method(
    heap: &mut Heap,
    owner: Handle,
    key: Symbol,
    f: Handle,
    attributes: Attributes,
) -> Result<(), StorageError> {
    if !heap.define_symbol(
        owner,
        key,
        Data {
            value: Member::Value(Value::Object(f)),
            attributes,
        },
        false,
    )? {
        return Err(StorageError::Kind);
    }
    Ok(())
}
pub(super) fn getter(
    heap: &mut Heap,
    registry: Handle,
    owner: Handle,
    name: &str,
    display: &str,
    kind: Method,
) -> Result<(), StorageError> {
    let key = identity(heap, registry, name)?;
    let get = Some(callable(heap, display, 0, kind)?);
    if !heap.define_symbol(
        owner,
        key,
        Data {
            value: Member::Accessor { get, set: None },
            attributes: INFO,
        },
        false,
    )? {
        return Err(StorageError::Kind);
    }
    Ok(())
}
pub(super) fn species(
    heap: &mut Heap,
    registry: Handle,
    owner: Handle,
) -> Result<(), StorageError> {
    getter(
        heap,
        registry,
        owner,
        "species",
        "get [Symbol.species]",
        Method::ArraySpecies,
    )
}
pub(super) fn values(
    heap: &mut Heap,
    registry: Handle,
    owner: Handle,
) -> Result<Handle, StorageError> {
    let key = identity(heap, registry, "iterator")?;
    let Some(Data {
        value: Member::Value(Value::Object(f)),
        ..
    }) = heap.observed_member(owner, &text("values")?)?
    else {
        return Err(StorageError::Kind);
    };
    method(heap, owner, key, f, METHOD)?;
    Ok(f)
}
// Keep only the original identities before symbol keys are observable.
// In particular, replacing a binding or deleting Array.prototype.values
// must not change the original method used by arguments and array spread.
pub(super) fn retain_defaults(
    heap: &mut Heap,
    registry: Handle,
    ctor: Handle,
    json: Handle,
) -> Result<(), StorageError> {
    // The registry and the prototype share one deferred function identity.
    declare(heap, registry, "values", 0, Method::ArrayValues)?;
    for (name, h) in [("ArrayConstructor", ctor), ("JSON", json)] {
        put(heap, registry, name, Value::Object(h), FIXED)?;
    }
    Ok(())
}

fn retained(heap: &Heap, registry: Handle, name: &str) -> Result<Handle, StorageError> {
    let Some(Data {
        value: Value::Object(h),
        ..
    }) = heap.own(registry, &text(name)?)?
    else {
        return Err(StorageError::Kind);
    };
    Ok(h)
}

/// Make implicit keys concrete before reflection or an integrity change.
/// Ordinary objects with no hidden keys need no extra installation.
pub fn expose_symbols(heap: &mut Heap, h: Handle) -> Result<(), StorageError> {
    if heap.symbol_prototype().is_some() {
        return Ok(());
    }
    let r = heap.realm().ok_or(StorageError::Kind)?;
    if h == r.function
        || h == r.array
        || h == r.string
        || heap.is_arguments(h)?
        || h == retained(heap, r.registry, "ArrayConstructor")?
        || h == retained(heap, r.registry, "JSON")?
        || heap.symbol_field(h, 0)?.is_some()
    {
        install_family(heap)?;
    }
    Ok(())
}

fn install_defaults(
    heap: &mut Heap,
    registry: Handle,
    array: Handle,
    function: Handle,
    string: Handle,
) -> Result<(), StorageError> {
    let ctor = retained(heap, registry, "ArrayConstructor")?;
    let json = retained(heap, registry, "JSON")?;
    let Some(Data {
        value: Member::Value(Value::Object(values)),
        ..
    }) = heap.observed_member(registry, &b"values".map(u16::from))?
    else {
        return Err(StorageError::Kind);
    };
    let iterator = identity(heap, registry, "iterator")?;
    let has_instance = identity(heap, registry, "hasInstance")?;
    // A storage retry can revisit some published descriptors. Skip the
    // fixed method once installed. All others are still configurable.
    if heap.symbol_member(function, has_instance)?.is_none() {
        let f = callable(heap, "[Symbol.hasInstance]", 1, Method::HasInstance)?;
        method(heap, function, has_instance, f, FIXED)?;
    }
    tag(heap, registry, json, "JSON")?;
    species(heap, registry, ctor)?;
    method(heap, array, iterator, values, METHOD)?;
    let f = callable(heap, "[Symbol.iterator]", 0, Method::StringIterator)?;
    method(heap, string, iterator, f, METHOD)?;
    let unscopables = identity(heap, registry, "unscopables")?;
    let names = heap.object()?;
    heap.set_prototype(names, Prototype::Null)?;
    for name in [
        "at",
        "copyWithin",
        "entries",
        "fill",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "flat",
        "flatMap",
        "includes",
        "keys",
        "toReversed",
        "toSorted",
        "toSpliced",
        "values",
    ] {
        put(
            heap,
            names,
            name,
            Value::Boolean(true),
            Attributes::ORDINARY,
        )?;
    }
    symbol_data(heap, array, unscopables, Value::Object(names))
}

pub fn iterator_prototype(heap: &mut Heap, string: bool) -> Result<Handle, StorageError> {
    let r = heap.realm().ok_or(StorageError::Kind)?;
    let registry = r.registry;
    let name = if string {
        "String Iterator"
    } else {
        "Array Iterator"
    };
    if let Some(Data {
        value: Value::Object(h),
        ..
    }) = heap.own(registry, &text(name)?)?
    {
        return Ok(h);
    }
    let (_, parent) = iterator_family(heap)?;
    let proto = heap.object()?;
    heap.set_prototype(proto, Prototype::Link(parent))?;
    declare(
        heap,
        proto,
        "next",
        0,
        if string {
            Method::StringNext
        } else {
            Method::ArrayNext
        },
    )?;
    tag(heap, registry, proto, name)?;
    put(heap, registry, name, Value::Object(proto), FIXED)?;
    Ok(proto)
}

/// Publish the constructor and prototype together. Neither a changed global
/// nor edits to the public accessors can replace the intrinsic identity.
pub fn iterator_family(heap: &mut Heap) -> Result<(Handle, Handle), StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    if let Some(Data {
        value: Value::Object(ctor),
        ..
    }) = heap.own(registry, &b"Iterator".map(u16::from))?
    {
        let Some(Data {
            value: Value::Object(proto),
            ..
        }) = heap.own(ctor, &b"prototype".map(u16::from))?
        else {
            return Err(StorageError::Kind);
        };
        return Ok((ctor, proto));
    }
    let ctor = callable(heap, "Iterator", 0, Method::Iterator)?;
    declare(heap, ctor, "concat", 0, Method::IteratorConcat)?;
    declare(heap, ctor, "from", 1, Method::IteratorFrom)?;
    let base = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(base), FIXED)?;
    let get = callable(heap, "get constructor", 0, Method::IteratorConstructor)?;
    let set = callable(heap, "set constructor", 1, Method::SetIteratorConstructor)?;
    if !heap.define_accessor(base, text("constructor")?, Some(get), Some(set), INFO)? {
        return Err(StorageError::Kind);
    }
    for (key, arity, op) in [
        ("drop", 1, Method::IteratorDrop),
        ("every", 1, Method::IteratorEvery),
        ("filter", 1, Method::IteratorFilter),
        ("find", 1, Method::IteratorFind),
        ("flatMap", 1, Method::IteratorFlatMap),
        ("forEach", 1, Method::IteratorForEach),
        ("map", 1, Method::IteratorMap),
        ("reduce", 1, Method::IteratorReduce),
        ("some", 1, Method::IteratorSome),
        ("take", 1, Method::IteratorTake),
        ("toArray", 0, Method::IteratorToArray),
    ] {
        declare(heap, base, key, arity, op)?;
    }
    let k = identity(heap, registry, "dispose")?;
    let f = callable(heap, "[Symbol.dispose]", 0, Method::IteratorDispose)?;
    method(heap, base, k, f, METHOD)?;
    let k = identity(heap, registry, "iterator")?;
    let f = callable(heap, "[Symbol.iterator]", 0, Method::IteratorSelf)?;
    method(heap, base, k, f, METHOD)?;
    let k = identity(heap, registry, "toStringTag")?;
    let get = callable(heap, "get [Symbol.toStringTag]", 0, Method::IteratorTag)?;
    let set = callable(heap, "set [Symbol.toStringTag]", 1, Method::SetIteratorTag)?;
    let tag = Member::Accessor {
        get: Some(get),
        set: Some(set),
    };
    if !heap.define_symbol(
        base,
        k,
        Data {
            value: tag,
            attributes: INFO,
        },
        false,
    )? {
        return Err(StorageError::Kind);
    }
    put(heap, registry, "Iterator", Value::Object(ctor), FIXED)?;
    Ok((ctor, base))
}

/// Distinct brands share the base iterator methods, never the private state.
pub fn adapter_prototype(heap: &mut Heap, helper: bool) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let (name, next, ret) = if helper {
        ("Iterator Helper", Method::HelperNext, Method::HelperReturn)
    } else {
        (
            "Wrapped Iterator",
            Method::WrappedNext,
            Method::WrappedReturn,
        )
    };
    if let Some(Data {
        value: Value::Object(h),
        ..
    }) = heap.own(registry, &text(name)?)?
    {
        return Ok(h);
    }
    let (_, parent) = iterator_family(heap)?;
    let proto = heap.object()?;
    heap.set_prototype(proto, Prototype::Link(parent))?;
    declare(heap, proto, "next", 0, next)?;
    declare(heap, proto, "return", 0, ret)?;
    if helper {
        tag(heap, registry, proto, name)?;
    }
    put(heap, registry, name, Value::Object(proto), FIXED)?;
    Ok(proto)
}
