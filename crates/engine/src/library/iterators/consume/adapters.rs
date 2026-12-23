//! Wrappers forward the captured method directly. Helpers own an independent
//! cursor and reject recursive entry only while their algorithm is executing.
use super::*;
use ruvex_heap::Prototype;
mod joint;
mod lazy;

const PARTIAL: u8 = 8;
const TAG: u8 = 4;
const INDEX: u8 = 5;
const INNER: u8 = 6;
const INNER_NEXT: u8 = 7;
const LOOKUP: u8 = 26;
const PROXY_PARENT: u8 = 27;

pub(in crate::library) fn adapter(c: &mut Invocation<'_>, op: Method, arg: Slot) -> Step {
    match op {
        WrappedNext | WrappedReturn => wrapped(c, op),
        HelperNext | HelperReturn => lazy::resume(c, op == HelperReturn),
        IteratorConcat => concat(c),
        IteratorZip | IteratorZipKeyed => joint::create(c, op, arg),
        _ => create(c, op, arg),
    }
}

fn wrapped(c: &mut Invocation<'_>, op: Method) -> Step {
    let h = object(c.receiver)?;
    let Some((Iteration::Wrapped, Some(record), _)) = c.heap.iterator_state(h)? else {
        return Err(TYPE);
    };
    c.saved = Some(Value::Object(record));
    let iter = slot(c, OWNER)?;
    let f = if op == WrappedNext {
        slot(c, NEXT)?
    } else {
        let Some(method) = c.descriptor_field(object(iter)?, "return")? else {
            return Ok(None);
        };
        match method {
            None | Some(Value::Null | Value::Undefined) => {
                return result(c, Value::Undefined, true);
            }
            Some(v) => v,
        }
    };
    c.forward_list(callable(c, f)?, iter, None)?;
    Ok(None)
}

fn build(c: &mut Invocation<'_>, op: Method, arg: Slot) -> Step {
    let h = object(c.saved.ok_or(StorageError::Kind)?)?;
    let helper = op != IteratorFrom;
    if helper {
        save(c, ACC, arg)?;
        save(c, TAG, Value::Number(op as u16 as f64))?;
        save(c, INDEX, Value::Number(0.))?;
        save(c, INNER, Value::Undefined)?;
        if matches!(op, IteratorChunks | IteratorWindows) {
            save(c, INNER_NEXT, Value::Undefined)?;
            save(
                c,
                PARTIAL,
                Value::Boolean(op == IteratorChunks || c.length == 1),
            )?;
        }
    }
    let proto = standard::adapter_prototype(c.heap, helper)?;
    let kind = if helper {
        Iteration::Helper
    } else {
        Iteration::Wrapped
    };
    Ok(Some(Value::Object(c.heap.iterator(h, proto, kind)?)))
}

fn create(c: &mut Invocation<'_>, op: Method, arg: Slot) -> Step {
    match c.phase {
        CLOSING | CLOSED => cleanup(c),
        0 if op == IteratorFrom => {
            if !matches!(arg, Value::Object(_) | Value::String(_)) {
                return Err(TYPE);
            }
            acquire(c, arg, true)
        }
        OPENED => {
            let owner = object(c.callback_result()?)?;
            record(c, owner)
        }
        0 => {
            let owner = object(c.receiver)?;
            if let Some(e) = c.callback_throw() {
                return close_throw(c, owner, e);
            }
            if matches!(op, IteratorChunks | IteratorWindows) {
                let Value::Number(n) = arg else {
                    return error(c, owner, Exception::TypeError);
                };
                if !n.is_finite()
                    || standard::math::round(n, standard::math::Rounding::TowardZero) != n
                {
                    return error(c, owner, Exception::TypeError);
                }
                if !(1.0..=f64::from(u32::MAX)).contains(&n) {
                    return error(c, owner, Exception::RangeError);
                }
                if op == IteratorWindows {
                    let mode = c.argument(1)?;
                    let named = |key: &str| {
                        c.string_units(mode)
                            .is_some_and(|u| u.iter().copied().eq(key.encode_utf16()))
                    };
                    let partial = named("allow-partial");
                    if !partial && mode != Value::Undefined && !named("only-full") {
                        return error(c, owner, Exception::TypeError);
                    }
                    c.length = u64::from(partial);
                }
            } else if matches!(op, IteratorTake | IteratorDrop) {
                match c.number_step(arg) {
                    Err(Failure::Thrown(kind)) => return error(c, owner, kind),
                    Err(e) => return Err(e),
                    Ok(None) => {
                        c.catch_if_pending();
                        return Ok(None);
                    }
                    Ok(Some(n)) => {
                        let n = standard::math::round(n, standard::math::Rounding::TowardZero);
                        if n.is_nan() || n < 0. {
                            return error(c, owner, Exception::RangeError);
                        }
                        c.length = n.to_bits();
                    }
                }
            } else if !matches!(arg,Value::Object(f) if c.heap.is_callable(f)?) {
                return error(c, owner, Exception::TypeError);
            }
            record(c, owner)
        }
        CAPTURE => {
            let owner = object(slot(c, OWNER)?)?;
            let Some(next) = c.descriptor_field(owner, "next")? else {
                return Ok(None);
            };
            save(c, NEXT, next.unwrap_or(Value::Undefined))?;
            if op == IteratorFrom {
                c.output = Some(owner);
                c.phase = LOOKUP;
                return Ok(None);
            }
            let arg = if matches!(op, IteratorTake | IteratorDrop) {
                Value::Number(f64::from_bits(c.length))
            } else {
                arg
            };
            build(c, op, arg)
        }
        LOOKUP | PROXY_PARENT => {
            // OrdinaryHasInstance observes [[GetPrototypeOf]] at each link.
            // Keep the captured next method even if a trap changes the owner.
            let parent = if c.phase == PROXY_PARENT {
                c.phase = LOOKUP;
                match c.callback_result()? {
                    Value::Null => return build(c, op, arg),
                    Value::Object(parent) => parent,
                    _ => return Err(TYPE),
                }
            } else {
                let h = c.output.ok_or(StorageError::Kind)?;
                if c.heap.is_proxy(h)? {
                    let f = standard::internal_method(c.heap, Method::ReflectGetPrototypeOf)?;
                    c.call_one(f, Value::Undefined, Value::Object(h));
                    c.phase = PROXY_PARENT;
                    return Ok(None);
                }
                let Prototype::Link(parent) = c.heap.prototype(h)? else {
                    return build(c, op, arg);
                };
                parent
            };
            if parent == standard::iterator_family(c.heap)?.1 {
                return Ok(Some(slot(c, OWNER)?));
            }
            c.output = Some(parent);
            Ok(None)
        }
        _ => Err(StorageError::Kind.into()),
    }
}

// Capture open methods left to right, without starting any source yet.
fn concat(c: &mut Invocation<'_>) -> Step {
    let list = if let Some(h) = c.output {
        h
    } else {
        let h = c.heap.array()?;
        c.output = Some(h);
        h
    };
    if c.cursor == c.count as usize {
        let fields = c.heap.array()?;
        c.saved = Some(Value::Object(fields));
        return build(c, IteratorConcat, Value::Object(list));
    }
    let item = c.argument(c.cursor as u32)?;
    let h = object(item)?;
    let key = c
        .heap
        .well_known(&b"iterator".map(u16::from))?
        .ok_or(StorageError::Kind)?;
    let Some(f) = c.symbol_field(h, item, key)? else {
        return Ok(None);
    };
    let method = callable(c, f.ok_or(TYPE)?)?;
    standard::append(c.heap, list, item)?;
    standard::append(c.heap, list, Value::Object(method))?;
    c.cursor += 1;
    Ok(None)
}
