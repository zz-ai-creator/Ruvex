//! Search and literal-separator splitting. String positions are UTF-16 offsets.
use super::*;
use ruvex_heap::Data;

pub(super) fn find(c: &mut Invocation<'_>, source: Slot, method: Method) -> Step {
    use Method::*;
    if matches!(method, StartsWith | EndsWith | Includes)
        && c.output.is_none()
        && c.phase != 20
        && let Value::Object(h) = c.argument(0)?
    {
        let mut regexp = c.heap.regexp_source(h)?.is_some();
        if let Some(sym) = c.heap.well_known(&b"match".map(u16::from))? {
            let Some(flag) = c.symbol_field(h, Value::Object(h), sym)? else {
                return Ok(None);
            };
            if let Some(v) = flag
                && !matches!(v, Value::Undefined)
            {
                regexp = c.truthy(v);
            }
        }
        if regexp {
            return Err(TYPE);
        }
        c.phase = 20;
    }
    let needle = match (c.argument(0)?, c.output) {
        (v @ Value::String(_), _) => v,
        (_, Some(h)) => Value::String(PayloadKey::Dynamic(h)),
        (v, None) => {
            let Some(part) = c.key_step(v)? else {
                return Ok(None);
            };
            let h = c.heap.insert(part)?;
            c.output = Some(h);
            c.phase = 0;
            Value::String(PayloadKey::Dynamic(h))
        }
    };
    let bound = c.argument(1)?;
    let n = if method == EndsWith && matches!(bound, Value::Undefined) {
        f64::INFINITY
    } else {
        let Some(x) = c.number_step(bound)? else {
            return Ok(None);
        };
        if method == LastIndexOf && x.is_nan() {
            f64::INFINITY
        } else {
            x
        }
    };
    let full = units(c, source)?;
    let pat = units(c, needle)?;
    let pos = position(n as i64, full.len(), false);
    if method == StartsWith {
        return Ok(Some(Value::Boolean(full[pos..].starts_with(pat))));
    }
    if method == EndsWith {
        return Ok(Some(Value::Boolean(full[..pos].ends_with(pat))));
    }
    let available = c.heap.available();
    let found = if method == LastIndexOf {
        let end = pos.saturating_add(pat.len()).min(full.len());
        utf16::locate(&full[..end], pat, true, available)?
    } else {
        utf16::locate(&full[pos..], pat, false, available)?.map(|i| pos + i)
    };
    Ok(Some(if method == Includes {
        Value::Boolean(found.is_some())
    } else {
        Value::Number(found.map_or(-1., |x| x as f64))
    }))
}

// The two operands can each be guest conversion results. If the separator
// is already a string it stays in the original caller window. Otherwise the
// private record keeps both operands live while the output array grows.
pub(super) const EMIT: u8 = 8;
pub(super) fn split(c: &mut Invocation<'_>, source: Slot) -> Step {
    let sep = c.argument(0)?;
    if c.cursor == 0 {
        let bound = c.argument(1)?;
        let limit = if matches!(bound, Value::Undefined) {
            u32::MAX
        } else {
            let Some(n) = c.uint32_step(bound)? else {
                return Ok(None);
            };
            n
        };
        c.length = u64::from(limit);
        c.cursor = 1;
        c.phase = 0;
    }
    // Limit zero still observes separator coercion.
    let Some(pattern) = c.string_step(sep)? else {
        return Ok(None);
    };
    let array = c.heap.array()?;
    if c.length == 0 {
        return Ok(Some(Value::Object(array)));
    }
    if matches!(sep, Value::Undefined) {
        standard::append(c.heap, array, source)?;
        return Ok(Some(Value::Object(array)));
    }
    if !matches!(sep, Value::String(_)) {
        let pair = c.heap.object()?;
        for (i, value) in [source, pattern].into_iter().enumerate() {
            c.heap
                .define_initial(pair, standard::decimal(i)?, Data::ordinary(value))?;
        }
        c.saved = Some(Value::Object(pair));
    }
    c.output = Some(array);
    c.phase = EMIT;
    c.cursor = 0;
    Ok(None)
}

/// Emit one element per paid step. No result is observable before completion.
pub(super) fn emit(c: &mut Invocation<'_>) -> Step {
    let array = c.output.ok_or(StorageError::Kind)?;
    let (source, pattern) = match c.saved.ok_or(StorageError::Kind)? {
        Value::Object(pair) => {
            let item = |i| {
                c.heap
                    .own(pair, &[i])?
                    .map(|d| d.value)
                    .ok_or(StorageError::Kind)
            };
            (item(48)?, item(49)?)
        }
        v => (v, c.argument(0)?),
    };
    let s = units(c, source)?;
    let pat = units(c, pattern)?;
    let start = c.cursor;
    let (end, next) = if pat.is_empty() {
        if start == s.len() {
            return Ok(Some(Value::Object(array)));
        }
        (start + 1, (start + 1 < s.len()).then_some(start + 1))
    } else if let Some(i) = utf16::locate(&s[start..], pat, false, c.heap.available())? {
        (start + i, Some(start + i + pat.len()))
    } else {
        (s.len(), None)
    };
    let part = copy(c, source, start, end)?.ok_or(StorageError::Kind)?;
    standard::append(c.heap, array, part)?;
    c.length -= 1;
    if let Some(i) = next.filter(|_| c.length != 0) {
        c.cursor = i;
        Ok(None)
    } else {
        Ok(Some(Value::Object(array)))
    }
}
