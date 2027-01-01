//! Time-only operations never consult the host clock.
use super::*;
use ruvex_calendar::{PlainTime as Clock, duration::Duration as Span};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);
pub(super) fn make(c: &mut Invocation<'_>, t: Clock) -> Step {
    let proto = standard::plain_time_prototype(c.heap)?;
    Ok(Some(Value::Object(c.heap.plain_time_object(proto, t)?)))
}
pub(super) fn input(
    c: &mut Invocation<'_>,
    v: Slot,
    base: Option<Clock>,
    options: bool,
) -> Result<Option<Clock>, Failure> {
    let existing = if let Value::Object(h) = v {
        c.heap.plain_time(h)?.or(c
            .heap
            .plain_date_time(h)?
            .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
            .map(|dt| dt.time()))
    } else {
        if base.is_some() {
            return Err(TYPE);
        }
        let s = c.string_units(v).ok_or(TYPE)?;
        #[cfg(feature = "temporal-provider")]
        let parsed = match c.temporal_provider {
            Some(p) => p.time(s).and_then(Clock::new),
            None => Clock::parse_iso(s),
        };
        #[cfg(not(feature = "temporal-provider"))]
        let parsed = Clock::parse_iso(s);
        Some(parsed.ok_or(RANGE)?)
    };
    if let Some(time) = existing {
        if base.is_some() {
            return Err(TYPE);
        }
        if options && plain::overflow(c)?.is_none() {
            return Ok(None);
        }
        return Ok(Some(time));
    }
    let Value::Object(h) = v else {
        return Err(TYPE);
    };
    if c.saved.is_none() {
        if base.is_some()
            && (c.heap.year_month(h)?.is_some()
                || c.heap.month_day(h)?.is_some()
                || c.heap.plain_date(h)?.is_some())
        {
            return Err(TYPE);
        }
        scratch::begin(c, h)?;
        c.cursor = if base.is_some() { 0 } else { 2 };
    }
    // Read in observable order, then reorder into descending units.
    let names = [
        "calendar",
        "timeZone",
        "hour",
        "microsecond",
        "millisecond",
        "minute",
        "nanosecond",
        "second",
        "overflow",
    ];
    while c.cursor < if options { 9 } else { 8 } {
        let i = c.cursor;
        if i == 8 && c.length == 0 {
            return Err(TYPE);
        }
        if c.phase == 0 {
            let target = if i == 8 {
                match c.argument(1)? {
                    Value::Object(o) => Some(o),
                    Value::Undefined => None,
                    _ => return Err(TYPE),
                }
            } else {
                Some(h)
            };
            let value = if let Some(obj) = target {
                let Some(field) = c.descriptor_field(obj, names[i])? else {
                    return Ok(None);
                };
                field.unwrap_or(Value::Undefined)
            } else {
                Value::Undefined
            };
            scratch::save(c, 1, value)?;
            c.phase = 1;
        }
        let field = scratch::slot(c, 1)?;
        if i < 2 {
            if field != Value::Undefined {
                return Err(TYPE);
            }
        } else if i == 8 {
            if field != Value::Undefined {
                let Some(text) = c.string_step(field)? else {
                    return Ok(None);
                };
                let key = c.string_units(text).ok_or(TYPE)?;
                if matches_text(key, "reject") {
                    c.length = 2
                } else if !matches_text(key, "constrain") {
                    return Err(RANGE);
                }
            }
        } else {
            let value = if field == Value::Undefined {
                field
            } else {
                let Some(n) = c.number_step(field)? else {
                    return Ok(None);
                };
                if !n.is_finite() {
                    return Err(RANGE);
                }
                c.length = 1;
                Value::Number(n)
            };
            scratch::save(c, i as u8, value)?;
        }
        c.cursor += 1;
        c.phase = 0;
    }
    if c.length == 0 {
        return Err(TYPE);
    }
    let mut fields = base.map_or([0; 6], Clock::fields);
    for (i, index) in [0, 4, 3, 1, 5, 2].into_iter().enumerate() {
        if let Value::Number(n) = scratch::slot(c, i as u8 + 2)? {
            fields[index] = if c.length == 2 {
                n as i64
            } else {
                (n as i64).clamp(0, Clock::LIMIT[index] - 1)
            };
        }
    }
    Clock::new(fields).map(Some).ok_or(RANGE)
}
fn first(c: &mut Invocation<'_>, arg: Slot) -> Result<Option<Clock>, Failure> {
    if let Some(h) = c.output {
        return c.heap.plain_time(h).map_err(Into::into);
    }
    let Some(t) = input(c, arg, None, false)? else {
        return Ok(None);
    };
    let Some(Value::Object(h)) = make(c, t)? else {
        return Err(TYPE);
    };
    c.output = Some(h);
    c.saved = None;
    c.phase = 0;
    c.length = 0;
    c.cursor = 0;
    Ok(Some(t))
}
fn construct(c: &mut Invocation<'_>) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        scratch::begin(c, c.callee)?
    }
    while c.cursor < 6 {
        let v = c.argument(c.cursor as u32)?;
        let n = if v == Value::Undefined {
            0.
        } else {
            let Some(n) = c.number_step(v)? else {
                return Ok(None);
            };
            if !n.is_finite() {
                return Err(RANGE);
            }
            n
        };
        scratch::save(c, c.cursor as u8 + 1, Value::Number(n))?;
        c.cursor += 1;
    }
    let mut fields = [0; 6];
    for (i, x) in fields.iter_mut().enumerate() {
        let Value::Number(n) = scratch::slot(c, i as u8 + 1)? else {
            return Err(TYPE);
        };
        *x = n as i64;
    }
    make(c, Clock::new(fields).ok_or(RANGE)?)
}
pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    match method {
        PlainTime => return construct(c),
        ClockFrom => {
            let Some(t) = input(c, arg, None, true)? else {
                return Ok(None);
            };
            return make(c, t);
        }
        ClockCompare => {
            let Some(a) = first(c, arg)? else {
                return Ok(None);
            };
            let Some(b) = input(c, c.argument(1)?, None, false)? else {
                return Ok(None);
            };
            return Ok(Some(Value::Number(a.cmp(&b) as i8 as f64)));
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let t = c.heap.plain_time(h)?.ok_or(TYPE)?;
    let index = match method {
        ClockHour => 0,
        ClockMinute => 1,
        ClockSecond => 2,
        ClockMillisecond => 3,
        ClockMicrosecond => 4,
        ClockNanosecond => 5,
        ClockValueOf => return Err(TYPE),
        ClockEquals => return Ok(input(c, arg, None, false)?.map(|v| Value::Boolean(t == v))),
        ClockWith => {
            let Some(time) = input(c, arg, Some(t), true)? else {
                return Ok(None);
            };
            return make(c, time);
        }
        ClockRound => {
            let Some((unit, inc, mode)) = round_options(c, arg)? else {
                return Ok(None);
            };
            let index = span::unit(c.string_units(unit).ok_or(TYPE)?)?
                .checked_sub(4)
                .ok_or(RANGE)?;
            let max = Clock::LIMIT[index] as u64;
            if inc == 0 || inc >= max || !max.is_multiple_of(inc) {
                return Err(RANGE);
            }
            let step = Clock::SCALE[index] as u64 * inc;
            let rounded = Time::from_nanoseconds(t.nanos().into())
                .and_then(|v| v.round(step, mode))
                .ok_or(RANGE)?;
            return make(c, Clock::wrapping(rounded.nanoseconds()));
        }
        ClockAdd | ClockSubtract => {
            let Some(d) = duration(c, arg)? else {
                return Ok(None);
            };
            let mut fields = *d.fields();
            fields[..4].fill(0);
            let ns = Span::new(fields).and_then(|v| v.time_ns()).ok_or(RANGE)?;
            return make(
                c,
                Clock::wrapping(i128::from(t.nanos()) + if method == ClockAdd { ns } else { -ns }),
            );
        }
        ClockToJSON | ClockToString | ClockToLocaleString => {
            if method == ClockToString {
                return format_options(c, IsoTarget::Clock(t), arg);
            }
            if method == ClockToLocaleString
                && let Some(cycle) = HourCycle::requested(c)?
            {
                return plain::text(c, format_args!("{}", cycle.display(t)));
            }
            return plain::text(c, format_args!("{t}"));
        }
        ClockUntil | ClockSince => {
            let Some(other) = first(c, arg)? else {
                return Ok(None);
            };
            if c.saved.is_none() {
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 9.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?
                }
            }
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 { 4 } else { largest };
            if largest < 4 || largest > smallest {
                return Err(RANGE);
            }
            let limit = Clock::LIMIT[smallest - 4] as usize;
            if inc >= limit || !limit.is_multiple_of(inc) {
                return Err(RANGE);
            }
            let step = i128::from(Clock::SCALE[smallest - 4]) * inc as i128;
            let delta =
                i128::from(other.nanos() - t.nanos()) * if method == ClockSince { -1 } else { 1 };
            return span::make(
                c,
                Span::elapsed(delta, largest, step, MODES[mode].1).ok_or(RANGE)?,
            );
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(t.fields()[index] as f64)))
}
