//! Promise combinators consume iterables incrementally. Only the capability,
//! result list and remaining count escape into element callbacks.
use super::super::errors::{field, string};
use super::*;
use scratch::{save, slot};

const RESOLVE: u8 = 2;
const ITERATOR: u8 = 3;
const OPEN: u8 = 4;
const NEXT: u8 = 5;
const ADVANCE: u8 = 6;
const RESULT: u8 = 7;
const DONE: u8 = 8;
const VALUE: u8 = 9;
const WRAP: u8 = 10;
const THEN: u8 = 11;
const LINK: u8 = 12;
const ATTACHED: u8 = 13;
const FINISH: u8 = 14;
const CLOSE: u8 = 15;
const CLOSED: u8 = 16;
const REJECT: u8 = 17;
const RETURN: u8 = 18;
const SETTLED: u8 = 19;

fn obj(v: Slot) -> Result<Handle, Failure> {
    match v {
        Value::Object(h) => Ok(h),
        _ => Err(TYPE),
    }
}
fn read(c: &Invocation<'_>, h: Handle, i: u32) -> Result<Slot, Failure> {
    c.heap.direct_index(h, i)?.ok_or(UNKNOWN)
}
fn count(c: &mut Invocation<'_>, state: Handle, delta: f64) -> Result<bool, Failure> {
    let Value::Number(n) = read(c, state, 3)? else {
        return Err(UNKNOWN);
    };
    if !c.heap.replace_index(state, 3, Value::Number(n + delta))? {
        return Err(UNKNOWN);
    }
    Ok(n + delta == 0.0)
}
fn complete(c: &mut Invocation<'_>, state: Handle, any: bool) -> Result<(), Failure> {
    let f = obj(read(c, state, u32::from(any))?)?;
    let list = read(c, state, 2)?;
    let v = if any {
        let e = standard::error(c.heap, AggregateError, None)?;
        field(c, e, "errors", list, false)?;
        Value::Object(e)
    } else {
        list
    };
    c.call_one(f, Value::Undefined, v);
    Ok(())
}
pub(super) fn element(c: &mut Invocation<'_>, op: Method, v: Slot) -> Step {
    if c.phase != 0 {
        return Ok(Some(c.callback_result()?));
    }
    let r = c.heap.captured_record(c.callee)?;
    let Some(Value::Object(state)) = c.heap.cell(r, 0, 0)? else {
        return Ok(Some(Value::Undefined));
    };
    let Some(Value::Number(index)) = c.heap.cell(r, 0, 1)? else {
        return Err(UNKNOWN);
    };
    let list = obj(read(c, state, 2)?)?;
    let item = if matches!(op, PromiseSettledOk | PromiseSettledErr) {
        let yes = op == PromiseSettledOk;
        let item = c.heap.object()?;
        let status = string(c, if yes { "fulfilled" } else { "rejected" })?;
        field(c, item, "status", status, true)?;
        field(c, item, if yes { "value" } else { "reason" }, v, true)?;
        Value::Object(item)
    } else {
        v
    };
    if !c.heap.replace_index(list, index as u32, item)? {
        return Err(UNKNOWN);
    }
    c.heap.set_cell(r, 0, 0, Value::Undefined, false)?;
    if count(c, state, -1.)? {
        c.phase = 1;
        complete(c, state, op == PromiseAnyErr)?;
        return Ok(None);
    }
    Ok(Some(Value::Undefined))
}

/// Join internal import promises without invoking user-provided combinators.
/// Each attachment consumes a separate invocation step.
pub(super) fn join_modules(c: &mut Invocation<'_>, source: Slot) -> Step {
    let inputs = obj(source)?;
    if c.phase == 0 {
        let len = c.heap.length(inputs)?.ok_or(TYPE)?.value;
        if len == 0 || len > 1024 {
            return Err(TYPE);
        }
        let (_, proto) = standard::promise_family(c.heap)?;
        let promise = c.heap.promise(proto)?;
        let (yes, no) = resolvers(c, promise)?;
        let state = c.heap.array()?;
        let values = c.heap.array()?;
        c.heap.set_prototype(values, ruvex_heap::Prototype::Null)?;
        for item in [
            Value::Object(yes),
            Value::Object(no),
            Value::Object(values),
            Value::Number(0.),
        ] {
            standard::append(c.heap, state, item)?;
        }
        c.output = Some(promise);
        c.prototype = Some(state);
        c.length = u64::from(len);
        c.phase = 1;
    }
    if c.cursor as u64 == c.length {
        return Ok(Some(Value::Object(c.output.ok_or(UNKNOWN)?)));
    }
    let state = c.prototype.ok_or(UNKNOWN)?;
    let values = obj(read(c, state, 2)?)?;
    let src = obj(read(c, inputs, c.cursor as u32)?)?;
    if !c.heap.is_promise(src)? {
        return Err(TYPE);
    }
    standard::append(c.heap, values, Value::Undefined)?;
    let pair = callbacks(c, PromiseAll, state)?;
    let reaction = c.heap.array()?;
    for item in pair {
        standard::append(c.heap, reaction, item)?;
    }
    c.heap.react(src, reaction)?;
    c.cursor += 1;
    Ok(None)
}

fn callbacks(c: &mut Invocation<'_>, op: Method, state: Handle) -> Result<[Slot; 2], Failure> {
    let mut args = [read(c, state, 0)?, read(c, state, 1)?];
    if op == PromiseRace {
        return Ok(args);
    }
    let r = c.heap.environment(None, 2)?;
    c.heap.set_cell(r, 0, 0, Value::Object(state), true)?;
    c.heap
        .set_cell(r, 0, 1, Value::Number(c.cursor as f64), true)?;
    let mut callback = |kind| standard::promise_callback(c.heap, kind, r).map(Value::Object);
    match op {
        PromiseAll => args[0] = callback(PromiseAllOk)?,
        PromiseAny => args[1] = callback(PromiseAnyErr)?,
        _ => args = [callback(PromiseSettledOk)?, callback(PromiseSettledErr)?],
    }
    count(c, state, 1.)?;
    Ok(args)
}

fn abrupt(c: &mut Invocation<'_>, err: Result<Slot, Exception>) -> Step {
    if matches!(c.phase, CLOSE | CLOSED) {
        c.phase = REJECT;
    } else {
        let v = reason(c, err)?;
        save(c, 5, v)?;
        c.phase = if (WRAP..=ATTACHED).contains(&c.phase) {
            CLOSE
        } else {
            REJECT
        };
    }
    Ok(None)
}
pub(super) fn run(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    if c.phase == 0 {
        return new_capability(c, obj(c.receiver)?);
    }
    if c.phase == 1 {
        let p = obj(c.callback_result()?)?;
        let r = record(c)?;
        let state = c.heap.array()?;
        let list = c.heap.array()?;
        for i in 0..2 {
            let f = callable(c, c.heap.cell(r, 0, i)?.ok_or(TYPE)?)?;
            standard::append(c.heap, state, Value::Object(f))?;
        }
        // The extra count keeps synchronous callbacks from completing
        // before iteration ends, including for a custom constructor.
        standard::append(c.heap, state, Value::Object(list))?;
        standard::append(c.heap, state, Value::Number(1.))?;
        scratch::begin(c, state)?;
        c.output = Some(p);
        c.phase = RESOLVE;
        return Ok(None);
    }
    if c.phase == RETURN {
        return Ok(Some(Value::Object(c.output.ok_or(UNKNOWN)?)));
    }
    if let Some(e) = c.callback_throw() {
        return abrupt(c, e);
    }
    match advance(c, op, source) {
        Err(Failure::Thrown(k)) => abrupt(c, Err(k)),
        Ok(None) => {
            if c.phase != RETURN {
                c.catch_if_pending();
            }
            Ok(None)
        }
        other => other,
    }
}

fn advance(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    let state = obj(slot(c, 0)?)?;
    match c.phase {
        RESOLVE => {
            let Some(v) = c.descriptor_field(obj(c.receiver)?, "resolve")? else {
                return Ok(None);
            };
            let f = callable(c, v.ok_or(TYPE)?)?;
            save(c, 1, Value::Object(f))?;
            standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            c.phase = ITERATOR;
        }
        ITERATOR => {
            let Some(v) = iterators::consume::iterator_method(c, source)? else {
                return Ok(None);
            };
            c.call_zero(callable(c, v)?, source);
            c.phase = OPEN;
        }
        OPEN => {
            let it = obj(c.callback_result()?)?;
            save(c, 2, Value::Object(it))?;
            c.phase = NEXT;
        }
        NEXT => {
            let Some(v) = c.descriptor_field(obj(slot(c, 2)?)?, "next")? else {
                return Ok(None);
            };
            save(c, 3, v.unwrap_or(Value::Undefined))?;
            c.phase = ADVANCE;
        }
        ADVANCE => {
            c.call_zero(callable(c, slot(c, 3)?)?, slot(c, 2)?);
            c.phase = RESULT;
        }
        RESULT => {
            c.prototype = Some(obj(c.callback_result()?)?);
            c.phase = DONE;
        }
        DONE => {
            let Some(v) = c.descriptor_field(c.prototype.ok_or(UNKNOWN)?, "done")? else {
                return Ok(None);
            };
            c.phase = if c.truthy(v.unwrap_or(Value::Undefined)) {
                FINISH
            } else {
                VALUE
            };
        }
        VALUE => {
            let Some(v) = c.descriptor_field(c.prototype.ok_or(UNKNOWN)?, "value")? else {
                return Ok(None);
            };
            save(c, 4, v.unwrap_or(Value::Undefined))?;
            c.phase = WRAP;
        }
        WRAP => {
            if op != PromiseRace {
                let list = obj(read(c, state, 2)?)?;
                standard::append(c.heap, list, Value::Undefined)?;
            }
            c.call_one(obj(slot(c, 1)?)?, c.receiver, slot(c, 4)?);
            c.phase = THEN;
        }
        THEN => {
            let next = c.callback_result()?;
            save(c, 4, next)?;
            c.prototype = Some(match next {
                Value::Object(h) => h,
                Value::Null | Value::Undefined => return Err(TYPE),
                _ => obj(wrappers::wrap(c, next)?.ok_or(TYPE)?)?,
            });
            c.phase = LINK;
        }
        LINK => {
            let next = slot(c, 4)?;
            let Some(v) = c.receiver_field(c.prototype.ok_or(UNKNOWN)?, next, "then")? else {
                return Ok(None);
            };
            let f = callable(c, v.ok_or(TYPE)?)?;
            let args = callbacks(c, op, state)?;
            c.call_two(f, next, args);
            c.phase = ATTACHED;
        }
        ATTACHED => {
            c.callback_result()?;
            c.cursor += 1;
            c.phase = ADVANCE;
        }
        FINISH => {
            if op != PromiseRace && count(c, state, -1.)? {
                complete(c, state, op == PromiseAny)?;
                c.phase = SETTLED;
            } else {
                c.phase = RETURN;
            }
        }
        SETTLED => {
            c.callback_result()?;
            c.phase = RETURN;
        }
        CLOSE => {
            let it = slot(c, 2)?;
            let Some(v) = c.descriptor_field(obj(it)?, "return")? else {
                return Ok(None);
            };
            if let Some(Value::Object(f)) = v
                && c.heap.is_callable(f)?
            {
                c.call_zero(f, it);
                c.phase = CLOSED;
            } else {
                c.phase = REJECT;
            }
        }
        CLOSED => {
            c.callback_result()?;
            c.phase = REJECT;
        }
        REJECT => {
            c.call_one(obj(read(c, state, 1)?)?, Value::Undefined, slot(c, 5)?);
            c.phase = RETURN;
        }
        _ => return Err(UNKNOWN),
    }
    Ok(None)
}
