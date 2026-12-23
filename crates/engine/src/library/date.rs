//! Date uses epoch milliseconds and the host's explicitly supplied clock.
use super::*;
use ruvex_calendar::{clip, compose, fields, parse_iso};
use ruvex_heap::{Handle, PayloadKey};

fn now(c: &Invocation<'_>) -> Result<f64, Failure> {
    let read = c
        .wall_clock
        .ok_or(Failure::Unsupported(Feature::HostBinding))?;
    Ok(clip(read() as f64))
}
fn number(n: f64) -> Step {
    Ok(Some(Value::Number(n)))
}
fn finish(c: &mut Invocation<'_>, ms: f64) -> Step {
    let Some(d) = c.heap.own(c.callee, &b"prototype".map(u16::from))? else {
        return Err(TYPE);
    };
    let Value::Object(proto) = d.value else {
        return Err(TYPE);
    };
    Ok(Some(Value::Object(c.heap.date_object(proto, ms)?)))
}
fn parts(
    c: &mut Invocation<'_>,
    first: usize,
    count: usize,
    mut values: [f64; 7],
    short_year: bool,
) -> Result<Option<f64>, Failure> {
    if c.saved.is_none() {
        scratch::begin(c, c.callee)?;
    }
    let n = (c.count as usize).clamp(1, count);
    if c.cursor < n {
        let Some(v) = c.number_step(c.argument(c.cursor as u32)?)? else {
            return Ok(None);
        };
        scratch::save(c, c.cursor as u8 + 1, Value::Number(v))?;
        c.cursor += 1;
        if c.cursor < n {
            return Ok(None);
        }
    }
    for i in 0..n {
        let Value::Number(v) = scratch::slot(c, i as u8 + 1)? else {
            return Err(StorageError::Kind.into());
        };
        values[first + i] = v;
    }
    Ok(Some(compose(values, short_year)))
}
fn update(c: &mut Invocation<'_>, h: Handle, t: f64) -> Step {
    c.heap.set_date_value(h, t)?;
    number(t)
}
pub(super) fn invoke_date(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    if method == DateToJSON {
        return json(c);
    }
    if method == DatePrimitive {
        return primitive(c, arg);
    }
    let method = match method {
        DateLocale => DateToString,
        DateLocaleDate => DateToDateString,
        DateLocaleTime => DateToTimeString,
        m => m,
    };
    match method {
        DateNow => return number(now(c)?),
        DateParse => {
            let Some(text) = c.string_step(arg)? else {
                return Ok(None);
            };
            return number(parse_iso(c.string_units(text).ok_or(TYPE)?));
        }
        Date if !c.construct => return format_date(c, now(c)?, DateToString),
        Date if c.count == 0 => return finish(c, now(c)?),
        Date if c.count == 1 => {
            if let Value::Object(h) = arg
                && let Some(t) = c.heap.date_value(h)?
            {
                return finish(c, t);
            }
            let Some(v) = c.default_primitive_step(arg)? else {
                return Ok(None);
            };
            let t = if let Some(units) = c.string_units(v) {
                parse_iso(units)
            } else {
                clip(c.number(v)?)
            };
            return finish(c, t);
        }
        Date | DateUTC => {
            let Some(t) = parts(c, 0, 7, [0., 0., 1., 0., 0., 0., 0.], true)? else {
                return Ok(None);
            };
            return if method == Date {
                finish(c, t)
            } else {
                number(t)
            };
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let date = c.heap.date_value(h)?.ok_or(TYPE)?;
    match method {
        DateGetTime | DateValueOf => return number(date),
        DateSetTime => {
            let Some(v) = c.number_step(arg)? else {
                return Ok(None);
            };
            return update(c, h, clip(v));
        }
        DateToISOString | DateToString | DateToDateString | DateToTimeString | DateToUTCString => {
            return format_date(c, date, method);
        }
        DateGetTimezoneOffset => return number(if date.is_nan() { date } else { 0. }),
        _ => {}
    }
    let (i, count) = match method {
        DateGetFullYear | DateGetYear => (0, 0),
        DateSetYear => (0, 1),
        DateSetFullYear => (0, 3),
        DateGetUTCFullYear => (0, 0),
        DateSetUTCFullYear => (0, 3),
        DateGetMonth => (1, 0),
        DateSetMonth => (1, 2),
        DateGetUTCMonth => (1, 0),
        DateSetUTCMonth => (1, 2),
        DateGetDate => (2, 0),
        DateSetDate => (2, 1),
        DateGetUTCDate => (2, 0),
        DateSetUTCDate => (2, 1),
        DateGetHours => (3, 0),
        DateSetHours => (3, 4),
        DateGetUTCHours => (3, 0),
        DateSetUTCHours => (3, 4),
        DateGetMinutes => (4, 0),
        DateSetMinutes => (4, 3),
        DateGetUTCMinutes => (4, 0),
        DateSetUTCMinutes => (4, 3),
        DateGetSeconds => (5, 0),
        DateSetSeconds => (5, 2),
        DateGetUTCSeconds => (5, 0),
        DateSetUTCSeconds => (5, 2),
        DateGetMilliseconds => (6, 0),
        DateSetMilliseconds => (6, 1),
        DateGetUTCMilliseconds => (6, 0),
        DateSetUTCMilliseconds => (6, 1),
        DateGetDay => (7, 0),
        DateGetUTCDay => (7, 0),
        _ => return Err(UNKNOWN),
    };
    if count == 0 {
        return number(if date.is_nan() {
            date
        } else {
            let field = fields(date as i64).ok_or(TYPE)?[i];
            f64::from(if method == DateGetYear {
                field - 1900
            } else {
                field
            })
        });
    }
    // Preserve the original date if argument coercion mutates this receiver.
    if c.saved.is_none() {
        c.length = date.to_bits()
    }
    let original = f64::from_bits(c.length);
    let f = fields(if original.is_nan() {
        0
    } else {
        original as i64
    })
    .ok_or(TYPE)?;
    let Some(t) = parts(
        c,
        i,
        count,
        core::array::from_fn(|j| f64::from(f[j])),
        method == DateSetYear,
    )?
    else {
        return Ok(None);
    };
    if original.is_nan() && i != 0 {
        return number(f64::NAN);
    }
    update(c, h, t)
}
fn format_date(c: &mut Invocation<'_>, t: f64, method: Method) -> Step {
    use Method::*;
    use core::fmt::Write;
    let mut text = alloc::string::String::new();
    text.try_reserve(96).map_err(|_| StorageError::Allocation)?;
    if t.is_nan() {
        if method == DateToISOString {
            return Err(Failure::Thrown(Exception::RangeError));
        }
        text.push_str("Invalid Date");
    } else {
        let [y, mo, d, h, m, s, ms, wd] = fields(t as i64).ok_or(TYPE)?;
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][wd as usize];
        let month = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][mo as usize];
        if method == DateToISOString {
            if (0..=9999).contains(&y) {
                write!(text, "{y:04}")
            } else {
                write!(text, "{y:+07}")
            }
            .map_err(|_| TYPE)?;
            write!(text, "-{:02}-{d:02}T{h:02}:{m:02}:{s:02}.{ms:03}Z", mo + 1)
                .map_err(|_| TYPE)?;
        } else {
            if method != DateToTimeString {
                if method == DateToUTCString {
                    write!(text, "{day}, {d:02} {month} ")
                } else {
                    write!(text, "{day} {month} {d:02} ")
                }
                .map_err(|_| TYPE)?;
                if y < 0 {
                    text.push('-')
                }
                write!(text, "{:04}", y.abs()).map_err(|_| TYPE)?;
            }
            if method != DateToDateString {
                if !text.is_empty() {
                    text.push(' ')
                }
                write!(text, "{h:02}:{m:02}:{s:02} GMT").map_err(|_| TYPE)?;
                if method != DateToUTCString {
                    text.push_str("+0000 (UTC)")
                }
            }
        }
    }
    let mut units = c.heap.buffer(text.len())?;
    units.extend(text.encode_utf16());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}

fn primitive(c: &mut Invocation<'_>, hint: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let key = c.string_units(hint).ok_or(TYPE)?;
    let string_first = if key == b"string".map(u16::from) || key == b"default".map(u16::from) {
        true
    } else if key == b"number".map(u16::from) {
        false
    } else {
        return Err(TYPE);
    };
    loop {
        if c.phase == 1 {
            let result = c.callback_result()?;
            if !matches!(result, Value::Object(_)) {
                return Ok(Some(result));
            }
            c.phase = 0;
        }
        if c.cursor == 2 {
            return Err(TYPE);
        }
        let name: &[u16] = if (c.cursor == 0) == string_first {
            &b"toString".map(u16::from)
        } else {
            &b"valueOf".map(u16::from)
        };
        let Some(method) = c.property_field(h, name)? else {
            return Ok(None);
        };
        c.cursor += 1;
        if let Some(Value::Object(f)) = method
            && c.heap.is_callable(f)?
        {
            c.phase = 1;
            c.call_zero(f, c.receiver);
            return Ok(None);
        }
    }
}
fn json(c: &mut Invocation<'_>) -> Step {
    let h = if let Some(h) = c.output {
        h
    } else {
        let h = match c.receiver {
            Value::Null | Value::Undefined => return Err(TYPE),
            Value::Object(h) => h,
            v => {
                let Some(Value::Object(h)) = wrappers::wrap(c, v)? else {
                    return Err(TYPE);
                };
                h
            }
        };
        c.output = Some(h);
        h
    };
    if c.phase == 0 {
        let Some(p) = c.primitive_step(Value::Object(h), false)? else {
            return Ok(None);
        };
        if matches!(p,Value::Number(v) if !v.is_finite()) {
            return Ok(Some(Value::Null));
        }
        c.phase = 1;
    }
    if c.phase == 1 {
        let Some(method) = c.property_field(h, &b"toISOString".map(u16::from))? else {
            return Ok(None);
        };
        let Some(Value::Object(f)) = method else {
            return Err(TYPE);
        };
        if !c.heap.is_callable(f)? {
            return Err(TYPE);
        }
        c.phase = 2;
        c.call_zero(f, Value::Object(h));
        return Ok(None);
    }
    Ok(Some(c.callback_result()?))
}
