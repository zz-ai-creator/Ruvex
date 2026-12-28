//! Promise construction and capability operations. Observable calls resume
//! through the normal register VM, including accessors on thenables.
use super::*;
mod asynchronous;
mod combine;
mod from_async;
mod generator;
pub(super) mod imports;
use Method::*;
use ruvex_heap::{
    Handle,
    Settlement::{Fulfilled, Rejected},
};

fn callable(c: &Invocation<'_>, v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(f) = v
        && c.heap.is_callable(f)?
    {
        return Ok(f);
    }
    Err(TYPE)
}
fn reason(c: &mut Invocation<'_>, e: Result<Slot, Exception>) -> Result<Slot, Failure> {
    Ok(match e {
        Ok(v) => v,
        Err(k) => Value::Object((LIBRARY.error)(c.heap, k)?),
    })
}
fn record(c: &Invocation<'_>) -> Result<Handle, Failure> {
    let Some(Value::Object(f)) = c.saved else {
        return Err(UNKNOWN);
    };
    Ok(c.heap.captured_record(f)?)
}
pub(super) fn step(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    match op {
        ArrayFromAsync | ArrayResume | ArrayReject => from_async::step(c, op, first),
        ModuleAwait => asynchronous::module_await(c, first),
        ModuleJoin => combine::join_modules(c, first),
        ImportCall | ImportResolve => imports::step(c, op, first),
        AsyncDispose | AsyncDisposeCall | AsyncDisposeDone => generator::dispose(c, op),
        GenerateNext | GenerateReturn | GenerateThrow | GenerateOk | GenerateErr
        | GenerateReturnOk | GenerateReturnErr => generator::step(c, op, first),
        SyncRejected => asynchronous::reject_sync(c, first),
        SyncContinuation => asynchronous::from_sync(c, first),
        SyncValue | SyncDone => iterators::result(c, first, op == SyncDone),
        AsyncEntry | AsyncNext | AsyncThrow => asynchronous::run(c, op, first),
        PromiseErrorList => iterators::consume::iterable_list(c, first),
        PromiseAll | PromiseAny | PromiseAllSettled | PromiseRace => combine::run(c, op, first),
        PromiseAllOk | PromiseAnyErr | PromiseSettledOk | PromiseSettledErr => {
            combine::element(c, op, first)
        }
        PromiseJob => job(c),
        PromiseFinally => finally(c, first),
        PromiseFinallyOk | PromiseFinallyErr | PromiseValue | PromiseThrow => cleanup(c, op, first),
        PromiseThen => then(c, first),
        PromiseCatch => catch(c, first),
        PromiseCtor => construct(c, first),
        PromiseFulfillFn | PromiseRejectFn => resolve(c, op, first),
        PromiseExecutor => {
            let r = c.heap.captured_record(c.callee)?;
            for i in 0..2 {
                if !matches!(c.heap.cell(r, 0, i)?, Some(Value::Undefined)) {
                    return Err(TYPE);
                }
            }
            c.heap.set_cell(r, 0, 0, first, false)?;
            c.heap.set_cell(r, 0, 1, c.argument(1)?, false)?;
            Ok(Some(Value::Undefined))
        }
        _ => capability(c, op, first),
    }
}

fn construct(c: &mut Invocation<'_>, executor: Slot) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.phase == 0 {
        let exec = callable(c, executor)?;
        let proto = if let Some(t) = c.alternate_target {
            let Some(p) = c.property_field(t, &b"prototype".map(u16::from))? else {
                return Ok(None);
            };
            p
        } else {
            None
        };
        let proto = match proto {
            Some(Value::Object(p)) => p,
            _ => in_target_realm(c, standard::promise_family)?.1,
        };
        let p = c.heap.promise(proto)?;
        let (yes, no) = resolvers(c, p)?;
        c.saved = Some(Value::Object(yes));
        c.output = Some(p);
        c.phase = 1;
        c.call_two(
            exec,
            Value::Undefined,
            [Value::Object(yes), Value::Object(no)],
        );
        c.catch_callback();
        return Ok(None);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    if let Some(e) = c.callback_throw() {
        let r = record(c)?;
        if matches!(c.heap.cell(r, 0, 0)?, Some(Value::Object(_))) {
            let v = reason(c, e)?;
            c.heap.set_cell(r, 0, 0, Value::Undefined, false)?;
            c.heap.settle(p, Rejected(v))?;
        }
    }
    Ok(Some(Value::Object(p)))
}

fn resolve(c: &mut Invocation<'_>, op: Method, v: Slot) -> Step {
    let done = Ok(Some(Value::Undefined));
    if c.phase == 0 {
        let r = c.heap.captured_record(c.callee)?;
        let Some(Value::Object(p)) = c.heap.cell(r, 0, 0)? else {
            return done;
        };
        // Clear both functions' authority before any reentrant getter.
        c.heap.set_cell(r, 0, 0, Value::Undefined, false)?;
        if op == PromiseRejectFn {
            c.heap.settle(p, Rejected(v))?;
            return done;
        }
        c.output = Some(p);
        c.phase = 1;
        return Ok(None);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    if let Some(e) = c.callback_throw() {
        let err = reason(c, e)?;
        c.heap.settle(p, Rejected(err))?;
        return done;
    }
    if let Value::Object(obj) = v {
        if obj == p {
            let err = reason(c, Err(Exception::TypeError))?;
            c.heap.settle(p, Rejected(err))?;
            return done;
        }
        match c.property_field(obj, &b"then".map(u16::from)) {
            Ok(None) => {
                c.catch_if_pending();
                return Ok(None);
            }
            Ok(Some(Some(Value::Object(f)))) if c.heap.is_callable(f)? => {
                c.heap.enqueue_thenable(p, obj, f)?;
                return done;
            }
            Err(Failure::Thrown(k)) => {
                let err = reason(c, Err(k))?;
                c.heap.settle(p, Rejected(err))?;
                return done;
            }
            Err(e) => return Err(e),
            _ => {}
        }
    }
    c.heap.settle(p, Fulfilled(v))?;
    done
}

fn capability(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let Value::Object(ctor) = c.receiver else {
        return Err(TYPE);
    };
    if c.phase == 0 {
        if op == PromiseResolve
            && let Value::Object(x) = first
            && c.heap.is_promise(x)?
        {
            let Some(found) = c.property_field(x, &b"constructor".map(u16::from))? else {
                return Ok(None);
            };
            if matches!(found,Some(Value::Object(h)) if h==ctor) {
                return Ok(Some(first));
            }
        }
        return new_capability(c, ctor);
    }
    if c.phase == 1 {
        let Value::Object(p) = c.callback_result()? else {
            return Err(TYPE);
        };
        let r = record(c)?;
        let yes = callable(c, c.heap.cell(r, 0, 0)?.ok_or(TYPE)?)?;
        let no = callable(c, c.heap.cell(r, 0, 1)?.ok_or(TYPE)?)?;
        if op == PromiseWithResolvers {
            let obj = c.heap.object()?;
            for (name, h) in [("promise", p), ("resolve", yes), ("reject", no)] {
                let mut key = c.heap.buffer(name.len())?;
                key.extend(name.encode_utf16());
                c.heap.create_data_property(obj, key, Value::Object(h))?;
            }
            return Ok(Some(Value::Object(obj)));
        }
        c.output = Some(p);
        if op == PromiseTry {
            // The capability already exists. Short calls fit the traced
            // invocation payload without constructing a temporary array.
            if let Value::Object(f) = first
                && c.heap.is_callable(f)?
            {
                let receiver = Value::Undefined;
                match c.count {
                    _ if cfg!(feature = "disable-promise-arguments") => c.call_rest(f, receiver),
                    1 => c.call_zero(f, receiver),
                    2 => c.call_one(f, receiver, c.argument(1)?),
                    3 => c.call_two(f, receiver, [c.argument(1)?, c.argument(2)?]),
                    4 => c.call_three(
                        f,
                        receiver,
                        [c.argument(1)?, c.argument(2)?, c.argument(3)?],
                    ),
                    5 => c.call_four(
                        f,
                        receiver,
                        [
                            c.argument(1)?,
                            c.argument(2)?,
                            c.argument(3)?,
                            c.argument(4)?,
                        ],
                    ),
                    _ => c.call_rest(f, receiver),
                }
                c.phase = 4;
                c.catch_callback();
            } else {
                let error = reason(c, Err(Exception::TypeError))?;
                c.phase = 2;
                c.call_one(no, Value::Undefined, error);
            }
            return Ok(None);
        }
        c.phase = 2;
        c.call_one(
            if op == PromiseReject { no } else { yes },
            Value::Undefined,
            first,
        );
        return Ok(None);
    }
    if c.phase == 4 {
        let (index, v) = if let Some(e) = c.callback_throw() {
            (1, reason(c, e)?)
        } else {
            (0, c.callback_result()?)
        };
        let r = record(c)?;
        let target = callable(c, c.heap.cell(r, 0, index)?.ok_or(TYPE)?)?;
        c.phase = 2;
        c.call_one(target, Value::Undefined, v);
        return Ok(None);
    }
    Ok(Some(Value::Object(c.output.ok_or(UNKNOWN)?)))
}

fn new_capability(c: &mut Invocation<'_>, ctor: Handle) -> Step {
    if !c.is_constructor(ctor)? {
        return Err(TYPE);
    }
    let r = c.heap.environment(None, 2)?;
    for i in 0..2 {
        c.heap.set_cell(r, 0, i, Value::Undefined, true)?;
    }
    let exec = standard::promise_callback(c.heap, PromiseExecutor, r)?;
    c.saved = Some(Value::Object(exec));
    c.phase = 1;
    c.construct_one(ctor, Value::Object(exec));
    Ok(None)
}

fn catch(c: &mut Invocation<'_>, first: Slot) -> Step {
    if c.phase == 1 {
        return Ok(Some(c.callback_result()?));
    }
    let obj = match c.receiver {
        Value::Object(h) => h,
        Value::Undefined | Value::Null => return Err(TYPE),
        v => {
            if let Some(h) = c.output {
                h
            } else {
                let Some(Value::Object(h)) = wrappers::wrap(c, v)? else {
                    return Err(TYPE);
                };
                c.output = Some(h);
                h
            }
        }
    };
    let Some(field) = c.receiver_field(obj, c.receiver, "then")? else {
        return Ok(None);
    };
    let f = callable(c, field.ok_or(TYPE)?)?;
    c.phase = 1;
    c.call_two(f, c.receiver, [Value::Undefined, first]);
    Ok(None)
}

fn then(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(source) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.is_promise(source)? {
        return Err(TYPE);
    }
    if c.phase != 1 {
        let Some(ctor) = species(c, source)? else {
            return Ok(None);
        };
        return new_capability(c, ctor);
    }
    let Value::Object(p) = c.callback_result()? else {
        return Err(TYPE);
    };
    let r = record(c)?;
    let yes = callable(c, c.heap.cell(r, 0, 0)?.ok_or(TYPE)?)?;
    let no = callable(c, c.heap.cell(r, 0, 1)?.ok_or(TYPE)?)?;
    let reaction = c.heap.array()?;
    for v in [Value::Object(yes), Value::Object(no), first, c.argument(1)?] {
        standard::append(c.heap, reaction, v)?;
    }
    c.heap.react(source, reaction)?;
    Ok(Some(Value::Object(p)))
}

fn resolvers(c: &mut Invocation<'_>, p: Handle) -> Result<(Handle, Handle), Failure> {
    let r = c.heap.environment(None, 1)?;
    c.heap.set_cell(r, 0, 0, Value::Object(p), true)?;
    let yes = standard::promise_callback(c.heap, PromiseFulfillFn, r)?;
    let no = standard::promise_callback(c.heap, PromiseRejectFn, r)?;
    Ok((yes, no))
}

// Keep the head rooted until the VM commits completion. Any nested jobs
// append behind it, including those scheduled by a throwing callback.
fn job(c: &mut Invocation<'_>) -> Step {
    use ruvex_heap::Job;
    let done = Ok(Some(Value::Undefined));
    match c.heap.front_job().ok_or(UNKNOWN)? {
        Job::Cleanup => {
            if c.phase == 0
                && let Some((callback, held)) = c.heap.cleanup_callback()?
            {
                c.phase = 1;
                c.call_one(callback, Value::Undefined, held);
                return Ok(None);
            }
            done
        }
        Job::Thenable {
            promise,
            receiver,
            then,
        } => {
            if c.phase == 0 {
                let (yes, no) = resolvers(c, promise)?;
                c.saved = Some(Value::Object(no));
                c.phase = 1;
                c.call_two(
                    then,
                    Value::Object(receiver),
                    [Value::Object(yes), Value::Object(no)],
                );
                c.catch_callback();
                return Ok(None);
            }
            if c.phase == 1
                && let Some(e) = c.callback_throw()
            {
                let v = reason(c, e)?;
                let no = callable(c, c.saved.ok_or(UNKNOWN)?)?;
                c.phase = 2;
                c.call_one(no, Value::Undefined, v);
                return Ok(None);
            }
            done
        }
        Job::Reaction {
            continuation,
            result,
        } => {
            if c.phase == 2 {
                return done;
            }
            let (reject, value) = if c.phase == 0 {
                let (reject, v) = match result {
                    Fulfilled(v) => (false, v),
                    Rejected(v) => (true, v),
                };
                if let Some(Value::Object(handler)) =
                    c.heap.direct_index(continuation, 2 + u32::from(reject))?
                    && c.heap.is_callable(handler)?
                {
                    c.phase = 1;
                    c.call_one(handler, Value::Undefined, v);
                    c.catch_callback();
                    return Ok(None);
                }
                (reject, v)
            } else if let Some(e) = c.callback_throw() {
                (true, reason(c, e)?)
            } else {
                (false, c.callback_result()?)
            };
            let Some(Value::Object(f)) = c.heap.direct_index(continuation, u32::from(reject))?
            else {
                return Err(UNKNOWN);
            };
            c.phase = 2;
            c.call_one(f, Value::Undefined, value);
            Ok(None)
        }
    }
}

fn species(c: &mut Invocation<'_>, source: Handle) -> Result<Option<Handle>, Failure> {
    if c.phase == 0 {
        let Some(field) = c.property_field(source, &b"constructor".map(u16::from))? else {
            return Ok(None);
        };
        match field {
            Some(Value::Object(h)) => c.output = Some(h),
            None | Some(Value::Undefined) => {}
            _ => return Err(TYPE),
        }
        c.phase = 3;
    }

    let species = if let Some(h) = c.output {
        let key = standard::species_key(c.heap)?;
        let Some(v) = c.symbol_field(h, Value::Object(h), key)? else {
            return Ok(None);
        };
        v
    } else {
        None
    };
    let ctor = match species {
        None | Some(Value::Undefined | Value::Null) => standard::promise_family(c.heap)?.0,
        Some(Value::Object(h)) => h,
        _ => return Err(TYPE),
    };
    Ok(Some(ctor))
}

fn finally(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(source) = c.receiver else {
        return Err(TYPE);
    };
    if c.phase == 5 {
        return Ok(Some(c.callback_result()?));
    }
    if c.phase != 4 {
        let Some(ctor) = species(c, source)? else {
            return Ok(None);
        };
        if !c.is_constructor(ctor)? {
            return Err(TYPE);
        }
        c.output = Some(ctor);
        c.phase = 4;
    }
    let Some(field) = c.property_field(source, &b"then".map(u16::from))? else {
        return Ok(None);
    };
    let method = callable(c, field.ok_or(TYPE)?)?;
    let args = if let Value::Object(handler) = first
        && c.heap.is_callable(handler)?
    {
        let record = c.heap.environment(None, 2)?;
        c.heap
            .set_cell(record, 0, 0, Value::Object(c.output.ok_or(UNKNOWN)?), true)?;
        c.heap.set_cell(record, 0, 1, first, true)?;
        [
            Value::Object(standard::promise_callback(
                c.heap,
                PromiseFinallyOk,
                record,
            )?),
            Value::Object(standard::promise_callback(
                c.heap,
                PromiseFinallyErr,
                record,
            )?),
        ]
    } else {
        [first, first]
    };
    c.phase = 5;
    c.call_two(method, c.receiver, args);
    Ok(None)
}

fn cleanup(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let r = c.heap.captured_record(c.callee)?;
    if matches!(op, PromiseValue | PromiseThrow) {
        let v = c.heap.cell(r, 0, 0)?.ok_or(UNKNOWN)?;
        return if op == PromiseThrow {
            Err(c.rethrow(v))
        } else {
            Ok(Some(v))
        };
    }
    if c.phase == 0 {
        let f = callable(c, c.heap.cell(r, 0, 1)?.ok_or(TYPE)?)?;
        c.phase = 1;
        c.call_zero(f, Value::Undefined);
        return Ok(None);
    }
    if c.phase == 1 {
        let ctor = c.heap.cell(r, 0, 0)?.ok_or(UNKNOWN)?;
        let v = c.callback_result()?;
        let resolve = standard::internal_method(c.heap, PromiseResolve)?;
        c.phase = 2;
        c.call_one(resolve, ctor, v);
        return Ok(None);
    }
    if c.phase == 2 {
        let Value::Object(obj) = c.callback_result()? else {
            return Err(TYPE);
        };
        c.output = Some(obj);
        c.phase = 3;
    }
    if c.phase == 3 {
        let obj = c.output.ok_or(UNKNOWN)?;
        let Some(field) = c.property_field(obj, &b"then".map(u16::from))? else {
            return Ok(None);
        };
        let then = callable(c, field.ok_or(TYPE)?)?;
        let record = c.heap.environment(None, 1)?;
        c.heap.set_cell(record, 0, 0, first, true)?;
        let kind = if op == PromiseFinallyOk {
            PromiseValue
        } else {
            PromiseThrow
        };
        let thunk = standard::promise_callback(c.heap, kind, record)?;
        c.phase = 4;
        c.call_one(then, Value::Object(obj), Value::Object(thunk));
        return Ok(None);
    }
    Ok(Some(c.callback_result()?))
}
