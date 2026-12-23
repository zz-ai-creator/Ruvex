//! Array.fromAsync keeps the live iteration state in a traced environment.
//! Only a single input or mapping operation can be outstanding.
use super::*;

const PROMISE: u8 = 0;
const SOURCE: u8 = 1;
const MAP: u8 = 2;
const THIS: u8 = 3;
const METHOD: u8 = 4;
const OWNER: u8 = 5;
const NEXT: u8 = 6;
const RESULT: u8 = 7;
const INDEX: u8 = 8;
const LIMIT: u8 = 9;
const KIND: u8 = 10;
const RESUME: u8 = 11;
const ERROR: u8 = 12;

const SYNC: u8 = 1;
const LIST: u8 = 2;
const ASYNC: u8 = 3;

const LOOKUP: u8 = 1;
const FALLBACK: u8 = 2;
const LENGTH: u8 = 3;
const NUMBER: u8 = 4;
const CREATE: u8 = 5;
const CREATED: u8 = 6;
const OPEN: u8 = 7;
const CAPTURE: u8 = 8;
const ADVANCE: u8 = 9;
const CALLED: u8 = 10;
const DONE: u8 = 11;
const VALUE: u8 = 12;
const WRAPPED: u8 = 13;
const ADOPT: u8 = 14;
const ITERATED: u8 = 15;
const ITEM: u8 = 16;
const MAPPED: u8 = 17;
const STORE: u8 = 18;
const CONVERT: u8 = 19;
const FINISH: u8 = 20;
const RESOLVE: u8 = 21;
const RESOLVED: u8 = 22;
const CLOSE: u8 = 23;
const RETURNED: u8 = 24;
const RETURN_DONE: u8 = 25;
const RETURN_VALUE: u8 = 26;
const RETURN_WRAP: u8 = 27;
const CLOSED: u8 = 28;

fn get(c: &Invocation<'_>, key: u8) -> Result<Slot, Failure> {
    c.heap
        .cell(c.prototype.ok_or(UNKNOWN)?, 0, key)?
        .ok_or(UNKNOWN)
}
fn obj(v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(h) = v {
        Ok(h)
    } else {
        Err(TYPE)
    }
}
fn number(c: &Invocation<'_>, key: u8) -> Result<u64, Failure> {
    if let Value::Number(n) = get(c, key)? {
        Ok(n as u64)
    } else {
        Err(UNKNOWN)
    }
}
fn put(c: &mut Invocation<'_>, key: u8, v: Slot) -> Result<(), Failure> {
    let h = c.prototype.ok_or(UNKNOWN)?;
    let init = c.heap.cell(h, 0, key)?.is_none();
    if !c.heap.set_cell(h, 0, key, v, init)? {
        return Err(UNKNOWN);
    }
    Ok(())
}
fn done(c: &Invocation<'_>, op: Method) -> Step {
    Ok(Some(if op == ArrayFromAsync {
        get(c, PROMISE)?
    } else {
        Value::Undefined
    }))
}
fn fail(c: &mut Invocation<'_>, op: Method, e: Slot) -> Step {
    let phase = if c.phase == ADOPT {
        number(c, RESUME)? as u8
    } else {
        c.phase
    };
    if matches!(phase, MAPPED | STORE | CONVERT) && number(c, KIND)? != u64::from(LIST) {
        put(c, ERROR, e)?;
        c.phase = CLOSE;
        return Ok(None);
    }
    let err = if phase >= CLOSE { get(c, ERROR)? } else { e };
    c.heap.settle(obj(get(c, PROMISE)?)?, Rejected(err))?;
    done(c, op)
}
fn adopt(c: &mut Invocation<'_>, v: Slot, phase: u8) -> Step {
    put(c, RESUME, Value::Number(phase.into()))?;
    let (ctor, _) = standard::promise_family(c.heap)?;
    let resolve = standard::internal_method(c.heap, PromiseResolve)?;
    c.call_one(resolve, Value::Object(ctor), v);
    c.phase = ADOPT;
    Ok(None)
}
pub(super) fn step(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    if c.phase == 0 {
        if op == ArrayFromAsync {
            let (_, proto) = standard::promise_family(c.heap)?;
            let p = c.heap.promise(proto)?;
            c.prototype = Some(c.heap.environment(None, u16::from(ERROR) + 1)?);
            put(c, PROMISE, Value::Object(p))?;
            put(c, SOURCE, first)?;
            put(c, MAP, c.argument(1)?)?;
            put(c, THIS, c.argument(2)?)?;
            put(c, INDEX, Value::Number(0.))?;
        } else {
            c.prototype = Some(c.heap.captured_record(c.callee)?);
            c.phase = number(c, RESUME)? as u8;
            if op == ArrayReject {
                return fail(c, op, first);
            }
            c.saved = Some(first);
        }
    } else if let Some(e) = c.callback_throw() {
        let v = reason(c, e)?;
        return fail(c, op, v);
    }
    match advance(c, op) {
        Err(Failure::Thrown(k)) => {
            let v = reason(c, Err(k))?;
            fail(c, op, v)
        }
        Ok(None) => {
            c.catch_if_pending();
            Ok(None)
        }
        other => other,
    }
}
fn advance(c: &mut Invocation<'_>, op: Method) -> Step {
    let src = get(c, SOURCE)?;
    let i = number(c, INDEX)?;
    match c.phase {
        0 => {
            let map = get(c, MAP)?;
            if map != Value::Undefined {
                callable(c, map)?;
            }
            standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            c.phase = LOOKUP;
        }
        LOOKUP | FALLBACK => {
            let asynchronous = c.phase == LOOKUP;
            let method = if asynchronous {
                iterators::consume::lookup_method(c, src, &b"asyncIterator".map(u16::from))?
            } else {
                iterators::consume::iterator_method(c, src)?
            };
            let Some(method) = method else {
                return Ok(None);
            };
            if matches!(method, Value::Null | Value::Undefined) {
                if asynchronous {
                    c.phase = FALLBACK;
                } else {
                    let base = if matches!(src, Value::Object(_)) {
                        src
                    } else {
                        wrappers::wrap(c, src)?.ok_or(TYPE)?
                    };
                    put(c, OWNER, base)?;
                    put(c, KIND, Value::Number(LIST.into()))?;
                    c.phase = LENGTH;
                }
            } else {
                callable(c, method)?;
                put(c, METHOD, method)?;
                put(
                    c,
                    KIND,
                    Value::Number(if asynchronous { ASYNC } else { SYNC }.into()),
                )?;
                c.phase = CREATE;
            }
        }
        LENGTH => {
            let Some(v) = c.read_from(get(c, OWNER)?, None)? else {
                return Ok(None);
            };
            put(c, LIMIT, v)?;
            c.phase = NUMBER;
        }
        NUMBER => {
            let Some(v) = c.number_step(get(c, LIMIT)?)? else {
                return Ok(None);
            };
            put(
                c,
                LIMIT,
                Value::Number((v as u64).min((1 << 53) - 1) as f64),
            )?;
            c.phase = CREATE;
        }
        CREATE | CREATED => {
            let list = number(c, KIND)? as u8 == LIST;
            let len = if list { number(c, LIMIT)? } else { 0 };
            let out = if c.phase == CREATED {
                obj(c.callback_result()?)?
            } else if let Value::Object(h) = c.receiver
                && c.is_constructor(h)?
            {
                if list {
                    c.construct_one(h, Value::Number(len as f64))
                } else {
                    c.construct_zero(h)
                }
                c.phase = CREATED;
                return Ok(None);
            } else {
                array_result::allocate(c, len)?
            };
            put(c, RESULT, Value::Object(out))?;
            if list {
                c.phase = ADVANCE;
            } else {
                c.call_zero(obj(get(c, METHOD)?)?, src);
                c.phase = OPEN;
            }
        }
        OPEN => {
            let owner = c.callback_result()?;
            obj(owner)?;
            put(c, OWNER, owner)?;
            c.phase = CAPTURE;
        }
        CAPTURE => {
            let Some(v) = c.descriptor_field(obj(get(c, OWNER)?)?, "next")? else {
                return Ok(None);
            };
            put(c, NEXT, v.unwrap_or(Value::Undefined))?;
            c.phase = ADVANCE;
        }
        ADVANCE => {
            let owner = get(c, OWNER)?;
            if number(c, KIND)? as u8 == LIST {
                if i == number(c, LIMIT)? {
                    c.phase = FINISH;
                } else {
                    let Some(v) = c.read_from(owner, Some(i))? else {
                        return Ok(None);
                    };
                    return adopt(c, v, ITEM);
                }
            } else {
                if i >= (1 << 53) - 1 {
                    c.phase = STORE;
                    return Err(TYPE);
                }
                c.call_zero(callable(c, get(c, NEXT)?)?, owner);
                c.phase = CALLED;
            }
        }
        CALLED | ITERATED => {
            let v = if c.phase == CALLED {
                let v = c.callback_result()?;
                if number(c, KIND)? as u8 == ASYNC {
                    return adopt(c, v, ITERATED);
                }
                v
            } else {
                c.saved.ok_or(UNKNOWN)?
            };
            obj(v)?;
            c.saved = Some(v);
            c.cursor = usize::from(c.phase == CALLED);
            c.phase = DONE;
        }
        DONE => {
            let Some(v) = c.descriptor_field(obj(c.saved.ok_or(UNKNOWN)?)?, "done")? else {
                return Ok(None);
            };
            let finished = c.truthy(v.unwrap_or(Value::Undefined));
            if finished && c.cursor == 0 {
                c.phase = FINISH;
            } else {
                if finished {
                    c.cursor = 2;
                }
                c.phase = VALUE;
            }
        }
        VALUE => {
            let Some(v) = c.descriptor_field(obj(c.saved.ok_or(UNKNOWN)?)?, "value")? else {
                return Ok(None);
            };
            let v = v.unwrap_or(Value::Undefined);
            if c.cursor != 0 {
                let f = standard::internal_method(c.heap, SyncContinuation)?;
                c.call_one(
                    f,
                    if c.cursor == 2 {
                        Value::Boolean(true)
                    } else {
                        get(c, OWNER)?
                    },
                    v,
                );
                c.phase = WRAPPED;
            } else {
                c.saved = Some(v);
                c.phase = ITEM;
            }
        }
        WRAPPED => {
            let v = c.callback_result()?;
            return adopt(c, v, ITERATED);
        }
        ADOPT => {
            let source = obj(c.callback_result()?)?;
            let r = c.prototype.ok_or(UNKNOWN)?;
            let yes = standard::promise_callback(c.heap, ArrayResume, r)?;
            let no = standard::promise_callback(c.heap, ArrayReject, r)?;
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
            return done(c, op);
        }
        ITEM => {
            let map = get(c, MAP)?;
            if map == Value::Undefined {
                c.phase = STORE;
            } else {
                c.call_two(
                    callable(c, map)?,
                    get(c, THIS)?,
                    [c.saved.ok_or(UNKNOWN)?, Value::Number(i as f64)],
                );
                c.phase = MAPPED;
            }
        }
        MAPPED => {
            let v = c.callback_result()?;
            return adopt(c, v, STORE);
        }
        STORE | CONVERT => {
            if array_result::define(
                c,
                obj(get(c, RESULT)?)?,
                i,
                c.saved.ok_or(UNKNOWN)?,
                c.phase == CONVERT,
            )? {
                put(c, INDEX, Value::Number((i + 1) as f64))?;
                c.phase = ADVANCE;
            } else {
                c.phase = CONVERT;
            }
        }
        FINISH => {
            let out = get(c, RESULT)?;
            if c.finish_length(obj(out)?, i)? {
                // A setter or proxy trap may still be pending.
                c.phase = RESOLVE;
            }
        }
        RESOLVE => {
            let (resolve, _) = resolvers(c, obj(get(c, PROMISE)?)?)?;
            c.call_one(resolve, Value::Undefined, get(c, RESULT)?);
            c.phase = RESOLVED;
        }
        RESOLVED => return done(c, op),
        CLOSE => {
            let owner = get(c, OWNER)?;
            let Some(f) = c.descriptor_field(obj(owner)?, "return")? else {
                return Ok(None);
            };
            if let Some(Value::Object(f)) = f
                && c.heap.is_callable(f)?
            {
                c.call_zero(f, owner);
                c.phase = RETURNED;
            } else {
                c.phase = CLOSED;
            }
        }
        RETURNED => {
            let v = c.callback_result()?;
            if number(c, KIND)? as u8 == ASYNC {
                return adopt(c, v, CLOSED);
            }
            obj(v)?;
            c.saved = Some(v);
            c.phase = RETURN_DONE;
        }
        RETURN_DONE => {
            let Some(v) = c.descriptor_field(obj(c.saved.ok_or(UNKNOWN)?)?, "done")? else {
                return Ok(None);
            };
            c.cursor = usize::from(c.truthy(v.unwrap_or(Value::Undefined)));
            c.phase = RETURN_VALUE;
        }
        RETURN_VALUE => {
            let Some(v) = c.descriptor_field(obj(c.saved.ok_or(UNKNOWN)?)?, "value")? else {
                return Ok(None);
            };
            let f = standard::internal_method(c.heap, SyncContinuation)?;
            c.call_one(
                f,
                Value::Boolean(c.cursor != 0),
                v.unwrap_or(Value::Undefined),
            );
            c.phase = RETURN_WRAP;
        }
        RETURN_WRAP => {
            let v = c.callback_result()?;
            return adopt(c, v, CLOSED);
        }
        CLOSED => return fail(c, op, get(c, ERROR)?),
        _ => return Err(UNKNOWN),
    }
    Ok(None)
}
