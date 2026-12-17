//! Declarative method metadata. Each name is encoded and checked at build
//! time, independently of any realm. Tables preserve own-property order.
use super::Method;
use core::num::NonZeroU16;
use ruvex_heap::MethodTable;

const fn ascii<const N: usize>(name: &str) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        let byte = name.as_bytes()[i];
        assert!(byte.is_ascii());
        out[i] = byte as u16;
        i += 1;
    }
    out
}

macro_rules! methods {
    ($table:ident, $(($name:literal, $arity:literal, $method:ident)),+ $(,)?) => {
        pub(super) static $table: MethodTable = MethodTable::checked(&[
            $((&ascii::<{ $name.len() }>($name), (
                NonZeroU16::new(Method::$method as u16).unwrap(), $arity
            )),)+
        ]).expect("invalid intrinsic method table");
    };
}

methods!(
    OBJECT,
    ("getOwnPropertyDescriptor", 2, Descriptor),
    ("getOwnPropertyDescriptors", 1, Descriptors),
    ("create", 2, Create),
    ("setPrototypeOf", 2, SetPrototypeOf),
    ("hasOwn", 2, HasOwn),
    ("freeze", 1, Freeze),
    ("defineProperty", 3, DefineProperty),
    ("defineProperties", 2, DefineProperties),
    ("keys", 1, Keys),
    ("getPrototypeOf", 1, GetPrototypeOf),
    ("getOwnPropertyNames", 1, OwnNames),
    ("getOwnPropertySymbols", 1, OwnSymbols),
    ("is", 2, Is),
    ("assign", 2, Unavailable),
    ("entries", 1, Unavailable),
    ("fromEntries", 1, Unavailable),
    ("groupBy", 2, Unavailable),
    ("isExtensible", 1, IsExtensible),
    ("isFrozen", 1, IsFrozen),
    ("isSealed", 1, IsSealed),
    ("preventExtensions", 1, PreventExtensions),
    ("seal", 1, Seal),
    ("values", 1, Unavailable),
);

methods!(
    OBJECT_PROTOTYPE,
    ("hasOwnProperty", 1, HasOwnProperty),
    ("propertyIsEnumerable", 1, Enumerable),
    ("isPrototypeOf", 1, IsPrototypeOf),
    ("valueOf", 0, ObjectValue),
    ("toString", 0, ObjectTag),
);

methods!(
    FUNCTION_PROTOTYPE,
    ("apply", 2, Apply),
    ("bind", 1, Bind),
    ("call", 1, Call),
    ("toString", 0, Unavailable),
);

methods!(
    ARRAY,
    ("isArray", 1, IsArray),
    ("from", 1, Unavailable),
    ("fromAsync", 1, Unavailable),
    ("of", 0, Unavailable),
);

methods!(
    ARRAY_PROTOTYPE,
    ("push", 1, Push),
    ("pop", 0, Pop),
    ("at", 1, Unavailable),
    ("concat", 1, Unavailable),
    ("copyWithin", 2, Unavailable),
    ("fill", 1, Unavailable),
    ("find", 1, ArrayFind),
    ("findIndex", 1, ArrayFindIndex),
    ("findLast", 1, ArrayFindLast),
    ("findLastIndex", 1, ArrayFindLastIndex),
    ("lastIndexOf", 1, Unavailable),
    ("reverse", 0, Unavailable),
    ("shift", 0, Unavailable),
    ("unshift", 1, Unavailable),
    ("slice", 2, Unavailable),
    ("sort", 1, Unavailable),
    ("splice", 2, Unavailable),
    ("includes", 1, Unavailable),
    ("indexOf", 1, Unavailable),
    ("join", 1, ArrayJoin),
    ("keys", 0, ArrayKeys),
    ("entries", 0, ArrayEntries),
    ("values", 0, ArrayValues),
    ("forEach", 1, ArrayForEach),
    ("filter", 1, Unavailable),
    ("flat", 0, Unavailable),
    ("flatMap", 1, Unavailable),
    ("map", 1, Unavailable),
    ("every", 1, ArrayEvery),
    ("some", 1, ArraySome),
    ("reduce", 1, ArrayReduce),
    ("reduceRight", 1, ArrayReduceRight),
    ("toReversed", 0, Unavailable),
    ("toSorted", 1, Unavailable),
    ("toSpliced", 2, Unavailable),
    ("with", 2, Unavailable),
    ("toLocaleString", 0, Unavailable),
    ("toString", 0, ArrayToString),
);

methods!(
    OBJECT_LEGACY,
    ("toLocaleString", 0, Unavailable),
    ("__defineGetter__", 2, Unavailable),
    ("__defineSetter__", 2, Unavailable),
    ("__lookupGetter__", 1, Unavailable),
    ("__lookupSetter__", 1, Unavailable),
);

methods!(
    STRING,
    ("fromCharCode", 1, FromCharCode),
    ("fromCodePoint", 1, FromCodePoint),
    ("raw", 1, StringRaw),
);

methods!(
    STRING_PROTOTYPE,
    ("toString", 0, StringToString),
    ("valueOf", 0, StringValue),
    ("at", 1, At),
    ("charAt", 1, CharAt),
    ("charCodeAt", 1, CharCodeAt),
    ("codePointAt", 1, CodePointAt),
    ("slice", 2, Slice),
    ("substring", 2, Substring),
    ("trim", 0, Trim),
    ("indexOf", 1, IndexOf),
    ("lastIndexOf", 1, LastIndexOf),
    ("includes", 1, Includes),
    ("startsWith", 1, StartsWith),
    ("endsWith", 1, EndsWith),
    ("isWellFormed", 0, IsWellFormed),
    ("toWellFormed", 0, ToWellFormed),
    ("padStart", 1, PadStart),
    ("padEnd", 1, PadEnd),
    ("repeat", 1, Repeat),
    ("split", 2, Split),
    ("substr", 2, Substr),
    ("concat", 1, Concat),
    ("anchor", 1, Unavailable),
    ("big", 0, Unavailable),
    ("blink", 0, Unavailable),
    ("bold", 0, Unavailable),
    ("fontcolor", 1, Unavailable),
    ("fontsize", 1, Unavailable),
    ("fixed", 0, Unavailable),
    ("italics", 0, Unavailable),
    ("link", 1, Unavailable),
    ("localeCompare", 1, Unavailable),
    ("match", 1, Unavailable),
    ("matchAll", 1, Unavailable),
    ("normalize", 0, Unavailable),
    ("replace", 2, Unavailable),
    ("replaceAll", 2, Unavailable),
    ("search", 1, Unavailable),
    ("small", 0, Unavailable),
    ("strike", 0, Unavailable),
    ("sub", 0, Unavailable),
    ("sup", 0, Unavailable),
    ("toLocaleLowerCase", 0, Unavailable),
    ("toLocaleUpperCase", 0, Unavailable),
    ("toLowerCase", 0, Unavailable),
    ("toUpperCase", 0, Unavailable),
);

methods!(
    JSON,
    ("stringify", 3, Stringify),
    ("parse", 2, Unavailable),
    ("isRawJSON", 1, IsRawJson),
    ("rawJSON", 1, RawJson),
);
