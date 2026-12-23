//! Lazy globals share the realm's ordinary, replaceable binding table.
use super::*;
use ruvex_heap::{Namespace, Scalar};

pub fn install_global(heap: &mut Heap, key: &[u16]) -> Result<(), StorageError> {
    let bindings = heap.realm().ok_or(StorageError::Kind)?.bindings;
    if heap.own(bindings, key)?.is_some() {
        return Ok(());
    }
    if key == b"parseInt".map(u16::from) {
        return parser(heap, bindings, Method::ParseInt);
    }
    if key == b"parseFloat".map(u16::from) {
        return parser(heap, bindings, Method::ParseFloat);
    }
    if key == b"Temporal".map(u16::from) {
        let ns = temporal::namespace(heap)?;
        return put(heap, bindings, "Temporal", Value::Object(ns), METHOD);
    }
    if key == b"Date".map(u16::from) {
        let ctor = callable(heap, "Date", 7, Method::Date)?;
        let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
        let proto = heap.object()?;
        put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
        put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
        put(
            heap,
            registry,
            "Date.prototype",
            Value::Object(proto),
            FIXED,
        )?;
        symbols::date_primitive(heap, proto)?;
        declare(heap, proto, "toTemporalInstant", 0, Method::DateInstant)?;
        declare(heap, proto, "toJSON", 1, Method::DateToJSON)?;
        declare(heap, proto, "toLocaleString", 0, Method::DateLocale)?;
        declare(heap, proto, "toLocaleDateString", 0, Method::DateLocaleDate)?;
        declare(heap, proto, "toLocaleTimeString", 0, Method::DateLocaleTime)?;
        declare(heap, ctor, "now", 0, Method::DateNow)?;
        declare(heap, ctor, "UTC", 7, Method::DateUTC)?;
        declare(heap, ctor, "parse", 1, Method::DateParse)?;
        declare(heap, proto, "valueOf", 0, Method::DateValueOf)?;
        declare(heap, proto, "getTime", 0, Method::DateGetTime)?;
        declare(
            heap,
            proto,
            "getTimezoneOffset",
            0,
            Method::DateGetTimezoneOffset,
        )?;
        declare(heap, proto, "toISOString", 0, Method::DateToISOString)?;
        declare(heap, proto, "toString", 0, Method::DateToString)?;
        declare(heap, proto, "toDateString", 0, Method::DateToDateString)?;
        declare(heap, proto, "toTimeString", 0, Method::DateToTimeString)?;
        let utc = function(heap, proto, "toUTCString", 0, Method::DateToUTCString)?;
        put(heap, proto, "toGMTString", Value::Object(utc), METHOD)?;
        declare(heap, proto, "getYear", 0, Method::DateGetYear)?;
        declare(heap, proto, "setYear", 1, Method::DateSetYear)?;
        declare(heap, proto, "setTime", 1, Method::DateSetTime)?;
        declare(heap, proto, "getFullYear", 0, Method::DateGetFullYear)?;
        declare(heap, proto, "setFullYear", 3, Method::DateSetFullYear)?;
        declare(heap, proto, "getUTCFullYear", 0, Method::DateGetUTCFullYear)?;
        declare(heap, proto, "setUTCFullYear", 3, Method::DateSetUTCFullYear)?;
        declare(heap, proto, "getMonth", 0, Method::DateGetMonth)?;
        declare(heap, proto, "setMonth", 2, Method::DateSetMonth)?;
        declare(heap, proto, "getUTCMonth", 0, Method::DateGetUTCMonth)?;
        declare(heap, proto, "setUTCMonth", 2, Method::DateSetUTCMonth)?;
        declare(heap, proto, "getDate", 0, Method::DateGetDate)?;
        declare(heap, proto, "setDate", 1, Method::DateSetDate)?;
        declare(heap, proto, "getUTCDate", 0, Method::DateGetUTCDate)?;
        declare(heap, proto, "setUTCDate", 1, Method::DateSetUTCDate)?;
        declare(heap, proto, "getHours", 0, Method::DateGetHours)?;
        declare(heap, proto, "setHours", 4, Method::DateSetHours)?;
        declare(heap, proto, "getUTCHours", 0, Method::DateGetUTCHours)?;
        declare(heap, proto, "setUTCHours", 4, Method::DateSetUTCHours)?;
        declare(heap, proto, "getMinutes", 0, Method::DateGetMinutes)?;
        declare(heap, proto, "setMinutes", 3, Method::DateSetMinutes)?;
        declare(heap, proto, "getUTCMinutes", 0, Method::DateGetUTCMinutes)?;
        declare(heap, proto, "setUTCMinutes", 3, Method::DateSetUTCMinutes)?;
        declare(heap, proto, "getSeconds", 0, Method::DateGetSeconds)?;
        declare(heap, proto, "setSeconds", 2, Method::DateSetSeconds)?;
        declare(heap, proto, "getUTCSeconds", 0, Method::DateGetUTCSeconds)?;
        declare(heap, proto, "setUTCSeconds", 2, Method::DateSetUTCSeconds)?;
        declare(
            heap,
            proto,
            "getMilliseconds",
            0,
            Method::DateGetMilliseconds,
        )?;
        declare(
            heap,
            proto,
            "setMilliseconds",
            1,
            Method::DateSetMilliseconds,
        )?;
        declare(
            heap,
            proto,
            "getUTCMilliseconds",
            0,
            Method::DateGetUTCMilliseconds,
        )?;
        declare(
            heap,
            proto,
            "setUTCMilliseconds",
            1,
            Method::DateSetUTCMilliseconds,
        )?;
        declare(heap, proto, "getDay", 0, Method::DateGetDay)?;
        declare(heap, proto, "getUTCDay", 0, Method::DateGetUTCDay)?;
        return put(heap, bindings, "Date", Value::Object(ctor), METHOD);
    }
    if key == b"RegExp".map(u16::from) {
        let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
        let Some(Data {
            value: Value::Object(regexp),
            ..
        }) = heap.own(registry, key)?
        else {
            return Err(StorageError::Kind);
        };
        let ctor = callable(heap, "RegExp", 2, Method::RegExp)?;
        put(heap, ctor, "prototype", Value::Object(regexp), FIXED)?;
        declare(heap, ctor, "escape", 1, Method::RegExpEscape)?;
        symbols::species(heap, registry, ctor)?;
        put(
            heap,
            registry,
            "RegExpConstructor",
            Value::Object(ctor),
            FIXED,
        )?;
        for (name, op) in [
            ("input", Method::RegExpInput),
            ("$_", Method::RegExpInput),
            ("lastMatch", Method::RegExpLastMatch),
            ("$&", Method::RegExpLastMatch),
            ("lastParen", Method::RegExpLastParen),
            ("$+", Method::RegExpLastParen),
            ("leftContext", Method::RegExpLeft),
            ("$`", Method::RegExpLeft),
            ("rightContext", Method::RegExpRight),
            ("$'", Method::RegExpRight),
        ]
        .into_iter()
        .chain(
            ["$1", "$2", "$3", "$4", "$5", "$6", "$7", "$8", "$9"]
                .map(|n| (n, Method::RegExpCapture)),
        ) {
            // Punctuation aliases need a computed PropertyName in native
            // source. Keep the exposed getter name and descriptor unchanged.
            let label = alloc::format!("get {name}");
            let get = if matches!(name, "$&" | "$+" | "$`" | "$'") {
                let get = callable(heap, &alloc::format!("get [{name:?}]"), 0, op)?;
                let id = heap.insert(text(&label)?)?;
                put(
                    heap,
                    get,
                    "name",
                    Value::String(PayloadKey::Dynamic(id)),
                    INFO,
                )?;
                get
            } else {
                callable(heap, &label, 0, op)?
            };
            let set = if op == Method::RegExpInput {
                Some(callable(
                    heap,
                    &alloc::format!("set {name}"),
                    1,
                    Method::RegExpSetInput,
                )?)
            } else {
                None
            };
            if !heap.define_accessor(ctor, text(name)?, Some(get), set, INFO)? {
                return Err(StorageError::Kind);
            }
        }
        put(heap, regexp, "constructor", Value::Object(ctor), METHOD)?;

        put(heap, bindings, "RegExp", Value::Object(ctor), METHOD)?;
    } else if key == b"Proxy".map(u16::from) {
        let ctor = callable(heap, "Proxy", 2, Method::Proxy)?;
        declare(heap, ctor, "revocable", 2, Method::ProxyRevocable)?;
        put(heap, bindings, "Proxy", Value::Object(ctor), METHOD)?;
    } else if key == b"Reflect".map(u16::from) {
        let reflect = heap.namespace(Namespace::Reflect)?;
        heap.defer_methods(reflect, &tables::REFLECT)?;
        symbols::tag(
            heap,
            heap.realm().ok_or(StorageError::Kind)?.registry,
            reflect,
            "Reflect",
        )?;
        put(heap, bindings, "Reflect", Value::Object(reflect), METHOD)?;
    } else if key == b"Atomics".map(u16::from) {
        let atomics = heap.namespace(Namespace::Atomics)?;
        for (name, arity, method) in [
            ("add", 3, Method::AtomicAdd),
            ("sub", 3, Method::AtomicSub),
            ("and", 3, Method::AtomicAnd),
            ("or", 3, Method::AtomicOr),
            ("xor", 3, Method::AtomicXor),
            ("exchange", 3, Method::AtomicExchange),
            ("compareExchange", 4, Method::AtomicCompareExchange),
            ("load", 2, Method::AtomicLoad),
            ("store", 3, Method::AtomicStore),
            ("isLockFree", 1, Method::AtomicIsLockFree),
            ("pause", 0, Method::AtomicPause),
            ("notify", 3, Method::AtomicNotify),
            ("wait", 4, Method::AtomicWait),
            ("waitAsync", 4, Method::AtomicWaitAsync),
        ] {
            declare(heap, atomics, name, arity, method)?;
        }
        symbols::tag(
            heap,
            heap.realm().ok_or(StorageError::Kind)?.registry,
            atomics,
            "Atomics",
        )?;
        put(heap, bindings, "Atomics", Value::Object(atomics), METHOD)?;
    } else if key == b"Math".map(u16::from) {
        let math = heap.namespace(Namespace::Math)?;
        for (name, value) in [
            ("E", core::f64::consts::E),
            ("LN10", core::f64::consts::LN_10),
            ("LN2", core::f64::consts::LN_2),
            ("LOG10E", core::f64::consts::LOG10_E),
            ("LOG2E", core::f64::consts::LOG2_E),
            ("PI", core::f64::consts::PI),
            ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
            ("SQRT2", core::f64::consts::SQRT_2),
        ] {
            put(heap, math, name, Value::Number(value), FIXED)?;
        }
        use Method::*;
        for (name, arity, method) in [
            ("abs", 1, Abs),
            ("acos", 1, Acos),
            ("acosh", 1, Acosh),
            ("asin", 1, Asin),
            ("asinh", 1, Asinh),
            ("atan", 1, Atan),
            ("atanh", 1, Atanh),
            ("atan2", 2, Atan2),
            ("cbrt", 1, Cbrt),
            ("ceil", 1, Ceil),
            ("clz32", 1, Clz32),
            ("cos", 1, Cos),
            ("cosh", 1, Cosh),
            ("exp", 1, Exp),
            ("expm1", 1, Expm1),
            ("floor", 1, Floor),
            ("fround", 1, Fround),
            ("f16round", 1, F16round),
            ("hypot", 2, Hypot),
            ("imul", 2, Imul),
            ("log", 1, Log),
            ("log1p", 1, Log1p),
            ("log10", 1, Log10),
            ("log2", 1, Log2),
            ("max", 2, Max),
            ("min", 2, Min),
            ("pow", 2, Pow),
            ("random", 0, Random),
            ("round", 1, Round),
            ("sign", 1, Sign),
            ("sin", 1, Sin),
            ("sinh", 1, Sinh),
            ("sqrt", 1, Sqrt),
            ("sumPrecise", 1, SumPrecise),
            ("tan", 1, Tan),
            ("tanh", 1, Tanh),
            ("trunc", 1, Trunc),
        ] {
            declare(heap, math, name, arity, method)?;
        }
        symbols::tag(
            heap,
            heap.realm().ok_or(StorageError::Kind)?.registry,
            math,
            "Math",
        )?;
        // Publish only after the entire namespace is ready.
        put(heap, bindings, "Math", Value::Object(math), METHOD)?;
    } else if let Some(kind) = ruvex_heap::Element::ALL
        .iter()
        .find(|e| key.iter().copied().eq(e.name().encode_utf16()))
    {
        let (ctor, _) = binary_constructor(heap, Method::for_element(*kind))?;
        put(heap, bindings, kind.name(), Value::Object(ctor), METHOD)?;
    } else if key == b"SharedArrayBuffer".map(u16::from) {
        let (ctor, _) = binary_constructor(heap, Method::SharedArrayBuffer)?;
        put(
            heap,
            bindings,
            "SharedArrayBuffer",
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"ArrayBuffer".map(u16::from) || key == b"DataView".map(u16::from) {
        let (name, method) = if key == b"ArrayBuffer".map(u16::from) {
            ("ArrayBuffer", Method::ArrayBuffer)
        } else {
            ("DataView", Method::DataView)
        };
        let (ctor, _) = binary_constructor(heap, method)?;
        put(heap, bindings, name, Value::Object(ctor), METHOD)?;
    } else if key == b"Promise".map(u16::from) {
        let (ctor, _) = promise_family(heap)?;
        put(heap, bindings, "Promise", Value::Object(ctor), METHOD)?;
    } else if key == b"WeakRef".map(u16::from) || key == b"FinalizationRegistry".map(u16::from) {
        symbols::install_family(heap)?;
        let finalizer = key == b"FinalizationRegistry".map(u16::from);
        let (ctor, _) = symbols::reference_family(heap, finalizer)?;
        put(
            heap,
            bindings,
            if finalizer {
                "FinalizationRegistry"
            } else {
                "WeakRef"
            },
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"WeakMap".map(u16::from) || key == b"WeakSet".map(u16::from) {
        let map = key == b"WeakMap".map(u16::from);
        let (ctor, _) = weak_family(heap, map)?;
        put(
            heap,
            bindings,
            if map { "WeakMap" } else { "WeakSet" },
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"Map".map(u16::from) || key == b"Set".map(u16::from) {
        let map = key == b"Map".map(u16::from);
        // Spread may consume these iterables without a prior global Symbol read.
        symbols::install_family(heap)?;
        let (ctor, _) = collection_family(heap, map)?;
        put(
            heap,
            bindings,
            if map { "Map" } else { "Set" },
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"AsyncDisposableStack".map(u16::from) {
        symbols::install_family(heap)?;
        let (ctor, _) = symbols::disposable_family(heap, true)?;
        put(
            heap,
            bindings,
            "AsyncDisposableStack",
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"DisposableStack".map(u16::from) {
        symbols::install_family(heap)?;
        let (ctor, _) = symbols::disposable_family(heap, false)?;
        put(
            heap,
            bindings,
            "DisposableStack",
            Value::Object(ctor),
            METHOD,
        )?;
    } else if key == b"Iterator".map(u16::from) {
        symbols::install_family(heap)?;
        let (ctor, _) = symbols::iterator_family(heap)?;
        put(heap, bindings, "Iterator", Value::Object(ctor), METHOD)?;
    } else if key == b"Symbol".map(u16::from) {
        symbols::install_family(heap)?;
    } else if key == b"Number".map(u16::from) {
        scalar_prototype(heap, Scalar::Number(0.))?;
    } else if key == b"BigInt".map(u16::from) {
        scalar_prototype(heap, Scalar::BIGINT_ZERO)?;
    } else if key == b"Boolean".map(u16::from) {
        scalar_prototype(heap, Scalar::Boolean(false))?;
    } else if key == b"eval".map(u16::from) {
        function(heap, bindings, "eval", 1, Method::Eval)?;
    } else if key == b"isNaN".map(u16::from) {
        function(heap, bindings, "isNaN", 1, Method::GlobalNaN)?;
    } else if let Some((name, method)) = [
        ("encodeURI", Method::EncodeUri),
        ("encodeURIComponent", Method::EncodeComponent),
        ("decodeURI", Method::DecodeUri),
        ("decodeURIComponent", Method::DecodeComponent),
        ("escape", Method::Escape),
        ("unescape", Method::Unescape),
    ]
    .into_iter()
    .find(|(name, _)| key.iter().copied().eq(name.encode_utf16()))
    {
        function(heap, bindings, name, 1, method)?;
    } else if key == b"isFinite".map(u16::from) {
        function(heap, bindings, "isFinite", 1, Method::GlobalFinite)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_once_and_never_expose_partial_namespaces() {
        let mut heap = Heap::new(1 << 18);
        install(&mut heap).unwrap();
        let global = heap.realm().unwrap().bindings;
        let key = text("Math").unwrap();
        let base = heap.used();
        assert!(heap.own(global, &key).unwrap().is_none());
        install_global(&mut heap, &key).unwrap();
        let total = heap.used();
        heap.collect(&[]).unwrap();
        let Value::Object(math) = heap.own(global, &key).unwrap().unwrap().value else {
            panic!()
        };
        assert_eq!(heap.namespace_kind(math), Ok(Some(Namespace::Math)));
        assert_eq!(
            heap.own(math, &text("PI").unwrap())
                .unwrap()
                .unwrap()
                .attributes,
            FIXED
        );
        install_global(&mut heap, &key).unwrap();
        assert_eq!(heap.used(), total);
        let mut small = Heap::new(base + (total - base) / 2);
        install(&mut small).unwrap();
        assert_eq!(install_global(&mut small, &key), Err(StorageError::Limit));
        assert!(
            small
                .own(small.realm().unwrap().bindings, &key)
                .unwrap()
                .is_none()
        );
        small.collect(&[]).unwrap();
        assert_eq!(small.used(), base);
    }
}
