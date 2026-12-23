//! Segment views retain the original UTF-16 string. Each iterator owns its position.
use super::*;
use ruvex_heap::Handle;

fn instance(c: &mut Invocation<'_>, kind: Method, formatter: Slot, input: Slot) -> Step {
    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
    let Value::Object(proto) = c
        .heap
        .own(registry, &[0, kind as u16, 1])?
        .ok_or(UNKNOWN)?
        .value
    else {
        return Err(UNKNOWN);
    };
    let record = c.heap.array()?;
    for value in [formatter, input, Value::Number(0.)] {
        standard::append(c.heap, record, value)?;
    }
    let object = c.heap.object()?;
    c.heap.set_prototype(object, Prototype::Link(proto))?;
    if !c.heap.add_private(
        object,
        brand(c, kind)?,
        PrivateElement::Field(Value::Object(record)),
    )? {
        return Err(UNKNOWN);
    }
    Ok(Some(Value::Object(object)))
}
fn position(c: &mut Invocation<'_>, record: Handle, index: usize) -> Result<(), Failure> {
    if !c
        .heap
        .replace_index(record, 2, Value::Number(index as f64))?
    {
        return Err(UNKNOWN);
    }
    Ok(())
}
pub(super) fn invoke(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    use Method::*;
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let kind = match method {
        SegmentText => SegmenterCtor,
        SegmentNext => SegmentNext,
        _ => SegmentContaining,
    };
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(h, brand(c, kind)?)?
    else {
        return Err(TYPE);
    };
    if method == SegmentText {
        let Some(input) = c.string_step(first)? else {
            return Ok(None);
        };
        return instance(c, SegmentContaining, Value::Object(record), input);
    }
    let Value::Object(formatter) = c.heap.direct_index(record, 0)?.ok_or(UNKNOWN)? else {
        return Err(UNKNOWN);
    };
    let input = c.heap.direct_index(record, 1)?.ok_or(UNKNOWN)?;
    if method == SegmentIterate {
        return instance(c, SegmentNext, Value::Object(formatter), input);
    }
    let len = c.string_length(input).ok_or(UNKNOWN)?;
    let query = if method == SegmentContaining {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        if n <= -1. || n >= len as f64 || len == 0 {
            return Ok(Some(Value::Undefined));
        }
        Some(n as usize)
    } else {
        None
    };
    let Value::Number(index) = c.heap.direct_index(record, 2)?.ok_or(UNKNOWN)? else {
        return Err(UNKNOWN);
    };
    let cached = index as usize;
    let target = query.unwrap_or(cached);
    if target >= len {
        return iterators::result(c, Value::Undefined, true);
    }
    let locale = ascii(c, c.heap.direct_index(formatter, 0)?.ok_or(UNKNOWN)?)?;
    let granularity = ascii(c, c.heap.direct_index(formatter, 1)?.ok_or(UNKNOWN)?)?;
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let (start, end, word) = c.with_string_work(input, input, |text, _, work| {
        let mut start = if cached <= target { cached } else { 0 };
        loop {
            let (width, word) = provider
                .next_segment(&locale, &granularity, &text[start..], work)
                .ok_or(StorageError::Work)?;
            if width == 0 || width > len - start {
                return Err(UNKNOWN);
            }
            let end = start + width;
            if end > target {
                return Ok((start, end, word));
            }
            start = end;
        }
    })?;
    let segment = strings::copy(c, input, start, end)?.ok_or(UNKNOWN)?;
    let obj = c.heap.object()?;
    for (key, v) in [
        ("segment", segment),
        ("index", Value::Number(start as f64)),
        ("input", input),
    ]
    .into_iter()
    .chain((granularity == "word").then_some(("isWordLike", Value::Boolean(word))))
    {
        let mut name = c.heap.buffer(key.len())?;
        name.extend(key.encode_utf16());
        c.heap.define_initial(obj, name, Data::ordinary(v))?;
    }
    let result = Value::Object(obj);
    if query.is_some() {
        position(c, record, start)?;
        Ok(Some(result))
    } else {
        let step = iterators::result(c, result, false)?;
        position(c, record, end)?;
        Ok(step)
    }
}
