//! Each async generator has a private activation and a FIFO of requests.
//! Only the head may resume the activation, including across promise jobs.
use super::*;

const RUN: u8 = 1;
const ADOPT: u8 = 2;
const RETURNING: u8 = 3;
const FINISH: u8 = 4;
const DRAIN: u8 = 5;
const INNER: u8 = 0;
const HEAD: u8 = 1;
const TAIL: u8 = 2;
const OWNER: u8 = 0;
const PROMISE: u8 = 1;
const ARG: u8 = 2;
const NEXT: u8 = 3;
const KIND: u8 = 4;

fn object(v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(h) = v {
        Ok(h)
    } else {
        Err(UNKNOWN)
    }
}
fn get(c: &Invocation<'_>, r: Handle, i: u8) -> Result<Slot, Failure> {
    c.heap.cell(r, 0, i)?.ok_or(UNKNOWN)
}
fn put(c: &mut Invocation<'_>, r: Handle, i: u8, v: Slot) -> Result<(), Failure> {
    if !c.heap.set_cell(r, 0, i, v, false)? {
        return Err(UNKNOWN);
    }
    Ok(())
}
fn state(c: &Invocation<'_>) -> Result<Handle, Failure> {
    c.heap
        .async_state(c.prototype.ok_or(UNKNOWN)?)?
        .ok_or(UNKNOWN)
}
fn request(c: &Invocation<'_>) -> Result<Handle, Failure> {
    Ok(c.heap.captured_record(object(get(c, state(c)?, HEAD)?)?)?)
}
fn done(c: &Invocation<'_>) -> Step {
    Ok(Some(
        c.output.map(Value::Object).unwrap_or(Value::Undefined),
    ))
}
fn resume(c: &mut Invocation<'_>, op: Method, arg: Slot) -> Step {
    let inner = get(c, state(c)?, INNER)?;
    let method = standard::internal_method(c.heap, op)?;
    c.phase = RUN;
    c.call_one(method, inner, arg);
    c.catch_callback();
    Ok(None)
}
fn adopt(c: &mut Invocation<'_>, v: Slot, phase: u8) -> Step {
    let (ctor, _) = standard::promise_family(c.heap)?;
    let resolve = standard::internal_method(c.heap, PromiseResolve)?;
    c.phase = phase;
    c.call_one(resolve, Value::Object(ctor), v);
    c.catch_callback();
    Ok(None)
}
fn finish(c: &mut Invocation<'_>, result: Result<Slot, Slot>) -> Step {
    let p = object(get(c, request(c)?, PROMISE)?)?;
    match result {
        Err(e) => {
            c.heap.settle(p, Rejected(e))?;
            c.phase = FINISH;
        }
        Ok(v) => {
            let (yes, _) = resolvers(c, p)?;
            c.phase = FINISH;
            c.call_one(yes, Value::Undefined, v);
        }
    }
    Ok(None)
}
fn drain(c: &mut Invocation<'_>) -> Step {
    let r = request(c)?;
    let v = get(c, r, ARG)?;
    match get(c, r, KIND)? {
        Value::Number(0.) => resume(c, GeneratorNext, v),
        Value::Number(1.) => resume(c, GeneratorThrow, v),
        _ => adopt(c, v, RETURNING),
    }
}
pub(super) fn step(c: &mut Invocation<'_>, op: Method, arg: Slot) -> Step {
    if c.phase == 0 {
        if matches!(op, GenerateNext | GenerateThrow | GenerateReturn) {
            let (_, proto) = standard::promise_family(c.heap)?;
            let p = c.heap.promise(proto)?;
            c.output = Some(p);
            let s = if let Value::Object(h) = c.receiver {
                c.prototype = Some(h);
                c.heap.async_state(h)?
            } else {
                None
            };
            let Some(s) = s else {
                let error = (LIBRARY.error)(c.heap, Exception::TypeError)?;
                c.heap.settle(p, Rejected(Value::Object(error)))?;
                return done(c);
            };
            let kind = match op {
                GenerateNext => 0.,
                GenerateThrow => 1.,
                _ => 2.,
            };
            let r = c.heap.environment(None, 5)?;
            for (i, v) in [
                c.receiver,
                Value::Object(p),
                arg,
                Value::Undefined,
                Value::Number(kind),
            ]
            .into_iter()
            .enumerate()
            {
                c.heap.set_cell(r, 0, i as u8, v, true)?;
            }
            let node = Value::Object(standard::promise_callback(c.heap, GenerateOk, r)?);
            let tail = get(c, s, TAIL)?;
            if let Value::Object(last) = tail {
                let prev = c.heap.captured_record(last)?;
                put(c, prev, NEXT, node)?;
                put(c, s, TAIL, node)?;
                return done(c);
            }
            put(c, s, HEAD, node)?;
            put(c, s, TAIL, node)?;
            return drain(c);
        }
        let r = c.heap.captured_record(c.callee)?;
        c.prototype = Some(object(get(c, r, OWNER)?)?);
        return resume(
            c,
            match op {
                GenerateOk => GeneratorNext,
                GenerateReturnOk => GeneratorReturn,
                _ => GeneratorThrow,
            },
            arg,
        );
    }
    match c.phase {
        RUN => {
            if let Some(e) = c.callback_throw() {
                let err = reason(c, e)?;
                return finish(c, Err(err));
            }
            let reply = object(c.callback_result()?)?;
            let value = c
                .heap
                .own(reply, &b"value".map(u16::from))?
                .ok_or(UNKNOWN)?
                .value;
            match c.heap.own(reply, &b"done".map(u16::from))?.map(|x| x.value) {
                Some(Value::Boolean(false)) => adopt(c, value, ADOPT),
                Some(Value::Boolean(true)) => finish(c, Ok(Value::Object(reply))),
                None => {
                    let result = iterators::result(c, value, false)?.ok_or(UNKNOWN)?;
                    finish(c, Ok(result))
                }
                _ => Err(UNKNOWN),
            }
        }
        ADOPT | RETURNING => {
            if let Some(e) = c.callback_throw() {
                let err = reason(c, e)?;
                return resume(c, GeneratorThrow, err);
            }
            let source = object(c.callback_result()?)?;
            let r = request(c)?;
            let (yes, no) = if c.phase == ADOPT {
                (GenerateOk, GenerateErr)
            } else {
                (GenerateReturnOk, GenerateReturnErr)
            };
            let yes = standard::promise_callback(c.heap, yes, r)?;
            let no = standard::promise_callback(c.heap, no, r)?;
            let reaction = c.heap.array()?;
            for v in [
                Value::Object(yes),
                Value::Object(no),
                Value::Undefined,
                Value::Undefined,
            ] {
                standard::append(c.heap, reaction, v)?;
            }
            c.heap.react(source, reaction)?;
            done(c)
        }
        FINISH => {
            let s = state(c)?;
            let next = get(c, request(c)?, NEXT)?;
            put(c, s, HEAD, next)?;
            if next == Value::Undefined {
                put(c, s, TAIL, next)?;
                return done(c);
            }
            c.phase = DRAIN;
            Ok(None)
        }
        DRAIN => drain(c),
        _ => Err(UNKNOWN),
    }
}

/// Catch lookup and invocation separately so a missing method needs no job.
/// The returned promise follows return() but erases its fulfillment value.
pub(super) fn dispose(c: &mut Invocation<'_>, op: Method) -> Step {
    if op == AsyncDisposeDone {
        return Ok(Some(Value::Undefined));
    }
    if op == AsyncDisposeCall {
        let owner = array_text::receiver(c)?;
        let Some(method) = c.descriptor_field(owner, "return")? else {
            return Ok(None);
        };
        let Some(v) = method else {
            return Ok(Some(Value::Undefined));
        };
        if matches!(v, Value::Null | Value::Undefined) {
            return Ok(Some(Value::Undefined));
        }
        return Ok(Some(Value::Object(callable(c, v)?)));
    }
    if c.phase == 0 {
        let (_, proto) = standard::promise_family(c.heap)?;
        c.output = Some(c.heap.promise(proto)?);
        let f = standard::internal_method(c.heap, AsyncDisposeCall)?;
        c.phase = 1;
        c.call_zero(f, c.receiver);
        c.catch_callback();
        return Ok(None);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    if let Some(e) = c.callback_throw() {
        let err = reason(c, e)?;
        c.heap.settle(p, Rejected(err))?;
        return done(c);
    }
    let reply = c.callback_result()?;
    if c.phase == 1 {
        if reply == Value::Undefined {
            c.heap.settle(p, Fulfilled(Value::Undefined))?;
            return done(c);
        }
        c.phase = 2;
        c.call_zero(object(reply)?, c.receiver);
        c.catch_callback();
        return Ok(None);
    }
    if c.phase == 2 {
        let (ctor, _) = standard::promise_family(c.heap)?;
        let f = standard::internal_method(c.heap, PromiseResolve)?;
        c.phase = 3;
        c.call_one(f, Value::Object(ctor), reply);
        c.catch_callback();
        return Ok(None);
    }
    let source = object(reply)?;
    let (yes, no) = resolvers(c, p)?;
    let callback = standard::internal_method(c.heap, AsyncDisposeDone)?;
    let reaction = c.heap.array()?;
    for v in [
        Value::Object(yes),
        Value::Object(no),
        Value::Object(callback),
        Value::Undefined,
    ] {
        standard::append(c.heap, reaction, v)?;
    }
    c.heap.react(source, reaction)?;
    done(c)
}
