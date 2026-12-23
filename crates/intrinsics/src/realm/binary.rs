//! Install the original constructor once. A reassigned global cannot
//! redirect an internal allocation or change the receiver brand.
use super::*;
use ruvex_heap::{Element, Namespace};

// Keep the element mapping exhaustive and derive registry keys from the
// same names used to install constructors. Hits need no UTF-16 allocation.
macro_rules! binary_methods {
    ($($base:ident),+; $($method:ident => $element:ident),+ $(,)?) => {
        impl Method {
            pub fn element(self) -> Option<Element> {
                match self {
                    $(Self::$method => Some(Element::$element),)+
                    _ => None,
                }
            }

            pub fn for_element(element: Element) -> Self {
                match element {
                    $(Element::$element => Self::$method,)+
                }
            }

            fn binary_name(self) -> Option<(&'static str, &'static [u16])> {
                match self {
                    $(Self::$base => Some(binary_key!(stringify!($base))),)+
                    $(Self::$method => Some(binary_key!(Element::$element.name())),)+
                    _ => None,
                }
            }
        }
    };
}

macro_rules! binary_key {
    ($name:expr) => {{
        const NAME: &str = $name;
        const KEY: &[u16] = &tables::ascii::<{ NAME.len() }>(NAME);
        (NAME, KEY)
    }};
}

binary_methods!(
    ArrayBuffer, SharedArrayBuffer, DataView, TypedArray;
    Int8Array => Int8,
    Uint8Array => Uint8,
    Uint8ClampedArray => Uint8Clamped,
    Int16Array => Int16,
    Uint16Array => Uint16,
    Int32Array => Int32,
    Uint32Array => Uint32,
    Float16Array => Float16,
    Float32Array => Float32,
    Float64Array => Float64,
    BigInt64Array => BigInt64,
    BigUint64Array => BigUint64,
);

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
    let (name, key) = method.binary_name().ok_or(StorageError::Kind)?;
    if let Some(d) = heap.own(registry, key)? {
        let Value::Object(ctor) = d.value else {
            return Err(StorageError::Kind);
        };
        let Value::Object(proto) = heap
            .own(ctor, binary_key!("prototype").1)?
            .ok_or(StorageError::Kind)?
            .value
        else {
            return Err(StorageError::Kind);
        };
        return Ok((ctor, proto));
    }
    if method == TypedArray {
        // Install the intrinsic iterator key before any concrete view escapes.
        // Array and argument spread need it even without a global Symbol read.
        symbols::install_family(heap)?;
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
    let proto = heap.namespace(if method == SharedArrayBuffer {
        Namespace::SharedArrayBuffer
    } else if method == ArrayBuffer {
        Namespace::ArrayBuffer
    } else {
        Namespace::DataView
    })?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    if method == SharedArrayBuffer {
        symbols::species(heap, registry, ctor)?;
        for (key, id) in [
            ("byteLength", SharedLength),
            ("maxByteLength", SharedMaximum),
            ("growable", SharedGrowable),
        ] {
            getter(heap, proto, key, id)?;
        }
        declare(heap, proto, "grow", 1, SharedGrow)?;
        declare(heap, proto, "slice", 2, SharedSlice)?;
    } else if method == ArrayBuffer {
        symbols::species(heap, registry, ctor)?;
        declare(heap, ctor, "isView", 1, BufferIsView)?;
        for (key, id) in [
            ("byteLength", BufferLength),
            ("detached", BufferDetached),
            ("immutable", BufferImmutable),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_keys_resolve_original_per_realm_identities() {
        let mut heap = Heap::new(4 << 20);
        install(&mut heap).unwrap();
        let other = heap.create_realm(install).unwrap();
        let mut count = 0;
        for &method in Method::ALL {
            let Some((name, key)) = method.binary_name() else {
                continue;
            };
            count += 1;
            assert!(key.iter().copied().eq(name.encode_utf16()));
            if let Some(element) = method.element() {
                assert_eq!(Method::for_element(element), method);
                assert_eq!(element.name(), name);
            }
            let first = binary_constructor(&mut heap, method).unwrap();
            let previous = heap.enter_realm_of(other.object).unwrap();
            let second = binary_constructor(&mut heap, method).unwrap();
            assert_ne!(first.0, second.0);
            assert_ne!(first.1, second.1);
            heap.enter_realm_of(previous).unwrap();
            assert_eq!(binary_constructor(&mut heap, method).unwrap(), first);
        }
        assert_eq!(count, 16);
    }
}
