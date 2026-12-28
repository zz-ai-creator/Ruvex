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
    ArrayFrom,
    ArrayFromAsync,
    ArrayResume,
    ArrayReject,
    ArrayOf,
    IsError,
    Function, AsyncFunctionCtor, GeneratorFunctionCtor, AsyncGeneratorFunctionCtor,
    FunctionPrototype,
    FunctionText,
    Call,
    Apply,
    Proxy,
    ProxyRevocable,
    Revoke,
    ProxyCopy,
    ProxyField,
    ProxyNextKey,
    GlobalRead, GlobalProbe, GlobalMissing, GlobalWrite, GlobalStrictWrite,
    ProxyStrictSet,
    ProxyStrictDelete,
    ProxyCallable,
    ProxyConstructor,
    ReflectApply,
    ReflectConstruct,
    ReflectDefineProperty,
    ReflectDeleteProperty,
    ReflectGet,
    ReflectGetOwnPropertyDescriptor,
    ReflectGetPrototypeOf,
    ReflectHas,
    ReflectIsExtensible,
    ReflectOwnKeys,
    ReflectPreventExtensions,
    ReflectSet,
    ReflectSetPrototypeOf,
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
    ArrayAt,
    ArrayFlat,
    ArrayFlatMap,
    ArraySort,
    ArrayToSorted,
    ArrayWith,
    ArrayToReversed,
    ArrayToSpliced,
    ArraySlice,
    ArraySplice,
    ArrayShift,
    ArrayUnshift,
    ArrayFill,
    ArrayCopyWithin,
    ArrayReverse,
    ArrayConcat,
    ArrayIndexOf,
    ArrayLastIndexOf,
    ArrayIncludes,
    ArrayMap,
    ArrayFilter,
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
    DefineGetter, DefineSetter, LookupGetter, LookupSetter,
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
    ParseJson,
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
    NumberToString, NumberFixed, NumberPrecision, NumberExponential,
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
    ToWellFormed, UpperCase, LowerCase, LocaleLower, LocaleUpper, Normalize, LocaleCompare,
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
    GlobalNaN, ParseInt, ParseFloat,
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
    AtomicAdd, AtomicSub, AtomicAnd, AtomicOr, AtomicXor, AtomicExchange, AtomicCompareExchange, AtomicLoad, AtomicStore, AtomicIsLockFree, AtomicPause, AtomicNotify, AtomicWait, AtomicWaitAsync,
    SharedArrayBuffer, SharedLength, SharedMaximum, SharedGrowable, SharedGrow, SharedSlice,
    ArrayBuffer,
    BufferIsView,
    BufferLength,
    BufferMaximum,
    BufferResizable,
    BufferDetached,
    BufferImmutable,
    BufferResize,
    BufferSlice,
    BufferSliceImmutable,
    BufferTransfer,
    BufferTransferImmutable,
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
    StringIterator, StringNext, IteratorSelf, IteratorDispose, AsyncDispose, AsyncDisposeCall, AsyncDisposeDone, ArraySpecies, HasInstance,
    Symbol,
    SymbolFor,
    SymbolKeyFor,
    SymbolValue,
    SymbolDescription,
    SymbolToString,
    SymbolPrimitive,
    AsyncEntry, AsyncNext, AsyncThrow, SyncContinuation, SyncRejected, SyncDone, SyncValue,
    Eval, RunScript, AggregateError, PromiseErrorList, PromiseAll, PromiseAny, PromiseAllSettled, PromiseRace, PromiseAllOk, PromiseAnyErr, PromiseSettledOk, PromiseSettledErr,
    ModuleAwait,ModuleJoin,ImportCall,ImportResolve,PromiseFinally, PromiseFinallyOk, PromiseFinallyErr, PromiseValue, PromiseThrow, PromiseTry, PromiseJob, PromiseThen, PromiseCatch, PromiseCtor, PromiseResolve, PromiseReject, PromiseWithResolvers, PromiseExecutor, PromiseFulfillFn, PromiseRejectFn,
    RegistryCtor, RegistryRegister, RegistryUnregister, WeakRefCtor, WeakRefDeref,
    WeakMapCtor, WeakMapSet, WeakMapGet, WeakMapDelete, WeakMapHas, WeakMapGetOrInsert, WeakMapGetOrInsertComputed,
    WeakSetCtor, WeakSetAdd, WeakSetDelete, WeakSetHas,
    MapGroupBy, MapGetOrInsert, MapGetOrInsertComputed,
    SetUnion, SetIntersection, SetDifference, SetSymmetricDifference, SetIsDisjointFrom, SetIsSubsetOf, SetIsSupersetOf,
    MapCtor, MapSize, MapClear, MapDelete, MapForEach, MapHas, MapGet, MapSet, MapKeys, MapValues, MapEntries, MapNext,
    SetCtor, SetSize, SetClear, SetDelete, SetForEach, SetHas, SetAdd, SetValues, SetEntries, SetNext,
    Iterator, IteratorConstructor, IteratorTag, SetIteratorConstructor, SetIteratorTag,
    IteratorToArray, IteratorReduce, IteratorIncludes, IteratorSome, IteratorEvery, IteratorFind, IteratorForEach,
    IteratorFrom, WrappedNext, WrappedReturn,
    IteratorChunks, IteratorWindows, IteratorDrop, IteratorFilter, IteratorFlatMap, IteratorMap, IteratorTake,
    IteratorConcat, HelperNext, HelperReturn,
    GeneratorNext, GeneratorReturn, GeneratorThrow, GenerateNext, GenerateReturn, GenerateThrow, GenerateOk, GenerateErr, GenerateReturnOk, GenerateReturnErr,
    IteratorZip, IteratorZipKeyed,
    ObjectValues, ObjectEntries, ObjectFromEntries, ObjectAssign, ObjectGroupBy,
    ObjectLocale,
    NumberLocale,
    ArrayLocale,
    TypedLocale,
    TypedFrom,
    TypedOf,
    TypedFill,
    TypedForEach, TypedEvery, TypedSome, TypedFind, TypedFindIndex, TypedFindLast, TypedFindLastIndex, TypedReduce, TypedReduceRight, TypedAt, TypedIncludes, TypedJoin, TypedMap, TypedFilter, TypedSlice, TypedWith, TypedToReversed, TypedReverse, TypedSort, TypedToSorted,
    Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array,
    RegExpHasIndices, RegExpGlobal, RegExpIgnoreCase, RegExpMultiline, RegExpDotAll, RegExpUnicode, RegExpUnicodeSets, RegExpSticky,
    RegExpText, RegExpSource, RegExpFlags, RegExpTest,
    Instant, InstantMs, InstantNs, InstantFrom, InstantCompare, InstantEquals, InstantRound, InstantSince, InstantUntil,
    InstantZone,CivilZone, ZonedDateTime, ZoneCalendarId, ZoneEra, ZoneEraYear, ZoneYear, ZoneMonth, ZoneMonthCode, ZoneDay, ZoneDayOfWeek, ZoneDayOfYear, ZoneWeekOfYear, ZoneYearOfWeek, ZoneDaysInWeek, ZoneDaysInMonth, ZoneDaysInYear, ZoneMonthsInYear, ZoneInLeapYear, ZoneHour, ZoneMinute, ZoneSecond, ZoneMillisecond, ZoneMicrosecond, ZoneNanosecond, ZoneTimeZoneId, ZoneOffset, ZoneOffsetNanoseconds, ZoneEpochMilliseconds, ZoneEpochNanoseconds, ZoneHoursInDay, ZoneToPlainDate, ZoneToPlainTime, ZoneToPlainDateTime, ZoneToInstant, ZoneWithTimeZone, ZoneWithCalendar, ZoneToString, ZoneToJSON, ZoneToLocaleString, ZoneFrom, ZoneCompare, ZoneEquals, ZoneAdd, ZoneSubtract, ZoneWithPlainTime, ZoneUntil, ZoneSince, ZoneRound, ZoneWith, ZoneTransition, ZoneValueOf, ZoneStartOfDay,
    PlainYearMonth, YmCalendarId, YmEra, YmEraYear, YmYear, YmMonth, YmMonthCode, YmDaysInMonth, YmDaysInYear, YmMonthsInYear, YmInLeapYear, YmFrom, YmWith, YmAdd, YmSubtract, YmUntil, YmSince, YmEquals, YmToString, YmToJSON, YmToLocaleString, YmValueOf, YmToPlainDate, YmCompare,
    PlainMonthDay, MdCalendarId, MdMonthCode, MdDay, MdFrom, MdWith, MdEquals, MdToString, MdToJSON, MdToLocaleString, MdValueOf, MdToPlainDate,
    PlainToYearMonth, PlainToMonthDay, PlainZone, PlainCombine, PlainDateTime, CivilCalendarId, CivilEra, CivilEraYear, CivilYear, CivilMonth, CivilMonthCode, CivilDay, CivilDayOfWeek, CivilDayOfYear, CivilWeekOfYear, CivilYearOfWeek, CivilDaysInWeek, CivilDaysInMonth, CivilDaysInYear, CivilMonthsInYear, CivilInLeapYear, CivilHour, CivilMinute, CivilSecond, CivilMillisecond, CivilMicrosecond, CivilNanosecond, CivilFrom, CivilCompare, CivilWithCalendar, CivilWithPlainTime, CivilAdd, CivilSubtract, CivilRound, CivilWith, CivilUntil, CivilSince, CivilEquals, CivilToString, CivilToLocaleString, CivilToJSON, CivilValueOf, CivilToPlainDate, CivilToPlainTime,
    PlainTime, ClockFrom, ClockCompare, ClockHour, ClockMinute, ClockSecond, ClockMillisecond, ClockMicrosecond, ClockNanosecond, ClockWith, ClockAdd, ClockSubtract, ClockUntil, ClockSince, ClockRound, ClockEquals, ClockToString, ClockToLocaleString, ClockToJSON, ClockValueOf,
    PlainDate, PlainFrom, PlainCompare, PlainCalendarId, PlainEra, PlainEraYear, PlainYear, PlainMonth, PlainMonthCode, PlainDay, PlainDayOfWeek, PlainDayOfYear, PlainWeekOfYear, PlainYearOfWeek, PlainDaysInWeek, PlainDaysInMonth, PlainDaysInYear, PlainMonthsInYear, PlainInLeapYear, PlainWithCalendar, PlainWith, PlainEquals, PlainAdd, PlainSubtract, PlainUntil, PlainSince, PlainToString, PlainToJSON, PlainToLocaleString, PlainValueOf,
    Duration, DurationFrom, DurationRound, DurationTotal, DurationWith, DurationAdd, DurationSubtract, DurationCompare, DurationLocale, InstantLocale, DurationNegated, DurationAbs, DurationValue, DurationString, DurationJSON, DurationYears, DurationMonths, DurationWeeks, DurationDays, DurationHours, DurationMinutes, DurationSeconds, DurationMilliseconds, DurationMicroseconds, DurationNanoseconds, DurationSign, DurationBlank,
     InstantAdd, InstantSubtract, NowInstant, NowZoneId, NowDate, NowTime, NowDateTime, NowZoned, InstantGetMs, InstantGetNs, InstantString, InstantJSON, InstantValue, DateInstant,
    DatePrimitive, DateToJSON, DateLocale, DateLocaleDate, DateLocaleTime, Date,DateNow,DateUTC,DateParse,DateValueOf,DateGetTime,DateGetTimezoneOffset,DateToISOString,DateToString,DateToDateString,DateToTimeString,DateToUTCString,DateSetTime,DateGetFullYear,DateSetFullYear,DateGetUTCFullYear,DateSetUTCFullYear,DateGetMonth,DateSetMonth,DateGetUTCMonth,DateSetUTCMonth,DateGetDate,DateSetDate,DateGetUTCDate,DateSetUTCDate,DateGetHours,DateSetHours,DateGetUTCHours,DateSetUTCHours,DateGetMinutes,DateSetMinutes,DateGetUTCMinutes,DateSetUTCMinutes,DateGetSeconds,DateSetSeconds,DateGetUTCSeconds,DateSetUTCSeconds,DateGetMilliseconds,DateSetMilliseconds,DateGetUTCMilliseconds,DateSetUTCMilliseconds,DateGetDay,DateGetUTCDay,
    RegExp,
    RegExpInput, RegExpSetInput, RegExpLastMatch, RegExpLastParen, RegExpLeft, RegExpRight, RegExpCapture,
    RegExpEscape,
    RegExpExec, StringMatch, RegExpMatch, StringSearch, StringReplace, StringReplaceAll, RegExpSearch, RegExpReplace, RegExpSplit, RegExpMatchAll, RegExpNext, StringMatchAll,
    AsyncDisposableStack, AsyncStackUse, AsyncStackAdopt, AsyncStackDefer, AsyncStackDispose, AsyncStackDisposed, AsyncStackMove, StackFulfilled, StackRejected,
    DisposableStack, StackUse, StackAdopt, StackDefer, StackDispose, StackDisposed, StackMove,
    RegisterResource, ReleaseResource, AwaitResource, GetCanonicalLocales, NumberFormatCtor, DateTimeCtor, DateTimeSupported, DateTimeGetter, DateTimeValue, DateTimeParts, DateTimeRange, DateTimeRangeParts, DateTimeResolved, SegmenterCtor, SegmenterSupported, SegmenterResolved, SegmentText, SegmentContaining, SegmentIterate, SegmentNext, DisplayNamesCtor, DisplayNamesSupported, DisplayNamesResolved, DisplayNamesOf, RelativeCtor, RelativeSupported, RelativeResolved, RelativeValue, RelativeParts, ListFormatCtor, ListSupported, ListResolved, ListFormatValue, ListParts, DurationFormatCtor, DurationSupported, DurationResolved, DurationFormatValue, DurationParts, PluralCtor, PluralSupported, PluralResolved, PluralSelect, PluralRange, CollatorCtor, NumberSupported, CollatorSupported, NumberResolved, CollatorResolved, CollatorGetter, CollatorCompare, NumberGetter, NumberFormatValue, NumberParts, NumberRange, NumberRangeParts, LocaleCtor, LocaleCollations, LocaleNumbers, LocaleZones, LocaleCalendars, LocaleHourCycles, LocaleWeekInfo, LocaleTextInfo, LocaleMaximize, LocaleMinimize, LocaleToString, LocaleBaseName, LocaleLanguage, LocaleScript, LocaleRegion, LocaleVariants, LocaleFirstDay, LocaleCalendar, LocaleCollation, LocaleHourCycle, LocaleCaseFirst, LocaleNumeric, LocaleNumberingSystem,
    EncodeUri, EncodeComponent, DecodeUri, DecodeComponent, Escape, Unescape,
    ErrorDisplay,
    SuppressedError,
    HtmlAnchor, HtmlBig, HtmlBlink, HtmlBold, HtmlFontcolor, HtmlFontsize, HtmlFixed, HtmlItalics, HtmlLink, HtmlSmall, HtmlStrike, HtmlSub, HtmlSup,
    DateGetYear, DateSetYear,
    RegExpCompile, SupportedValuesOf,
}

mod binary;
pub use binary::binary_constructor;
mod globals;
mod temporal;
pub use globals::install_global;
pub use temporal::{
    duration_prototype, instant_prototype, month_day_prototype, plain_date_prototype,
    plain_date_time_prototype, plain_time_prototype, year_month_prototype,
    zoned_date_time_prototype,
};
mod scalar;
mod symbols;
mod tables;
pub use scalar::scalar_prototype;
pub use symbols::{
    adapter_prototype, async_prototype, collection_family, collection_iterator, disposable_family,
    expose_symbols, generator_family, iterator_family, iterator_prototype, promise_callback,
    promise_family, reference_family, regexp_iterator_prototype, species_key, weak_family,
};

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
/// The two public properties can be replaced independently. Neither is
/// authoritative for the original function when the other is installed.
fn parser(heap: &mut Heap, owner: Handle, method: Method) -> Result<(), StorageError> {
    let (name, arity) = if method == Method::ParseInt {
        ("parseInt", 2)
    } else {
        ("parseFloat", 1)
    };
    let fun = heap.shared_builtin(
        &text(name)?,
        NonZeroU16::new(method as u16).ok_or(StorageError::Kind)?,
        arity,
    )?;
    put(heap, owner, name, Value::Object(fun), METHOD)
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
    heap.named_builtin(
        NonZeroU16::new(method as u16).expect("method identity"),
        text(name)?,
        arity,
    )
}

/// Private per-realm entry points cannot be replaced by assigning to Reflect.
pub fn internal_method(heap: &mut Heap, method: Method) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let key = [0, method as u16];
    if let Some(d) = heap.own(registry, &key)? {
        let Value::Object(h) = d.value else {
            return Err(StorageError::Kind);
        };
        return Ok(h);
    }
    let h = heap.builtin(NonZeroU16::new(method as u16).ok_or(StorageError::Kind)?)?;
    let mut k = heap.buffer(2)?;
    k.extend(key);
    heap.define_initial(registry, k, Data::ordinary(Value::Object(h)))?;
    Ok(h)
}

pub fn proxy_revoker(heap: &mut Heap, proxy: Handle) -> Result<Handle, StorageError> {
    let h = callable(heap, "", 0, Method::Revoke)?;
    heap.attach_revoker(h, proxy)?;
    Ok(h)
}

const ERRORS: [(&str, Method); 9] = [
    ("Error", Method::Error),
    ("TypeError", Method::TypeError),
    ("RangeError", Method::RangeError),
    ("ReferenceError", Method::ReferenceError),
    ("SyntaxError", Method::SyntaxError),
    ("URIError", Method::URIError),
    ("EvalError", Method::EvalError),
    ("AggregateError", Method::AggregateError),
    ("SuppressedError", Method::SuppressedError),
];

pub fn error_name(kind: Method) -> Option<&'static str> {
    ERRORS
        .iter()
        .find(|(_, k)| *k == kind)
        .map(|(name, _)| *name)
}

/// Error construction uses the original prototype even when a global was overwritten.
pub fn error(
    heap: &mut Heap,
    kind: Method,
    message: Option<PropertyValue>,
) -> Result<Handle, StorageError> {
    install(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let name = error_name(kind).ok_or(StorageError::Kind)?;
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
    let function_constructor = ctor;
    let proto = heap.builtin(NonZeroU16::new(Method::FunctionPrototype as u16).expect("method"))?;
    heap.set_prototype(proto, Prototype::Link(object))?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "length", Value::Number(0.0), INFO)?;
    put(heap, proto, "name", Value::String(PayloadKey::Empty), INFO)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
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
    let regexp = heap.object()?;
    heap.set_prototype(regexp, Prototype::Link(object))?;
    put(heap, registry, "RegExp", Value::Object(regexp), METHOD)?;
    declare(heap, regexp, "compile", 2, Method::RegExpCompile)?;
    declare(heap, regexp, "toString", 0, Method::RegExpText)?;
    for (name, display, op) in [
        ("hasIndices", "get hasIndices", Method::RegExpHasIndices),
        ("global", "get global", Method::RegExpGlobal),
        ("ignoreCase", "get ignoreCase", Method::RegExpIgnoreCase),
        ("multiline", "get multiline", Method::RegExpMultiline),
        ("dotAll", "get dotAll", Method::RegExpDotAll),
        ("unicode", "get unicode", Method::RegExpUnicode),
        ("unicodeSets", "get unicodeSets", Method::RegExpUnicodeSets),
        ("sticky", "get sticky", Method::RegExpSticky),
        ("source", "get source", Method::RegExpSource),
        ("flags", "get flags", Method::RegExpFlags),
    ] {
        let getter = callable(heap, display, 0, op)?;
        if !heap.define_accessor(regexp, text(name)?, Some(getter), None, INFO)? {
            return Err(StorageError::Kind);
        }
    }
    declare(heap, regexp, "test", 1, Method::RegExpTest)?;
    declare(heap, regexp, "exec", 1, Method::RegExpExec)?;
    let mut base = None;
    for (name, method) in ERRORS {
        let ctor = function(
            heap,
            bindings,
            name,
            if method == Method::SuppressedError {
                3
            } else if method == Method::AggregateError {
                2
            } else {
                1
            },
            method,
        )?;
        let display = if base.is_none() {
            NonZeroU16::new(Method::ErrorDisplay as u16)
        } else {
            None
        };
        let proto = heap.error_prototype(ctor, display)?;
        if let Some((parent, constructor)) = base {
            heap.set_prototype(proto, Prototype::Link(parent))?;
            heap.set_prototype(ctor, Prototype::Link(constructor))?;
        } else {
            heap.set_prototype(proto, Prototype::Link(object))?;
            declare(heap, ctor, "isError", 1, Method::IsError)?;
            base = Some((proto, ctor));
        }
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
        function_constructor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn borrowed_binding_identity_matches_realm_snapshots() {
        let mut heap = Heap::new(4 << 20);
        let early = heap.object().unwrap();
        assert!(heap.shares_current_bindings(early).unwrap());
        install(&mut heap).unwrap();
        let main = heap.realm().unwrap();
        let a = heap.create_realm(install).unwrap();
        let b = heap.create_realm(install).unwrap();
        for active in [a.object, b.object, main.object] {
            heap.enter_realm_of(active).unwrap();
            for target in [early, main.object, a.bindings, b.function] {
                assert_eq!(
                    heap.shares_current_bindings(target).unwrap(),
                    heap.realm_of(target).unwrap().map(|r| r.bindings)
                        == heap.realm().map(|r| r.bindings)
                );
            }
        }
    }

    #[test]
    fn independent_realms_keep_intrinsics_across_collection() {
        let mut heap = Heap::new(4 << 20);
        let early = heap.object().unwrap();
        install(&mut heap).unwrap();
        let main = heap.realm().unwrap();
        let a = heap.create_realm(install).unwrap();
        let b = heap.create_realm(install).unwrap();
        assert_ne!(main.object, a.object);
        assert_ne!(b.function, a.function);
        assert_eq!(heap.realm().unwrap().bindings, main.bindings);
        let symbol = text("Symbol").unwrap();
        let iterator = text("iterator").unwrap();
        install_global(&mut heap, &symbol).unwrap();
        let shared = heap.well_known(&iterator).unwrap().unwrap();
        let previous = heap.enter_realm_of(a.object).unwrap();
        let array = heap.array().unwrap();
        install_global(&mut heap, &symbol).unwrap();
        assert_eq!(heap.well_known(&iterator).unwrap(), Some(shared));
        assert_eq!(heap.prototype(early).unwrap(), Prototype::Link(main.object));
        let scalar = scalar_prototype(&mut heap, ruvex_heap::Scalar::Number(0.)).unwrap();
        heap.enter_realm_of(b.object).unwrap();
        heap.collect(&[early, array]).unwrap();
        assert_eq!(heap.prototype(array).unwrap(), Prototype::Link(a.array));
        assert!(
            !heap
                .set_prototype(a.object, Prototype::Link(b.object))
                .unwrap()
        );
        let data = heap
            .observed_member(a.array, &text("push").unwrap())
            .unwrap()
            .unwrap();
        let ruvex_heap::Member::Value(Value::Object(push)) = data.value else {
            panic!()
        };
        assert_eq!(heap.prototype(push).unwrap(), Prototype::Link(a.function));
        assert_eq!(heap.realm().unwrap().object, b.object);
        assert_ne!(
            scalar_prototype(&mut heap, ruvex_heap::Scalar::Number(0.)).unwrap(),
            scalar
        );
        heap.enter_realm_of(a.object).unwrap();
        assert_eq!(
            scalar_prototype(&mut heap, ruvex_heap::Scalar::Number(0.)).unwrap(),
            scalar
        );
        heap.enter_realm_of(previous).unwrap();
        assert_eq!(heap.realm().unwrap().object, main.object);
    }

    #[test]
    fn failed_realm_creation_restores_context() {
        let mut heap = Heap::new(1 << 20);
        install(&mut heap).unwrap();
        let root = heap.realm().unwrap().bindings;
        assert!(matches!(
            heap.create_realm(|h| {
                h.object()?;
                Err(StorageError::Limit)
            }),
            Err(StorageError::Limit)
        ));
        assert_eq!(heap.realm().unwrap().bindings, root);
        heap.collect(&[]).unwrap();
        assert!(heap.create_realm(install).is_ok());
    }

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

#[cfg(feature = "intl")]
pub fn install_intl(heap: &mut Heap, global: Handle) -> Result<(), StorageError> {
    install(heap)?;
    let intl = heap.object()?;
    declare(
        heap,
        intl,
        "getCanonicalLocales",
        1,
        Method::GetCanonicalLocales,
    )?;
    declare(
        heap,
        intl,
        "supportedValuesOf",
        1,
        Method::SupportedValuesOf,
    )?;
    symbols::tag(
        heap,
        heap.realm().ok_or(StorageError::Kind)?.registry,
        intl,
        "Intl",
    )?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let proto = heap.object()?;
    for (name, label, method, supported, resolved) in [
        (
            "NumberFormat",
            "Intl.NumberFormat",
            Method::NumberFormatCtor,
            Method::NumberSupported,
            Method::NumberResolved,
        ),
        (
            "DateTimeFormat",
            "Intl.DateTimeFormat",
            Method::DateTimeCtor,
            Method::DateTimeSupported,
            Method::DateTimeResolved,
        ),
        (
            "Segmenter",
            "Intl.Segmenter",
            Method::SegmenterCtor,
            Method::SegmenterSupported,
            Method::SegmenterResolved,
        ),
        (
            "DisplayNames",
            "Intl.DisplayNames",
            Method::DisplayNamesCtor,
            Method::DisplayNamesSupported,
            Method::DisplayNamesResolved,
        ),
        (
            "RelativeTimeFormat",
            "Intl.RelativeTimeFormat",
            Method::RelativeCtor,
            Method::RelativeSupported,
            Method::RelativeResolved,
        ),
        (
            "ListFormat",
            "Intl.ListFormat",
            Method::ListFormatCtor,
            Method::ListSupported,
            Method::ListResolved,
        ),
        (
            "DurationFormat",
            "Intl.DurationFormat",
            Method::DurationFormatCtor,
            Method::DurationSupported,
            Method::DurationResolved,
        ),
        (
            "PluralRules",
            "Intl.PluralRules",
            Method::PluralCtor,
            Method::PluralSupported,
            Method::PluralResolved,
        ),
        (
            "Collator",
            "Intl.Collator",
            Method::CollatorCtor,
            Method::CollatorSupported,
            Method::CollatorResolved,
        ),
    ] {
        let arity = if method == Method::DisplayNamesCtor {
            2
        } else {
            0
        };
        let constructor = function(heap, intl, name, arity, method)?;
        let prototype = heap.object()?;
        put(
            heap,
            constructor,
            "prototype",
            Value::Object(prototype),
            FIXED,
        )?;
        put(
            heap,
            prototype,
            "constructor",
            Value::Object(constructor),
            METHOD,
        )?;
        symbols::tag(heap, registry, prototype, label)?;
        if method == Method::SegmenterCtor {
            declare(heap, prototype, "segment", 1, Method::SegmentText)?;
            symbols::segments(heap, registry)?;
        } else if method == Method::DisplayNamesCtor {
            declare(heap, prototype, "of", 1, Method::DisplayNamesOf)?;
        } else if method == Method::RelativeCtor {
            declare(heap, prototype, "format", 2, Method::RelativeValue)?;
            declare(heap, prototype, "formatToParts", 2, Method::RelativeParts)?;
        } else if method == Method::ListFormatCtor {
            declare(heap, prototype, "format", 1, Method::ListFormatValue)?;
            declare(heap, prototype, "formatToParts", 1, Method::ListParts)?;
        } else if method == Method::DurationFormatCtor {
            declare(heap, prototype, "format", 1, Method::DurationFormatValue)?;
            declare(heap, prototype, "formatToParts", 1, Method::DurationParts)?;
        } else if method == Method::PluralCtor {
            declare(heap, prototype, "select", 1, Method::PluralSelect)?;
            declare(heap, prototype, "selectRange", 2, Method::PluralRange)?;
        } else {
            let (label, property, accessor, bound) = if method == Method::CollatorCtor {
                (
                    "get compare",
                    "compare",
                    Method::CollatorGetter,
                    Method::CollatorCompare,
                )
            } else if method == Method::DateTimeCtor {
                declare(heap, prototype, "formatToParts", 1, Method::DateTimeParts)?;
                declare(heap, prototype, "formatRange", 2, Method::DateTimeRange)?;
                declare(
                    heap,
                    prototype,
                    "formatRangeToParts",
                    2,
                    Method::DateTimeRangeParts,
                )?;
                (
                    "get format",
                    "format",
                    Method::DateTimeGetter,
                    Method::DateTimeValue,
                )
            } else {
                (
                    "get format",
                    "format",
                    Method::NumberGetter,
                    Method::NumberFormatValue,
                )
            };
            let getter = callable(heap, label, 0, accessor)?;
            if !heap.define_accessor(prototype, text(property)?, Some(getter), None, INFO)? {
                return Err(StorageError::Kind);
            }
            let symbol = heap.new_symbol(None)?;
            let mut key = heap.buffer(3)?;
            key.extend([0, bound as u16, 0]);
            heap.define_initial(registry, key, Data::ordinary(Value::Symbol(symbol)))?;
        }
        if method == Method::NumberFormatCtor {
            declare(heap, prototype, "formatToParts", 1, Method::NumberParts)?;
            declare(heap, prototype, "formatRange", 2, Method::NumberRange)?;
            declare(
                heap,
                prototype,
                "formatRangeToParts",
                2,
                Method::NumberRangeParts,
            )?;
        }
        declare(heap, constructor, "supportedLocalesOf", 1, supported)?;
        declare(heap, prototype, "resolvedOptions", 0, resolved)?;
        let primary = heap.primary_realm().ok_or(StorageError::Kind)?.registry;
        let brand = if registry == primary {
            Value::Symbol(heap.new_symbol(None)?)
        } else {
            heap.own(primary, &[0, method as u16, 0])?
                .ok_or(StorageError::Kind)?
                .value
        };
        if method == Method::NumberFormatCtor {
            let description = heap.insert(text("IntlLegacyConstructedSymbol")?)?;
            let legacy = Value::Symbol(heap.new_symbol(Some(description))?);
            let mut key = heap.buffer(3)?;
            key.extend([0, method as u16, 2]);
            heap.define_initial(registry, key, Data::ordinary(legacy))?;
        }
        for (index, value) in [brand, Value::Object(prototype)].into_iter().enumerate() {
            let mut key = heap.buffer(3)?;
            key.extend([0, method as u16, index as u16]);
            heap.define_initial(registry, key, Data::ordinary(value))?;
        }
    }
    let ctor = function(heap, intl, "Locale", 1, Method::LocaleCtor)?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    symbols::tag(heap, registry, proto, "Intl.Locale")?;
    declare(heap, proto, "toString", 0, Method::LocaleToString)?;
    declare(heap, proto, "getCollations", 0, Method::LocaleCollations)?;
    declare(heap, proto, "getNumberingSystems", 0, Method::LocaleNumbers)?;
    declare(heap, proto, "getTimeZones", 0, Method::LocaleZones)?;
    declare(heap, proto, "getCalendars", 0, Method::LocaleCalendars)?;
    declare(heap, proto, "getHourCycles", 0, Method::LocaleHourCycles)?;
    declare(heap, proto, "getWeekInfo", 0, Method::LocaleWeekInfo)?;
    declare(heap, proto, "getTextInfo", 0, Method::LocaleTextInfo)?;
    declare(heap, proto, "maximize", 0, Method::LocaleMaximize)?;
    declare(heap, proto, "minimize", 0, Method::LocaleMinimize)?;
    for (name, label, method) in [
        ("baseName", "get baseName", Method::LocaleBaseName),
        ("language", "get language", Method::LocaleLanguage),
        ("script", "get script", Method::LocaleScript),
        ("region", "get region", Method::LocaleRegion),
        ("variants", "get variants", Method::LocaleVariants),
        (
            "firstDayOfWeek",
            "get firstDayOfWeek",
            Method::LocaleFirstDay,
        ),
        ("calendar", "get calendar", Method::LocaleCalendar),
        ("collation", "get collation", Method::LocaleCollation),
        ("hourCycle", "get hourCycle", Method::LocaleHourCycle),
        ("caseFirst", "get caseFirst", Method::LocaleCaseFirst),
        ("numeric", "get numeric", Method::LocaleNumeric),
        (
            "numberingSystem",
            "get numberingSystem",
            Method::LocaleNumberingSystem,
        ),
    ] {
        let get = callable(heap, label, 0, method)?;
        if !heap.define_accessor(proto, text(name)?, Some(get), None, INFO)? {
            return Err(StorageError::Kind);
        }
    }
    // Locale slots share one private brand across the agent's realms.
    let primary = heap.primary_realm().ok_or(StorageError::Kind)?.registry;
    let brand = if registry == primary {
        Value::Symbol(heap.new_symbol(None)?)
    } else {
        heap.own(primary, &[0, Method::LocaleCtor as u16, 0])?
            .ok_or(StorageError::Kind)?
            .value
    };
    for (index, value) in [brand, Value::Object(proto)].into_iter().enumerate() {
        let mut key = heap.buffer(3)?;
        key.extend([0, Method::LocaleCtor as u16, index as u16]);
        heap.define_initial(registry, key, Data::ordinary(value))?;
    }
    put(heap, global, "Intl", Value::Object(intl), METHOD)
}
