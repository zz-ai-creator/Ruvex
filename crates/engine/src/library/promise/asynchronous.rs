//! Async functions use private suspended register windows. Only the outer
//! promise escapes. Await reactions resume through paid native callbacks.
use super::*;

const STARTED: u8 = 1;
const RUNNING: u8 = 2;
const ADOPTING: u8 = 3;
const COMPLETE: u8 = 4;

fn resume(c: &mut Invocation<'_>, thrown: bool, value: Slot) -> Step {
    let id = c.prototype.ok_or(UNKNOWN)?;
    let op = if thrown {
        GeneratorThrow
    } else {
        GeneratorNext
    };
    let method = standard::internal_method(c.heap, op)?;
    c.phase = RUNNING;
    c.call_one(method, Value::Object(id), value);
    c.catch_callback();
    Ok(None)
}

pub(super) fn run(c: &mut Invocation<'_>, op: Method, input: Slot) -> Step {
    if c.phase == 0 {
        if op == AsyncEntry {
            let (_, proto) = standard::promise_family(c.heap)?;
            c.output = Some(c.heap.promise(proto)?);
            c.phase = STARTED;
            c.start_async_body();
            return Ok(None);
        }
        let r = c.heap.captured_record(c.callee)?;
        let (Some(Value::Object(p)), Some(Value::Object(id))) =
            (c.heap.cell(r, 0, 0)?, c.heap.cell(r, 0, 1)?)
        else {
            return Err(UNKNOWN);
        };
        c.output = Some(p);
        c.prototype = Some(id);
        return resume(c, op == AsyncThrow, input);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    let done = Ok(Some(if op == AsyncEntry {
        Value::Object(p)
    } else {
        Value::Undefined
    }));
    if c.phase == COMPLETE {
        return done;
    }
    if let Some(e) = c.callback_throw() {
        let err = reason(c, e)?;
        if c.phase == ADOPTING {
            return resume(c, true, err);
        }
        c.heap.settle(p, Rejected(err))?;
        return done;
    }
    let Value::Object(reply) = c.callback_result()? else {
        return Err(UNKNOWN);
    };
    match c.phase {
        STARTED => {
            c.prototype = Some(reply);
            resume(c, false, Value::Undefined)
        }
        RUNNING => {
            let completed = c
                .heap
                .own(reply, &b"done".map(u16::from))?
                .ok_or(UNKNOWN)?
                .value;
            let value = c
                .heap
                .own(reply, &b"value".map(u16::from))?
                .ok_or(UNKNOWN)?
                .value;
            if matches!(completed, Value::Boolean(true)) {
                let (resolve, _) = resolvers(c, p)?;
                c.phase = COMPLETE;
                c.call_one(resolve, Value::Undefined, value);
            } else {
                let (ctor, _) = standard::promise_family(c.heap)?;
                let resolve = standard::internal_method(c.heap, PromiseResolve)?;
                c.phase = ADOPTING;
                c.call_one(resolve, Value::Object(ctor), value);
                c.catch_callback();
            }
            Ok(None)
        }
        ADOPTING => {
            let r = c.heap.environment(None, 2)?;
            c.heap.set_cell(r, 0, 0, Value::Object(p), true)?;
            c.heap
                .set_cell(r, 0, 1, Value::Object(c.prototype.ok_or(UNKNOWN)?), true)?;
            let yes = standard::promise_callback(c.heap, AsyncNext, r)?;
            let no = standard::promise_callback(c.heap, AsyncThrow, r)?;
            // Subscribe directly, without looking up an overridden then.
            let reaction = c.heap.array()?;
            for v in [
                Value::Object(yes),
                Value::Object(no),
                Value::Undefined,
                Value::Undefined,
            ] {
                standard::append(c.heap, reaction, v)?;
            }
            c.heap.react(reply, reaction)?;
            done
        }
        _ => Err(UNKNOWN),
    }
}

// IteratorClose with an existing throw completion. A secondary guest
// exception from GetMethod or Call cannot replace the original reason.
fn close_sync(c: &mut Invocation<'_>, owner: Handle, err: Slot) -> Step {
    if c.callback_throw().is_none() {
        if c.phase != 3 {
            match c.descriptor_field(owner, "return") {
                Ok(None) => {
                    c.catch_if_pending();
                    return Ok(None);
                }
                Ok(Some(Some(Value::Object(f)))) if c.heap.is_callable(f)? => {
                    c.phase = 3;
                    c.call_zero(f, Value::Object(owner));
                    c.catch_callback();
                    return Ok(None);
                }
                Err(Failure::Thrown(_)) | Ok(_) => {}
                Err(e) => return Err(e),
            }
        } else {
            c.callback_result()?;
        }
    }
    if let Some(p) = c.output {
        c.heap.settle(p, Rejected(err))?;
        Ok(Some(Value::Object(p)))
    } else {
        Err(c.rethrow(err))
    }
}

pub(super) fn reject_sync(c: &mut Invocation<'_>, err: Slot) -> Step {
    let env = c.heap.captured_record(c.callee)?;
    let Some(Value::Object(owner)) = c.heap.cell(env, 0, 0)? else {
        return Err(UNKNOWN);
    };
    close_sync(c, owner, err)
}

/// Preserve the intermediate promise and its reaction turn. A failure
/// reading the value promise's constructor rejects the wrapper.
pub(super) fn from_sync(c: &mut Invocation<'_>, value: Slot) -> Step {
    if c.phase == 0 {
        let (ctor, proto) = standard::promise_family(c.heap)?;
        c.output = Some(c.heap.promise(proto)?);
        let resolve = standard::internal_method(c.heap, PromiseResolve)?;
        c.phase = 1;
        c.call_one(resolve, Value::Object(ctor), value);
        c.catch_callback();
        return Ok(None);
    }
    let p = c.output.ok_or(UNKNOWN)?;
    if c.phase >= 2 {
        let Value::Object(owner) = c.receiver else {
            return Err(UNKNOWN);
        };
        return close_sync(c, owner, c.saved.ok_or(UNKNOWN)?);
    }
    if let Some(e) = c.callback_throw() {
        let err = reason(c, e)?;
        if matches!(c.receiver, Value::Object(_)) {
            c.saved = Some(err);
            c.phase = 2;
            return Ok(None);
        }
        c.heap.settle(p, Rejected(err))?;
    } else {
        let Value::Object(source) = c.callback_result()? else {
            return Err(UNKNOWN);
        };
        let (yes, no) = resolvers(c, p)?;
        let callback = standard::internal_method(
            c.heap,
            if matches!(c.receiver, Value::Boolean(true)) {
                SyncDone
            } else {
                SyncValue
            },
        )?;
        let reject = if let Value::Object(owner) = c.receiver {
            let env = c.heap.environment(None, 1)?;
            c.heap.set_cell(env, 0, 0, Value::Object(owner), true)?;
            Value::Object(standard::promise_callback(c.heap, SyncRejected, env)?)
        } else {
            Value::Undefined
        };
        let reaction = c.heap.array()?;
        for v in [
            Value::Object(yes),
            Value::Object(no),
            Value::Object(callback),
            reject,
        ] {
            standard::append(c.heap, reaction, v)?;
        }
        c.heap.react(source, reaction)?;
    }
    Ok(Some(Value::Object(p)))
}

/// Run the module's continuation at its own FIFO position. The root
/// register window remains live while earlier reactions execute.
pub(super) fn module_await(c: &mut Invocation<'_>, value: Slot) -> Step {
    use ruvex_heap::Job;
    match c.phase {
        0 => {
            let (ctor, _) = standard::promise_family(c.heap)?;
            let resolve = standard::internal_method(c.heap, PromiseResolve)?;
            c.call_one(resolve, Value::Object(ctor), value);
            c.phase = 1;
            return Ok(None);
        }
        1 => {
            let Value::Object(source) = c.callback_result()? else {
                return Err(UNKNOWN);
            };
            let marker = c.heap.object()?;
            c.heap.react(source, marker)?;
            c.output = Some(marker);
            c.phase = 2;
            return Ok(None);
        }
        3 => {
            c.callback_result()?;
            if !c.heap.finish_job() {
                return Err(UNKNOWN);
            }
            c.phase = 2;
            return Ok(None);
        }
        _ => {}
    }
    let Some(job) = c.heap.front_job() else {
        return Err(Failure::Unsupported(Feature::PendingModule));
    };
    if let Job::Reaction {
        continuation,
        result,
    } = job
        && Some(continuation) == c.output
    {
        if !c.heap.finish_job() {
            return Err(UNKNOWN);
        }
        return match result {
            Fulfilled(v) => Ok(Some(v)),
            Rejected(e) => Err(c.rethrow(e)),
        };
    }
    let step = standard::internal_method(c.heap, PromiseJob)?;
    c.call_zero(step, Value::Undefined);
    c.phase = 3;
    Ok(None)
}
