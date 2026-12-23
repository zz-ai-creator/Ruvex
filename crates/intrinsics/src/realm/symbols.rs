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
            "match" | "matchAll" | "search" | "split" | "replace" => {
                let Some(Data {
                    value: Value::Object(re),
                    ..
                }) = heap.own(r.registry, &text("RegExp")?)?
                else {
                    return Err(StorageError::Kind);
                };
                let (display, arity) = match name {
                    "match" => ("[Symbol.match]", 1),
                    "matchAll" => ("[Symbol.matchAll]", 1),
                    "search" => ("[Symbol.search]", 1),
                    "split" => ("[Symbol.split]", 2),
                    _ => ("[Symbol.replace]", 2),
                };
                let f = callable(
                    heap,
                    display,
                    arity,
                    match name {
                        "match" => Method::RegExpMatch,
                        "search" => Method::RegExpSearch,
                        "replace" => Method::RegExpReplace,
                        "split" => Method::RegExpSplit,
                        _ => Method::RegExpMatchAll,
                    },
                )?;
                method(heap, re, sym, f, METHOD)?;
            }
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
pub(super) fn date_primitive(heap: &mut Heap, proto: Handle) -> Result<(), StorageError> {
    install_family(heap)?;
    let id = heap
        .well_known(&b"toPrimitive".map(u16::from))?
        .ok_or(StorageError::Kind)?;
    let f = callable(heap, "[Symbol.toPrimitive]", 1, Method::DatePrimitive)?;
    symbol_data(heap, proto, id, Value::Object(f))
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
    let sym = if let Some(shared) = heap.agent_registry().filter(|&h| h != registry) {
        identity(heap, shared, name)?
    } else {
        let mut label = heap.buffer(key.len())?;
        label.extend_from_slice(&key);
        let id = heap.insert(label)?;
        heap.new_symbol(Some(id))?
    };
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
            value: Member::accessor(get, None)?,
            attributes: INFO,
        },
        false,
    )? {
        return Err(StorageError::Kind);
    }
    Ok(())
}
/// Resolve the intrinsic key even before the global Symbol binding is read.
pub fn species_key(heap: &mut Heap) -> Result<Symbol, StorageError> {
    // The inherited constructor getter must exist even when the script
    // has never evaluated the global Symbol binding.
    install_family(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    identity(heap, registry, "species")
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
    // The iterator and array stringifier each have multiple public aliases.
    heap.defer_methods(registry, &tables::ARRAY_ORIGINALS)?;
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

/// Both generator prototypes are created lazily. Keep the cache in the
/// internal registry so replacing public properties cannot change it.
pub fn async_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    install(heap)?;
    let r = heap.realm().ok_or(StorageError::Kind)?;
    let name = "AsyncFunction";
    if let Some(Data {
        value: Value::Object(proto),
        ..
    }) = heap.own(r.registry, &b"AsyncFunction".map(u16::from))?
    {
        return Ok(proto);
    }
    let proto = heap.object()?;
    heap.set_prototype(proto, Prototype::Link(r.function))?;
    let ctor = callable(heap, name, 1, Method::AsyncFunctionCtor)?;
    heap.set_prototype(ctor, Prototype::Link(r.function_constructor))?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), INFO)?;
    tag(heap, r.registry, proto, name)?;
    put(heap, r.registry, name, Value::Object(proto), FIXED)?;
    Ok(proto)
}

pub fn generator_family(
    heap: &mut Heap,
    asynchronous: bool,
) -> Result<(Handle, Handle), StorageError> {
    install(heap)?;
    let r = heap.realm().ok_or(StorageError::Kind)?;
    let name = if asynchronous {
        "Async generator intrinsics"
    } else {
        "Generator intrinsics"
    };
    if let Some(Data {
        value: Value::Object(cache),
        ..
    }) = heap.own(r.registry, &text(name)?)?
    {
        let get = |key: &str| match heap.own(cache, &text(key)?)? {
            Some(Data {
                value: Value::Object(h),
                ..
            }) => Ok(h),
            _ => Err(StorageError::Kind),
        };
        return Ok((get("function")?, get("generator")?));
    }
    let base = if asynchronous {
        install_family(heap)?;
        let base = heap.object()?;
        let key = identity(heap, r.registry, "asyncIterator")?;
        let f = callable(heap, "[Symbol.asyncIterator]", 0, Method::IteratorSelf)?;
        method(heap, base, key, f, METHOD)?;
        let key = identity(heap, r.registry, "asyncDispose")?;
        let f = callable(heap, "[Symbol.asyncDispose]", 0, Method::AsyncDispose)?;
        method(heap, base, key, f, METHOD)?;
        base
    } else {
        iterator_family(heap)?.1
    };
    // Generator instances expose iterator symbols even before guest code
    // first reads the Symbol binding. Spread and flatMap must see them.
    install_family(heap)?;
    let function = heap.object()?;
    heap.set_prototype(function, Prototype::Link(r.function))?;
    let generator = heap.object()?;
    heap.set_prototype(generator, Prototype::Link(base))?;
    let title = if asynchronous {
        "AsyncGeneratorFunction"
    } else {
        "GeneratorFunction"
    };
    let ctor = callable(
        heap,
        title,
        1,
        if asynchronous {
            Method::AsyncGeneratorFunctionCtor
        } else {
            Method::GeneratorFunctionCtor
        },
    )?;
    heap.set_prototype(ctor, Prototype::Link(r.function_constructor))?;
    put(heap, ctor, "prototype", Value::Object(function), FIXED)?;
    put(heap, function, "constructor", Value::Object(ctor), INFO)?;
    put(heap, function, "prototype", Value::Object(generator), INFO)?;
    put(
        heap,
        generator,
        "constructor",
        Value::Object(function),
        INFO,
    )?;
    for (key, code) in if asynchronous {
        [
            ("next", Method::GenerateNext),
            ("return", Method::GenerateReturn),
            ("throw", Method::GenerateThrow),
        ]
    } else {
        [
            ("next", Method::GeneratorNext),
            ("return", Method::GeneratorReturn),
            ("throw", Method::GeneratorThrow),
        ]
    } {
        declare(heap, generator, key, 1, code)?;
    }
    tag(heap, r.registry, function, title)?;
    tag(
        heap,
        r.registry,
        generator,
        if asynchronous {
            "AsyncGenerator"
        } else {
            "Generator"
        },
    )?;
    let cache = heap.object()?;
    put(heap, cache, "function", Value::Object(function), FIXED)?;
    put(heap, cache, "generator", Value::Object(generator), FIXED)?;
    put(heap, r.registry, name, Value::Object(cache), FIXED)?;
    Ok((function, generator))
}

#[cfg(feature = "intl")]
pub(super) fn segments(heap: &mut Heap, registry: Handle) -> Result<(), StorageError> {
    // Spread can request @@iterator before script ever reads the Symbol binding.
    install_family(heap)?;
    let collection = heap.object()?;
    declare(heap, collection, "containing", 1, Method::SegmentContaining)?;
    let key = identity(heap, registry, "iterator")?;
    let f = callable(heap, "[Symbol.iterator]", 0, Method::SegmentIterate)?;
    method(heap, collection, key, f, METHOD)?;
    let cursor = cursor_prototype(heap, "Segmenter String Iterator", Method::SegmentNext)?;
    let primary = heap.primary_realm().ok_or(StorageError::Kind)?.registry;
    for (id, proto) in [
        (Method::SegmentContaining, collection),
        (Method::SegmentNext, cursor),
    ] {
        let brand = if registry == primary {
            Value::Symbol(heap.new_symbol(None)?)
        } else {
            heap.own(primary, &[0, id as u16, 0])?
                .ok_or(StorageError::Kind)?
                .value
        };
        for (index, value) in [brand, Value::Object(proto)].into_iter().enumerate() {
            let mut key = heap.buffer(3)?;
            key.extend([0, id as u16, index as u16]);
            heap.define_initial(registry, key, Data::ordinary(value))?;
        }
    }
    Ok(())
}

pub fn iterator_prototype(heap: &mut Heap, string: bool) -> Result<Handle, StorageError> {
    if string {
        cursor_prototype(heap, "String Iterator", Method::StringNext)
    } else {
        cursor_prototype(heap, "Array Iterator", Method::ArrayNext)
    }
}
pub fn regexp_iterator_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    cursor_prototype(heap, "RegExp String Iterator", Method::RegExpNext)
}
fn cursor_prototype(heap: &mut Heap, name: &str, next: Method) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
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
    tag(heap, registry, proto, name)?;
    put(heap, registry, name, Value::Object(proto), FIXED)?;
    Ok(proto)
}

/// Keep the original constructor in the realm, independent of global writes.
pub fn disposable_family(
    heap: &mut Heap,
    asynchronous: bool,
) -> Result<(Handle, Handle), StorageError> {
    use Method::*;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let (name, constructor, dispose, symbol, methods) = if asynchronous {
        (
            "AsyncDisposableStack",
            AsyncDisposableStack,
            "disposeAsync",
            "asyncDispose",
            [
                AsyncStackUse,
                AsyncStackDefer,
                AsyncStackAdopt,
                AsyncStackMove,
                AsyncStackDisposed,
                AsyncStackDispose,
            ],
        )
    } else {
        (
            "DisposableStack",
            DisposableStack,
            "dispose",
            "dispose",
            [
                StackUse,
                StackDefer,
                StackAdopt,
                StackMove,
                StackDisposed,
                StackDispose,
            ],
        )
    };
    if let Some(Data {
        value: Value::Object(ctor),
        ..
    }) = heap.own(registry, &text(name)?)?
    {
        let Some(Data {
            value: Value::Object(proto),
            ..
        }) = heap.own(ctor, &text("prototype")?)?
        else {
            return Err(StorageError::Kind);
        };
        return Ok((ctor, proto));
    }
    let ctor = callable(heap, name, 0, constructor)?;
    let proto = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    for (key, n, op) in [
        ("use", 1, methods[0]),
        ("defer", 1, methods[1]),
        ("adopt", 2, methods[2]),
        ("move", 0, methods[3]),
    ] {
        declare(heap, proto, key, n, op)?;
    }
    let getter = callable(heap, "get disposed", 0, methods[4])?;
    if !heap.define_accessor(proto, text("disposed")?, Some(getter), None, INFO)? {
        return Err(StorageError::Kind);
    }
    let f = callable(heap, dispose, 0, methods[5])?;
    put(heap, proto, dispose, Value::Object(f), METHOD)?;
    let key = identity(heap, registry, symbol)?;
    method(heap, proto, key, f, METHOD)?;
    tag(heap, registry, proto, name)?;
    put(heap, registry, name, Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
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
    declare(heap, ctor, "zip", 1, Method::IteratorZip)?;
    declare(heap, ctor, "zipKeyed", 1, Method::IteratorZipKeyed)?;
    let base = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(base), FIXED)?;
    let get = callable(heap, "get constructor", 0, Method::IteratorConstructor)?;
    let set = callable(heap, "set constructor", 1, Method::SetIteratorConstructor)?;
    if !heap.define_accessor(base, text("constructor")?, Some(get), Some(set), INFO)? {
        return Err(StorageError::Kind);
    }
    for (key, arity, op) in [
        ("chunks", 1, Method::IteratorChunks),
        ("windows", 1, Method::IteratorWindows),
        ("drop", 1, Method::IteratorDrop),
        ("every", 1, Method::IteratorEvery),
        ("filter", 1, Method::IteratorFilter),
        ("find", 1, Method::IteratorFind),
        ("flatMap", 1, Method::IteratorFlatMap),
        ("forEach", 1, Method::IteratorForEach),
        ("map", 1, Method::IteratorMap),
        ("reduce", 1, Method::IteratorReduce),
        ("includes", 1, Method::IteratorIncludes),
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
    let tag = Member::accessor(Some(get), Some(set))?;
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

pub fn collection_family(heap: &mut Heap, map: bool) -> Result<(Handle, Handle), StorageError> {
    keyed_family(heap, map, false)
}
pub fn reference_family(
    heap: &mut Heap,
    finalizer: bool,
) -> Result<(Handle, Handle), StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let name = if finalizer {
        "FinalizationRegistry"
    } else {
        "WeakRef"
    };
    if let Some(Data {
        value: Value::Object(ctor),
        ..
    }) = heap.own(registry, &text(name)?)?
    {
        let Value::Object(proto) = heap
            .own(ctor, &text("prototype")?)?
            .ok_or(StorageError::Kind)?
            .value
        else {
            return Err(StorageError::Kind);
        };
        return Ok((ctor, proto));
    }
    let ctor = callable(
        heap,
        name,
        1,
        if finalizer {
            Method::RegistryCtor
        } else {
            Method::WeakRefCtor
        },
    )?;
    let proto = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    tag(heap, registry, proto, name)?;
    if finalizer {
        declare(heap, proto, "register", 2, Method::RegistryRegister)?;
        declare(heap, proto, "unregister", 1, Method::RegistryUnregister)?;
    } else {
        declare(heap, proto, "deref", 0, Method::WeakRefDeref)?;
    }
    put(heap, registry, name, Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
}

pub fn weak_family(heap: &mut Heap, map: bool) -> Result<(Handle, Handle), StorageError> {
    keyed_family(heap, map, true)
}
fn keyed_family(heap: &mut Heap, map: bool, weak: bool) -> Result<(Handle, Handle), StorageError> {
    use Method::*;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let (name, code) = match (weak, map) {
        (true, true) => ("WeakMap", WeakMapCtor),
        (true, false) => ("WeakSet", WeakSetCtor),
        (false, true) => ("Map", MapCtor),
        (false, false) => ("Set", SetCtor),
    };
    if let Some(Data {
        value: Value::Object(ctor),
        ..
    }) = heap.own(registry, &text(name)?)?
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
    let ctor = callable(heap, name, 0, code)?;
    let proto = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    tag(heap, registry, proto, name)?;
    if weak {
        declare(
            heap,
            proto,
            "delete",
            1,
            if map { WeakMapDelete } else { WeakSetDelete },
        )?;
        declare(
            heap,
            proto,
            "has",
            1,
            if map { WeakMapHas } else { WeakSetHas },
        )?;
        if map {
            declare(heap, proto, "get", 1, WeakMapGet)?;
            declare(heap, proto, "set", 2, WeakMapSet)?;
            declare(heap, proto, "getOrInsert", 2, WeakMapGetOrInsert)?;
            declare(
                heap,
                proto,
                "getOrInsertComputed",
                2,
                WeakMapGetOrInsertComputed,
            )?;
        } else {
            declare(heap, proto, "add", 1, WeakSetAdd)?;
        }
        put(heap, registry, name, Value::Object(ctor), FIXED)?;
        return Ok((ctor, proto));
    }
    species(heap, registry, ctor)?;
    let get = callable(heap, "get size", 0, if map { MapSize } else { SetSize })?;
    if !heap.define_accessor(proto, text("size")?, Some(get), None, INFO)? {
        return Err(StorageError::Kind);
    }
    for (key, arity, m, s) in [
        ("clear", 0, MapClear, SetClear),
        ("delete", 1, MapDelete, SetDelete),
        ("forEach", 1, MapForEach, SetForEach),
        ("has", 1, MapHas, SetHas),
    ] {
        declare(heap, proto, key, arity, if map { m } else { s })?;
    }
    let default = if map {
        declare(heap, ctor, "groupBy", 2, MapGroupBy)?;
        declare(heap, proto, "getOrInsert", 2, MapGetOrInsert)?;
        declare(
            heap,
            proto,
            "getOrInsertComputed",
            2,
            MapGetOrInsertComputed,
        )?;
        declare(heap, proto, "get", 1, MapGet)?;
        declare(heap, proto, "set", 2, MapSet)?;
        declare(heap, proto, "keys", 0, MapKeys)?;
        declare(heap, proto, "values", 0, MapValues)?;
        let f = callable(heap, "entries", 0, MapEntries)?;
        put(heap, proto, "entries", Value::Object(f), METHOD)?;
        f
    } else {
        for (name, op) in [
            ("union", SetUnion),
            ("intersection", SetIntersection),
            ("difference", SetDifference),
            ("symmetricDifference", SetSymmetricDifference),
            ("isDisjointFrom", SetIsDisjointFrom),
            ("isSubsetOf", SetIsSubsetOf),
            ("isSupersetOf", SetIsSupersetOf),
        ] {
            declare(heap, proto, name, 1, op)?;
        }
        declare(heap, proto, "add", 1, SetAdd)?;
        declare(heap, proto, "entries", 0, SetEntries)?;
        let f = callable(heap, "values", 0, SetValues)?;
        for key in ["values", "keys"] {
            put(heap, proto, key, Value::Object(f), METHOD)?;
        }
        f
    };
    let key = identity(heap, registry, "iterator")?;
    method(heap, proto, key, default, METHOD)?;
    put(heap, registry, name, Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
}

pub fn collection_iterator(heap: &mut Heap, map: bool) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let name = if map { "Map Iterator" } else { "Set Iterator" };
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
        if map {
            Method::MapNext
        } else {
            Method::SetNext
        },
    )?;
    tag(heap, registry, proto, name)?;
    put(heap, registry, name, Value::Object(proto), FIXED)?;
    Ok(proto)
}
pub fn promise_family(heap: &mut Heap) -> Result<(Handle, Handle), StorageError> {
    install(heap)?;
    use Method::*;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    if let Some(Data {
        value: Value::Object(ctor),
        ..
    }) = heap.own(registry, &b"Promise".map(u16::from))?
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
    let ctor = callable(heap, "Promise", 1, PromiseCtor)?;
    let proto = heap.object()?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    tag(heap, registry, proto, "Promise")?;
    species(heap, registry, ctor)?;
    declare(heap, proto, "then", 2, PromiseThen)?;
    declare(heap, proto, "catch", 1, PromiseCatch)?;
    declare(heap, proto, "finally", 1, PromiseFinally)?;
    declare(heap, ctor, "all", 1, PromiseAll)?;
    declare(heap, ctor, "allSettled", 1, PromiseAllSettled)?;
    declare(heap, ctor, "race", 1, PromiseRace)?;
    declare(heap, ctor, "any", 1, PromiseAny)?;
    declare(heap, ctor, "try", 1, PromiseTry)?;
    declare(heap, ctor, "resolve", 1, PromiseResolve)?;
    declare(heap, ctor, "reject", 1, PromiseReject)?;
    declare(heap, ctor, "withResolvers", 0, PromiseWithResolvers)?;
    put(heap, registry, "Promise", Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
}

pub fn promise_callback(
    heap: &mut Heap,
    method: Method,
    record: Handle,
) -> Result<Handle, StorageError> {
    let arity = match method {
        Method::ReleaseResource
        | Method::AwaitResource
        | Method::SyncRejected
        | Method::StackFulfilled
        | Method::StackRejected
        | Method::PromiseFulfillFn
        | Method::PromiseRejectFn => 1,
        Method::GenerateOk
        | Method::GenerateErr
        | Method::GenerateReturnOk
        | Method::GenerateReturnErr
        | Method::ArrayResume
        | Method::ArrayReject
        | Method::AsyncNext
        | Method::AsyncThrow => 1,
        Method::PromiseExecutor => 2,
        Method::PromiseAllOk
        | Method::PromiseAnyErr
        | Method::PromiseSettledOk
        | Method::PromiseSettledErr => 1,
        Method::PromiseFinallyOk | Method::PromiseFinallyErr => 1,
        Method::PromiseValue | Method::PromiseThrow => 0,
        _ => return Err(StorageError::Kind),
    };
    let h = callable(heap, "", arity, method)?;
    heap.capture_record(h, record)?;
    Ok(h)
}
