//! Adapt the independent interpreter and standard library at the engine seam.
use core::ops::{Deref, DerefMut};
use ruvex_bytecode::Program;
use ruvex_heap::{PropertyKey, PropertyValue as Slot, Resize, StorageError};
use ruvex_intrinsics::{self as standard, Method};
use ruvex_value::Value;
use ruvex_vm::{
    Exception, Failure, Feature,
    services::{Invocation, Library},
};

mod array_text;
mod binary;
mod descriptor;
mod functions;
mod iterators;
mod math;
mod reflect;
mod strings;
mod symbols;
mod visit;
mod wrappers;
static LIBRARY: Library = Library {
    install: standard::install,
    install_global: standard::install_global,
    scalar_prototype: standard::scalar_prototype,
    error: |heap, kind| {
        standard::error(
            heap,
            match kind {
                Exception::TypeError => Method::TypeError,
                Exception::ReferenceError => Method::ReferenceError,
                Exception::SyntaxError => Method::SyntaxError,
                Exception::RangeError => Method::RangeError,
            },
            None,
        )
    },
    classify: |heap, h| match Method::resolve(heap.error_code(h).ok()??)? {
        Method::TypeError => Some(Exception::TypeError),
        Method::ReferenceError => Some(Exception::ReferenceError),
        Method::RangeError => Some(Exception::RangeError),
        Method::SyntaxError => Some(Exception::SyntaxError),
        _ => None,
    },
    synchronous: |code| {
        Method::resolve(code).is_some_and(|method| {
            matches!(
                method,
                Method::GetParent
                    | Method::BufferLength
                    | Method::BufferMaximum
                    | Method::BufferResizable
                    | Method::BufferDetached
                    | Method::ViewLength
                    | Method::ViewBuffer
                    | Method::ViewOffset
                    | Method::SetParent
                    | Method::ObjectValue
                    | Method::ThrowTypeError
                    | Method::FunctionPrototype
                    | Method::StringValue
                    | Method::StringToString
                    | Method::NumberValue
                    | Method::BooleanValue
                    | Method::BooleanToString
                    | Method::SymbolDescription
                    | Method::SymbolValue
                    | Method::SymbolPrimitive
                    | Method::SymbolToString
                    | Method::BigIntValue
                    | Method::BigIntLocale
                    | Method::Boolean
                    | Method::IsInteger
                    | Method::IsSafeInteger
                    | Method::IsNaN
                    | Method::IsFinite
            )
        })
    },
    step,
};
pub struct Task<'p>(ruvex_vm::Task<'p>);
impl<'p> Task<'p> {
    #[inline]
    pub fn start(p: &'p Program, frame_limit: usize) -> Result<Self, StorageError> {
        Self::with_limits(p, frame_limit, ruvex_vm::Task::DEFAULT_HEAP_LIMIT)
    }
    #[inline]
    pub fn with_limits(
        p: &'p Program,
        frame_limit: usize,
        heap_limit: usize,
    ) -> Result<Self, StorageError> {
        ruvex_vm::Task::configured(p, frame_limit, heap_limit, Some(&LIBRARY)).map(Self)
    }
}
#[cfg(feature = "host-memory")]
impl<'p> Task<'p> {
    /// Grant the listed memory operations to this task only. Compile the
    /// inputs with compile_scripts to keep unbound Script names resolvable.
    pub fn with_memory(
        program: &'p Program,
        frame_limit: usize,
        heap_limit: usize,
        namespace: &'p crate::MemoryNamespace<'p>,
    ) -> Result<Self, StorageError> {
        const _: () = assert!((Method::Unavailable as u16) < ruvex_vm::memory::FIRST_CODE);
        ruvex_vm::Task::configured_with_memory(
            program,
            frame_limit,
            heap_limit,
            &LIBRARY,
            namespace,
        )
        .map(Self)
    }
}

impl<'p> Deref for Task<'p> {
    type Target = ruvex_vm::Task<'p>;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Task<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const UNKNOWN: Failure = Failure::Unsupported(Feature::ObjectPrototype);
type Step = Result<Option<Slot>, Failure>;

fn step(c: &mut Invocation<'_>) -> Step {
    let method = Method::resolve(c.code).ok_or(UNKNOWN)?;
    let error = matches!(
        method,
        Method::Error
            | Method::RangeError
            | Method::SyntaxError
            | Method::TypeError
            | Method::ReferenceError
            | Method::EvalError
            | Method::URIError
    );
    if method == Method::Function {
        return Err(UNKNOWN);
    }
    if c.construct
        && !error
        && !matches!(
            method,
            Method::ArrayBuffer
                | Method::DataView
                | Method::Uint8Array
                | Method::Object
                | Method::Array
                | Method::Number
                | Method::Boolean
                | Method::String
        )
    {
        return Err(TYPE);
    }
    let first = c.argument(0)?;
    match method {
        Method::Iterator => Err(TYPE),
        Method::IteratorConstructor
        | Method::IteratorTag
        | Method::SetIteratorConstructor
        | Method::SetIteratorTag => iterators::accessor(c, method, first),
        Method::IteratorFrom
        | Method::WrappedNext
        | Method::WrappedReturn
        | Method::IteratorDrop
        | Method::IteratorFilter
        | Method::IteratorMap
        | Method::IteratorTake
        | Method::IteratorFlatMap
        | Method::IteratorConcat
        | Method::HelperNext
        | Method::HelperReturn => iterators::consume::adapter(c, method, first),
        Method::IteratorToArray
        | Method::IteratorReduce
        | Method::IteratorSome
        | Method::IteratorEvery
        | Method::IteratorFind
        | Method::IteratorForEach => iterators::consume::run(c, method, first),
        Method::ArrayKeys
        | Method::ArrayValues
        | Method::ArrayEntries
        | Method::StringIterator
        | Method::ArrayNext
        | Method::StringNext
        | Method::IteratorSelf
        | Method::IteratorDispose
        | Method::TypedTag
        | Method::TypedEntries
        | Method::TypedKeys
        | Method::TypedValues
        | Method::ArraySpecies => iterators::call(c, method),
        Method::HasInstance => c.ordinary_instance(first),
        Method::Function => Err(UNKNOWN),
        Method::FunctionPrototype => Ok(Some(Value::Undefined)),
        Method::Bind => functions::bind(c, first),
        Method::Call | Method::Apply => functions::forward(c, first, method == Method::Apply),
        Method::IsError => Ok(Some(Value::Boolean(
            matches!(first, Value::Object(h) if c.heap.error_code(h)?.is_some()),
        ))),
        Method::Object => match first {
            Value::Object(_) => Ok(Some(first)),
            Value::Undefined | Value::Null => Ok(Some(Value::Object(c.heap.object()?))),
            _ => wrappers::wrap(c, first),
        },
        Method::Array => array(c, first),
        Method::FromBase64
        | Method::FromHex
        | Method::ToBase64
        | Method::ToHex
        | Method::SetFromBase64
        | Method::SetFromHex => binary::codec::call(c, first, method),
        Method::ArrayBuffer
        | Method::BufferIsView
        | Method::BufferLength
        | Method::BufferMaximum
        | Method::BufferResizable
        | Method::BufferDetached
        | Method::BufferResize
        | Method::BufferSlice
        | Method::BufferTransfer
        | Method::BufferTransferFixed
        | Method::DataView
        | Method::TypedArray
        | Method::Uint8Array
        | Method::TypedBuffer
        | Method::TypedLength
        | Method::TypedByteLength
        | Method::TypedOffset
        | Method::TypedSubarray
        | Method::TypedSet
        | Method::TypedCopyWithin
        | Method::TypedIndexOf
        | Method::TypedLastIndexOf
        | Method::ViewBuffer
        | Method::ViewLength
        | Method::ViewOffset
        | Method::GetInt8
        | Method::GetUint8
        | Method::GetInt16
        | Method::GetUint16
        | Method::GetInt32
        | Method::GetUint32
        | Method::GetFloat16
        | Method::GetFloat32
        | Method::GetFloat64
        | Method::GetBigInt64
        | Method::GetBigUint64
        | Method::SetInt8
        | Method::SetUint8
        | Method::SetInt16
        | Method::SetUint16
        | Method::SetInt32
        | Method::SetUint32
        | Method::SetFloat16
        | Method::SetFloat32
        | Method::SetFloat64
        | Method::SetBigInt64
        | Method::SetBigUint64 => binary::call(c, first, method),
        Method::BigInt
        | Method::AsIntN
        | Method::AsUintN
        | Method::BigIntValue
        | Method::BigIntToString
        | Method::BigIntLocale => wrappers::bigint(c, first, method),
        Method::Number
        | Method::Boolean
        | Method::NumberValue
        | Method::NumberToString
        | Method::BooleanValue
        | Method::BooleanToString
        | Method::IsFinite
        | Method::IsNaN
        | Method::IsInteger
        | Method::IsSafeInteger => wrappers::call(c, first, method),
        Method::Symbol
        | Method::SymbolFor
        | Method::SymbolKeyFor
        | Method::SymbolValue
        | Method::SymbolPrimitive
        | Method::SymbolDescription
        | Method::SymbolToString => symbols::call(c, first, method),
        Method::String => {
            if let Value::Symbol(id) = first {
                if !c.construct {
                    return symbols::show(c, id);
                }
            }
            let value = if c.count == 0 {
                Value::String(ruvex_heap::PayloadKey::Empty)
            } else {
                let Some(v) = c.string_step(first)? else {
                    return Ok(None);
                };
                v
            };
            if c.construct {
                wrappers::wrap(c, value)
            } else {
                Ok(Some(value))
            }
        }
        Method::Stringify => stringify(c, first),
        Method::RawJson => {
            let Some(source) = c.key_step(first)? else {
                return Ok(None);
            };
            if !standard::valid_raw_json(&source) {
                return Err(Failure::Thrown(Exception::SyntaxError));
            }
            let id = ruvex_heap::PayloadKey::Dynamic(c.heap.insert(source)?);
            Ok(Some(Value::Object(c.heap.raw_json_object(id)?)))
        }
        Method::IsRawJson => Ok(Some(Value::Boolean(
            matches!(first,Value::Object(h) if c.heap.raw_json(h)?.is_some()),
        ))),
        Method::Is => Ok(Some(Value::Boolean(c.same(first, c.argument(1)?)))),
        Method::GetPrototypeOf
        | Method::SetPrototypeOf
        | Method::Create
        | Method::IsPrototypeOf
        | Method::GetParent
        | Method::SetParent => reflect::prototype(c, first, method),
        Method::ObjectValue => match c.receiver {
            Value::Null | Value::Undefined => Err(TYPE),
            Value::Object(_) => Ok(Some(c.receiver)),
            _ => wrappers::wrap(c, c.receiver),
        },
        Method::ObjectTag => reflect::tag(c),
        Method::StringRaw
        | Method::FromCharCode
        | Method::FromCodePoint
        | Method::CharAt
        | Method::At
        | Method::CharCodeAt
        | Method::CodePointAt
        | Method::Slice
        | Method::Substring
        | Method::StringValue
        | Method::Trim
        | Method::IndexOf
        | Method::LastIndexOf
        | Method::Includes
        | Method::StartsWith
        | Method::EndsWith
        | Method::IsWellFormed
        | Method::ToWellFormed
        | Method::PadStart
        | Method::PadEnd
        | Method::Repeat
        | Method::Split
        | Method::Substr
        | Method::Concat
        | Method::TrimStart
        | Method::TrimEnd
        | Method::StringToString => strings::call(c, method),
        Method::IsArray => Ok(Some(Value::Boolean(standard::is_array(c.heap, first)?))),
        Method::HasOwn | Method::Keys | Method::OwnNames | Method::OwnSymbols => {
            if matches!(first, Value::Null | Value::Undefined) {
                return Err(TYPE);
            }
            if matches!(first,Value::Object(h) if c.protected_global(h)) {
                return Err(UNKNOWN);
            }
            let n = c.string_length(first);
            if method == Method::HasOwn {
                let Some(key) = c.name_step(c.argument(1)?)? else {
                    return Ok(None);
                };
                let yes = match key {
                    PropertyKey::Text(name) => standard::has_own(c.heap, first, n, &name)?,
                    PropertyKey::Symbol(id) => {
                        matches!(first,Value::Object(h) if c.heap.symbol_member(h,id)?.is_some())
                    }
                };
                return Ok(Some(Value::Boolean(yes)));
            }
            let Some(out) = c.output else {
                c.output = Some(c.heap.array()?);
                return Ok(None);
            };
            if method == Method::OwnSymbols {
                if let Value::Object(h) = first {
                    standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
                    if let Some((key, _)) = c.heap.symbol_field(h, c.cursor)? {
                        standard::append(c.heap, out, Value::Symbol(key))?;
                        c.cursor += 1;
                        return Ok(None);
                    }
                }
                return Ok(Some(Value::Object(out)));
            }
            if standard::copy_key(c.heap, first, n, c.cursor, out, method == Method::OwnNames)? {
                c.cursor += 1;
                Ok(None)
            } else {
                Ok(Some(Value::Object(out)))
            }
        }
        Method::ArrayForEach
        | Method::ArraySome
        | Method::ArrayEvery
        | Method::ArrayFind
        | Method::ArrayFindIndex
        | Method::ArrayFindLast
        | Method::ArrayFindLastIndex
        | Method::ArrayReduce
        | Method::ArrayReduceRight => visit::call(c, first, method),
        Method::ArrayJoin => array_text::join(c, first),
        Method::ArrayToString => array_text::to_string(c),
        Method::Push | Method::Pop => mutate(c, method == Method::Push),
        Method::IsExtensible
        | Method::IsFrozen
        | Method::IsSealed
        | Method::Freeze
        | Method::Seal
        | Method::PreventExtensions => integrity(c, first, method),
        Method::DefineProperty => descriptor::define(c, first),
        Method::DefineProperties => descriptor::many(c, first),
        Method::ThrowTypeError => Err(TYPE),
        Method::HasOwnProperty | Method::Enumerable => reflect::test(c, first, method),
        Method::Descriptor => reflect::one(c, first),
        Method::Descriptors => reflect::all(c, first),
        Method::Error
        | Method::RangeError
        | Method::SyntaxError
        | Method::TypeError
        | Method::ReferenceError
        | Method::EvalError
        | Method::URIError => {
            if matches!(c.argument(1)?, Value::Object(_)) {
                return Err(UNKNOWN);
            }
            let message = match first {
                Value::Undefined => None,
                Value::String(_) => Some(first),
                _ => {
                    let key = c.property_key(first)?;
                    Some(Value::String(ruvex_heap::PayloadKey::Dynamic(
                        c.heap.insert(key)?,
                    )))
                }
            };
            Ok(Some(Value::Object(standard::error(
                c.heap, method, message,
            )?)))
        }
        Method::Random => {
            let (realm, position) = c.heap.random_position()?;
            Ok(Some(Value::Number(standard::math::random(realm, position))))
        }
        Method::SumPrecise => math::sum_precise(c, first),
        Method::Abs
        | Method::Acos
        | Method::Acosh
        | Method::Asin
        | Method::Asinh
        | Method::Atan
        | Method::Atanh
        | Method::Atan2
        | Method::Cbrt
        | Method::Cos
        | Method::Cosh
        | Method::Exp
        | Method::Expm1
        | Method::Log
        | Method::Log1p
        | Method::Log10
        | Method::Log2
        | Method::Pow
        | Method::Sin
        | Method::Sinh
        | Method::Tan
        | Method::Tanh
        | Method::Ceil
        | Method::Clz32
        | Method::Floor
        | Method::Fround
        | Method::F16round
        | Method::Hypot
        | Method::Imul
        | Method::Max
        | Method::Min
        | Method::Round
        | Method::Sign
        | Method::Sqrt
        | Method::Trunc
        | Method::GlobalFinite
        | Method::GlobalNaN => math::call(c, first, method),
        Method::Unavailable => Err(UNKNOWN),
    }
}

// Serialize primitive roots. Objects and replacers require the separate
// property walk and callback protocol. Never silently discard those effects.
fn stringify(c: &mut Invocation<'_>, first: Slot) -> Step {
    if matches!(c.argument(1)?, Value::Object(_)) || matches!(c.argument(2)?, Value::Object(_)) {
        return Err(UNKNOWN);
    }
    // The root key is the empty string. Save a hook result before any
    // wrapper conversion, which can itself suspend or invoke guest code.
    if c.cursor == 0 {
        let base = match first {
            Value::Object(h) => Some(h),
            Value::BigInt { .. } => Some(standard::scalar_prototype(
                c.heap,
                ruvex_heap::Scalar::BIGINT_ZERO,
            )?),
            _ => None,
        };
        if let Some(base) = base {
            let Some(value) = c.transform_step(
                base,
                first,
                &b"toJSON".map(u16::from),
                Value::String(ruvex_heap::PayloadKey::Empty),
            )?
            else {
                return Ok(None);
            };
            c.saved = Some(value);
        }
        c.cursor = 1;
    }
    let first = c.saved.unwrap_or(first);
    let first = if let Value::Object(h) = first {
        if let Some(raw) = c.heap.raw_json(h)? {
            return Ok(Some(raw));
        }
        let data = c.heap.scalar_data(h)?;
        if data.is_none() && c.heap.string_data(h)?.is_none() {
            return Err(UNKNOWN);
        }
        match data {
            None => {
                let Some(v) = c.string_step(first)? else {
                    return Ok(None);
                };
                v
            }
            Some(ruvex_heap::Scalar::Symbol(_)) => return Err(UNKNOWN),
            Some(ruvex_heap::Scalar::BigInt { .. }) => return Err(TYPE),
            Some(b @ ruvex_heap::Scalar::Boolean(_)) => b.value(),
            Some(ruvex_heap::Scalar::Number(_)) => {
                let Some(n) = c.number_step(first)? else {
                    return Ok(None);
                };
                Value::Number(n)
            }
        }
    } else {
        first
    };
    let units = match first {
        Value::Undefined | Value::Symbol(_) => return Ok(Some(Value::Undefined)),
        Value::BigInt { .. } => return Err(TYPE),
        Value::String(_) => standard::quote_json(
            c.string_units(first).ok_or(StorageError::Kind)?,
            c.heap.available(),
        )?,
        Value::Number(n) if !n.is_finite() => c.property_key(Value::Null)?,
        _ => c.property_key(first)?,
    };
    Ok(Some(Value::String(ruvex_heap::PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}

fn array(c: &mut Invocation<'_>, first: Slot) -> Step {
    if let Some(out) = c.output {
        if c.cursor == c.count as usize {
            return Ok(Some(Value::Object(out)));
        }
        let item = c.argument(c.cursor as u32)?;
        standard::append(c.heap, out, item)?;
        c.cursor += 1;
        return Ok(None);
    }
    let out = c.heap.array()?;
    if let (1, Value::Number(n)) = (c.count, first) {
        if (n as u32) as f64 != n {
            return Err(Failure::Thrown(Exception::RangeError));
        }
        if c.heap.resize_step(out, n as u32, true)? != Resize::Complete(true) {
            return Err(StorageError::Kind.into());
        }
        return Ok(Some(Value::Object(out)));
    }
    c.output = Some(out);
    Ok(None)
}

// Each transition owns at most one observable read, write or deletion. A
// setter advances its phase before guest entry. A getter waits for a reply.
fn mutate(c: &mut Invocation<'_>, push: bool) -> Step {
    const MAX: u64 = (1 << 53) - 1;
    if c.phase == 0 {
        if matches!(c.receiver, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        if !matches!(c.receiver, Value::Object(_)) {
            return Err(Failure::Unsupported(Feature::PrimitivePrototype));
        }
        let Some(v) = c.read(None)? else {
            return Ok(None);
        };
        let length = (c.number(v)? as u64).min(MAX);
        if push && length + u64::from(c.count) > MAX {
            return Err(TYPE);
        }
        c.length = length;
        c.phase = 1;
        return Ok(None);
    }
    if push {
        if c.cursor < c.count as usize {
            let item = c.argument(c.cursor as u32)?;
            c.write(Some(c.length), item)?;
            c.length += 1;
            c.cursor += 1;
            return Ok(None);
        }
    } else if c.phase == 1 && c.length != 0 {
        let Some(last) = c.read(Some(c.length - 1))? else {
            return Ok(None);
        };
        c.saved = Some(last);
        c.length -= 1;
        c.phase = 2;
        return Ok(None);
    } else if c.phase == 2 {
        c.delete(c.length)?;
        c.phase = 3;
        return Ok(None);
    }
    let n = Value::Number(c.length as f64);
    if c.phase != 4 {
        c.write(None, n)?;
        c.phase = 4;
        return Ok(None);
    }
    Ok(Some(if push {
        n
    } else {
        c.saved.unwrap_or(Value::Undefined)
    }))
}

/// The current heap has ordinary own keys, array length and argument mappings.
/// No guest getter runs while testing or tightening property attributes.
fn integrity(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    use Method::*;
    let test = matches!(method, IsFrozen | IsSealed);
    let Value::Object(h) = first else {
        return Ok(Some(match method {
            IsExtensible => Value::Boolean(false),
            IsFrozen | IsSealed => Value::Boolean(true),
            _ => first,
        }));
    };
    if method == IsExtensible {
        return Ok(Some(Value::Boolean(c.heap.extensible(h)?)));
    }
    if test {
        if c.heap.extensible(h)? {
            return Ok(Some(Value::Boolean(false)));
        }
        let Some(field) = c
            .heap
            .field(h, c.cursor)?
            .map(|(_, d)| d)
            .or(c.heap.symbol_after_names(h, c.cursor)?.map(|(_, d)| d))
        else {
            return Ok(Some(Value::Boolean(true)));
        };
        if field.attributes.configurable || (method == IsFrozen && field.attributes.writable) {
            return Ok(Some(Value::Boolean(false)));
        }
    } else {
        if c.protected_global(h) {
            return Err(UNKNOWN);
        }
        if c.cursor == 0 {
            if c.heap.is_indexed(h)?
                && c.heap
                    .block(c.heap.view_buffer(h)?.ok_or(TYPE)?)?
                    .ok_or(TYPE)?
                    .resizable()
            {
                return Err(TYPE);
            }
            standard::expose_symbols(c.heap, h)?;
            c.heap.prevent_extensions(h)?;
            if method != PreventExtensions && c.heap.indexed_length(h)?.is_some_and(|n| n != 0) {
                return Err(TYPE);
            }
        }
        if method == PreventExtensions || !c.heap.restrict_field(h, c.cursor, method == Freeze)? {
            return Ok(Some(first));
        }
    }
    c.cursor += 1;
    Ok(None)
}
