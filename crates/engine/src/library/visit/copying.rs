//! Species-aware copying. Capture bounds once, but read each property at
//! the point required by the operation. All counters that address guest
//! properties are safe integers, independent of host pointer width.
use super::*;
use ruvex_heap::Handle;
use scratch::frame::{save, slot};

mod flattening;
pub(in crate::library) use flattening::flatten;
mod movement;
mod sorting;
pub(in crate::library) use sorting::sort;
mod splice;
pub(in crate::library) use movement::mutate;
const MAX: u64 = (1 << 53) - 1;

// Scratch slot zero belongs to the pending constructor, then the result.
// The invocation output roots the boxed receiver throughout the operation.
const RESULT: u8 = 0;
const START: u8 = 1;
const COUNT: u8 = 2;
const POSITION: u8 = 3;
const ITEM: u8 = 4;
const OFFSET: u8 = 5;

const LENGTH: u8 = 1;
const CONVERT_LENGTH: u8 = 2;
const FIRST: u8 = 3;
const SECOND: u8 = 4;
// ArraySpeciesCreate owns phases 9 through 12.
const SPREAD: u8 = 19;
const BRAND: u8 = 28;
const DENSE: u8 = 29;
const SINGLE: u8 = 13;
const COPY: u8 = 14;
const CONVERT_ELEMENT: u8 = 15;
const SET_LENGTH: u8 = 16;
const DONE: u8 = 17;
const CONVERT_SINGLE: u8 = 18;

fn put(c: &mut Invocation<'_>, key: u8, n: u64) -> Result<(), Failure> {
    save(c, key, Value::Number(n as f64))
}

fn get(c: &Invocation<'_>, key: u8) -> Result<u64, Failure> {
    let Value::Number(n) = slot(c, key)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(n as u64)
}

fn result(c: &Invocation<'_>) -> Result<Handle, Failure> {
    let Value::Object(h) = slot(c, RESULT)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(h)
}

fn relative(len: u64, n: f64) -> u64 {
    let i = n as i64;
    if i < 0 {
        len.saturating_sub(i.unsigned_abs())
    } else {
        len.min(i as u64)
    }
}

// For concat the receiver comes first. Keep the argument index separate
// from the source position and the output offset.
fn source(c: &Invocation<'_>, owner: Handle) -> Result<Slot, Failure> {
    match c.cursor {
        0 => Ok(Value::Object(owner)),
        i => c.argument((i - 1) as u32),
    }
}

pub(in crate::library) fn copy(c: &mut Invocation<'_>, op: Method) -> Step {
    let owner = array_text::receiver(c)?;
    match c.phase {
        0 => {
            scratch::frame::begin(c, owner, OFFSET + 1)?;
            if op == ArrayConcat {
                put(c, COUNT, 0)?;
                c.phase = array_result::CONSTRUCTOR;
            } else {
                c.phase = LENGTH;
            }
        }
        LENGTH => {
            let Some(len) = c.read_from(source(c, owner)?, None)? else {
                return Ok(None);
            };
            save(c, ITEM, len)?;
            c.phase = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(len) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            c.length = (len as u64).min(MAX);
            if op == ArrayToReversed {
                return dense_start(c, c.length);
            }
            if op == ArrayConcat {
                if c.length > MAX - get(c, OFFSET)? {
                    return Err(TYPE);
                }
                put(c, POSITION, 0)?;
                put(c, COUNT, c.length)?;
                c.phase = COPY;
            } else {
                c.phase = FIRST;
            }
        }
        FIRST => {
            let Some(n) = c.number_step(c.argument(0)?)? else {
                return Ok(None);
            };
            if op == ArrayWith {
                let raw = n as i64;
                let index = if raw < 0 { c.length as i64 + raw } else { raw };
                if !(0..c.length as i64).contains(&index) {
                    return Err(Failure::Thrown(Exception::RangeError));
                }
                put(c, START, index as u64)?;
                return dense_start(c, c.length);
            }
            put(c, START, relative(c.length, n))?;
            c.phase = SECOND;
        }
        SECOND => {
            let first = get(c, START)?;
            let arg = c.argument(1)?;
            let count = match op {
                ArraySlice if arg == Value::Undefined => c.length - first,
                ArraySplice | ArrayToSpliced if c.count == 0 => 0,
                ArraySplice | ArrayToSpliced if c.count == 1 => c.length - first,
                _ => {
                    let Some(n) = c.number_step(arg)? else {
                        return Ok(None);
                    };
                    if op == ArraySlice {
                        relative(c.length, n).saturating_sub(first)
                    } else {
                        (n as u64).min(c.length - first)
                    }
                }
            };
            if matches!(op, ArraySplice | ArrayToSpliced)
                && c.length - count + splice::inserted(c) > MAX
            {
                return Err(TYPE);
            }
            put(c, COUNT, count)?;
            if op == ArrayToSpliced {
                return dense_start(c, c.length - count + splice::inserted(c));
            }
            c.phase = array_result::CONSTRUCTOR;
        }
        DENSE => return dense_copy(c, owner, op),
        array_result::CONSTRUCTOR..SINGLE => {
            let Some(h) = array_result::species(c, owner, get(c, COUNT)?)? else {
                return Ok(None);
            };
            save(c, RESULT, Value::Object(h))?;
            put(c, OFFSET, 0)?;
            if op == ArrayConcat {
                put(c, START, 0)?;
                c.phase = SPREAD;
            } else {
                put(c, POSITION, 0)?;
                c.phase = COPY;
            }
        }
        SPREAD | BRAND => {
            let v = source(c, owner)?;
            if let Value::Object(h) = v {
                let spread = if c.phase == BRAND {
                    None
                } else if let Some(key) =
                    c.heap.well_known(&b"isConcatSpreadable".map(u16::from))?
                {
                    let Some(field) = c.symbol_field(h, v, key)? else {
                        return Ok(None);
                    };
                    field
                } else {
                    None
                };
                let expand = match spread {
                    None | Some(Value::Undefined) => {
                        c.phase = BRAND;
                        let Some(array) = array_result::brand(c, h)? else {
                            return Ok(None);
                        };
                        array
                    }
                    Some(flag) => c.truthy(flag),
                };
                if expand {
                    c.phase = LENGTH;
                    return Ok(None);
                }
            }
            if get(c, OFFSET)? == MAX {
                return Err(TYPE);
            }
            c.phase = SINGLE;
        }
        SINGLE | CONVERT_SINGLE => {
            let i = get(c, OFFSET)?;
            if array_result::define(
                c,
                result(c)?,
                i,
                source(c, owner)?,
                c.phase == CONVERT_SINGLE,
            )? {
                next(c, i + 1)?;
            } else {
                c.phase = CONVERT_SINGLE;
            }
        }
        COPY | CONVERT_ELEMENT => transfer(c, owner, op)?,
        SET_LENGTH => {
            let n = if op == ArrayConcat {
                get(c, OFFSET)?
            } else {
                get(c, COUNT)?
            };
            if c.finish_length(result(c)?, n)? {
                c.phase = if op == ArraySplice {
                    splice::BEGIN
                } else {
                    DONE
                };
            }
        }
        DONE => return Ok(Some(slot(c, RESULT)?)),
        _ if op == ArraySplice => splice::step(c, owner, op)?,
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}

fn next(c: &mut Invocation<'_>, end: u64) -> Result<(), Failure> {
    put(c, OFFSET, end)?;
    if c.cursor == c.count as usize {
        c.phase = SET_LENGTH;
    } else {
        c.cursor += 1;
        c.phase = SPREAD;
    }
    Ok(())
}

fn transfer(c: &mut Invocation<'_>, owner: Handle, op: Method) -> Result<(), Failure> {
    let count = get(c, COUNT)?;
    let i = get(c, POSITION)?;
    let offset = get(c, OFFSET)?;
    if i == count {
        if op == ArrayConcat {
            return next(c, offset + count);
        }
        c.phase = SET_LENGTH;
        return Ok(());
    }
    let resuming = c.phase == CONVERT_ELEMENT;
    let value = if resuming {
        slot(c, ITEM)?
    } else {
        let Value::Object(h) = source(c, owner)? else {
            return Err(StorageError::Kind.into());
        };
        let start = get(c, START)?;
        let Some(field) = c.present_field(h, start + i)? else {
            return Ok(());
        };
        let Some(value) = field else {
            let n = after_hole(c, h, start + i)? - start;
            return put(c, POSITION, count.min(n));
        };
        value
    };
    if array_result::define(c, result(c)?, offset + i, value, resuming)? {
        put(c, POSITION, i + 1)?;
        c.phase = COPY;
    } else {
        save(c, ITEM, value)?;
        c.phase = CONVERT_ELEMENT;
    }
    Ok(())
}

// Change-by-copy methods construct an ordinary Array without consulting species.
// Only the output length is fixed here. Source values stay live across getters.
fn dense_start(c: &mut Invocation<'_>, length: u64) -> Step {
    if length > u32::MAX as u64 {
        return Err(Failure::Thrown(Exception::RangeError));
    }
    let array = c.heap.array()?;
    save(c, RESULT, Value::Object(array))?;
    put(c, POSITION, 0)?;
    put(c, OFFSET, length)?;
    c.phase = DENSE;
    Ok(None)
}

fn dense_copy(c: &mut Invocation<'_>, owner: Handle, op: Method) -> Step {
    let i = get(c, POSITION)?;
    let out = result(c)?;
    if i == get(c, OFFSET)? {
        return Ok(Some(Value::Object(out)));
    }
    let index = match op {
        ArrayToReversed => Some(c.length - 1 - i),
        ArrayWith => (i != get(c, START)?).then_some(i),
        ArrayToSpliced => {
            let start = get(c, START)?;
            let inserted = splice::inserted(c);
            if i < start {
                Some(i)
            } else if i - start < inserted {
                None
            } else {
                Some(i - inserted + get(c, COUNT)?)
            }
        }
        _ => return Err(StorageError::Kind.into()),
    };
    let value = match index {
        Some(k) => {
            let Some(field) = c.element_field(owner, k)? else {
                return Ok(None);
            };
            field.unwrap_or(Value::Undefined)
        }
        None if op == ArrayWith => c.argument(1)?,
        None => c.argument((i - get(c, START)? + 2) as u32)?,
    };
    standard::append(c.heap, out, value)?;
    put(c, POSITION, i + 1)?;
    Ok(None)
}
