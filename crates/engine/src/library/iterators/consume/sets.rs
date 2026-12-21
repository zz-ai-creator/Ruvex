//! Set records are acquired once, in size/has/keys order. Difference
//! scans a snapshot; intersection and predicates observe live mutations.
use super::*;
use ruvex_heap::CollectionKind;

const SIZE: u8 = 1;
const NUMBER: u8 = 2;
const HAS: u8 = 3;
const KEYS: u8 = 4;
const SNAPSHOT: u8 = 5;
const SCAN: u8 = 6;
const CHECK: u8 = 7;
const CALL_KEYS: u8 = 8;
const ITERATOR: u8 = 9;
const READ_NEXT: u8 = 10;
const HAS_FN: u8 = 4;
const KEYS_FN: u8 = 5;
const OTHER_SIZE: u8 = 6;
const SMALL: u8 = 7;

pub(super) fn operation(op: Method) -> bool {
    matches!(
        op,
        SetUnion
            | SetIntersection
            | SetDifference
            | SetSymmetricDifference
            | SetIsDisjointFrom
            | SetIsSubsetOf
            | SetIsSupersetOf
    )
}
pub(super) fn finish_set(c: &Invocation<'_>) -> Step {
    Ok(Some(
        c.output.map(Value::Object).unwrap_or(Value::Boolean(true)),
    ))
}

pub(super) fn step(c: &mut Invocation<'_>, op: Method, owner: Handle, other: Slot) -> Step {
    if c.phase >= SOURCE {
        return run(c, op, other);
    }
    let h = object(other)?;
    match c.phase {
        0 => {
            scratch::begin(c, h)?;
            c.phase = SIZE;
        }
        SIZE => {
            let Some(v) = c.descriptor_field(h, "size")? else {
                return Ok(None);
            };
            save(c, OTHER_SIZE, v.unwrap_or(Value::Undefined))?;
            c.phase = NUMBER;
        }
        NUMBER => {
            let Some(n) = c.number_step(slot(c, OTHER_SIZE)?)? else {
                return Ok(None);
            };
            if n.is_nan() {
                return Err(TYPE);
            }
            if n <= -1. {
                return Err(Failure::Thrown(Exception::RangeError));
            }
            save(c, OTHER_SIZE, Value::Number(n as u64 as f64))?;
            c.phase = HAS;
        }
        HAS | KEYS => {
            let Some(v) = c.descriptor_field(h, if c.phase == HAS { "has" } else { "keys" })?
            else {
                return Ok(None);
            };
            let f = callable(c, v.unwrap_or(Value::Undefined))?;
            if c.phase == HAS {
                save(c, HAS_FN, Value::Object(f))?;
                c.phase = KEYS;
                return Ok(None);
            }
            save(c, KEYS_FN, Value::Object(f))?;
            let size = c.heap.collection_info(owner)?.ok_or(TYPE)?.1 as f64;
            let Value::Number(n) = slot(c, OTHER_SIZE)? else {
                return Err(TYPE);
            };
            let small = size <= n;
            save(c, SMALL, Value::Boolean(small))?;
            if matches!(
                op,
                SetUnion | SetDifference | SetSymmetricDifference | SetIntersection
            ) {
                let (_, proto) = standard::collection_family(c.heap, false)?;
                c.output = Some(c.heap.collection(CollectionKind::Set, proto)?);
            }
            c.phase = match op {
                SetIsSubsetOf if !small => return Ok(Some(Value::Boolean(false))),
                SetIsSupersetOf if size < n => return Ok(Some(Value::Boolean(false))),
                SetIsSubsetOf => SCAN,
                SetDifference => SNAPSHOT,
                SetIntersection | SetIsDisjointFrom if small => SCAN,
                _ => CALL_KEYS,
            };
        }
        SNAPSHOT => {
            if let Some((id, k, _)) = c.heap.collection_next(owner, c.length)? {
                c.keyed_put(c.output.ok_or(TYPE)?, k, k)?;
                c.length = id;
            } else {
                c.length = 0;
                c.phase = if op != SetDifference {
                    ADVANCE
                } else if slot(c, SMALL)? == Value::Boolean(true) {
                    SCAN
                } else {
                    CALL_KEYS
                };
            }
        }
        SCAN => {
            let src = if op == SetDifference {
                c.output.ok_or(TYPE)?
            } else {
                owner
            };
            let Some((id, k, _)) = c.heap.collection_next(src, c.length)? else {
                return finish_set(c);
            };
            c.length = id;
            save(c, CURRENT, k)?;
            c.call_one(object(slot(c, HAS_FN)?)?, other, k);
            c.phase = CHECK;
        }
        CHECK => {
            let reply = c.callback_result()?;
            let yes = c.truthy(reply);
            let k = slot(c, CURRENT)?;
            match op {
                SetDifference if yes => {
                    c.keyed_delete(c.output.ok_or(TYPE)?, k)?;
                }
                SetIntersection if yes => {
                    c.keyed_put(c.output.ok_or(TYPE)?, k, k)?;
                }
                SetIsSubsetOf if !yes => return Ok(Some(Value::Boolean(false))),
                SetIsDisjointFrom if yes => return Ok(Some(Value::Boolean(false))),
                _ => {}
            }
            c.phase = SCAN;
        }
        CALL_KEYS => {
            c.call_zero(object(slot(c, KEYS_FN)?)?, other);
            c.phase = ITERATOR;
        }
        ITERATOR => {
            let iterator = c.callback_result()?;
            object(iterator)?;
            save(c, OWNER, iterator)?;
            c.phase = READ_NEXT;
        }
        READ_NEXT => {
            let Some(next) = c.descriptor_field(object(slot(c, OWNER)?)?, "next")? else {
                return Ok(None);
            };
            save(c, NEXT, next.unwrap_or(Value::Undefined))?;
            c.phase = if matches!(op, SetUnion | SetSymmetricDifference) {
                SNAPSHOT
            } else {
                ADVANCE
            };
        }
        _ => return Err(UNKNOWN),
    }
    Ok(None)
}

pub(super) fn accept(c: &mut Invocation<'_>, iterator: Handle, op: Method, k: Slot) -> Step {
    let owner = object(c.receiver)?;
    match op {
        SetDifference => {
            c.keyed_delete(c.output.ok_or(TYPE)?, k)?;
        }
        SetUnion => {
            c.keyed_put(c.output.ok_or(TYPE)?, k, k)?;
        }
        _ => {
            let found = c.keyed_get(owner, k)?.is_some();
            match op {
                SetIsSupersetOf if !found => {
                    return close(c, iterator, Value::Boolean(false), NORMAL);
                }
                SetIsDisjointFrom if found => {
                    return close(c, iterator, Value::Boolean(false), NORMAL);
                }
                SetIntersection if found => {
                    c.keyed_put(c.output.ok_or(TYPE)?, k, k)?;
                }
                SetSymmetricDifference if found => {
                    c.keyed_delete(c.output.ok_or(TYPE)?, k)?;
                }
                SetSymmetricDifference => {
                    c.keyed_put(c.output.ok_or(TYPE)?, k, k)?;
                }
                _ => {}
            }
        }
    }
    c.phase = ADVANCE;
    Ok(None)
}
