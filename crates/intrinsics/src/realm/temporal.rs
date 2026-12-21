//! Private realm roots survive guest replacement of Temporal.Instant.
use super::*;

pub(super) fn namespace(heap: &mut Heap) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    if let Some(data) = heap.own(registry, &text("Temporal")?)? {
        let Value::Object(ns) = data.value else {
            return Err(StorageError::Kind);
        };
        return Ok(ns);
    }
    symbols::install_family(heap)?;
    let ns = heap.object()?;
    // Fail explicitly on access rather than allowing absent constructors
    // to silently behave as undefined values or throw unrelated TypeErrors.
    for name in [
        "Now",
        "Duration",
        "PlainDate",
        "PlainDateTime",
        "PlainMonthDay",
        "PlainTime",
        "PlainYearMonth",
        "ZonedDateTime",
    ] {
        binary::getter(heap, ns, name, Method::TemporalPending)?;
    }
    let ctor = callable(heap, "Instant", 1, Method::Instant)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, ns, "Temporal")?;
    symbols::tag(heap, registry, proto, "Temporal.Instant")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    for (name, arity, method) in [
        ("fromEpochMilliseconds", 1, Method::InstantMs),
        ("fromEpochNanoseconds", 1, Method::InstantNs),
        ("from", 1, Method::InstantFrom),
        ("compare", 2, Method::InstantCompare),
    ] {
        declare(heap, ctor, name, arity, method)?;
    }
    for (name, arity, method) in [
        ("round", 1, Method::InstantRound),
        ("equals", 1, Method::InstantEquals),
        ("toString", 0, Method::InstantString),
        ("toJSON", 0, Method::InstantJSON),
        ("valueOf", 0, Method::InstantValue),
    ] {
        declare(heap, proto, name, arity, method)?;
    }
    binary::getter(heap, proto, "epochMilliseconds", Method::InstantGetMs)?;
    binary::getter(heap, proto, "epochNanoseconds", Method::InstantGetNs)?;
    put(heap, ns, "Instant", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.Instant.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    put(heap, registry, "Temporal", Value::Object(ns), FIXED)?;
    Ok(ns)
}
pub fn instant_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.Instant.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
