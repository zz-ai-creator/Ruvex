//! Built-in identities are private to the installed library. A portable program
//! never refers to their discriminants. A property is always looked up normally.
use alloc::vec::Vec;
use core::num::NonZeroU16;
use ruvex_heap::{
    Attributes, Data, Handle, Heap, PayloadKey, PropertyValue, Prototype, Realm, StorageError,
};
use ruvex_value::Value;

// One declaration fixes the private, contiguous codes and their checked
// inverse. Resuming a multi-step built-in never scans the registry.
macro_rules! methods {
    ($first:ident, $($name:ident,)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u16)]
        pub enum Method {
            $first = 1,
            $($name,)*
        }

        impl Method {
            const ALL: &'static [Self] = &[Self::$first, $(Self::$name,)*];

            #[inline]
            pub fn resolve(code: NonZeroU16) -> Option<Self> {
                Self::ALL.get(usize::from(code.get() - 1)).copied()
            }
        }
    }
}

methods! {
    Object,
    Array,
    IsArray,
    IsError,
    Function,
    FunctionPrototype,
    Call,
    Apply,
    Bind,
    ThrowTypeError,
    Descriptor,
    Descriptors,
    HasOwnProperty,
    Enumerable,
    GetParent,
    SetParent,
    SetPrototypeOf,
    Create,
    IsPrototypeOf,
    ObjectValue,
    ObjectTag,
    HasOwn,
    Keys,
    Push,
    Pop,
    ArrayJoin,
    ArrayToString,
    ArrayForEach,
    ArraySome,
    ArrayEvery,
    ArrayFind,
    ArrayFindIndex,
    ArrayFindLast,
    ArrayFindLastIndex,
    ArrayReduce,
    ArrayReduceRight,
    Freeze,
    IsExtensible,
    IsFrozen,
    IsSealed,
    PreventExtensions,
    Seal,
    DefineProperty,
    DefineProperties,
    Error,
    TypeError,
    RangeError,
    ReferenceError,
    SyntaxError,
    URIError,
    EvalError,
    String,
    Stringify,
    RawJson,
    IsRawJson,
    GetPrototypeOf,
    OwnNames,
    OwnSymbols,
    Is,
    FromCharCode,
    FromCodePoint,
    CharAt,
    At,
    CharCodeAt,
    CodePointAt,
    Slice,
    Substring,
    StringValue,
    StringToString,
    Number,
    Boolean,
    NumberValue,
    BooleanValue,
    NumberToString,
    BooleanToString,
    IsFinite,
    IsNaN,
    IsInteger,
    IsSafeInteger,
    Trim,
    IndexOf,
    LastIndexOf,
    Includes,
    StartsWith,
    EndsWith,
    IsWellFormed,
    ToWellFormed,
    PadStart,
    PadEnd,
    Repeat,
    Split,
    Substr,
    Concat,
    TrimStart,
    TrimEnd,
    StringRaw,
    BigInt,
    BigIntValue,
    BigIntToString,
    BigIntLocale,
    AsIntN,
    AsUintN,
    GlobalFinite,
    GlobalNaN,
    Abs,
    Acos,
    Acosh,
    Asin,
    Asinh,
    Atan,
    Atanh,
    Atan2,
    Cbrt,
    Cos,
    Cosh,
    Exp,
    Expm1,
    Log,
    Log1p,
    Log10,
    Log2,
    Pow,
    Sin,
    Sinh,
    Tan,
    Tanh,
    Ceil,
    Clz32,
    Floor,
    Fround,
    F16round,
    Hypot,
    Imul,
    Max,
    Min,
    Random,
    Round,
    Sign,
    Sqrt,
    SumPrecise,
    Trunc,
    ArrayBuffer,
    BufferIsView,
    BufferLength,
    BufferMaximum,
    BufferResizable,
    BufferDetached,
    BufferResize,
    BufferSlice,
    BufferTransfer,
    BufferTransferFixed,
    DataView,
    ViewBuffer,
    ViewLength,
    ViewOffset,
    GetInt8,
    GetUint8,
    GetInt16,
    GetUint16,
    GetInt32,
    GetUint32,
    GetFloat16,
    GetFloat32,
    GetFloat64,
    GetBigInt64,
    GetBigUint64,
    SetInt8,
    SetUint8,
    SetInt16,
    SetUint16,
    SetInt32,
    SetUint32,
    SetFloat16,
    SetFloat32,
    SetFloat64,
    SetBigInt64,
    SetBigUint64,
    TypedArray,
    Uint8Array,
    TypedBuffer,
    TypedLength,
    TypedByteLength,
    TypedOffset,
    TypedSubarray,
    TypedSet,
    TypedCopyWithin,
    TypedIndexOf,
    TypedLastIndexOf,
    FromBase64,
    FromHex,
    SetFromBase64,
    SetFromHex,
    ToBase64,
    ToHex,
    ArrayKeys, ArrayEntries, ArrayValues, ArrayNext, TypedKeys, TypedEntries, TypedValues, TypedTag,
    StringIterator, StringNext, IteratorSelf, IteratorDispose, ArraySpecies, HasInstance,
    Symbol,
    SymbolFor,
    SymbolKeyFor,
    SymbolValue,
    SymbolDescription,
    SymbolToString,
    SymbolPrimitive,
    Iterator, IteratorConstructor, IteratorTag, SetIteratorConstructor, SetIteratorTag,
    IteratorToArray, IteratorReduce, IteratorSome, IteratorEvery, IteratorFind, IteratorForEach,
    IteratorFrom, WrappedNext, WrappedReturn,
    IteratorDrop, IteratorFilter, IteratorFlatMap, IteratorMap, IteratorTake,
    IteratorConcat, HelperNext, HelperReturn,
    Unavailable,
}

mod binary;
pub use binary::binary_constructor;
mod globals;
pub use globals::install_global;
mod scalar;
mod symbols;
mod tables;
pub use scalar::scalar_prototype;
pub use symbols::{adapter_prototype, expose_symbols, iterator_family, iterator_prototype};

const METHOD: Attributes = Attributes {
    writable: true,
    enumerable: false,
    configurable: true,
};
const INFO: Attributes = Attributes {
    writable: false,
    ..METHOD
};
const FIXED: Attributes = Attributes {
    configurable: false,
    ..INFO
};

fn text(s: &str) -> Result<Vec<u16>, StorageError> {
    let mut v = Vec::new();
    v.try_reserve_exact(s.len())
        .map_err(|_| StorageError::Allocation)?;
    v.extend(s.encode_utf16());
    Ok(v)
}
fn put(
    heap: &mut Heap,
    owner: Handle,
    name: &str,
    value: PropertyValue,
    attributes: Attributes,
) -> Result<(), StorageError> {
    if heap.define(owner, text(name)?, Data { value, attributes }, |_, _| false)? {
        Ok(())
    } else {
        Err(StorageError::Kind)
    }
}
fn declare(
    heap: &mut Heap,
    owner: Handle,
    name: &str,
    arity: u8,
    method: Method,
) -> Result<(), StorageError> {
    heap.defer_builtin(
        owner,
        text(name)?,
        NonZeroU16::new(method as u16).expect("method identity"),
        arity,
    )
}
fn function(
    heap: &mut Heap,
    owner: Handle,
    name: &str,
    arity: u8,
    method: Method,
) -> Result<Handle, StorageError> {
    let h = callable(heap, name, arity, method)?;
    put(heap, owner, name, Value::Object(h), METHOD)?;
    Ok(h)
}

fn callable(
    heap: &mut Heap,
    name: &str,
    arity: u8,
    method: Method,
) -> Result<Handle, StorageError> {
    let h = heap.builtin(NonZeroU16::new(method as u16).expect("method identity"))?;
    put(heap, h, "length", Value::Number(arity.into()), INFO)?;
    let id = heap.insert(text(name)?)?;
    put(
        heap,
        h,
        "name",
        Value::String(PayloadKey::Dynamic(id)),
        INFO,
    )?;
    Ok(h)
}

const ERRORS: [(&str, Method); 7] = [
    ("Error", Method::Error),
    ("TypeError", Method::TypeError),
    ("RangeError", Method::RangeError),
    ("ReferenceError", Method::ReferenceError),
    ("SyntaxError", Method::SyntaxError),
    ("URIError", Method::URIError),
    ("EvalError", Method::EvalError),
];

/// Error construction uses the original prototype even when a global was overwritten.
pub fn error(
    heap: &mut Heap,
    kind: Method,
    message: Option<PropertyValue>,
) -> Result<Handle, StorageError> {
    install(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let name = ERRORS
        .iter()
        .find(|(_, k)| *k == kind)
        .ok_or(StorageError::Kind)?
        .0;
    let Value::Object(proto) = heap
        .own(registry, &text(name)?)?
        .ok_or(StorageError::Kind)?
        .value
    else {
        return Err(StorageError::Kind);
    };
    let h = heap.error_object(NonZeroU16::new(kind as u16).ok_or(StorageError::Kind)?)?;
    heap.set_prototype(h, Prototype::Link(proto))?;
    if let Some(value) = message {
        put(heap, h, "message", value, METHOD)?;
    }
    Ok(h)
}

/// Publish all roots together. A failed transaction leaves only
/// unrooted allocations and cannot expose a partial standard library.
pub fn install(heap: &mut Heap) -> Result<(), StorageError> {
    if heap.realm().is_some() {
        return Ok(());
    }
    let bindings = heap.object()?;
    let object = heap.object()?;
    let array = heap.array()?;
    heap.set_prototype(bindings, Prototype::Null)?;
    heap.set_prototype(object, Prototype::Null)?;
    heap.set_prototype(array, Prototype::Link(object))?;
    let ctor = function(heap, bindings, "Function", 1, Method::Function)?;
    let proto = heap.builtin(NonZeroU16::new(Method::FunctionPrototype as u16).expect("method"))?;
    heap.set_prototype(proto, Prototype::Link(object))?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    put(heap, proto, "name", Value::String(PayloadKey::Empty), INFO)?;
    put(heap, proto, "length", Value::Number(0.0), INFO)?;
    for key in ["caller", "arguments"] {
        if !heap.restrict(proto, text(key)?, true)? {
            return Err(StorageError::Kind);
        }
    }
    let obj = function(heap, bindings, "Object", 1, Method::Object)?;
    let arr = function(heap, bindings, "Array", 1, Method::Array)?;
    for (ctor, proto) in [(obj, object), (arr, array)] {
        put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
        put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    }
    heap.defer_methods(obj, &tables::OBJECT)?;
    heap.defer_methods(object, &tables::OBJECT_PROTOTYPE)?;
    heap.defer_methods(proto, &tables::FUNCTION_PROTOTYPE)?;
    heap.defer_methods(arr, &tables::ARRAY)?;
    heap.defer_methods(array, &tables::ARRAY_PROTOTYPE)?;
    let get = callable(heap, "get __proto__", 0, Method::GetParent)?;
    let set = callable(heap, "set __proto__", 1, Method::SetParent)?;
    if !heap.define_accessor(object, text("__proto__")?, Some(get), Some(set), INFO)? {
        return Err(StorageError::Kind);
    }
    heap.defer_methods(object, &tables::OBJECT_LEGACY)?;
    let ctor = function(heap, bindings, "String", 1, Method::String)?;
    let string = heap.string_object(None, object)?;
    put(heap, ctor, "prototype", Value::Object(string), FIXED)?;
    put(heap, string, "constructor", Value::Object(ctor), METHOD)?;
    heap.defer_methods(ctor, &tables::STRING)?;
    heap.defer_methods(string, &tables::STRING_PROTOTYPE)?;
    for (name, alias, method) in [
        ("trimStart", "trimLeft", Method::TrimStart),
        ("trimEnd", "trimRight", Method::TrimEnd),
    ] {
        let f = function(heap, string, name, 0, method)?;
        put(heap, string, alias, Value::Object(f), METHOD)?;
    }
    let json = heap.namespace(ruvex_heap::Namespace::Json)?;
    put(heap, bindings, "JSON", Value::Object(json), METHOD)?;
    heap.defer_methods(json, &tables::JSON)?;
    let registry = heap.object()?;
    heap.set_prototype(registry, Prototype::Null)?;
    let mut base = None;
    for (name, method) in ERRORS {
        let ctor = function(heap, bindings, name, 1, method)?;
        let proto = heap.object()?;
        if let Some((parent, constructor)) = base {
            heap.set_prototype(proto, Prototype::Link(parent))?;
            heap.set_prototype(ctor, Prototype::Link(constructor))?;
        } else {
            heap.set_prototype(proto, Prototype::Link(object))?;
            declare(heap, ctor, "isError", 1, Method::IsError)?;
            declare(heap, proto, "toString", 0, Method::Unavailable)?;
            base = Some((proto, ctor));
        }
        let label = heap.insert(text(name)?)?;
        put(
            heap,
            proto,
            "name",
            Value::String(PayloadKey::Dynamic(label)),
            METHOD,
        )?;
        put(
            heap,
            proto,
            "message",
            Value::String(PayloadKey::Empty),
            METHOD,
        )?;
        put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
        put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
        put(heap, registry, name, Value::Object(proto), FIXED)?;
    }
    // The same non-extensible thrower is exposed by every restricted
    // accessor in this realm, including strict arguments objects.
    let thrower = heap.builtin(NonZeroU16::new(Method::ThrowTypeError as u16).expect("thrower"))?;
    put(heap, thrower, "length", Value::Number(0.), FIXED)?;
    put(
        heap,
        thrower,
        "name",
        Value::String(PayloadKey::Empty),
        FIXED,
    )?;
    heap.prevent_extensions(thrower)?;
    symbols::retain_defaults(heap, registry, arr, json)?;
    heap.install_realm(Realm {
        thrower,
        bindings,
        registry,
        object,
        array,
        string,
        function: proto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn method_ids_are_dense_and_checked() {
        for (i, &method) in Method::ALL.iter().enumerate() {
            let id = NonZeroU16::new(method as u16).unwrap();
            assert_eq!(usize::from(id.get()), i + 1);
            assert_eq!(Method::resolve(id), Some(method));
        }
        let past = NonZeroU16::new(Method::ALL.len() as u16 + 1).unwrap();
        assert_eq!(Method::resolve(past), None);
        assert_eq!(Method::resolve(NonZeroU16::MAX), None);
    }

    #[test]
    fn publication_is_atomic_and_roots_survive_rebinding() {
        let mut small = Heap::new(1024);
        assert_eq!(install(&mut small), Err(StorageError::Limit));
        assert!(small.realm().is_none());
        assert_eq!(small.collect(&[]).unwrap().live_entries, 0);
        let mut heap = Heap::new(1 << 18);
        let a = heap.array().unwrap();
        install(&mut heap).unwrap();
        let r = heap.realm().unwrap();
        let n = heap.used();
        install(&mut heap).unwrap();
        assert_eq!(heap.used(), n);
        assert_eq!(heap.prototype(a).unwrap(), Prototype::Link(r.array));
        assert!(!heap.set_prototype(r.array, Prototype::Link(a)).unwrap());
        assert!(!heap.set_prototype(r.object, Prototype::Link(a)).unwrap());
        assert!(heap.delete(r.bindings, &text("Array").unwrap()).unwrap());
        heap.collect(&[a]).unwrap();
        let ctor = heap
            .own(r.array, &text("constructor").unwrap())
            .unwrap()
            .unwrap();
        let Value::Object(h) = ctor.value else {
            panic!()
        };
        assert_eq!(
            Method::resolve(heap.native(h).unwrap().unwrap()),
            Some(Method::Array)
        );
        assert!(!ctor.attributes.enumerable);
    }
}
