use super::*;

// GetMethod precedes ToString: a custom matcher receives the original value.
pub(in crate::library) fn string(c: &mut Invocation<'_>, pattern: Slot, kind: Method) -> Step {
    let all = kind == Method::StringMatchAll;
    let symbol: &[u16] = if all {
        &b"matchAll".map(u16::from)
    } else if kind == Method::StringSearch {
        &b"search".map(u16::from)
    } else {
        &b"match".map(u16::from)
    };
    if matches!(c.receiver, Value::Null | Value::Undefined) {
        return Err(TYPE);
    }
    if c.phase == 1 {
        return c.callback_result().map(Some);
    }
    if all
        && c.phase == 0
        && let Value::Object(h) = pattern
    {
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        let key = c
            .heap
            .well_known(&b"match".map(u16::from))?
            .ok_or(UNKNOWN)?;
        let Some(m) = c.symbol_field(h, pattern, key)? else {
            return Ok(None);
        };
        let regex = match m {
            None | Some(Value::Undefined) => c.heap.regexp_source(h)?.is_some(),
            Some(v) => c.truthy(v),
        };
        c.phase = if regex { 4 } else { 6 };
    }
    if c.phase == 4 {
        let Value::Object(h) = pattern else {
            return Err(TYPE);
        };
        let Some(flags) = c.descriptor_field(h, "flags")? else {
            return Ok(None);
        };
        let Some(flags) = flags else { return Err(TYPE) };
        if matches!(flags, Value::Undefined | Value::Null) {
            return Err(TYPE);
        }
        c.saved = Some(flags);
        c.phase = 5;
    }
    if c.phase == 5 {
        let Some(flags) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
            return Ok(None);
        };
        if !c.string_units(flags).ok_or(UNKNOWN)?.contains(&103) {
            return Err(TYPE);
        }
        c.saved = None;
        c.phase = 6;
    }
    if c.phase == 0 || c.phase == 6 {
        // Only object arguments participate in the matcher protocol.
        if let Value::Object(h) = pattern {
            standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            let key = c.heap.well_known(symbol)?.ok_or(UNKNOWN)?;
            let Some(method) = c.symbol_field(h, pattern, key)? else {
                return Ok(None);
            };
            match method {
                Some(Value::Object(f)) if c.heap.is_callable(f)? => {
                    c.phase = 1;
                    c.call_one(f, pattern, c.receiver);
                    return Ok(None);
                }
                None | Some(Value::Null | Value::Undefined) => {}
                _ => return Err(TYPE),
            }
        }
        c.phase = 2;
    }
    let input = if let Some(v) = c.saved {
        v
    } else {
        let Some(v) = c.string_step(c.receiver)? else {
            return Ok(None);
        };
        c.saved = Some(v);
        v
    };
    if c.phase == 2 {
        standard::install_global(c.heap, &b"RegExp".map(u16::from))?;
        let source = if matches!(pattern, Value::Undefined) {
            Value::String(PayloadKey::Empty)
        } else {
            let Some(s) = c.string_step(pattern)? else {
                return Ok(None);
            };
            s
        };
        let flags = if all {
            Value::String(PayloadKey::Dynamic(c.heap.insert({
                let mut b = c.heap.buffer(1)?;
                b.push(103);
                b
            })?))
        } else {
            Value::String(PayloadKey::Empty)
        };
        let Some(Value::Object(h)) = constructor::build(c, source, flags)? else {
            return Err(UNKNOWN);
        };
        c.prototype = Some(h);
        c.phase = 3;
    }
    let h = c.prototype.ok_or(UNKNOWN)?;
    standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
    let sym = c.heap.well_known(symbol)?.ok_or(UNKNOWN)?;
    let Some(method) = c.symbol_field(h, Value::Object(h), sym)? else {
        return Ok(None);
    };
    let Some(Value::Object(f)) = method else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(f)? {
        return Err(TYPE);
    }
    c.phase = 1;
    c.call_one(f, Value::Object(h), input);
    Ok(None)
}

fn set_index(c: &mut Invocation<'_>, index: f64) -> Step {
    c.phase = 4;
    c.write_named("lastIndex", Value::Number(index))?;
    Ok(None)
}

pub(in crate::library) fn symbol(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let input = if let Some(v) = c.saved {
        v
    } else {
        let Some(v) = c.string_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(v);
        v
    };
    loop {
        match c.phase {
            0 => {
                let Some(flags) = c.descriptor_field(h, "flags")? else {
                    return Ok(None);
                };
                c.phase = 1;
                if let Value::Object(f) = flags.unwrap_or(Value::Undefined) {
                    c.prototype = Some(f)
                } else {
                    return flags_step(c, flags.unwrap_or(Value::Undefined));
                }
            }
            1 => return flags_step(c, Value::Object(c.prototype.ok_or(UNKNOWN)?)),
            4 => {
                c.discard_setter_result();
                c.phase = 5;
            }
            5 => {
                let Some(exec) = c.descriptor_field(h, "exec")? else {
                    return Ok(None);
                };
                if let Some(Value::Object(f)) = exec
                    && c.heap.is_callable(f)?
                {
                    c.phase = 6;
                    c.call_one(f, c.receiver, input);
                    return Ok(None);
                }
                c.prototype = None;
                c.phase = 7;
            }
            6 | 7 => {
                let result = if c.phase == 6 {
                    c.callback_result()?
                } else {
                    let Some(v) = call(c, Method::RegExpExec, input)? else {
                        return Ok(None);
                    };
                    v
                };
                match result {
                    Value::Null => {
                        return Ok(Some(match c.output {
                            Some(a) if c.cursor != 0 => Value::Object(a),
                            _ => Value::Null,
                        }));
                    }
                    Value::Object(m) => {
                        if c.output.is_none() {
                            return Ok(Some(result));
                        }
                        c.prototype = Some(m);
                        c.phase = 8;
                    }
                    _ => return Err(TYPE),
                }
            }
            8 => {
                let Some(value) = c.descriptor_field(c.prototype.ok_or(UNKNOWN)?, "0")? else {
                    return Ok(None);
                };
                let v = value.unwrap_or(Value::Undefined);
                if let Value::Object(f) = v {
                    c.prototype = Some(f);
                    c.phase = 9
                } else {
                    return append(c, v);
                }
            }
            9 => return append(c, Value::Object(c.prototype.ok_or(UNKNOWN)?)),
            10 => {
                let Some(value) = c.descriptor_field(h, "lastIndex")? else {
                    return Ok(None);
                };
                let v = value.unwrap_or(Value::Undefined);
                if let Value::Object(f) = v {
                    c.prototype = Some(f);
                    c.phase = 11
                } else {
                    return advance(c, input, v);
                }
            }
            11 => return advance(c, input, Value::Object(c.prototype.ok_or(UNKNOWN)?)),
            _ => return Err(UNKNOWN),
        }
    }
}

fn flags_step(c: &mut Invocation<'_>, flags: Slot) -> Step {
    let Some(value) = c.string_step(flags)? else {
        return Ok(None);
    };
    c.prototype = None;
    let s = c.string_units(value).ok_or(UNKNOWN)?;
    if !s.contains(&103) {
        c.phase = 5;
        return Ok(None);
    }
    c.length = u64::from(s.contains(&117) || s.contains(&118));
    c.output = Some(c.heap.array()?);
    set_index(c, 0.0)
}

fn append(c: &mut Invocation<'_>, v: Slot) -> Step {
    let Some(part) = c.string_step(v)? else {
        return Ok(None);
    };
    c.prototype = None;
    if !array_result::define(c, c.output.ok_or(UNKNOWN)?, c.cursor as u64, part, false)? {
        return Err(TYPE);
    }
    c.cursor += 1;
    c.phase = if c.string_length(part) == Some(0) {
        10
    } else {
        5
    };
    Ok(None)
}

fn advance(c: &mut Invocation<'_>, input: Slot, value: Slot) -> Step {
    let Some(n) = c.number_step(value)? else {
        return Ok(None);
    };
    c.prototype = None;
    let index = (n as u64).min(9_007_199_254_740_991);
    let units = c.string_units(input).ok_or(UNKNOWN)?;
    let pair = c.length != 0
        && index < units.len() as u64
        && matches!(
            units.get(index as usize..),
            Some([0xd800..=0xdbff, 0xdc00..=0xdfff, ..])
        );
    set_index(c, (index + 1 + u64::from(pair)) as f64)
}

// RegExp.prototype[@@search] restores lastIndex only on normal completion
// of RegExpExec. An abrupt completion leaves all observable writes intact.
pub(in crate::library) fn search(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    if c.saved.is_none() {
        let Some(s) = c.string_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(s);
    }
    loop {
        match c.phase {
            0 => {
                let Some(v) = c.descriptor_field(h, "lastIndex")? else {
                    return Ok(None);
                };
                let prior = v.unwrap_or(Value::Undefined);
                let zero = Value::Number(0.0);
                // Keep the common numeric case allocation-free, including -0 and NaN.
                if let Value::Number(n) = prior {
                    c.length = n.to_bits();
                } else {
                    let tmp = c.heap.object()?;
                    field(c, tmp, "prior", prior)?;
                    c.output = Some(tmp);
                }
                c.phase = 2;
                if !c.same(prior, zero) {
                    c.phase = 1;
                    c.write_named("lastIndex", zero)?;
                    return Ok(None);
                }
            }
            1 => {
                c.discard_setter_result();
                c.phase = 2;
            }
            2 => {
                let Some(exec) = c.descriptor_field(h, "exec")? else {
                    return Ok(None);
                };
                if let Some(Value::Object(f)) = exec
                    && c.heap.is_callable(f)?
                {
                    c.phase = 3;
                    c.call_one(f, c.receiver, c.saved.ok_or(UNKNOWN)?);
                    return Ok(None);
                }
                c.prototype = None;
                c.phase = 4;
            }
            3 | 4 => {
                let result = if c.phase == 3 {
                    c.callback_result()?
                } else {
                    let Some(v) = call(c, Method::RegExpExec, first)? else {
                        return Ok(None);
                    };
                    v
                };
                c.prototype = match result {
                    Value::Null => None,
                    Value::Object(obj) => Some(obj),
                    _ => return Err(TYPE),
                };
                c.saved = Some(if let Some(tmp) = c.output.take() {
                    c.heap
                        .own(tmp, &b"prior".map(u16::from))?
                        .ok_or(UNKNOWN)?
                        .value
                } else {
                    Value::Number(f64::from_bits(c.length))
                });
                c.phase = 5;
            }
            5 => {
                let Some(now) = c.descriptor_field(h, "lastIndex")? else {
                    return Ok(None);
                };
                let prior = c.saved.ok_or(UNKNOWN)?;
                c.phase = 7;
                if !c.same(now.unwrap_or(Value::Undefined), prior) {
                    c.phase = 6;
                    c.write_named("lastIndex", prior)?;
                    return Ok(None);
                }
            }
            6 => {
                c.discard_setter_result();
                c.phase = 7;
            }
            7 => {
                let Some(result) = c.prototype else {
                    return Ok(Some(Value::Number(-1.0)));
                };
                return Ok(c
                    .descriptor_field(result, "index")?
                    .map(|v| v.unwrap_or(Value::Undefined)));
            }
            _ => return Err(UNKNOWN),
        }
    }
}
