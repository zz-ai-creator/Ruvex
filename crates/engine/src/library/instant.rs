//! Exact epoch conversion at the Temporal boundary.
use super::*;
use ruvex_calendar::Instant as Time;
use ruvex_heap::PayloadKey;
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

fn create(c: &mut Invocation<'_>, time: Time) -> Step {
    let proto = standard::instant_prototype(c.heap)?;
    Ok(Some(Value::Object(c.heap.instant_object(proto, time)?)))
}
fn milliseconds(n: f64) -> Result<Time, Failure> {
    if n as i64 as f64 != n {
        return Err(RANGE);
    }
    Time::from_milliseconds(n as i64).ok_or(RANGE)
}
fn as_bigint(c: &mut Invocation<'_>, t: Time) -> Step {
    let n = t.nanoseconds();
    let mut magnitude = n.unsigned_abs();
    let words = if magnitude == 0 {
        PayloadKey::Empty
    } else {
        let mut words = alloc::vec::Vec::new();
        words
            .try_reserve_exact(3)
            .map_err(|_| StorageError::Allocation)?;
        while magnitude != 0 {
            words.push(magnitude as u32);
            magnitude >>= 32;
        }
        PayloadKey::Dynamic(c.heap.insert_integer(words)?)
    };
    Ok(Some(Value::BigInt {
        negative: n < 0,
        words,
    }))
}
fn convert(c: &mut Invocation<'_>, arg: Slot) -> Result<Option<Time>, Failure> {
    let text = match arg {
        Value::Object(h) => {
            if let Some(t) = c.heap.instant_value(h)? {
                return Ok(Some(t));
            }
            let Some(v) = c.primitive_step(arg, true)? else {
                return Ok(None);
            };
            v
        }
        v => v,
    };
    let units = c.string_units(text).ok_or(TYPE)?;
    Ok(Some(Time::parse_iso(units).ok_or(RANGE)?))
}
pub(super) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    match method {
        Instant if !c.construct => return Err(TYPE),
        Instant | InstantNs => {
            let Some(p) = c.primitive_step(arg, false)? else {
                return Ok(None);
            };
            if matches!(p, Value::Number(_)) {
                return Err(TYPE);
            }
            let Some(v) = c.bigint_step(p, None)? else {
                return Ok(None);
            };
            let (negative, words) = c.bigint_parts(&v).ok_or(TYPE)?;
            if words.len() > 3 {
                return Err(RANGE);
            }
            let n = words
                .iter()
                .rev()
                .fold(0i128, |n, w| (n << 32) | i128::from(*w));
            return create(
                c,
                Time::from_nanoseconds(if negative { -n } else { n }).ok_or(RANGE)?,
            );
        }
        InstantMs => {
            let Some(v) = c.number_step(arg)? else {
                return Ok(None);
            };
            return create(c, milliseconds(v)?);
        }
        InstantFrom => {
            let Some(time) = convert(c, arg)? else {
                return Ok(None);
            };
            return create(c, time);
        }
        InstantCompare => {
            if c.saved.is_none() {
                let Some(time) = convert(c, arg)? else {
                    return Ok(None);
                };
                c.saved = create(c, time)?;
            }
            let Some(Value::Object(h)) = c.saved else {
                return Err(StorageError::Kind.into());
            };
            let a = c.heap.instant_value(h)?.ok_or(TYPE)?;
            let Some(b) = convert(c, c.argument(1)?)? else {
                return Ok(None);
            };
            return Ok(Some(Value::Number(a.cmp(&b) as i8 as f64)));
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    if method == DateInstant {
        let t = milliseconds(c.heap.date_value(h)?.ok_or(TYPE)?)?;
        return create(c, t);
    }
    let t = c.heap.instant_value(h)?.ok_or(TYPE)?;
    match method {
        InstantGetMs => Ok(Some(Value::Number(t.milliseconds() as f64))),
        InstantGetNs => as_bigint(c, t),
        InstantEquals => {
            let Some(other) = convert(c, arg)? else {
                return Ok(None);
            };
            Ok(Some(Value::Boolean(t == other)))
        }
        InstantRound => round(c, t, arg),
        InstantValue => Err(TYPE),
        InstantString | InstantJSON => {
            if method == InstantString && !matches!(arg, Value::Undefined) {
                return Err(if matches!(arg, Value::Object(_)) {
                    UNKNOWN
                } else {
                    TYPE
                });
            }
            use core::fmt::Write;
            let mut s = alloc::string::String::new();
            s.try_reserve_exact(40)
                .map_err(|_| StorageError::Allocation)?;
            write!(s, "{t}").map_err(|_| StorageError::Kind)?;
            let mut u = c.heap.buffer(s.len())?;
            u.extend(s.encode_utf16());
            Ok(Some(Value::String(PayloadKey::Dynamic(c.heap.insert(u)?))))
        }
        _ => Err(UNKNOWN),
    }
}

fn matches_text(s: &[u16], name: &str) -> bool {
    s.iter().copied().eq(name.encode_utf16())
}
fn rounded(
    c: &mut Invocation<'_>,
    t: Time,
    key: Slot,
    increment: u64,
    mode: ruvex_calendar::Rounding,
) -> Step {
    let unit = c.string_units(key).ok_or(TYPE)?;
    let unit = unit.strip_suffix(&[115]).unwrap_or(unit);
    let scale = [
        ("hour", 3600000000000u64),
        ("minute", 60000000000),
        ("second", 1000000000),
        ("millisecond", 1000000),
        ("microsecond", 1000),
        ("nanosecond", 1),
    ]
    .into_iter()
    .find(|(name, _)| matches_text(unit, name))
    .ok_or(RANGE)?
    .1;
    let step = scale.checked_mul(increment).ok_or(RANGE)?;
    if step == 0 || 86400000000000u64 % step != 0 {
        return Err(RANGE);
    }
    create(c, t.round(step, mode).ok_or(RANGE)?)
}
fn round(c: &mut Invocation<'_>, t: Time, arg: Slot) -> Step {
    use ruvex_calendar::Rounding::*;
    const MODES: [(&str, ruvex_calendar::Rounding); 9] = [
        ("halfExpand", HalfExpand),
        ("ceil", Ceil),
        ("floor", Floor),
        ("expand", Expand),
        ("trunc", Trunc),
        ("halfCeil", HalfCeil),
        ("halfFloor", HalfFloor),
        ("halfTrunc", HalfTrunc),
        ("halfEven", HalfEven),
    ];
    if matches!(arg, Value::String(_)) {
        return rounded(c, t, arg, 1, HalfExpand);
    }
    let Value::Object(options) = arg else {
        return Err(TYPE);
    };
    // Keep the getter result rooted while ToNumber or ToString calls guest code.
    loop {
        let field = match c.phase {
            0 => "roundingIncrement",
            1 => "roundingMode",
            2 => "smallestUnit",
            _ => return Err(StorageError::Kind.into()),
        };
        if c.saved.is_none() {
            let Some(v) = c.descriptor_field(options, field)? else {
                return Ok(None);
            };
            c.saved = Some(v.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(StorageError::Kind)?;
        match c.phase {
            0 => {
                c.length = if v == Value::Undefined {
                    1
                } else {
                    let Some(n) = c.number_step(v)? else {
                        return Ok(None);
                    };
                    let inc = n as u64;
                    if !(1..=1_000_000_000).contains(&inc) {
                        return Err(RANGE);
                    }
                    inc
                };
            }
            1 => {
                c.cursor = if v == Value::Undefined {
                    0
                } else {
                    let Some(s) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    let text = c.string_units(s).ok_or(TYPE)?;
                    MODES
                        .iter()
                        .position(|(name, _)| matches_text(text, name))
                        .ok_or(RANGE)?
                };
            }
            _ => {
                if v == Value::Undefined {
                    return Err(RANGE);
                }
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                return rounded(c, t, s, c.length, MODES[c.cursor].1);
            }
        }
        c.saved = None;
        c.phase += 1;
    }
}
