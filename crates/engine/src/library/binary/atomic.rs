//! Single-agent integer operations. Conversion may invoke guest code, but
//! the final validation and update run in one non-suspending interpreter step.
use super::*;
use ruvex_heap::Element;

fn integer(x: f64) -> f64 {
    if x.is_nan() || x.abs() < 1.0 {
        0.0
    } else if x.abs() >= 4503599627370496.0 {
        x
    } else {
        (x as i64) as f64
    }
}

fn operand(
    c: &mut Invocation<'_>,
    kind: Element,
    input: Slot,
    store: bool,
) -> Result<Option<Slot>, Failure> {
    if kind.bigint() {
        if store {
            let Some(v) = c.primitive_step(input, false)? else {
                return Ok(None);
            };
            if matches!(v, Value::Number(_)) {
                return Err(TYPE);
            }
            return c.bigint_step(v, None);
        }
        return c.element_step(kind, input);
    }
    Ok(c.number_step(input)?.map(|x| Value::Number(integer(x))))
}

pub(in crate::library) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    if method == AtomicPause {
        match first {
            Value::Undefined => (),
            Value::Number(n) if n.is_finite() && n == integer(n) => (),
            _ => return Err(TYPE),
        }
        core::hint::spin_loop();
        return Ok(Some(Value::Undefined));
    }
    if method == AtomicIsLockFree {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        let size = integer(n);
        return Ok(Some(Value::Boolean(
            size == 4.0
                || (size == 1.0 && cfg!(target_has_atomic = "8"))
                || (size == 2.0 && cfg!(target_has_atomic = "16"))
                || (size == 8.0 && cfg!(target_has_atomic = "64")),
        )));
    }
    let h = object(first)?;
    let kind = c.heap.element(h)?.ok_or(TYPE)?;
    if c.cursor == 0 {
        if matches!(
            kind,
            Element::Uint8Clamped | Element::Float16 | Element::Float32 | Element::Float64
        ) || (matches!(method, AtomicNotify | AtomicWait | AtomicWaitAsync)
            && !matches!(kind, Element::Int32 | Element::BigInt64))
        {
            return Err(TYPE);
        }
        if !matches!(
            method,
            AtomicLoad | AtomicNotify | AtomicWait | AtomicWaitAsync
        ) && c
            .heap
            .block(c.heap.view_buffer(h)?.ok_or(TYPE)?)?
            .ok_or(TYPE)?
            .immutable()
        {
            return Err(TYPE);
        }
        c.length = c.heap.element_count(h)?.ok_or(TYPE)? as u64;
        if matches!(method, AtomicWait | AtomicWaitAsync) {
            let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
            if !c.heap.block(buffer)?.ok_or(TYPE)?.shared() {
                return Err(TYPE);
            }
        }
        c.cursor = 1;
    }
    if c.cursor == 1 {
        let Some(i) = index(c, c.argument(1)?)? else {
            return Ok(None);
        };
        if i >= c.length {
            return Err(RANGE);
        }
        c.length = i;
        c.cursor = 2;
        c.phase = 0;
        return Ok(None);
    }
    if method == AtomicNotify {
        let count = match c.argument(2)? {
            Value::Undefined => usize::MAX,
            v => {
                let Some(n) = c.number_step(v)? else {
                    return Ok(None);
                };
                integer(n) as usize
            }
        };
        let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
        if !c.heap.block(buffer)?.ok_or(TYPE)?.shared() {
            return Ok(Some(Value::Number(0.0)));
        }
        let offset = c.heap.view_range(h)?.ok_or(TYPE)?.start + c.length as usize * kind.size();
        c.charge_compilation(c.heap.pending_waits() as u64 * 2)?;
        let n = c.heap.notify_waits(buffer, offset, count)?;
        return Ok(Some(Value::Number(n as f64)));
    }
    if c.cursor == 2 && method != AtomicLoad {
        let Some(v) = operand(c, kind, c.argument(2)?, method == AtomicStore)? else {
            return Ok(None);
        };
        c.saved = Some(v);
        c.cursor = 3;
        c.phase = 0;
        return Ok(None);
    }
    let timeout = if matches!(method, AtomicWait | AtomicWaitAsync) {
        let Some(n) = c.number_step(c.argument(3)?)? else {
            return Ok(None);
        };
        if n.is_nan() { f64::INFINITY } else { n }
    } else {
        0.0
    };
    let replacement = if method == AtomicCompareExchange {
        let Some(v) = operand(c, kind, c.argument(3)?, false)? else {
            return Ok(None);
        };
        Some(v)
    } else {
        None
    };
    let i = u32::try_from(c.length).map_err(|_| RANGE)?;
    if method == AtomicLoad {
        return Ok(Some(c.heap.indexed_value(h, i)?.ok_or(TYPE)?));
    }
    let value = c.saved.ok_or(UNKNOWN)?;
    let input = if kind.bigint() {
        let Some(bits) = c.bigint_bits_step(value)? else {
            return Err(UNKNOWN);
        };
        bits
    } else {
        kind.bits(value)?
    };

    if matches!(method, AtomicWait | AtomicWaitAsync) {
        #[cfg(all(
            feature = "host-memory",
            target_has_atomic = "64",
            target_has_atomic = "ptr"
        ))]
        if let Some(host) = c.agent {
            if method == AtomicWait && !host.can_block() {
                return Err(TYPE);
            }
            let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
            let shared = c.heap.export_shared(buffer)?;
            if method == AtomicWait {
                let offset = c.heap.view_range(h)?.ok_or(TYPE)?.start + i as usize * kind.size();
                let status = if let Some(ticket) = shared
                    .subscribe(offset, kind.width(), input)
                    .map_err(|_| StorageError::Limit)?
                {
                    let start = host.now();
                    loop {
                        let left = timeout - (host.now() - start);
                        if let Some(ready) = ticket.poll(left <= 0.0) {
                            break if ready { "ok" } else { "timed-out" };
                        }
                        host.sleep(left.min(1.0))?;
                    }
                } else {
                    "not-equal"
                };
                let mut units = c.heap.buffer(status.len())?;
                units.extend(status.encode_utf16());
                return Ok(Some(Value::String(ruvex_heap::PayloadKey::Dynamic(
                    c.heap.insert(units)?,
                ))));
            }
        }
        let current = kind.bits(c.heap.indexed_value(h, i)?.ok_or(TYPE)?)?;
        let mut pending = current == input && timeout > 0.0;
        let value = if !pending {
            let status = if current != input {
                "not-equal"
            } else {
                "timed-out"
            };
            let mut units = c.heap.buffer(status.len())?;
            units.extend(status.encode_utf16());
            Value::String(ruvex_heap::PayloadKey::Dynamic(c.heap.insert(units)?))
        } else {
            if method == AtomicWait {
                return Err(Failure::Unsupported(Feature::HostBinding));
            }
            let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
            let offset = c.heap.view_range(h)?.ok_or(TYPE)?.start + i as usize * kind.size();
            let proto = standard::promise_family(c.heap)?.1;
            let promise = c.heap.promise(proto)?;
            pending = c
                .heap
                .wait_async(buffer, offset, promise, timeout, kind, input)?;
            if pending {
                Value::Object(promise)
            } else {
                let mut units = c.heap.buffer(9)?;
                units.extend("not-equal".encode_utf16());
                Value::String(ruvex_heap::PayloadKey::Dynamic(c.heap.insert(units)?))
            }
        };
        if method == AtomicWait {
            return Ok(Some(value));
        }
        let response = c.heap.object()?;
        for (name, v) in [("async", Value::Boolean(pending)), ("value", value)] {
            let mut key = c.heap.buffer(name.len())?;
            key.extend(name.encode_utf16());
            c.heap.create_data_property(response, key, v)?;
        }
        return Ok(Some(Value::Object(response)));
    }
    use ruvex_heap::Update;
    let op = match method {
        AtomicStore | AtomicExchange => Update::Exchange(input),
        AtomicAdd => Update::Add(input),
        AtomicSub => Update::Sub(input),
        AtomicAnd => Update::And(input),
        AtomicOr => Update::Or(input),
        AtomicXor => Update::Xor(input),
        AtomicCompareExchange => {
            Update::CompareExchange(input, kind.bits(replacement.ok_or(UNKNOWN)?)?)
        }
        _ => return Err(UNKNOWN),
    };
    let old = c.heap.update_indexed(h, i, op)?.ok_or(TYPE)?;
    Ok(Some(if method == AtomicStore { value } else { old }))
}
