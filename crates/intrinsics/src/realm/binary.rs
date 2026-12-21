//! Install the original constructor once. A reassigned global cannot
//! redirect an internal allocation or change the receiver brand.
use super::*;
use ruvex_heap::{Element, Namespace};

impl Method {
    pub fn element(self) -> Option<Element> {
        Some(match self {
            Self::Int8Array => Element::Int8,
            Self::Uint8Array => Element::Uint8,
            Self::Uint8ClampedArray => Element::Uint8Clamped,
            Self::Int16Array => Element::Int16,
            Self::Uint16Array => Element::Uint16,
            Self::Int32Array => Element::Int32,
            Self::Uint32Array => Element::Uint32,
            Self::Float16Array => Element::Float16,
            Self::Float32Array => Element::Float32,
            Self::Float64Array => Element::Float64,
            Self::BigInt64Array => Element::BigInt64,
            Self::BigUint64Array => Element::BigUint64,
            _ => return None,
        })
    }
    pub fn for_element(element: Element) -> Self {
        match element {
            Element::Int8 => Self::Int8Array,
            Element::Uint8 => Self::Uint8Array,
            Element::Uint8Clamped => Self::Uint8ClampedArray,
            Element::Int16 => Self::Int16Array,
            Element::Uint16 => Self::Uint16Array,
            Element::Int32 => Self::Int32Array,
            Element::Uint32 => Self::Uint32Array,
            Element::Float16 => Self::Float16Array,
            Element::Float32 => Self::Float32Array,
            Element::Float64 => Self::Float64Array,
            Element::BigInt64 => Self::BigInt64Array,
            Element::BigUint64 => Self::BigUint64Array,
        }
    }
}

pub(super) fn getter(
    heap: &mut Heap,
    proto: Handle,
    name: &str,
    method: Method,
) -> Result<(), StorageError> {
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
        TypedArray => "TypedArray",
        n if n.element().is_some() => n.element().ok_or(StorageError::Kind)?.name(),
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
    if method == TypedArray {
        let base = callable(heap, "TypedArray", 0, TypedArray)?;
        let common = heap.namespace(Namespace::TypedArray)?;
        heap.defer_methods(base, &tables::TYPED_FACTORIES)?;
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
        heap.defer_methods(common, &tables::TYPED_METHODS)?;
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
        put(heap, registry, name, Value::Object(base), FIXED)?;
        return Ok((base, common));
    }
    if let Some(kind) = method.element() {
        let (base, common) = binary_constructor(heap, TypedArray)?;
        let ctor = callable(heap, name, 3, method)?;
        let proto = heap.object()?;
        heap.set_prototype(ctor, Prototype::Link(base))?;
        heap.set_prototype(proto, Prototype::Link(common))?;
        put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
        put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
        if method == Uint8Array {
            heap.defer_methods(ctor, &tables::BYTE_FACTORIES)?;
            heap.defer_methods(proto, &tables::BYTE_METHODS)?;
        }
        for h in [ctor, proto] {
            put(
                heap,
                h,
                "BYTES_PER_ELEMENT",
                Value::Number(kind.size() as f64),
                FIXED,
            )?;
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
        heap.defer_methods(proto, &tables::BUFFER_METHODS)?;
    } else {
        for (key, id) in [
            ("buffer", ViewBuffer),
            ("byteLength", ViewLength),
            ("byteOffset", ViewOffset),
        ] {
            getter(heap, proto, key, id)?;
        }
        heap.defer_methods(proto, &tables::VIEW_METHODS)?;
    }
    symbols::tag(heap, registry, proto, name)?;
    put(heap, registry, name, Value::Object(ctor), FIXED)?;
    Ok((ctor, proto))
}
