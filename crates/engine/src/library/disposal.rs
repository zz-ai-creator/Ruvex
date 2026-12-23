//! The private field holds a linked list of immutable registration records.
//! Null denotes a disposed stack. Undefined denotes an empty active stack.
//! Detaching the head before invoking guest code makes disposal reentrant.
use super::*;
use Method::*;
use ruvex_heap::Settlement::{Fulfilled, Rejected};
use ruvex_heap::{Handle, PrivateElement::Field, Symbol};

fn allocate(c: &mut Invocation<'_>, key: Symbol, head: Slot, asynchronous: bool) -> Step {
    let (_, proto) = standard::disposable_family(c.heap, asynchronous)?;
    let h = c.heap.object()?;
    c.heap
        .set_prototype(h, ruvex_heap::Prototype::Link(proto))?;
    if !c.heap.add_private(h, key, Field(head))? {
        return Err(StorageError::Kind.into());
    }
    Ok(Some(Value::Object(h)))
}

fn state(c: &Invocation<'_>, h: Handle, key: Symbol) -> Result<Slot, Failure> {
    match c.heap.private_element(h, key)? {
        Some(Field(v)) => Ok(v),
        _ => Err(TYPE),
    }
}

fn update(c: &mut Invocation<'_>, h: Handle, key: Symbol, value: Slot) -> Result<(), Failure> {
    if !c.heap.write_private(h, key, value)? {
        return Err(StorageError::Kind.into());
    }
    Ok(())
}

pub(super) fn step(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let asynchronous = matches!(
        op,
        AsyncDisposableStack
            | AsyncStackDisposed
            | AsyncStackDispose
            | AsyncStackUse
            | AsyncStackAdopt
            | AsyncStackMove
            | AsyncStackDefer
    );
    let op = match op {
        StackFulfilled | StackRejected => return resume(c, op, first),
        AsyncDisposableStack => DisposableStack,
        AsyncStackDisposed => StackDisposed,
        AsyncStackDispose => StackDispose,
        AsyncStackUse => StackUse,
        AsyncStackAdopt => StackAdopt,
        AsyncStackDefer => StackDefer,
        AsyncStackMove => StackMove,
        _ => op,
    };
    let key = if asynchronous {
        c.heap.well_known(&b"asyncDispose".map(u16::from))?
    } else {
        c.heap.well_known(&b"dispose".map(u16::from))?
    }
    .ok_or(StorageError::Kind)?;
    if op == DisposableStack {
        if !c.construct {
            return Err(TYPE);
        }
        return allocate(c, key, Value::Undefined, asynchronous);
    }
    if asynchronous && op == StackDispose && c.phase == 0 {
        let (_, proto) = standard::promise_family(c.heap)?;
        let p = c.heap.promise(proto)?;
        c.prototype = Some(p);
        if !matches!(c.receiver,Value::Object(h) if c.heap.private_element(h,key)?.is_some()) {
            let error = (LIBRARY.error)(c.heap, Exception::TypeError)?;
            c.heap.settle(p, Rejected(Value::Object(error)))?;
            return result(c);
        }
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let head = state(c, h, key)?;
    if op == StackDisposed {
        return Ok(Some(Value::Boolean(head == Value::Null)));
    }
    if op == StackDispose {
        if c.phase == 0 {
            if head == Value::Null {
                return drain(c);
            }
            update(c, h, key, Value::Null)?;
            if let Value::Object(record) = head {
                c.output = Some(record);
            }
            c.phase = 1;
            return Ok(None);
        }
        return drain(c);
    }
    if head == Value::Null {
        return Err(Failure::Thrown(Exception::ReferenceError));
    }
    if op == StackMove {
        let result = allocate(c, key, head, asynchronous)?;
        update(c, h, key, Value::Null)?;
        return Ok(result);
    }
    let (callback, mode) = match op {
        StackUse => {
            if matches!(first, Value::Undefined | Value::Null) {
                if asynchronous {
                    // Adjacent empty registrations set the same pending await.
                    // A real callback always starts a new run.
                    if let Value::Object(record) = head
                        && c.heap.direct_index(record, 1)?.is_none()
                    {
                        return Ok(Some(first));
                    }
                    let record = c.heap.array()?;
                    standard::append(c.heap, record, head)?;
                    update(c, h, key, Value::Object(record))?;
                }
                return Ok(Some(first));
            }
            return push_resource(c, h, key, head, first, asynchronous);
        }
        StackAdopt => (c.argument(1)?, Value::Boolean(true)),
        StackDefer => (first, Value::Boolean(false)),
        _ => return Err(UNKNOWN),
    };
    let Value::Object(f) = callback else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(f)? {
        return Err(TYPE);
    }
    let record = c.heap.array()?;
    for v in [head, callback, first, mode] {
        standard::append(c.heap, record, v)?;
    }
    update(c, h, key, Value::Object(record))?;
    Ok(Some(if op == StackDefer {
        Value::Undefined
    } else {
        first
    }))
}

fn suppress(c: &mut Invocation<'_>, error: Slot) -> Result<(), Failure> {
    c.saved = Some(if let Some(previous) = c.saved {
        let h = standard::error(c.heap, SuppressedError, None)?;
        errors::field(c, h, "error", error, false)?;
        errors::field(c, h, "suppressed", previous, false)?;
        Value::Object(h)
    } else {
        error
    });
    Ok(())
}

// A continuation owns the remaining list, the outer promise and the
// optional abrupt completion. No guest-visible .then or species access.
fn suspend(c: &mut Invocation<'_>, source: Handle) -> Step {
    let env = c.heap.environment(None, 3)?;
    c.heap
        .set_cell(env, 0, 0, Value::Object(c.prototype.ok_or(UNKNOWN)?), true)?;
    c.heap.set_cell(
        env,
        0,
        1,
        c.output.map(Value::Object).unwrap_or(Value::Null),
        true,
    )?;
    if let Some(error) = c.saved {
        c.heap.set_cell(env, 0, 2, error, true)?;
    }
    let pair = c.heap.array()?;
    for op in [StackFulfilled, StackRejected] {
        let f = standard::promise_callback(c.heap, op, env)?;
        standard::append(c.heap, pair, Value::Object(f))?;
    }
    c.heap.react(source, pair)?;
    result(c)
}
fn result(c: &Invocation<'_>) -> Step {
    Ok(Some(if c.cursor == 1 {
        Value::Undefined
    } else {
        Value::Object(c.prototype.ok_or(UNKNOWN)?)
    }))
}

fn resume(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    if c.phase == 0 {
        let env = c.heap.captured_record(c.callee)?;
        let Some(Value::Object(p)) = c.heap.cell(env, 0, 0)? else {
            return Err(UNKNOWN);
        };
        c.prototype = Some(p);
        if let Some(Value::Object(link)) = c.heap.cell(env, 0, 1)? {
            c.output = Some(link)
        }
        c.saved = c.heap.cell(env, 0, 2)?;
        if op == StackRejected {
            suppress(c, first)?;
        }
        c.phase = 1;
        c.cursor = 1;
    }
    drain(c)
}
fn drain(c: &mut Invocation<'_>) -> Step {
    if c.phase >= 2 {
        if let Some(thrown) = c.callback_throw() {
            let error = match thrown {
                Ok(v) => v,
                Err(k) => Value::Object((LIBRARY.error)(c.heap, k)?),
            };
            if c.phase == 4 {
                let (_, proto) = standard::promise_family(c.heap)?;
                let rejected = c.heap.promise(proto)?;
                c.heap.settle(rejected, Rejected(error))?;
                return suspend(c, rejected);
            }
            suppress(c, error)?;
        } else {
            let reply = c.callback_result()?;
            if c.phase == 3 {
                let Value::Object(source) = reply else {
                    return Err(UNKNOWN);
                };
                return suspend(c, source);
            }
            if c.prototype.is_some() {
                let (ctor, _) = standard::promise_family(c.heap)?;
                let resolve = standard::internal_method(c.heap, PromiseResolve)?;
                let value = if c.phase == 4 {
                    Value::Undefined
                } else {
                    reply
                };
                c.call_one(resolve, Value::Object(ctor), value);
                c.catch_callback();
                c.phase = 3;
                return Ok(None);
            }
        }
        c.phase = 1;
        return Ok(None);
    }
    let Some(record) = c.output else {
        if let Some(p) = c.prototype {
            // A previous reaction already provided the required await.
            if c.length != 0 && c.cursor == 0 {
                let (_, proto) = standard::promise_family(c.heap)?;
                let ready = c.heap.promise(proto)?;
                c.heap.settle(ready, Fulfilled(Value::Undefined))?;
                return suspend(c, ready);
            }
            c.heap.settle(
                p,
                c.saved.map(Rejected).unwrap_or(Fulfilled(Value::Undefined)),
            )?;
            return result(c);
        }
        if let Some(error) = c.saved {
            return Err(c.rethrow(error));
        }
        return Ok(Some(Value::Undefined));
    };
    let read = |i| c.heap.direct_index(record, i)?.ok_or(StorageError::Kind);
    if c.heap.direct_index(record, 1)?.is_none() {
        c.output = match read(0)? {
            Value::Object(h) => Some(h),
            _ => None,
        };
        c.length = 1;
        return Ok(None);
    }
    let Value::Object(f) = read(1)? else {
        return Err(StorageError::Kind.into());
    };
    let item = read(2)?;
    let mode = read(3)?;
    c.output = match read(0)? {
        Value::Object(h) => Some(h),
        _ => None,
    };
    match mode {
        Value::Null | Value::Undefined => c.call_zero(f, item),
        Value::Boolean(true) => c.call_one(f, Value::Undefined, item),
        _ => c.call_zero(f, Value::Undefined),
    }
    c.catch_callback();
    c.phase = if mode == Value::Undefined { 4 } else { 2 };
    Ok(None)
}

fn lookup(
    c: &mut Invocation<'_>,
    first: Slot,
    key: Symbol,
    asynchronous: bool,
) -> Result<Option<(Slot, Slot)>, Failure> {
    let Value::Object(resource) = first else {
        return Err(TYPE);
    };
    let method = if c.phase == 0 {
        let Some(value) = c.symbol_field(resource, first, key)? else {
            return Ok(None);
        };
        value.unwrap_or(Value::Undefined)
    } else {
        Value::Undefined
    };
    Ok(Some(
        if asynchronous && matches!(method, Value::Undefined | Value::Null) {
            c.phase = 1;
            let fallback = c
                .heap
                .well_known(&b"dispose".map(u16::from))?
                .ok_or(StorageError::Kind)?;
            let Some(value) = c.symbol_field(resource, first, fallback)? else {
                return Ok(None);
            };
            (value.unwrap_or(Value::Undefined), Value::Undefined)
        } else {
            (method, Value::Null)
        },
    ))
}
fn record(
    c: &mut Invocation<'_>,
    head: Slot,
    first: Slot,
    key: Symbol,
    asynchronous: bool,
) -> Result<Option<Handle>, Failure> {
    let Some((callback, mode)) = lookup(c, first, key, asynchronous)? else {
        return Ok(None);
    };
    let Value::Object(f) = callback else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(f)? {
        return Err(TYPE);
    }
    let h = c.heap.array()?;
    for v in [head, callback, first, mode] {
        standard::append(c.heap, h, v)?;
    }
    Ok(Some(h))
}
fn push_resource(
    c: &mut Invocation<'_>,
    h: Handle,
    key: Symbol,
    head: Slot,
    first: Slot,
    asynchronous: bool,
) -> Step {
    let Some(r) = record(c, head, first, key, asynchronous)? else {
        return Ok(None);
    };
    update(c, h, key, Value::Object(r))?;
    Ok(Some(first))
}

/// Capture only the method and receiver. Guest mutations to stack
/// constructors and prototypes cannot change lexical cleanup.
pub(super) fn register(c: &mut Invocation<'_>, first: Slot) -> Step {
    let asynchronous = matches!(c.receiver, Value::Boolean(true));
    let key = if asynchronous {
        c.heap.well_known(&b"asyncDispose".map(u16::from))?
    } else {
        c.heap.well_known(&b"dispose".map(u16::from))?
    }
    .ok_or(StorageError::Kind)?;
    let resource = if matches!(first, Value::Null | Value::Undefined) {
        Value::Null
    } else {
        let Some(r) = record(c, Value::Undefined, first, key, asynchronous)? else {
            return Ok(None);
        };
        Value::Object(r)
    };
    let env = c.heap.environment(None, 1)?;
    c.heap.set_cell(env, 0, 0, resource, true)?;
    let op = if asynchronous {
        AwaitResource
    } else {
        ReleaseResource
    };
    Ok(Some(Value::Object(standard::promise_callback(
        c.heap, op, env,
    )?)))
}

pub(super) fn release(c: &mut Invocation<'_>, first: Slot, asynchronous: bool) -> Step {
    if asynchronous {
        // Lexical disposal has a single await in the enclosing function.
        // Its error edge calls back with the original and new completions.
        if c.count == 2 {
            let error = c.argument(1)?;
            if matches!(c.receiver, Value::Boolean(true)) {
                c.saved = Some(first);
            }
            suppress(c, error)?;
            return Err(c.rethrow(c.saved.ok_or(UNKNOWN)?));
        }
        if c.phase == 0 {
            let env = c.heap.captured_record(c.callee)?;
            let Some(Value::Object(record)) = c.heap.cell(env, 0, 0)? else {
                return Ok(Some(Value::Undefined));
            };
            let get = |i| c.heap.direct_index(record, i)?.ok_or(StorageError::Kind);
            let Value::Object(method) = get(1)? else {
                return Err(UNKNOWN);
            };
            let receiver = get(2)?;
            let fallback = get(3)? == Value::Undefined;
            c.call_zero(method, receiver);
            if fallback {
                c.catch_callback();
            }
            c.phase = if fallback { 2 } else { 1 };
            return Ok(None);
        }
        if c.phase == 1 {
            return Ok(Some(c.callback_result()?));
        }
        // A synchronous fallback discards its return value and turns
        // a synchronous throw into a rejected promise.
        if let Some(thrown) = c.callback_throw() {
            let error = match thrown {
                Ok(v) => v,
                Err(k) => Value::Object((LIBRARY.error)(c.heap, k)?),
            };
            let (_, proto) = standard::promise_family(c.heap)?;
            let rejected = c.heap.promise(proto)?;
            c.heap.settle(rejected, Rejected(error))?;
            return Ok(Some(Value::Object(rejected)));
        }
        return Ok(Some(Value::Undefined));
    }
    if c.phase == 0 {
        let env = c.heap.captured_record(c.callee)?;
        if let Some(Value::Object(r)) = c.heap.cell(env, 0, 0)? {
            c.output = Some(r);
        }
        // Only a pending throw is combined with a disposal failure.
        if matches!(c.receiver, Value::Boolean(true)) {
            c.saved = Some(first);
        }
        c.phase = 1;
    }
    drain(c)
}
