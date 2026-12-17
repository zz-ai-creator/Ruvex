//! Install the original constructor once. A reassigned global cannot
//! redirect an internal allocation or change the receiver brand.
use super::*;
use ruvex_heap::Namespace;

fn getter(heap: &mut Heap, proto: Handle, name: &str, method: Method) -> Result<(), StorageError> {
    let mut label = alloc::string::String::new();
    label.try_reserve_exact(name.len() + 4)?;
    label.push_str("get ");
    label.push_str(name);
    let get = callable(heap, &label, 0, method)?;
    if !heap.define_accessor(proto, text(name)?, Some(get), None, INFO)? {
        return Err(StorageError::Kind);
    }
    Ok(())
}

pub fn binary_constructor(
    heap: &mut Heap,
    method: Method,
) -> Result<(Handle, Handle), StorageError> {
    use Method::*;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let name = match method {
        ArrayBuffer => "ArrayBuffer",
        DataView => "DataView",
        Uint8Array => "Uint8Array",
        _ => return Err(StorageError::Kind),
    };
    let key = text(name)?;
    if let Some(d) = heap.own(registry, &key)? {
        let Value::Object(ctor) = d.value else {
            return Err(StorageError::Kind);
        };
        let Value::Object(proto) = heap
            .own(ctor, &text("prototype")?)?
            .ok_or(StorageError::Kind)?
            .value
        else {
            return Err(StorageError::Kind);
        };
        return Ok((ctor, proto));
    }
    if method == Uint8Array {
        let base = callable(heap, "TypedArray", 0, TypedArray)?;
        let common = heap.namespace(Namespace::TypedArray)?;
        put(heap, base, "prototype", Value::Object(common), FIXED)?;
        put(heap, common, "constructor", Value::Object(base), METHOD)?;
        for (key, id) in [
            ("buffer", TypedBuffer),
            ("byteOffset", TypedOffset),
            ("byteLength", TypedByteLength),
            ("length", TypedLength),
        ] {
            getter(heap, common, key, id)?;
        }
        for (name, kind) in [
            ("values", TypedValues),
            ("keys", TypedKeys),
            ("entries", TypedEntries),
        ] {
            declare(heap, common, name, 0, kind)?;
        }
        symbols::values(heap, registry, common)?;
        symbols::species(heap, registry, base)?;
        symbols::getter(
            heap,
            registry,
            common,
            "toStringTag",
            "get [Symbol.toStringTag]",
            TypedTag,
        )?;
        declare(heap, common, "subarray", 2, TypedSubarray)?;
        declare(heap, common, "set", 1, TypedSet)?;
        declare(heap, common, "copyWithin", 2, TypedCopyWithin)?;
        declare(heap, common, "indexOf", 1, TypedIndexOf)?;
        declare(heap, common, "lastIndexOf", 1, TypedLastIndexOf)?;
        let ctor = callable(heap, name, 3, method)?;
        let proto = heap.object()?;
        heap.set_prototype(ctor, Prototype::Link(base))?;
        heap.set_prototype(proto, Prototype::Link(common))?;
        put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
        put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
        declare(heap, ctor, "fromBase64", 1, FromBase64)?;
        declare(heap, ctor, "fromHex", 1, FromHex)?;
        declare(heap, proto, "setFromBase64", 1, SetFromBase64)?;
        declare(heap, proto, "setFromHex", 1, SetFromHex)?;
        declare(heap, proto, "toBase64", 0, ToBase64)?;
        declare(heap, proto, "toHex", 0, ToHex)?;
        for h in [ctor, proto] {
            put(heap, h, "BYTES_PER_ELEMENT", Value::Number(1.), FIXED)?;
        }
        put(heap, registry, name, Value::Object(ctor), FIXED)?;
        return Ok((ctor, proto));
    }
    let ctor = callable(heap, name, 1, method)?;
    let proto = heap.namespace(if method == ArrayBuffer {
        Namespace::ArrayBuffer
    } else {
        Namespace::DataView
    })?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    symbols::tag(heap, registry, proto, name)?;
    if method == ArrayBuffer {
        symbols::species(heap, registry, ctor)?;
        declare(heap, ctor, "isView", 1, BufferIsView)?;
        for (key, id) in [
            ("byteLength", BufferLength),
            ("detached", BufferDetached),
            ("maxByteLength", BufferMaximum),
            ("resizable", BufferResizable),
        ] {
            getter(heap, proto, key, id)?;
        }
        for (key, n, id) in [
            ("resize", 1, BufferResize),
            ("slice", 2, BufferSlice),
            ("transfer", 0, BufferTransfer),
            ("transferToFixedLength", 0, BufferTransferFixed),
        ] {
            declare(heap, proto, key, n, id)?;
        }
    } else {
        for (key, id) in [
            ("buffer", ViewBuffer),
            ("byteLength", ViewLength),
            ("byteOffset", ViewOffset),
        ] {
            getter(heap, proto, key, id)?;
        }
        for (key, n, id) in [
            ("getInt8", 1, GetInt8),
            ("getUint8", 1, GetUint8),
            ("getInt16", 1, GetInt16),
            ("getUint16", 1, GetUint16),
            ("getInt32", 1, GetInt32),
            ("getUint32", 1, GetUint32),
            ("getFloat16", 1, GetFloat16),
            ("getFloat32", 1, GetFloat32),
            ("getFloat64", 1, GetFloat64),
            ("getBigInt64", 1, GetBigInt64),
            ("getBigUint64", 1, GetBigUint64),
            ("setInt8", 2, SetInt8),
            ("setUint8", 2, SetUint8),
            ("setInt16", 2, SetInt16),
            ("setUint16", 2, SetUint16),
            ("setInt32", 2, SetInt32),
            ("setUint32", 2, SetUint32),
            ("setFloat16", 2, SetFloat16),
            ("setFloat32", 2, SetFloat32),
            ("setFloat64", 2, SetFloat64),
            ("setBigInt64", 2, SetBigInt64),
            ("setBigUint64", 2, SetBigUint64),
        ] {
            declare(heap, proto, key, n, id)?;
        }
    }
    put(heap, registry, name, Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
}
