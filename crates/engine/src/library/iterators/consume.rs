//! Synchronous iterator consumers. Each call, getter and advance returns
//! to paid dispatch. Only consumer failures and early success close the
//! iterator. A failing next, done or value read propagates directly.
use super::*;
use Method::*;

mod adapters;
mod keyed;
mod sets;
pub(in crate::library) use keyed::collection;
mod factory;
mod records;
pub(in crate::library) use adapters::adapter;
pub(in crate::library) use factory::array_factory;
pub(in crate::library) use records::objects;

const SOURCE: u8 = 16;
const OPENED: u8 = 17;
const CAPTURE: u8 = 18;
const ADVANCE: u8 = 19;
const RESULT: u8 = 20;
const DONE: u8 = 21;
const VALUE: u8 = 22;
const VISITED: u8 = 23;
const CLOSING: u8 = 24;
const CLOSED: u8 = 25;

// Private, traced slots. No prototype lookup or inherited setter is allowed.
const OWNER: u8 = 0;
const NEXT: u8 = 1;
const CURRENT: u8 = 2;
const ACC: u8 = 3;

fn object(v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(h) = v {
        Ok(h)
    } else {
        Err(TYPE)
    }
}

fn callable(c: &Invocation<'_>, v: Slot) -> Result<Handle, Failure> {
    let h = object(v)?;
    if c.heap.is_callable(h)? {
        Ok(h)
    } else {
        Err(TYPE)
    }
}

use scratch::{save, slot};

fn record(c: &mut Invocation<'_>, owner: Handle) -> Step {
    scratch::begin(c, owner)?;
    c.phase = CAPTURE;
    Ok(None)
}

/// The close path needs only the iterator and the pending completion.
/// Drop the accumulator and current result before entering user cleanup.
fn close(c: &mut Invocation<'_>, owner: Handle, result: Slot, kind: usize) -> Step {
    c.output = Some(owner);
    c.saved = Some(result);
    c.cursor = kind;
    c.phase = CLOSING;
    Ok(None)
}
const NORMAL: usize = 0;
const THROW: usize = 1;
const BUILTIN: usize = 2;

fn error(c: &mut Invocation<'_>, owner: Handle, kind: Exception) -> Step {
    close(c, owner, Value::Undefined, BUILTIN + kind as usize)
}

fn finish(c: &mut Invocation<'_>) -> Step {
    let v = c.saved.ok_or(StorageError::Kind)?;
    match c.cursor {
        NORMAL => Ok(Some(v)),
        THROW => Err(c.rethrow(v)),
        n => Err(Failure::Thrown(match n - BUILTIN {
            n if n == Exception::TypeError as usize => Exception::TypeError,
            n if n == Exception::RangeError as usize => Exception::RangeError,
            n if n == Exception::ReferenceError as usize => Exception::ReferenceError,
            n if n == Exception::SyntaxError as usize => Exception::SyntaxError,
            _ => return Err(StorageError::Kind.into()),
        })),
    }
}

fn cleanup(c: &mut Invocation<'_>) -> Step {
    let owner = c.output.ok_or(StorageError::Kind)?;
    let throwing = c.cursor != NORMAL;
    if throwing && c.callback_throw().is_some() {
        return finish(c);
    }
    if c.phase == CLOSED {
        let result = c.callback_result()?;
        if !throwing {
            object(result)?;
        }
        return finish(c);
    }
    let field = match c.descriptor_field(owner, "return") {
        Err(Failure::Thrown(_)) if throwing => return finish(c),
        other => other?,
    };
    let Some(method) = field else {
        if throwing {
            c.catch_callback();
        }
        return Ok(None);
    };
    let Some(v) = method else { return finish(c) };
    if matches!(v, Value::Null | Value::Undefined) {
        return finish(c);
    }
    let f = match callable(c, v) {
        Err(Failure::Thrown(_)) if throwing => return finish(c),
        other => other?,
    };
    c.call_zero(f, Value::Object(owner));
    if throwing {
        c.catch_callback();
    }
    c.phase = CLOSED;
    Ok(None)
}

fn close_throw(c: &mut Invocation<'_>, owner: Handle, e: Result<Slot, Exception>) -> Step {
    match e {
        Ok(v) => close(c, owner, v, THROW),
        Err(kind) => error(c, owner, kind),
    }
}

pub(in crate::library) fn iterable_list(c: &mut Invocation<'_>, source: Slot) -> Step {
    if c.phase < OPENED {
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        let Some(method) = iterator_method(c, source)? else {
            return Ok(None);
        };
        if matches!(method, Value::Undefined | Value::Null) {
            return Ok(Some(Value::Undefined));
        }
        c.call_zero(callable(c, method)?, source);
        c.phase = OPENED;
        return Ok(None);
    }
    run(c, IteratorToArray, source)
}

pub(in crate::library) fn iterator_method(c: &mut Invocation<'_>, source: Slot) -> Step {
    lookup_method(c, source, &b"iterator".map(u16::from))
}
pub(in crate::library) fn lookup_method(
    c: &mut Invocation<'_>,
    source: Slot,
    name: &[u16],
) -> Step {
    let proto = match source {
        Value::Object(h) => h,
        Value::String(_) => c.heap.realm().ok_or(UNKNOWN)?.string,
        v => standard::scalar_prototype(c.heap, ruvex_heap::Scalar::from_value(v).ok_or(TYPE)?)?,
    };
    let key = c.heap.well_known(name)?.ok_or(StorageError::Kind)?;
    let Some(method) = c.symbol_field(proto, source, key)? else {
        return Ok(None);
    };
    Ok(Some(method.unwrap_or(Value::Undefined)))
}

fn acquire(c: &mut Invocation<'_>, source: Slot, direct: bool) -> Step {
    let Some(method) = iterator_method(c, source)? else {
        return Ok(None);
    };
    if direct && matches!(method, Value::Null | Value::Undefined) {
        return record(c, object(source)?);
    }
    let f = callable(c, method)?;
    c.call_zero(f, source);
    c.phase = OPENED;
    Ok(None)
}

#[cfg(feature = "intl")]
pub(in crate::library) fn strings(c: &mut Invocation<'_>, source: Slot) -> Step {
    if c.phase == 0 {
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        c.phase = SOURCE;
    }
    run(c, ListFormatValue, source)
}

pub(in crate::library) fn sum(c: &mut Invocation<'_>, source: Slot) -> Step {
    if c.phase == 0 {
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        c.phase = SOURCE;
    }
    run(c, SumPrecise, source)
}

pub(in crate::library) fn run(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    match c.phase {
        0 => {
            let owner = object(c.receiver)?;
            if op == IteratorIncludes {
                match c.argument(1)? {
                    Value::Undefined => {}
                    Value::Number(n) if n == f64::INFINITY => {}
                    Value::Number(n) if n.is_nan() || (n.is_finite() && n % 1. != 0.) => {
                        return error(c, owner, Exception::TypeError);
                    }
                    Value::Number(n) if !(0. ..=9_007_199_254_740_991.).contains(&n) => {
                        return error(c, owner, Exception::RangeError);
                    }
                    Value::Number(_) => {}
                    _ => return error(c, owner, Exception::TypeError),
                }
            } else if op != IteratorToArray {
                match callable(c, first) {
                    Err(Failure::Thrown(kind)) => return error(c, owner, kind),
                    other => {
                        other?;
                    }
                }
            }
            return record(c, owner);
        }
        SOURCE => return acquire(c, first, false),
        OPENED => {
            let owner = object(c.callback_result()?)?;
            return record(c, owner);
        }
        CLOSING | CLOSED => return cleanup(c),
        _ => {}
    }
    let iter = slot(c, OWNER)?;
    let owner = object(iter)?;
    match c.phase {
        CAPTURE => {
            let Some(next) = c.descriptor_field(owner, "next")? else {
                return Ok(None);
            };
            save(c, NEXT, next.unwrap_or(Value::Undefined))?;
            match op {
                IteratorToArray | ListFormatValue => c.output = Some(c.heap.array()?),
                SumPrecise => c.output = Some(c.heap.start_sum()?),
                IteratorReduce if c.count > 1 => save(c, ACC, c.argument(1)?)?,
                _ => {}
            }
            c.phase = ADVANCE;
        }
        ADVANCE => {
            if matches!(op, ArrayFrom | MapGroupBy | ObjectGroupBy)
                && c.length >= factory::MAX_LENGTH
            {
                return error(c, owner, Exception::TypeError);
            }
            let f = callable(c, slot(c, NEXT)?)?;
            c.call_zero(f, iter);
            c.phase = RESULT;
        }
        RESULT => {
            let result = c.callback_result()?;
            object(result)?;
            save(c, CURRENT, result)?;
            c.phase = DONE;
        }
        DONE => {
            let result = object(slot(c, CURRENT)?)?;
            let Some(done) = c.descriptor_field(result, "done")? else {
                return Ok(None);
            };
            if done.is_some_and(|v| c.truthy(v)) {
                return exhausted(c, op);
            }
            c.phase = VALUE;
        }
        VALUE => {
            let result = object(slot(c, CURRENT)?)?;
            let Some(value) = c.descriptor_field(result, "value")? else {
                return Ok(None);
            };
            return consume(c, owner, op, first, value.unwrap_or(Value::Undefined));
        }
        VISITED => return visited(c, owner, op),
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}

fn exhausted(c: &mut Invocation<'_>, op: Method) -> Step {
    if sets::operation(op) {
        return sets::finish_set(c);
    }
    if matches!(op, MapCtor | SetCtor | WeakMapCtor | WeakSetCtor) {
        return keyed::complete(c);
    }
    if op == ArrayFrom {
        return factory::complete(c);
    }
    Ok(Some(match op {
        IteratorToArray | ListFormatValue | MapGroupBy | ObjectGroupBy | ObjectFromEntries => {
            Value::Object(c.output.ok_or(StorageError::Kind)?)
        }
        IteratorReduce if c.count < 2 && c.length == 0 => return Err(TYPE),
        IteratorReduce => slot(c, ACC)?,
        IteratorSome | IteratorIncludes => Value::Boolean(false),
        IteratorEvery => Value::Boolean(true),
        IteratorFind | IteratorForEach => Value::Undefined,
        SumPrecise => Value::Number(
            c.heap
                .active_sum(c.output.ok_or(StorageError::Kind)?)?
                .result(),
        ),
        _ => return Err(UNKNOWN),
    }))
}

fn consume(c: &mut Invocation<'_>, owner: Handle, op: Method, first: Slot, v: Slot) -> Step {
    if sets::operation(op) {
        return sets::accept(c, owner, op, v);
    }
    if matches!(
        op,
        MapCtor | SetCtor | WeakMapCtor | WeakSetCtor | MapGroupBy
    ) {
        return keyed::accept(c, owner, op, v);
    }
    if op == ArrayFrom {
        return factory::accept(c, v);
    }
    if matches!(op, ObjectGroupBy | ObjectFromEntries) {
        return records::accept(c, op, v);
    }
    let index = Value::Number(c.length as f64);
    c.phase = ADVANCE;
    match op {
        IteratorIncludes => {
            let skip = match c.argument(1)? {
                Value::Number(n) => n,
                _ => 0.,
            };
            if c.length as f64 >= skip
                && (c.same(first, v)
                    || matches!((first,v),(Value::Number(a), Value::Number(b)) if a == b))
            {
                return close(c, owner, Value::Boolean(true), NORMAL);
            }
        }
        ListFormatValue if !matches!(v, Value::String(_)) => {
            return error(c, owner, Exception::TypeError);
        }
        IteratorToArray | ListFormatValue => {
            standard::append(c.heap, c.output.ok_or(StorageError::Kind)?, v)?
        }
        SumPrecise => {
            if c.length >= (1 << 53) - 1 {
                return error(c, owner, Exception::RangeError);
            }
            let Value::Number(n) = v else {
                return error(c, owner, Exception::TypeError);
            };
            if !c
                .heap
                .active_sum(c.output.ok_or(StorageError::Kind)?)?
                .push(n)
            {
                return error(c, owner, Exception::RangeError);
            }
        }
        IteratorReduce if c.count < 2 && c.length == 0 => save(c, ACC, v)?,
        _ => {
            let f = callable(c, first)?;
            if op == IteratorReduce {
                let acc = slot(c, ACC)?;
                c.call_three(f, Value::Undefined, [acc, v, index]);
            } else {
                if op == IteratorFind {
                    save(c, CURRENT, v)?;
                }
                c.call_two(f, Value::Undefined, [v, index]);
            }
            c.catch_callback();
            c.phase = VISITED;
        }
    }
    c.length = c.length.saturating_add(1);
    Ok(None)
}

fn visited(c: &mut Invocation<'_>, owner: Handle, op: Method) -> Step {
    if let Some(e) = c.callback_throw() {
        return close_throw(c, owner, e);
    }
    let answer = c.callback_result()?;
    match op {
        IteratorReduce => save(c, ACC, answer)?,
        IteratorFind if c.truthy(answer) => return close(c, owner, slot(c, CURRENT)?, NORMAL),
        IteratorSome if c.truthy(answer) => return close(c, owner, Value::Boolean(true), NORMAL),
        IteratorEvery if !c.truthy(answer) => {
            return close(c, owner, Value::Boolean(false), NORMAL);
        }
        _ => {}
    }
    c.phase = ADVANCE;
    Ok(None)
}
