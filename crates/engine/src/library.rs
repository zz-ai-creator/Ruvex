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

mod array_result;
mod array_text;
mod binary;
mod date;
mod descriptor;
mod disposal;
mod enumerable;
mod errors;
mod functions;
mod instant;
mod intl;
mod iterators;
mod json_parse;
mod math;
mod numeric;
mod promise;
mod proxy;
mod reflect;
mod regexp;
mod scratch;
mod stringify;
mod strings;
mod symbols;
mod uri;
mod visit;
mod weak;
mod wrappers;
static LIBRARY: Library = Library {
    resource_namespace: promise::imports::resource_namespace,
    generator_next: core::num::NonZeroU16::new(Method::GeneratorNext as u16).unwrap(),
    array_next: core::num::NonZeroU16::new(Method::ArrayNext as u16).unwrap(),
    array_pop: core::num::NonZeroU16::new(Method::Pop as u16).unwrap(),
    number_conversion: core::num::NonZeroU16::new(Method::Number as u16).unwrap(),
    bigint_conversion: core::num::NonZeroU16::new(Method::BigInt as u16).unwrap(),
    array_push: core::num::NonZeroU16::new(Method::Push as u16).unwrap(),
    script_entry: core::num::NonZeroU16::new(Method::RunScript as u16).unwrap(),
    async_entry: core::num::NonZeroU16::new(Method::AsyncEntry as u16).unwrap(),
    module_await: |heap| {
        standard::install(heap)?;
        standard::internal_method(heap, Method::ModuleAwait)
    },
    job: |heap| standard::internal_method(heap, Method::PromiseJob),
    reflect: |heap, op| {
        use ruvex_bytecode::Op;
        standard::internal_method(
            heap,
            match op {
                Op::Get => Method::ReflectGet,
                Op::InstanceOf => Method::HasInstance,
                Op::HomePrototype => Method::ReflectGetPrototypeOf,
                Op::Spread | Op::SpreadExcept => Method::ProxyCopy,
                Op::Define => Method::ProxyField,
                Op::NextKey => Method::ProxyNextKey,
                Op::Has => Method::ReflectHas,
                Op::LoadName => Method::GlobalRead,
                Op::ProbeName => Method::GlobalProbe,
                Op::MissingName => Method::GlobalMissing,
                Op::StoreLoose => Method::GlobalWrite,
                Op::StoreName => Method::GlobalStrictWrite,
                Op::Delete | Op::StrictDelete => Method::ReflectDeleteProperty,
                Op::Set | Op::StrictSet | Op::SetSuper | Op::StrictSetSuper => Method::ReflectSet,
                _ => return Err(StorageError::Kind),
            },
        )
    },
    collection_effect: |heap, delete| {
        standard::internal_method(
            heap,
            if delete {
                Method::ProxyStrictDelete
            } else {
                Method::ProxyStrictSet
            },
        )
    },
    install: standard::install,
    async_prototype: standard::async_prototype,
    generator_family: standard::generator_family,
    array_iteration: iterators::array_iteration,
    pending_module: |heap| {
        let (_, proto) = standard::promise_family(heap)?;
        heap.promise(proto)
    },
    namespace: |heap| {
        use ruvex_heap::{Attributes, Data, Member, PayloadKey};
        standard::install(heap)?;
        let array = heap.realm().ok_or(StorageError::Kind)?.array;
        standard::expose_symbols(heap, array)?;
        let tag = heap
            .well_known(&b"toStringTag".map(u16::from))?
            .ok_or(StorageError::Kind)?;
        let h = heap.module_namespace()?;
        let mut label = heap.buffer(6)?;
        label.extend("Module".encode_utf16());
        let name = Value::String(PayloadKey::Dynamic(heap.insert(label)?));
        if !heap.define_symbol(
            h,
            tag,
            Data {
                value: Member::Value(name),
                attributes: Attributes {
                    writable: false,
                    configurable: false,
                    enumerable: false,
                },
            },
            true,
        )? {
            return Err(StorageError::Kind);
        }
        Ok(h)
    },
    register_resource: |heap| {
        standard::install(heap)?;
        let array = heap.realm().ok_or(StorageError::Kind)?.array;
        standard::expose_symbols(heap, array)?;
        standard::internal_method(heap, Method::RegisterResource)
    },
    module_join: |heap| {
        standard::install(heap)?;
        standard::internal_method(heap, Method::ModuleJoin)
    },
    import_function: |heap| {
        standard::install(heap)?;
        standard::internal_method(heap, Method::ImportCall)
    },
    sync_continuation: |heap| {
        standard::install(heap)?;
        standard::internal_method(heap, Method::SyncContinuation)
    },
    iterator_key: |heap, asynchronous| {
        standard::install(heap)?;
        let array = heap.realm().ok_or(StorageError::Kind)?.array;
        standard::expose_symbols(heap, array)?;
        if asynchronous {
            heap.well_known(&b"asyncIterator".map(u16::from))?
        } else {
            heap.well_known(&b"iterator".map(u16::from))?
        }
        .ok_or(StorageError::Kind)
    },
    realm_global: ruvex_compiler::realm_global_utf16,
    unavailable_intrinsic: |key| {
        ["Temporal", "ShadowRealm"]
            .iter()
            .any(|n| key.iter().copied().eq(n.encode_utf16()))
    },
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
    constructor: |code| Method::resolve(code).is_some_and(is_constructor),
    unary_number: |code, x, units| {
        let method = Method::resolve(code)?;
        match method {
            Method::Number => Some(Value::Number(x)),
            Method::CharCodeAt | Method::CodePointAt => {
                Some(strings::code_at(method, units?, x as i64))
            }
            _ => math::unary(method, x),
        }
    },
    read_native: |heap, code, receiver| {
        let method = Method::resolve(code)?;
        binary::is_getter(method).then(|| binary::property(heap, receiver, method))
    },
    synchronous: |code| {
        Method::resolve(code).is_some_and(|method| {
            (!cfg!(feature = "intl") && method == Method::BigIntLocale)
                || binary::is_getter(method)
                || matches!(
                    method,
                    Method::GetParent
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
    /// Retain the result of a completed task for independent read-only selection.
    pub fn into_snapshot(self) -> Result<crate::ResultSnapshot<'p>, StorageError> {
        self.0.into_snapshot()
    }

    /// Whether this task has an external locale provider configured.
    #[must_use]
    pub fn has_locale_provider(&self) -> bool {
        self.0.has_locale_provider()
    }

    /// Whether this task has an external temporal provider configured.
    #[must_use]
    pub fn has_temporal_provider(&self) -> bool {
        self.0.has_temporal_provider()
    }

    /// Select the Temporal parser before the first resume.
    #[cfg(feature = "temporal-provider")]
    pub fn enable_temporal(
        &mut self,
        provider: &'p dyn crate::TemporalProvider,
    ) -> Result<(), StorageError> {
        self.0.configure_temporal(provider)
    }
    #[cfg(feature = "intl")]
    pub fn enable_intl(
        &mut self,
        provider: &'p dyn crate::LocaleProvider,
    ) -> Result<(), StorageError> {
        self.0.configure_locales(provider, standard::install_intl)
    }

    /// Identify a native error without relying on its mutable name or constructor.
    pub fn uncaught_is_builtin_error(&self, name: &[u16]) -> bool {
        let Some(code) = self.0.uncaught_intrinsic_error(name) else {
            return false;
        };
        let Some(method) = Method::resolve(code) else {
            return false;
        };
        standard::error_name(method).is_some_and(|n| n.encode_utf16().eq(name.iter().copied()))
    }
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
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn set_agent_host(&mut self, host: &'p dyn crate::AgentHost) {
        self.configure_agent(host, |heap| {
            Ok(standard::binary_constructor(heap, Method::SharedArrayBuffer)?.1)
        });
    }
    /// Grant a shared allocation as the namespace's shared property.
    /// The wrapper and prototypes are task-local. Only bytes cross agents.
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn with_shared_memory(
        program: &'p Program,
        frame_limit: usize,
        heap_limit: usize,
        namespace: &'p crate::MemoryNamespace<'p>,
        shared: crate::SharedBlock,
    ) -> Result<Self, StorageError> {
        let mut task = Self::with_memory(program, frame_limit, heap_limit, namespace)?;
        task.grant_shared_buffer(shared, |heap| {
            Ok(standard::binary_constructor(heap, Method::SharedArrayBuffer)?.1)
        })?;
        Ok(task)
    }

    /// Grant the listed memory operations to this task only. Compile the
    /// inputs with compile_scripts to keep unbound Script names resolvable.
    pub fn with_memory(
        program: &'p Program,
        frame_limit: usize,
        heap_limit: usize,
        namespace: &'p crate::MemoryNamespace<'p>,
    ) -> Result<Self, StorageError> {
        const _: () = assert!((Method::SupportedValuesOf as u16) < ruvex_vm::memory::FIRST_CODE);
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

fn is_constructor(method: Method) -> bool {
    matches!(
        method,
        Method::Error
            | Method::RangeError
            | Method::SyntaxError
            | Method::TypeError
            | Method::ReferenceError
            | Method::AggregateError
            | Method::SuppressedError
            | Method::EvalError
            | Method::URIError
            | Method::PlainYearMonth
            | Method::PlainMonthDay
            | Method::ZonedDateTime
            | Method::PlainDateTime
            | Method::PlainTime
            | Method::PlainDate
            | Method::Duration
            | Method::Instant
            | Method::Date
            | Method::RegExp
            | Method::SharedArrayBuffer
            | Method::ArrayBuffer
            | Method::DataView
            | Method::Int8Array
            | Method::Uint8Array
            | Method::Uint8ClampedArray
            | Method::Int16Array
            | Method::Uint16Array
            | Method::Int32Array
            | Method::Uint32Array
            | Method::Float16Array
            | Method::Float32Array
            | Method::Float64Array
            | Method::BigInt64Array
            | Method::BigUint64Array
            | Method::Object
            | Method::Array
            | Method::Number
            | Method::Boolean
            | Method::String
            | Method::PromiseCtor
            | Method::NumberFormatCtor
            | Method::SegmenterCtor
            | Method::DisplayNamesCtor
            | Method::RelativeCtor
            | Method::ListFormatCtor
            | Method::DurationFormatCtor
            | Method::PluralCtor
            | Method::DateTimeCtor
            | Method::CollatorCtor
            | Method::LocaleCtor
            | Method::RegistryCtor
            | Method::WeakRefCtor
            | Method::WeakMapCtor
            | Method::WeakSetCtor
            | Method::MapCtor
            | Method::SetCtor
            | Method::AsyncDisposableStack
            | Method::DisposableStack
            | Method::Iterator
            | Method::TypedArray
            | Method::Symbol
            | Method::BigInt
            | Method::Function
            | Method::AsyncFunctionCtor
            | Method::AsyncGeneratorFunctionCtor
            | Method::GeneratorFunctionCtor
            | Method::Proxy
            | Method::ProxyConstructor
    )
}

fn in_target_realm<T>(
    c: &mut Invocation<'_>,
    resolve: impl FnOnce(&mut ruvex_heap::Heap) -> Result<T, StorageError>,
) -> Result<T, Failure> {
    let Some(new_target) = c.alternate_target else {
        return Ok(resolve(c.heap)?);
    };
    if !cfg!(feature = "disable-target-realm") && !c.heap.has_realms() {
        // GetFunctionRealm still rejects revoked proxies in a single realm.
        if c.heap.has_proxies() {
            c.function_target(new_target)?;
        }
        return Ok(resolve(c.heap)?);
    }
    let target = c.function_target(new_target)?;
    let previous = c.heap.enter_realm_of(target)?;
    let result = resolve(c.heap);
    c.heap.enter_realm_of(previous)?;
    Ok(result?)
}

// The private 0x8000..0xc000 range identifies up to 256 modules of
// 64 exports each. The image contains no pointers or dispatch entries.
const HOST_BASE: u16 = 0x8000;

fn host_call(c: &mut Invocation<'_>, slot: u16) -> Step {
    use ruvex_vm::{ExportValue, HostArguments, HostReturn};
    if c.construct {
        return Err(TYPE);
    }
    let module = c
        .imports
        .and_then(|table| table.get(usize::from(slot >> 6)))
        .ok_or(UNKNOWN)?;
    let call = match module.exports.get(usize::from(slot & 63)) {
        Some((_, ExportValue::AsyncFunction { call, .. })) => {
            let proto = standard::promise_family(c.heap)?.1;
            let request = c.heap.start_host_request(proto)?;
            let promise = c.heap.request_promise(request).ok_or(UNKNOWN)?;
            if let Err(error) = call(request, HostArguments::from_invocation(c)) {
                c.heap.finish_host_request(
                    request,
                    ruvex_heap::Settlement::Rejected(Value::Undefined),
                )?;
                return Err(Failure::Thrown(error));
            }
            return Ok(Some(Value::Object(promise)));
        }
        Some((_, ExportValue::Function { call, .. })) => call,
        _ => return Err(UNKNOWN),
    };
    let result = call(HostArguments::from_invocation(c)).map_err(Failure::Thrown)?;
    Ok(Some(match result {
        HostReturn::Null => Value::Null,
        HostReturn::Boolean(v) => Value::Boolean(v),
        HostReturn::Number(v) => Value::Number(v),
        HostReturn::Argument(i) if i < c.count => c.argument(i)?,
        HostReturn::Argument(_) | HostReturn::Undefined => Value::Undefined,
    }))
}

fn step(c: &mut Invocation<'_>) -> Step {
    if (HOST_BASE..0xc000).contains(&c.code.get()) {
        return host_call(c, c.code.get() - HOST_BASE);
    }
    let method = Method::resolve(c.code).ok_or(UNKNOWN)?;
    // Proxy internal methods execute in the caller's realm.
    if (cfg!(feature = "disable-service-realm") || c.heap.has_realms())
        && !matches!(method, Method::ProxyConstructor | Method::ProxyCallable)
        && !c.heap.shares_current_bindings(c.callee)?
    {
        if c.construct && !is_constructor(method) {
            return Err(TYPE);
        }
        if method == Method::Eval {
            c.indirect_eval();
        }
        let previous = c.heap.enter_realm_of(c.callee)?;
        let result = match step_in_realm(c, method) {
            Err(Failure::Thrown(kind)) => match (LIBRARY.error)(c.heap, kind) {
                Ok(h) => Err(c.rethrow(Value::Object(h))),
                Err(e) => Err(e.into()),
            },
            result => result,
        };
        c.heap.enter_realm_of(previous)?;
        return result;
    }
    step_in_realm(c, method)
}

fn step_in_realm(c: &mut Invocation<'_>, method: Method) -> Step {
    if matches!(
        method,
        Method::Function
            | Method::GeneratorFunctionCtor
            | Method::AsyncFunctionCtor
            | Method::AsyncGeneratorFunctionCtor
    ) {
        return functions::dynamic(c, method);
    }
    if c.construct
        && (!is_constructor(method)
            || matches!(method, Method::TypedArray | Method::Symbol | Method::BigInt))
    {
        return Err(TYPE);
    }
    let first = c.argument(0)?;
    #[cfg(feature = "intl")]
    if c.locale_provider.is_some() && matches!(method, Method::NumberLocale | Method::BigIntLocale)
    {
        return intl::services::dispatch(c, method, first);
    }
    #[cfg(feature = "intl")]
    if method == Method::LocaleCtor {
        return intl::construct(c, first);
    }
    #[cfg(feature = "intl")]
    if matches!(
        method,
        Method::NumberFormatCtor
            | Method::DateTimeCtor
            | Method::SegmenterCtor
            | Method::DisplayNamesCtor
            | Method::RelativeCtor
            | Method::ListFormatCtor
            | Method::DurationFormatCtor
            | Method::PluralCtor
            | Method::CollatorCtor
    ) {
        return intl::services::dispatch(c, method, first);
    }
    if let Some(target) = c.alternate_target {
        return functions::alternate(c, method, first, target);
    }
    if method == Method::IsPrototypeOf
        && c.heap.has_proxies()
        && let Value::Object(obj) = first
    {
        if c.output.is_none() {
            let proto = match c.receiver {
                Value::Object(p) => p,
                Value::Undefined | Value::Null => return Err(TYPE),
                primitive => {
                    let Some(Value::Object(p)) = wrappers::wrap(c, primitive)? else {
                        return Err(TYPE);
                    };
                    p
                }
            };
            c.output = Some(obj);
            c.prototype = Some(proto);
        }
        return c.prototype_step();
    }
    if matches!(
        method,
        Method::HasOwnProperty | Method::Enumerable | Method::GetParent | Method::SetParent
    ) && let Value::Object(h) = c.receiver
        && c.heap.is_proxy(h)?
    {
        return proxy::receiver(c, method, first);
    }
    if let Value::Object(h) = first
        && c.heap.is_proxy(h)?
    {
        if matches!(
            method,
            Method::Freeze
                | Method::Seal
                | Method::IsFrozen
                | Method::IsSealed
                | Method::Descriptors
        ) {
            return proxy::collection(c, method, first);
        }
        if let Some(op) = proxy::operation(method) {
            return proxy::intercept(c, h, op, method);
        }
    }
    invoke(c, method, first)
}

fn invoke(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    #[cfg(feature = "intl")]
    if c.locale_provider.is_some()
        && matches!(
            method,
            Method::DateLocale
                | Method::DateLocaleDate
                | Method::DateLocaleTime
                | Method::DurationLocale
                | Method::InstantLocale
                | Method::PlainToLocaleString
                | Method::CivilToLocaleString
                | Method::ClockToLocaleString
                | Method::YmToLocaleString
                | Method::MdToLocaleString
                | Method::ZoneToLocaleString
        )
    {
        return intl::services::dispatch(c, method, first);
    }
    if matches!(
        method,
        Method::InstantLocale
            | Method::PlainToLocaleString
            | Method::CivilToLocaleString
            | Method::ClockToLocaleString
            | Method::YmToLocaleString
            | Method::MdToLocaleString
            | Method::ZoneToLocaleString
    ) && (first != Value::Undefined || c.argument(1)? != Value::Undefined)
        && !intl::date_options::validate(c, method, first)?
    {
        return Ok(None);
    }
    match method {
        Method::RegExpHasIndices
        | Method::RegExpGlobal
        | Method::RegExpIgnoreCase
        | Method::RegExpMultiline
        | Method::RegExpDotAll
        | Method::RegExpUnicode
        | Method::RegExpUnicodeSets
        | Method::RegExpSticky
        | Method::RegExpText
        | Method::RegExpSource
        | Method::RegExpFlags => regexp::describe(c, method),
        Method::RegExpInput
        | Method::RegExpSetInput
        | Method::RegExpLastMatch
        | Method::RegExpLastParen
        | Method::RegExpLeft
        | Method::RegExpRight
        | Method::RegExpCapture => regexp::statics::access(c, method, first),
        Method::RegExpEscape => regexp::constructor::escape(c, first),
        Method::PlainYearMonth
        | Method::YmCalendarId
        | Method::YmEra
        | Method::YmEraYear
        | Method::YmYear
        | Method::YmMonth
        | Method::YmMonthCode
        | Method::YmDaysInMonth
        | Method::YmDaysInYear
        | Method::YmMonthsInYear
        | Method::YmInLeapYear
        | Method::YmFrom
        | Method::YmWith
        | Method::YmAdd
        | Method::YmSubtract
        | Method::YmUntil
        | Method::YmSince
        | Method::YmEquals
        | Method::YmToString
        | Method::YmToJSON
        | Method::YmToLocaleString
        | Method::YmValueOf
        | Method::YmToPlainDate
        | Method::YmCompare => instant::partial::invoke(c, method, first, true),
        Method::PlainMonthDay
        | Method::MdCalendarId
        | Method::MdMonthCode
        | Method::MdDay
        | Method::MdFrom
        | Method::MdWith
        | Method::MdEquals
        | Method::MdToString
        | Method::MdToJSON
        | Method::MdToLocaleString
        | Method::MdValueOf
        | Method::MdToPlainDate => instant::partial::invoke(c, method, first, false),
        Method::ZonedDateTime
        | Method::ZoneCalendarId
        | Method::ZoneEra
        | Method::ZoneEraYear
        | Method::ZoneYear
        | Method::ZoneMonth
        | Method::ZoneMonthCode
        | Method::ZoneDay
        | Method::ZoneDayOfWeek
        | Method::ZoneDayOfYear
        | Method::ZoneWeekOfYear
        | Method::ZoneYearOfWeek
        | Method::ZoneDaysInWeek
        | Method::ZoneDaysInMonth
        | Method::ZoneDaysInYear
        | Method::ZoneMonthsInYear
        | Method::ZoneInLeapYear
        | Method::ZoneHour
        | Method::ZoneMinute
        | Method::ZoneSecond
        | Method::ZoneMillisecond
        | Method::ZoneMicrosecond
        | Method::ZoneNanosecond
        | Method::ZoneTimeZoneId
        | Method::ZoneOffset
        | Method::ZoneOffsetNanoseconds
        | Method::ZoneEpochMilliseconds
        | Method::ZoneEpochNanoseconds
        | Method::ZoneHoursInDay
        | Method::ZoneToPlainDate
        | Method::ZoneToPlainTime
        | Method::ZoneToPlainDateTime
        | Method::ZoneToInstant
        | Method::ZoneWithTimeZone
        | Method::ZoneWithCalendar
        | Method::ZoneToString
        | Method::ZoneToJSON
        | Method::ZoneToLocaleString
        | Method::ZoneFrom
        | Method::ZoneCompare
        | Method::ZoneEquals
        | Method::ZoneAdd
        | Method::ZoneSubtract
        | Method::ZoneWithPlainTime
        | Method::ZoneUntil
        | Method::ZoneSince
        | Method::ZoneRound
        | Method::ZoneWith
        | Method::ZoneTransition
        | Method::ZoneValueOf
        | Method::ZoneStartOfDay => instant::zoned::invoke(c, method, first),
        Method::PlainDateTime
        | Method::CivilCalendarId
        | Method::CivilEra
        | Method::CivilEraYear
        | Method::CivilYear
        | Method::CivilMonth
        | Method::CivilMonthCode
        | Method::CivilDay
        | Method::CivilDayOfWeek
        | Method::CivilDayOfYear
        | Method::CivilWeekOfYear
        | Method::CivilYearOfWeek
        | Method::CivilDaysInWeek
        | Method::CivilDaysInMonth
        | Method::CivilDaysInYear
        | Method::CivilMonthsInYear
        | Method::CivilInLeapYear
        | Method::CivilHour
        | Method::CivilMinute
        | Method::CivilSecond
        | Method::CivilMillisecond
        | Method::CivilMicrosecond
        | Method::CivilNanosecond
        | Method::CivilFrom
        | Method::CivilCompare
        | Method::CivilZone
        | Method::CivilWithCalendar
        | Method::CivilWithPlainTime
        | Method::CivilAdd
        | Method::CivilSubtract
        | Method::CivilRound
        | Method::CivilWith
        | Method::CivilUntil
        | Method::CivilSince
        | Method::CivilEquals
        | Method::CivilToString
        | Method::CivilToLocaleString
        | Method::CivilToJSON
        | Method::CivilValueOf
        | Method::CivilToPlainDate
        | Method::CivilToPlainTime => instant::civil::invoke(c, method, first),
        Method::PlainTime
        | Method::ClockFrom
        | Method::ClockCompare
        | Method::ClockHour
        | Method::ClockMinute
        | Method::ClockSecond
        | Method::ClockMillisecond
        | Method::ClockMicrosecond
        | Method::ClockNanosecond
        | Method::ClockWith
        | Method::ClockAdd
        | Method::ClockSubtract
        | Method::ClockUntil
        | Method::ClockSince
        | Method::ClockRound
        | Method::ClockEquals
        | Method::ClockToString
        | Method::ClockToLocaleString
        | Method::ClockToJSON
        | Method::ClockValueOf => instant::clock::invoke(c, method, first),
        Method::PlainDate
        | Method::PlainFrom
        | Method::PlainCompare
        | Method::PlainCalendarId
        | Method::PlainEra
        | Method::PlainEraYear
        | Method::PlainYear
        | Method::PlainMonth
        | Method::PlainMonthCode
        | Method::PlainDay
        | Method::PlainDayOfWeek
        | Method::PlainDayOfYear
        | Method::PlainWeekOfYear
        | Method::PlainYearOfWeek
        | Method::PlainDaysInWeek
        | Method::PlainDaysInMonth
        | Method::PlainDaysInYear
        | Method::PlainMonthsInYear
        | Method::PlainInLeapYear
        | Method::PlainToYearMonth
        | Method::PlainToMonthDay
        | Method::PlainZone
        | Method::PlainCombine
        | Method::PlainWithCalendar
        | Method::PlainWith
        | Method::PlainEquals
        | Method::PlainAdd
        | Method::PlainSubtract
        | Method::PlainUntil
        | Method::PlainSince
        | Method::PlainToString
        | Method::PlainToJSON
        | Method::PlainToLocaleString
        | Method::PlainValueOf => instant::plain::invoke(c, method, first),
        Method::NowInstant
        | Method::NowZoneId
        | Method::NowDate
        | Method::NowTime
        | Method::NowDateTime
        | Method::NowZoned => instant::now(c, method, first),
        Method::Duration
        | Method::DurationRound
        | Method::DurationTotal
        | Method::DurationWith
        | Method::DurationAdd
        | Method::DurationSubtract
        | Method::DurationCompare
        | Method::DurationLocale
        | Method::DurationFrom
        | Method::DurationNegated
        | Method::DurationAbs
        | Method::DurationValue
        | Method::DurationString
        | Method::DurationJSON
        | Method::DurationYears
        | Method::DurationMonths
        | Method::DurationWeeks
        | Method::DurationDays
        | Method::DurationHours
        | Method::DurationMinutes
        | Method::DurationSeconds
        | Method::DurationMilliseconds
        | Method::DurationMicroseconds
        | Method::DurationNanoseconds
        | Method::DurationSign
        | Method::DurationBlank => instant::span::invoke(c, method, first),
        Method::Instant
        | Method::InstantSince
        | Method::InstantUntil
        | Method::InstantMs
        | Method::InstantNs
        | Method::InstantFrom
        | Method::InstantCompare
        | Method::InstantAdd
        | Method::InstantSubtract
        | Method::InstantLocale
        | Method::InstantRound
        | Method::InstantEquals
        | Method::InstantGetMs
        | Method::InstantGetNs
        | Method::InstantString
        | Method::InstantJSON
        | Method::InstantZone
        | Method::InstantValue
        | Method::DateInstant => instant::invoke(c, method, first),
        Method::Date
        | Method::DatePrimitive
        | Method::DateToJSON
        | Method::DateLocale
        | Method::DateLocaleDate
        | Method::DateLocaleTime
        | Method::DateNow
        | Method::DateUTC
        | Method::DateParse
        | Method::DateValueOf
        | Method::DateGetTime
        | Method::DateGetTimezoneOffset
        | Method::DateToISOString
        | Method::DateToString
        | Method::DateToDateString
        | Method::DateToTimeString
        | Method::DateToUTCString
        | Method::DateSetTime
        | Method::DateGetYear
        | Method::DateSetYear
        | Method::DateGetFullYear
        | Method::DateSetFullYear
        | Method::DateGetUTCFullYear
        | Method::DateSetUTCFullYear
        | Method::DateGetMonth
        | Method::DateSetMonth
        | Method::DateGetUTCMonth
        | Method::DateSetUTCMonth
        | Method::DateGetDate
        | Method::DateSetDate
        | Method::DateGetUTCDate
        | Method::DateSetUTCDate
        | Method::DateGetHours
        | Method::DateSetHours
        | Method::DateGetUTCHours
        | Method::DateSetUTCHours
        | Method::DateGetMinutes
        | Method::DateSetMinutes
        | Method::DateGetUTCMinutes
        | Method::DateSetUTCMinutes
        | Method::DateGetSeconds
        | Method::DateSetSeconds
        | Method::DateGetUTCSeconds
        | Method::DateSetUTCSeconds
        | Method::DateGetMilliseconds
        | Method::DateSetMilliseconds
        | Method::DateGetUTCMilliseconds
        | Method::DateSetUTCMilliseconds
        | Method::DateGetDay
        | Method::DateGetUTCDay => date::invoke_date(c, method, first),
        Method::RegExp => regexp::constructor::create(c, first),
        Method::StringReplace | Method::StringReplaceAll => {
            strings::replace::call(c, method == Method::StringReplaceAll)
        }
        Method::RegExpSplit | Method::RegExpMatchAll => {
            regexp::scan::create(c, first, method == Method::RegExpSplit)
        }
        Method::RegExpNext => regexp::scan::next(c),
        Method::StringMatchAll | Method::StringMatch | Method::StringSearch => {
            regexp::matching::string(c, first, method)
        }
        Method::RegExpReplace => regexp::replace::call_replace(c, first),
        Method::RegExpSearch => regexp::matching::search(c, first),
        Method::RegExpMatch => regexp::matching::symbol(c, first),
        Method::RegExpTest | Method::RegExpExec => regexp::call(c, method, first),
        Method::Proxy | Method::ProxyRevocable | Method::Revoke => proxy::create(c, method, first),
        Method::GlobalRead
        | Method::GlobalProbe
        | Method::GlobalMissing
        | Method::GlobalWrite
        | Method::GlobalStrictWrite => proxy::global_reference(c, method, first),
        Method::ProxyNextKey => proxy::next_key(c, first),
        Method::ProxyCallable | Method::ProxyConstructor => proxy::invoke_proxy(c),
        Method::ProxyStrictSet
        | Method::ProxyStrictDelete
        | Method::ProxyCopy
        | Method::ProxyField => proxy::collection(c, method, first),
        Method::Iterator | Method::Object if c.derived => Ok(Some(Value::Object(c.heap.object()?))),
        // Non-source arguments pass through unchanged. Source evaluation
        // needs a dynamic lexical environment and a separately verified unit.
        Method::Eval if matches!(first, Value::String(_)) => functions::evaluate(c, first, false),
        Method::RunScript if matches!(first, Value::String(_)) => {
            functions::evaluate(c, first, true)
        }
        Method::RunScript => Err(TYPE),
        Method::Eval => Ok(Some(first)),
        Method::ArrayFromAsync
        | Method::ArrayResume
        | Method::ArrayReject
        | Method::ModuleAwait
        | Method::ModuleJoin
        | Method::ImportCall
        | Method::ImportResolve
        | Method::AsyncDispose
        | Method::AsyncDisposeCall
        | Method::AsyncDisposeDone
        | Method::GenerateNext
        | Method::GenerateReturn
        | Method::GenerateThrow
        | Method::GenerateOk
        | Method::GenerateErr
        | Method::GenerateReturnOk
        | Method::GenerateReturnErr
        | Method::SyncContinuation
        | Method::SyncRejected
        | Method::SyncDone
        | Method::SyncValue
        | Method::AsyncEntry
        | Method::AsyncNext
        | Method::AsyncThrow
        | Method::PromiseCtor
        | Method::PromiseFinally
        | Method::PromiseFinallyOk
        | Method::PromiseFinallyErr
        | Method::PromiseValue
        | Method::PromiseThrow
        | Method::PromiseErrorList
        | Method::PromiseAll
        | Method::PromiseAny
        | Method::PromiseAllSettled
        | Method::PromiseRace
        | Method::PromiseAllOk
        | Method::PromiseAnyErr
        | Method::PromiseSettledOk
        | Method::PromiseSettledErr
        | Method::PromiseTry
        | Method::PromiseJob
        | Method::PromiseThen
        | Method::PromiseCatch
        | Method::PromiseResolve
        | Method::PromiseReject
        | Method::PromiseWithResolvers
        | Method::PromiseExecutor
        | Method::PromiseFulfillFn
        | Method::PromiseRejectFn => promise::step(c, method, first),
        Method::RegistryCtor
        | Method::RegistryRegister
        | Method::RegistryUnregister
        | Method::WeakRefCtor
        | Method::WeakRefDeref => weak::call(c, first, method),
        Method::WeakMapCtor
        | Method::WeakMapGet
        | Method::WeakMapSet
        | Method::WeakMapHas
        | Method::WeakMapDelete
        | Method::WeakMapGetOrInsert
        | Method::WeakMapGetOrInsertComputed
        | Method::WeakSetCtor
        | Method::WeakSetAdd
        | Method::WeakSetHas
        | Method::WeakSetDelete
        | Method::MapGroupBy
        | Method::MapGetOrInsert
        | Method::MapGetOrInsertComputed
        | Method::SetUnion
        | Method::SetIntersection
        | Method::SetDifference
        | Method::SetSymmetricDifference
        | Method::SetIsDisjointFrom
        | Method::SetIsSubsetOf
        | Method::SetIsSupersetOf
        | Method::MapCtor
        | Method::SetCtor
        | Method::MapSize
        | Method::MapClear
        | Method::MapDelete
        | Method::MapForEach
        | Method::MapHas
        | Method::MapGet
        | Method::MapSet
        | Method::MapKeys
        | Method::MapValues
        | Method::MapEntries
        | Method::MapNext
        | Method::SetSize
        | Method::SetClear
        | Method::SetDelete
        | Method::SetForEach
        | Method::SetHas
        | Method::SetAdd
        | Method::SetValues
        | Method::SetEntries
        | Method::SetNext => iterators::consume::collection(c, method, first),
        Method::Iterator => Err(TYPE),
        Method::GeneratorNext | Method::GeneratorReturn | Method::GeneratorThrow => {
            iterators::resume(c, method, first)
        }
        Method::IteratorConstructor
        | Method::IteratorTag
        | Method::SetIteratorConstructor
        | Method::SetIteratorTag => iterators::accessor(c, method, first),
        Method::IteratorFrom
        | Method::WrappedNext
        | Method::WrappedReturn
        | Method::IteratorChunks
        | Method::IteratorWindows
        | Method::IteratorDrop
        | Method::IteratorFilter
        | Method::IteratorMap
        | Method::IteratorTake
        | Method::IteratorFlatMap
        | Method::IteratorConcat
        | Method::IteratorZip
        | Method::IteratorZipKeyed
        | Method::HelperNext
        | Method::HelperReturn => iterators::consume::adapter(c, method, first),
        Method::IteratorToArray
        | Method::IteratorReduce
        | Method::IteratorIncludes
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
        Method::Function
        | Method::GeneratorFunctionCtor
        | Method::AsyncFunctionCtor
        | Method::AsyncGeneratorFunctionCtor => Err(UNKNOWN),
        Method::FunctionPrototype => Ok(Some(Value::Undefined)),
        Method::FunctionText => functions::source_text(c),
        Method::Bind => functions::bind(c, first),
        Method::Call | Method::Apply => functions::forward(c, first, method == Method::Apply),
        Method::ReflectDefineProperty
        | Method::ReflectDeleteProperty
        | Method::ReflectGet
        | Method::ReflectGetOwnPropertyDescriptor
        | Method::ReflectGetPrototypeOf
        | Method::ReflectHas
        | Method::ReflectIsExtensible
        | Method::ReflectOwnKeys
        | Method::ReflectPreventExtensions
        | Method::ReflectSet
        | Method::ReflectSetPrototypeOf => reflect::operation(c, first, method),
        #[cfg(feature = "intl")]
        Method::GetCanonicalLocales => intl::canonical(c, first),
        #[cfg(feature = "intl")]
        Method::SupportedValuesOf => intl::supported_values(c, first),
        #[cfg(feature = "intl")]
        Method::NumberFormatCtor
        | Method::CollatorCtor
        | Method::NumberSupported
        | Method::CollatorSupported
        | Method::SegmenterCtor
        | Method::DisplayNamesCtor
        | Method::RelativeCtor
        | Method::ListFormatCtor
        | Method::DurationFormatCtor
        | Method::PluralCtor
        | Method::SegmenterSupported
        | Method::SegmenterResolved
        | Method::SegmentText
        | Method::SegmentContaining
        | Method::SegmentIterate
        | Method::SegmentNext
        | Method::DisplayNamesSupported
        | Method::DisplayNamesResolved
        | Method::DisplayNamesOf
        | Method::RelativeSupported
        | Method::RelativeResolved
        | Method::RelativeValue
        | Method::RelativeParts
        | Method::ListSupported
        | Method::ListResolved
        | Method::ListFormatValue
        | Method::ListParts
        | Method::DurationSupported
        | Method::DurationResolved
        | Method::DurationFormatValue
        | Method::DurationParts
        | Method::PluralSupported
        | Method::DateTimeCtor
        | Method::DateTimeSupported
        | Method::DateTimeResolved
        | Method::DateTimeGetter
        | Method::DateTimeValue
        | Method::DateTimeParts
        | Method::DateTimeRange
        | Method::DateTimeRangeParts
        | Method::PluralResolved
        | Method::PluralSelect
        | Method::PluralRange
        | Method::NumberResolved
        | Method::NumberGetter
        | Method::NumberRange
        | Method::NumberRangeParts
        | Method::NumberParts
        | Method::NumberFormatValue
        | Method::CollatorGetter
        | Method::CollatorCompare
        | Method::CollatorResolved => intl::services::dispatch(c, method, first),
        #[cfg(feature = "intl")]
        Method::LocaleCtor
        | Method::LocaleCollations
        | Method::LocaleNumbers
        | Method::LocaleZones
        | Method::LocaleCalendars
        | Method::LocaleHourCycles
        | Method::LocaleWeekInfo
        | Method::LocaleTextInfo
        | Method::LocaleMaximize
        | Method::LocaleMinimize
        | Method::LocaleToString
        | Method::LocaleBaseName
        | Method::LocaleLanguage
        | Method::LocaleScript
        | Method::LocaleRegion
        | Method::LocaleVariants
        | Method::LocaleFirstDay
        | Method::LocaleCalendar
        | Method::LocaleCollation
        | Method::LocaleHourCycle
        | Method::LocaleCaseFirst
        | Method::LocaleNumeric
        | Method::LocaleNumberingSystem => intl::get(c, method),
        #[cfg(not(feature = "intl"))]
        Method::GetCanonicalLocales
        | Method::SupportedValuesOf
        | Method::NumberFormatCtor
        | Method::CollatorCtor
        | Method::NumberSupported
        | Method::CollatorSupported
        | Method::SegmenterCtor
        | Method::DisplayNamesCtor
        | Method::RelativeCtor
        | Method::ListFormatCtor
        | Method::DurationFormatCtor
        | Method::PluralCtor
        | Method::SegmenterSupported
        | Method::SegmenterResolved
        | Method::SegmentText
        | Method::SegmentContaining
        | Method::SegmentIterate
        | Method::SegmentNext
        | Method::DisplayNamesSupported
        | Method::DisplayNamesResolved
        | Method::DisplayNamesOf
        | Method::RelativeSupported
        | Method::RelativeResolved
        | Method::RelativeValue
        | Method::RelativeParts
        | Method::ListSupported
        | Method::ListResolved
        | Method::ListFormatValue
        | Method::ListParts
        | Method::DurationSupported
        | Method::DurationResolved
        | Method::DurationFormatValue
        | Method::DurationParts
        | Method::PluralSupported
        | Method::DateTimeCtor
        | Method::DateTimeSupported
        | Method::DateTimeResolved
        | Method::DateTimeGetter
        | Method::DateTimeValue
        | Method::DateTimeParts
        | Method::DateTimeRange
        | Method::DateTimeRangeParts
        | Method::PluralResolved
        | Method::PluralSelect
        | Method::PluralRange
        | Method::NumberResolved
        | Method::NumberGetter
        | Method::NumberRange
        | Method::NumberRangeParts
        | Method::NumberParts
        | Method::NumberFormatValue
        | Method::CollatorGetter
        | Method::CollatorCompare
        | Method::CollatorResolved
        | Method::LocaleCtor
        | Method::LocaleCollations
        | Method::LocaleNumbers
        | Method::LocaleZones
        | Method::LocaleCalendars
        | Method::LocaleHourCycles
        | Method::LocaleWeekInfo
        | Method::LocaleTextInfo
        | Method::LocaleMaximize
        | Method::LocaleMinimize
        | Method::LocaleToString
        | Method::LocaleBaseName
        | Method::LocaleLanguage
        | Method::LocaleScript
        | Method::LocaleRegion
        | Method::LocaleVariants
        | Method::LocaleFirstDay
        | Method::LocaleCalendar
        | Method::LocaleCollation
        | Method::LocaleHourCycle
        | Method::LocaleCaseFirst
        | Method::LocaleNumeric
        | Method::LocaleNumberingSystem => Err(UNKNOWN),
        Method::ReflectApply | Method::ReflectConstruct => functions::reflect(c, first, method),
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
        Method::AtomicAdd
        | Method::AtomicSub
        | Method::AtomicAnd
        | Method::AtomicOr
        | Method::AtomicXor
        | Method::AtomicExchange
        | Method::AtomicCompareExchange
        | Method::AtomicLoad
        | Method::AtomicStore
        | Method::AtomicIsLockFree
        | Method::AtomicPause
        | Method::AtomicWait
        | Method::AtomicWaitAsync
        | Method::AtomicNotify => binary::atomic::call(c, first, method),
        Method::SharedArrayBuffer
        | Method::SharedLength
        | Method::SharedMaximum
        | Method::SharedGrowable
        | Method::SharedGrow
        | Method::SharedSlice
        | Method::ArrayBuffer
        | Method::BufferIsView
        | Method::BufferLength
        | Method::BufferMaximum
        | Method::BufferResizable
        | Method::BufferDetached
        | Method::BufferImmutable
        | Method::BufferResize
        | Method::BufferSlice
        | Method::BufferSliceImmutable
        | Method::BufferTransfer
        | Method::BufferTransferImmutable
        | Method::BufferTransferFixed
        | Method::DataView
        | Method::TypedArray
        | Method::Int8Array
        | Method::Uint8Array
        | Method::Uint8ClampedArray
        | Method::Int16Array
        | Method::Uint16Array
        | Method::Int32Array
        | Method::Uint32Array
        | Method::Float16Array
        | Method::Float32Array
        | Method::Float64Array
        | Method::BigInt64Array
        | Method::BigUint64Array
        | Method::TypedBuffer
        | Method::TypedLength
        | Method::TypedByteLength
        | Method::TypedOffset
        | Method::TypedSubarray
        | Method::TypedSet
        | Method::TypedCopyWithin
        | Method::TypedFrom
        | Method::TypedOf
        | Method::TypedFill
        | Method::TypedForEach
        | Method::TypedEvery
        | Method::TypedSome
        | Method::TypedFind
        | Method::TypedFindIndex
        | Method::TypedFindLast
        | Method::TypedFindLastIndex
        | Method::TypedReduce
        | Method::TypedReduceRight
        | Method::TypedAt
        | Method::TypedIncludes
        | Method::TypedJoin
        | Method::TypedLocale
        | Method::TypedMap
        | Method::TypedFilter
        | Method::TypedSlice
        | Method::TypedWith
        | Method::TypedToReversed
        | Method::TypedReverse
        | Method::TypedSort
        | Method::TypedToSorted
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
        | Method::NumberFixed
        | Method::NumberPrecision
        | Method::NumberExponential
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
            if let Value::Symbol(id) = first
                && !c.construct
            {
                return symbols::show(c, id);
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
        Method::ParseJson => json_parse::parse(c, first),
        Method::Stringify => stringify::stringify(c, first),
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
        | Method::LocaleCompare
        | Method::Normalize
        | Method::LocaleLower
        | Method::LocaleUpper
        | Method::LowerCase
        | Method::UpperCase
        | Method::ToWellFormed
        | Method::PadStart
        | Method::PadEnd
        | Method::Repeat
        | Method::Split
        | Method::Substr
        | Method::HtmlAnchor
        | Method::HtmlBig
        | Method::HtmlBlink
        | Method::HtmlBold
        | Method::HtmlFontcolor
        | Method::HtmlFontsize
        | Method::HtmlFixed
        | Method::HtmlItalics
        | Method::HtmlLink
        | Method::HtmlSmall
        | Method::HtmlStrike
        | Method::HtmlSub
        | Method::HtmlSup
        | Method::Concat
        | Method::TrimStart
        | Method::TrimEnd
        | Method::StringToString => strings::call(c, method),
        Method::ArrayFrom | Method::ArrayOf => iterators::consume::array_factory(c, method, first),
        Method::IsArray => proxy::is_array(c, first),
        Method::ObjectEntries | Method::ObjectValues | Method::ObjectAssign => {
            enumerable::collect(c, method, first)
        }
        Method::ObjectFromEntries | Method::ObjectGroupBy => {
            iterators::consume::objects(c, method, first)
        }
        Method::HasOwn | Method::Keys | Method::OwnNames | Method::OwnSymbols => {
            if matches!(first, Value::Null | Value::Undefined) {
                return Err(TYPE);
            }
            let global = matches!(first,Value::Object(h) if c.protected_global(h));
            if global
                && matches!(method, Method::Keys | Method::OwnNames)
                && let Value::Object(h) = first
            {
                return reflect::global_keys(c, h, method == Method::OwnNames);
            }
            let n = c.string_length(first);
            if method == Method::HasOwn {
                let Some(key) = c.name_step(c.argument(1)?)? else {
                    return Ok(None);
                };
                let yes = match key {
                    PropertyKey::Text(name) if global => {
                        matches!(first,Value::Object(h) if c.heap.member(h,&name)?.is_some() || c.global_own(h,&name)?.is_some())
                    }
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
        Method::ArrayShift
        | Method::ArrayUnshift
        | Method::ArrayCopyWithin
        | Method::ArrayFill
        | Method::ArrayReverse => visit::mutate(c, method),
        Method::ArrayFlat | Method::ArrayFlatMap => visit::flatten(c, method, first),
        Method::ArraySort | Method::ArrayToSorted => visit::sort(c, method, first),
        Method::ArrayWith
        | Method::ArrayToReversed
        | Method::ArrayToSpliced
        | Method::ArrayConcat
        | Method::ArraySlice
        | Method::ArraySplice => visit::copy(c, method),
        Method::ArrayAt
        | Method::ArrayIndexOf
        | Method::ArrayLastIndexOf
        | Method::ArrayIncludes => visit::search(c, method, first),
        Method::ArrayMap
        | Method::ArrayFilter
        | Method::ArrayForEach
        | Method::ArraySome
        | Method::ArrayEvery
        | Method::ArrayFind
        | Method::ArrayFindIndex
        | Method::ArrayFindLast
        | Method::ArrayFindLastIndex
        | Method::ArrayReduce
        | Method::ArrayReduceRight => visit::call(c, first, method),
        Method::ArrayJoin => array_text::join(c, first, false),
        Method::ArrayLocale => array_text::join(c, Value::Undefined, true),
        Method::ObjectLocale => array_text::object_locale(c),
        Method::NumberLocale => wrappers::call(c, Value::Undefined, Method::NumberToString),
        Method::ArrayToString => array_text::to_string(c),
        Method::Push | Method::Pop => mutate(c, method == Method::Push, first),
        Method::IsExtensible
        | Method::IsFrozen
        | Method::IsSealed
        | Method::Freeze
        | Method::Seal
        | Method::PreventExtensions => integrity(c, first, method),
        Method::DefineGetter
        | Method::DefineSetter
        | Method::LookupGetter
        | Method::LookupSetter => descriptor::accessors::run(c, method),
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
        | Method::URIError
        | Method::SuppressedError
        | Method::AggregateError => errors::construct(c, method, first),
        Method::AsyncDisposableStack
        | Method::AsyncStackUse
        | Method::AsyncStackAdopt
        | Method::AsyncStackDefer
        | Method::AsyncStackMove
        | Method::AsyncStackDispose
        | Method::AsyncStackDisposed
        | Method::StackFulfilled
        | Method::StackRejected
        | Method::DisposableStack
        | Method::StackUse
        | Method::StackDefer
        | Method::StackAdopt
        | Method::StackMove
        | Method::StackDispose
        | Method::StackDisposed => disposal::step(c, method, first),
        Method::RegisterResource => disposal::register(c, first),
        Method::ReleaseResource | Method::AwaitResource => {
            disposal::release(c, first, method == Method::AwaitResource)
        }
        Method::ParseInt | Method::ParseFloat => numeric::call(c, first, method),
        Method::EncodeUri
        | Method::EncodeComponent
        | Method::DecodeUri
        | Method::DecodeComponent
        | Method::Escape
        | Method::Unescape => uri::call(c, method, first),
        Method::ErrorDisplay => errors::display(c),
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
        Method::RegExpCompile => regexp::constructor::recompile(c, first),
    }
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
fn mutate(c: &mut Invocation<'_>, push: bool, first: Slot) -> Step {
    const MAX: u64 = (1 << 53) - 1;
    // ToObject runs once, even when inherited accessors suspend this call.
    if !matches!(c.receiver, Value::Object(_)) {
        if matches!(c.receiver, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        if c.output.is_none() {
            let Some(Value::Object(wrapper)) = wrappers::wrap(c, c.receiver)? else {
                return Err(StorageError::Kind.into());
            };
            c.output = Some(wrapper);
        }
        c.receiver = Value::Object(c.output.ok_or(StorageError::Kind)?);
    }
    if c.phase == 0 {
        if !cfg!(feature = "disable-push-prefix")
            && push
            && c.saved.is_none()
            && let Value::Object(h) = c.receiver
            && let Some(length) = c.heap.length(h)?
            && length.attributes.writable
            && !c.heap.is_proxy(h)?
        {
            c.length = u64::from(length.value);
            c.phase = 1;
            return Ok(c
                .push_array_prefix(h, first)
                .then_some(Value::Number(c.length as f64)));
        }
        let v = if let Some(value) = c.saved {
            value
        } else {
            let Some(value) = c.read(None)? else {
                return Ok(None);
            };
            c.saved = Some(value);
            value
        };
        let Some(number) = c.number_step(v)? else {
            return Ok(None);
        };
        c.saved = None;
        let length = (number as u64).min(MAX);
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
        if c.heap.extensible(h)?
            || (c.protected_global(h)
                && !c.heap.global_bindings_restricted(h, method == IsFrozen)?)
        {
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
        if c.cursor == 0 {
            if c.heap.variable_index_set(h)? {
                return Err(TYPE);
            }
            standard::expose_symbols(c.heap, h)?;
            c.heap.prevent_extensions(h)?;
            if method != PreventExtensions && c.heap.indexed_length(h)?.is_some_and(|n| n != 0) {
                return Err(TYPE);
            }
        }
        if method == Freeze && c.heap.is_module_namespace(h)? && c.heap.field(h, 0)?.is_some() {
            return Err(TYPE);
        }
        if method == PreventExtensions || !c.heap.restrict_field(h, c.cursor, method == Freeze)? {
            if method != PreventExtensions && c.protected_global(h) {
                c.heap.restrict_global_bindings(h, method == Freeze)?;
            }
            return Ok(Some(first));
        }
    }
    c.cursor += 1;
    Ok(None)
}
