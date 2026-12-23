//! Declarative method metadata. Each name is encoded and checked at build
//! time, independently of any realm. Tables preserve own-property order.
use super::Method;
use core::num::NonZeroU16;
use ruvex_heap::MethodTable;

pub(super) const fn ascii<const N: usize>(name: &str) -> [u16; N] {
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
    REFLECT,
    ("apply", 3, ReflectApply),
    ("construct", 2, ReflectConstruct),
    ("defineProperty", 3, ReflectDefineProperty),
    ("deleteProperty", 2, ReflectDeleteProperty),
    ("get", 2, ReflectGet),
    (
        "getOwnPropertyDescriptor",
        2,
        ReflectGetOwnPropertyDescriptor
    ),
    ("getPrototypeOf", 1, ReflectGetPrototypeOf),
    ("has", 2, ReflectHas),
    ("isExtensible", 1, ReflectIsExtensible),
    ("ownKeys", 1, ReflectOwnKeys),
    ("preventExtensions", 1, ReflectPreventExtensions),
    ("set", 3, ReflectSet),
    ("setPrototypeOf", 2, ReflectSetPrototypeOf),
);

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
    ("assign", 2, ObjectAssign),
    ("entries", 1, ObjectEntries),
    ("fromEntries", 1, ObjectFromEntries),
    ("groupBy", 2, ObjectGroupBy),
    ("isExtensible", 1, IsExtensible),
    ("isFrozen", 1, IsFrozen),
    ("isSealed", 1, IsSealed),
    ("preventExtensions", 1, PreventExtensions),
    ("seal", 1, Seal),
    ("values", 1, ObjectValues),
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
    ("toString", 0, FunctionText),
);

methods!(
    ARRAY,
    ("isArray", 1, IsArray),
    ("from", 1, ArrayFrom),
    ("fromAsync", 1, ArrayFromAsync),
    ("of", 0, ArrayOf),
);

methods!(
    ARRAY_PROTOTYPE,
    ("push", 1, Push),
    ("pop", 0, Pop),
    ("at", 1, ArrayAt),
    ("concat", 1, ArrayConcat),
    ("copyWithin", 2, ArrayCopyWithin),
    ("fill", 1, ArrayFill),
    ("find", 1, ArrayFind),
    ("findIndex", 1, ArrayFindIndex),
    ("findLast", 1, ArrayFindLast),
    ("findLastIndex", 1, ArrayFindLastIndex),
    ("lastIndexOf", 1, ArrayLastIndexOf),
    ("reverse", 0, ArrayReverse),
    ("shift", 0, ArrayShift),
    ("unshift", 1, ArrayUnshift),
    ("slice", 2, ArraySlice),
    ("sort", 1, ArraySort),
    ("splice", 2, ArraySplice),
    ("includes", 1, ArrayIncludes),
    ("indexOf", 1, ArrayIndexOf),
    ("join", 1, ArrayJoin),
    ("keys", 0, ArrayKeys),
    ("entries", 0, ArrayEntries),
    ("values", 0, ArrayValues),
    ("forEach", 1, ArrayForEach),
    ("filter", 1, ArrayFilter),
    ("flat", 0, ArrayFlat),
    ("flatMap", 1, ArrayFlatMap),
    ("map", 1, ArrayMap),
    ("every", 1, ArrayEvery),
    ("some", 1, ArraySome),
    ("reduce", 1, ArrayReduce),
    ("reduceRight", 1, ArrayReduceRight),
    ("toReversed", 0, ArrayToReversed),
    ("toSorted", 1, ArrayToSorted),
    ("toSpliced", 2, ArrayToSpliced),
    ("with", 2, ArrayWith),
    ("toLocaleString", 0, ArrayLocale),
    ("toString", 0, ArrayToString),
);

methods!(
    OBJECT_LEGACY,
    ("toLocaleString", 0, ObjectLocale),
    ("__defineGetter__", 2, DefineGetter),
    ("__defineSetter__", 2, DefineSetter),
    ("__lookupGetter__", 1, LookupGetter),
    ("__lookupSetter__", 1, LookupSetter),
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
    ("anchor", 1, HtmlAnchor),
    ("big", 0, HtmlBig),
    ("blink", 0, HtmlBlink),
    ("bold", 0, HtmlBold),
    ("fontcolor", 1, HtmlFontcolor),
    ("fontsize", 1, HtmlFontsize),
    ("fixed", 0, HtmlFixed),
    ("italics", 0, HtmlItalics),
    ("link", 1, HtmlLink),
    ("localeCompare", 1, LocaleCompare),
    ("match", 1, StringMatch),
    ("matchAll", 1, StringMatchAll),
    ("normalize", 0, Normalize),
    ("replace", 2, StringReplace),
    ("replaceAll", 2, StringReplaceAll),
    ("search", 1, StringSearch),
    ("small", 0, HtmlSmall),
    ("strike", 0, HtmlStrike),
    ("sub", 0, HtmlSub),
    ("sup", 0, HtmlSup),
    ("toLocaleLowerCase", 0, LocaleLower),
    ("toLocaleUpperCase", 0, LocaleUpper),
    ("toLowerCase", 0, LowerCase),
    ("toUpperCase", 0, UpperCase),
);

methods!(
    JSON,
    ("stringify", 3, Stringify),
    ("parse", 2, ParseJson),
    ("isRawJSON", 1, IsRawJson),
    ("rawJSON", 1, RawJson),
);

methods!(
    ARRAY_ORIGINALS,
    ("values", 0, ArrayValues),
    ("toString", 0, ArrayToString),
);

methods!(TYPED_FACTORIES, ("from", 1, TypedFrom), ("of", 0, TypedOf),);

methods!(
    TYPED_METHODS,
    ("values", 0, TypedValues),
    ("keys", 0, TypedKeys),
    ("entries", 0, TypedEntries),
    ("subarray", 2, TypedSubarray),
    ("set", 1, TypedSet),
    ("copyWithin", 2, TypedCopyWithin),
    ("fill", 1, TypedFill),
    ("toString", 0, ArrayToString),
    ("forEach", 1, TypedForEach),
    ("every", 1, TypedEvery),
    ("some", 1, TypedSome),
    ("find", 1, TypedFind),
    ("findIndex", 1, TypedFindIndex),
    ("findLast", 1, TypedFindLast),
    ("findLastIndex", 1, TypedFindLastIndex),
    ("reduce", 1, TypedReduce),
    ("reduceRight", 1, TypedReduceRight),
    ("at", 1, TypedAt),
    ("includes", 1, TypedIncludes),
    ("join", 1, TypedJoin),
    ("toLocaleString", 0, TypedLocale),
    ("map", 1, TypedMap),
    ("filter", 1, TypedFilter),
    ("slice", 2, TypedSlice),
    ("with", 2, TypedWith),
    ("toReversed", 0, TypedToReversed),
    ("reverse", 0, TypedReverse),
    ("sort", 1, TypedSort),
    ("toSorted", 1, TypedToSorted),
    ("indexOf", 1, TypedIndexOf),
    ("lastIndexOf", 1, TypedLastIndexOf),
);

methods!(
    BYTE_FACTORIES,
    ("fromBase64", 1, FromBase64),
    ("fromHex", 1, FromHex),
);

methods!(
    BYTE_METHODS,
    ("setFromBase64", 1, SetFromBase64),
    ("setFromHex", 1, SetFromHex),
    ("toBase64", 0, ToBase64),
    ("toHex", 0, ToHex),
);

methods!(
    BUFFER_METHODS,
    ("resize", 1, BufferResize),
    ("slice", 2, BufferSlice),
    ("sliceToImmutable", 2, BufferSliceImmutable),
    ("transfer", 0, BufferTransfer),
    ("transferToFixedLength", 0, BufferTransferFixed),
    ("transferToImmutable", 0, BufferTransferImmutable),
);

methods!(
    VIEW_METHODS,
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
);
