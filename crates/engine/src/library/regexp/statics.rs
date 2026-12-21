use super::*;

pub(in crate::library) fn access(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
    let ctor = c
        .heap
        .own(registry, &b"RegExpConstructor".map(u16::from))?
        .ok_or(UNKNOWN)?
        .value;
    if c.receiver != ctor {
        return Err(TYPE);
    }
    if method == Method::RegExpSetInput {
        let Some(Value::String(key)) = c.string_step(first)? else {
            return Ok(None);
        };
        c.heap.regexp_statics().input = key;
        return Ok(Some(Value::Undefined));
    }
    let name = c.heap.initial_name(c.callee)?;
    let key = *name.last().ok_or(UNKNOWN)?;
    let state = c.heap.regexp_statics();
    // The getter's immutable initial name distinguishes the numbered captures.
    let source = Value::String(state.subject);
    let span = match method {
        Method::RegExpInput => return Ok(Some(Value::String(state.input))),
        Method::RegExpLastMatch => state.span.clone(),
        Method::RegExpLastParen => state.last.clone(),
        Method::RegExpLeft => 0..state.span.start,
        Method::RegExpRight => state.span.end..c.string_length(source).ok_or(UNKNOWN)?,
        Method::RegExpCapture => state
            .captures
            .get(usize::from(key) - 49)
            .ok_or(UNKNOWN)?
            .clone(),
        _ => return Err(UNKNOWN),
    };
    if span.is_empty() {
        return Ok(Some(Value::String(PayloadKey::Empty)));
    }
    let mut out = c.heap.buffer(span.len())?;
    out.extend_from_slice(
        c.string_units(source)
            .and_then(|s| s.get(span))
            .ok_or(UNKNOWN)?,
    );
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(out)?,
    ))))
}
