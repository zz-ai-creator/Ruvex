//! Duration slots are traced separately from the observable property table.
use super::*;
use ruvex_calendar::duration::{Duration as Span, UNITS};
use ruvex_heap::Handle;

pub(super) fn make(c: &mut Invocation<'_>, d: Span) -> Step {
    // Each public duration field has Number precision, including later operations.
    let d = Span::new(d.fields().map(|v| v as f64 as i128)).ok_or(RANGE)?;
    let parent = standard::duration_prototype(c.heap)?;
    let mut data = c.heap.buffer(80)?;
    for &x in d.fields() {
        for i in 0..8 {
            data.push((x >> (16 * i)) as u16);
        }
    }
    let record = c.heap.insert(data)?;
    Ok(Some(Value::Object(c.heap.duration_object(parent, record)?)))
}

pub(in crate::library) fn read(c: &Invocation<'_>, h: Handle) -> Result<Option<Span>, Failure> {
    let Some(key) = c.heap.duration_record(h)? else {
        return Ok(None);
    };
    let data = c.heap.get(key).ok_or(StorageError::Kind)?;
    if data.len() != 80 {
        return Err(StorageError::Kind.into());
    }
    let mut fields = [0; 10];
    for (out, words) in fields.iter_mut().zip(data.chunks_exact(8)) {
        *out = words
            .iter()
            .rev()
            .fold(0i128, |v, &w| (v << 16) | i128::from(w));
    }
    Ok(Some(Span::new(fields).ok_or(StorageError::Kind)?))
}

pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    if method == Duration {
        if !c.construct {
            return Err(TYPE);
        }
        if c.saved.is_none() {
            scratch::begin(c, c.callee)?;
        }
        while c.cursor < 10 {
            let v = c.argument(c.cursor as u32)?;
            let n = if v == Value::Undefined {
                0.
            } else {
                let Some(n) = c.number_step(v)? else {
                    return Ok(None);
                };
                if n as i128 as f64 != n {
                    return Err(RANGE);
                }
                n
            };
            scratch::save(c, c.cursor as u8 + 1, Value::Number(n))?;
            c.cursor += 1;
        }
        let mut fields = [0; 10];
        for (i, x) in fields.iter_mut().enumerate() {
            let Value::Number(n) = scratch::slot(c, i as u8 + 1)? else {
                return Err(StorageError::Kind.into());
            };
            *x = n as i128;
        }
        return make(c, Span::new(fields).ok_or(RANGE)?);
    }
    if method == DurationCompare {
        if c.output.is_none() {
            let Some(first) = duration(c, arg)? else {
                return Ok(None);
            };
            let Some(Value::Object(h)) = make(c, first)? else {
                return Err(TYPE);
            };
            c.output = Some(h);
            c.saved = None;
            c.cursor = 0;
            c.length = 0;
            c.phase = 0;
        }
        if c.phase < 2 {
            let Some(second) = duration(c, c.argument(1)?)? else {
                return Ok(None);
            };
            let Some(Value::Object(obj)) = make(c, second)? else {
                return Err(TYPE);
            };
            scratch::begin(c, obj)?;
            c.phase = 2;
        }
        let Value::Object(obj) = scratch::slot(c, 0)? else {
            return Err(TYPE);
        };
        let second = read(c, obj)?.ok_or(TYPE)?;
        let first = read(c, c.output.ok_or(TYPE)?)?.ok_or(TYPE)?;
        let mut anchor = None;
        let opts = c.argument(2)?;
        if opts != Value::Undefined {
            let Value::Object(h) = opts else {
                return Err(TYPE);
            };
            if c.phase == 2 {
                let Some(relative) = c.descriptor_field(h, "relativeTo")? else {
                    return Ok(None);
                };
                scratch::save(c, 6, relative.unwrap_or(Value::Undefined))?;
                c.phase = 3;
            }
            let value = scratch::slot(c, 6)?;
            if value != Value::Undefined {
                let Some(v) = prepare_relative(c, value)? else {
                    return Ok(None);
                };
                anchor = Some(relative_date(c, v)?)
            }
        }
        let order = if first == second {
            0.
        } else if first.fields()[..4]
            .iter()
            .chain(&second.fields()[..4])
            .all(|&v| v == 0)
        {
            fixed(first)?.cmp(&fixed(second)?) as i8 as f64
        } else if let Some(a) = anchor {
            a.elapsed(c, first)?.cmp(&a.elapsed(c, second)?) as i8 as f64
        } else {
            fixed(first)?.cmp(&fixed(second)?) as i8 as f64
        };
        return Ok(Some(Value::Number(order)));
    }
    if method == DurationFrom {
        let Some(d) = duration(c, arg)? else {
            return Ok(None);
        };
        return make(c, d);
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let d = read(c, h)?.ok_or(TYPE)?;
    let fields = *d.fields();
    let sign = fields.iter().find(|&&v| v != 0).map_or(0, |v| v.signum());
    match method {
        DurationRound | DurationTotal => measure(c, d, arg, method == DurationTotal),
        DurationWith => {
            let Value::Object(other) = arg else {
                return Err(TYPE);
            };
            let Some(d) = bag(c, other, fields)? else {
                return Ok(None);
            };
            make(c, d)
        }
        DurationAdd | DurationSubtract => {
            let Some(other) = duration(c, arg)? else {
                return Ok(None);
            };
            let largest = fields
                .iter()
                .zip(other.fields())
                .position(|(&a, &b)| a != 0 || b != 0)
                .unwrap_or(9);
            let ns = fixed(d)?
                + if method == DurationAdd {
                    fixed(other)?
                } else {
                    -fixed(other)?
                };
            let mut result = *Span::elapsed(ns, largest.max(4), 1, ruvex_calendar::Rounding::Trunc)
                .ok_or(RANGE)?
                .fields();
            if largest == 3 {
                result[3] = result[4] / 24;
                result[4] %= 24;
            }
            make(c, Span::new(result).ok_or(RANGE)?)
        }
        DurationBlank => Ok(Some(Value::Boolean(sign == 0))),
        DurationSign => Ok(Some(Value::Number(sign as f64))),
        DurationNegated | DurationAbs => make(
            c,
            Span::new(fields.map(|x| if method == DurationAbs { x.abs() } else { -x }))
                .ok_or(RANGE)?,
        ),
        DurationValue => Err(TYPE),
        DurationLocale | DurationJSON => format(c, d, None, ruvex_calendar::Rounding::Trunc),
        DurationString => format_options(c, IsoTarget::Span(&d), arg),
        _ => {
            let i = [
                DurationYears,
                DurationMonths,
                DurationWeeks,
                DurationDays,
                DurationHours,
                DurationMinutes,
                DurationSeconds,
                DurationMilliseconds,
                DurationMicroseconds,
                DurationNanoseconds,
            ]
            .iter()
            .position(|&m| m == method)
            .ok_or(TYPE)?;
            Ok(Some(Value::Number(fields[i] as f64)))
        }
    }
}

fn fixed(d: Span) -> Result<i128, Failure> {
    let mut fields = *d.fields();
    let days = fields[3];
    fields[3] = 0;
    Ok(days * 86400000000000 + Span::new(fields).ok_or(RANGE)?.time_ns().ok_or(RANGE)?)
}

pub(super) fn unit(s: &[u16]) -> Result<usize, Failure> {
    UNITS
        .iter()
        .position(|name| matches_text(s, name) || matches_text(s, &name[..name.len() - 1]))
        .ok_or(RANGE)
}

pub(super) fn difference_options(c: &mut Invocation<'_>) -> Result<Option<[usize; 4]>, Failure> {
    let opts = c.argument(1)?;
    if opts != Value::Undefined {
        let Value::Object(h) = opts else {
            return Err(TYPE);
        };
        while c.cursor < 4 {
            if c.phase == 0 {
                let key = [
                    "largestUnit",
                    "roundingIncrement",
                    "roundingMode",
                    "smallestUnit",
                ][c.cursor];
                let Some(v) = c.descriptor_field(h, key)? else {
                    return Ok(None);
                };
                scratch::save(c, 6, v.unwrap_or(Value::Undefined))?;
                c.phase = 1;
            }
            let v = scratch::slot(c, 6)?;
            if v != Value::Undefined {
                let n = if c.cursor == 1 {
                    let Some(n) = c.number_step(v)? else {
                        return Ok(None);
                    };
                    if !(1..=1_000_000_000).contains(&(n as u64)) {
                        return Err(RANGE);
                    }
                    n as u64 as f64
                } else {
                    let Some(key) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    let s = c.string_units(key).ok_or(TYPE)?;
                    match c.cursor {
                        0 if matches_text(s, "auto") => 10.,
                        2 => MODES
                            .iter()
                            .position(|(name, _)| matches_text(s, name))
                            .ok_or(RANGE)? as f64,
                        _ => unit(s)? as f64,
                    }
                };
                scratch::save(c, c.cursor as u8 + 2, Value::Number(n))?;
            }
            c.phase = 0;
            c.cursor += 1;
        }
    }
    let mut values = [0usize; 4];
    for (i, x) in values.iter_mut().enumerate() {
        let Value::Number(n) = scratch::slot(c, i as u8 + 2)? else {
            return Err(StorageError::Kind.into());
        };
        *x = n as usize;
    }
    Ok(Some(values))
}

pub(super) fn difference(c: &mut Invocation<'_>, receiver: Time, arg: Slot, since: bool) -> Step {
    if c.saved.is_none() {
        let Some(other) = convert(c, arg)? else {
            return Ok(None);
        };
        scratch::begin(c, c.callee)?;
        let object = create(c, other)?.ok_or(StorageError::Kind)?;
        scratch::save(c, 1, object)?;
        for (i, v) in [10., 1., 4., 9.].into_iter().enumerate() {
            scratch::save(c, i as u8 + 2, Value::Number(v))?;
        }
    }
    let Some(values) = difference_options(c)? else {
        return Ok(None);
    };
    let Value::Object(h) = scratch::slot(c, 1)? else {
        return Err(StorageError::Kind.into());
    };
    let other = c.heap.instant_value(h)?.ok_or(TYPE)?;
    let [largest, inc, mode, smallest] = values;
    let largest = if largest == 10 {
        smallest.min(6)
    } else {
        largest
    };
    if largest < 4 || smallest < largest {
        return Err(RANGE);
    }
    let max = [24, 60, 60, 1000, 1000, 1000][smallest - 4];
    if inc >= max || max % inc != 0 {
        return Err(RANGE);
    }
    let step =
        [3600000000000u64, 60000000000, 1000000000, 1000000, 1000, 1][smallest - 4] * inc as u64;
    let delta = other.nanoseconds() - receiver.nanoseconds();
    make(
        c,
        Span::elapsed(
            if since { -delta } else { delta },
            largest,
            i128::from(step),
            MODES[mode].1,
        )
        .ok_or(RANGE)?,
    )
}

const FIXED_SCALE: [i128; 7] = [
    86400000000000,
    3600000000000,
    60000000000,
    1000000000,
    1000000,
    1000,
    1,
];

// Scale the exact ratio to 53 significant bits before rounding once. The
// duration bound keeps all normalized numerators and divisors within u128.
fn quotient(ns: i128, scale: i128) -> f64 {
    if ns == 0 {
        return 0.;
    }
    let n = ns.unsigned_abs();
    let d = scale as u128;
    let mut shift = 52 + n.leading_zeros() as i32 - d.leading_zeros() as i32;
    let mut numerator = n << shift.max(0);
    let divisor = d << (-shift).max(0);
    if numerator / divisor < 1 << 52 {
        numerator *= 2;
        shift += 1;
    }
    let mut q = numerator / divisor;
    let rem = numerator % divisor;
    if rem * 2 > divisor || (rem * 2 == divisor && q % 2 == 1) {
        q += 1
    }
    (ns.signum() as f64) * (q as f64) * f64::from_bits(((1023 - shift) as u64) << 52)
}

fn measure(c: &mut Invocation<'_>, d: Span, arg: Slot, total: bool) -> Step {
    const ROUND: [&str; 5] = [
        "largestUnit",
        "relativeTo",
        "roundingIncrement",
        "roundingMode",
        "smallestUnit",
    ];
    const TOTAL: [&str; 2] = ["relativeTo", "unit"];
    let keys: &[&str] = if total { &TOTAL } else { &ROUND };
    let mut vals = [11usize, 0, 1, 0, 10];
    if let Some(s) = c.string_units(arg) {
        vals[4] = unit(s)?;
    } else {
        let Value::Object(h) = arg else {
            return Err(TYPE);
        };
        if c.saved.is_none() {
            scratch::begin(c, h)?;
            for (i, &v) in vals.iter().enumerate() {
                scratch::save(c, i as u8 + 1, Value::Number(v as f64))?;
            }
        }
        while c.cursor < keys.len() {
            let name = keys[c.cursor];
            if c.phase == 0 {
                let Some(v) = c.descriptor_field(h, name)? else {
                    return Ok(None);
                };
                scratch::save(c, 6, v.unwrap_or(Value::Undefined))?;
                c.phase = 1;
            }
            let v = scratch::slot(c, 6)?;
            if v != Value::Undefined {
                let (index, n) = match name {
                    "relativeTo" => {
                        let Some(converted) = prepare_relative(c, v)? else {
                            return Ok(None);
                        };
                        relative_date(c, converted)?;
                        scratch::save(c, 7, converted)?;
                        (1, 1)
                    }
                    "roundingIncrement" => {
                        let Some(n) = c.number_step(v)? else {
                            return Ok(None);
                        };
                        let inc = n as usize;
                        if !(1..=1_000_000_000).contains(&inc) {
                            return Err(RANGE);
                        }
                        (2, inc)
                    }
                    _ => {
                        let Some(key) = c.string_step(v)? else {
                            return Ok(None);
                        };
                        let s = c.string_units(key).ok_or(TYPE)?;
                        match name {
                            "roundingMode" => (
                                3,
                                MODES
                                    .iter()
                                    .position(|(key, _)| matches_text(s, key))
                                    .ok_or(RANGE)?,
                            ),
                            "largestUnit" => (
                                0,
                                if matches_text(s, "auto") {
                                    10
                                } else {
                                    unit(s)?
                                },
                            ),
                            _ => (4, unit(s)?),
                        }
                    }
                };
                scratch::save(c, index + 1, Value::Number(n as f64))?;
            }
            c.phase = 0;
            c.cursor += 1;
        }
        for (pos, x) in vals.iter_mut().enumerate() {
            let Value::Number(v) = scratch::slot(c, pos as u8 + 1)? else {
                return Err(StorageError::Kind.into());
            };
            *x = v as usize;
        }
    }
    let [large, has_anchor, inc, mode, small] = vals;
    if small == 10 && large == 11 {
        return Err(RANGE);
    }
    let smallest = small.min(9);
    let anchor = if has_anchor != 0 {
        Some(relative_date(c, scratch::slot(c, 7)?)?)
    } else {
        None
    };
    if total {
        let result = if anchor.is_some() && d.fields().iter().all(|&v| v == 0) {
            if smallest <= 3
                && let Some(z) = anchor.as_ref().and_then(|a| a.zone)
            {
                z.instant()
                    .checked_add(i128::from(Clock::DAY))
                    .ok_or(RANGE)?;
            }
            0.
        } else if let Some(a) = anchor {
            a.total(c, d, smallest)?
        } else {
            if smallest < 3 {
                return Err(RANGE);
            }
            quotient(fixed(d)?, FIXED_SCALE[smallest - 3])
        };
        return Ok(Some(Value::Number(result)));
    }
    let largest = if large >= 10 {
        d.fields()
            .iter()
            .position(|&n| n != 0)
            .unwrap_or(9)
            .min(smallest)
    } else {
        large
    };
    if largest > smallest {
        return Err(RANGE);
    }
    if smallest <= 3 && inc > 1 && largest != smallest {
        return Err(RANGE);
    }
    let mut elapsed = None;
    if let Some(a) = anchor {
        if d.fields().iter().all(|&n| n == 0) && (largest >= 4 || (smallest == 9 && inc == 1)) {
            return make(c, d);
        }
        if largest < 4
            && let Some(z) = a.zone.filter(uses_zone_rules)
        {
            let target = zoned::shift_named(c, z, d, false, false)?;
            return named_difference(c, z, target, [largest, inc, mode, smallest], false);
        }
        if largest >= 4 && a.zone.as_ref().is_some_and(uses_zone_rules) {
            elapsed = Some(a.elapsed(c, d)?);
        } else {
            let end = a.end(d)?;
            if let Some(z) = a.zone
                && largest <= 3
                && !(smallest == 9 && inc == 1)
            {
                let target = Zone::from_local(end, z.zone()).ok_or(RANGE)?;
                if target == z {
                    z.day_bounds().ok_or(RANGE)?;
                } else {
                    z.rounding_bounds(target, largest, smallest, inc as u32)
                        .ok_or(RANGE)?;
                }
            }
            if a.zone.is_some() || largest < 3 {
                let result = a
                    .start
                    .ok_or(RANGE)?
                    .difference(end, largest, smallest, inc as u32, MODES[mode].1, false)
                    .ok_or(RANGE)?;
                return make(c, result);
            }
            elapsed = Some(distance(a.start.ok_or(RANGE)?, end));
        }
    }
    if largest < 3 {
        return Err(RANGE);
    }
    if smallest > 3 {
        let max = [24, 60, 60, 1000, 1000, 1000][smallest - 4];
        if inc >= max || max % inc != 0 {
            return Err(RANGE);
        }
    }
    let ns = match elapsed {
        Some(n) => n,
        None => fixed(d)?,
    };
    let scale = FIXED_SCALE[smallest - 3];
    let mut fields = *Span::elapsed(ns, largest.max(4), scale * inc as i128, MODES[mode].1)
        .ok_or(RANGE)?
        .fields();
    if largest == 3 {
        fields[3] = fields[4] / 24;
        fields[4] %= 24;
    }
    make(c, Span::new(fields).ok_or(RANGE)?)
}

pub(super) fn format(
    c: &mut Invocation<'_>,
    d: Span,
    precision: Option<usize>,
    mode: ruvex_calendar::Rounding,
) -> Step {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    s.try_reserve_exact(192)
        .map_err(|_| StorageError::Allocation)?;
    if let Some(width) = precision {
        let mut fields = *d.fields();
        if width < 9 {
            let largest = fields.iter().position(|&v| v != 0).unwrap_or(6).clamp(4, 6);
            let mut clock = fields;
            clock[..4].fill(0);
            let ns = Span::new(clock).and_then(|t| t.time_ns()).ok_or(RANGE)?;
            let result =
                Span::elapsed(ns, largest, 10i128.pow(9 - width as u32), mode).ok_or(RANGE)?;
            fields[4..].copy_from_slice(&result.fields()[4..]);
            if fields[..4].iter().any(|&v| v != 0) {
                fields[3] += fields[4] / 24;
                fields[4] %= 24;
            }
        }
        let result = Span::new(fields).ok_or(RANGE)?;
        write!(s, "{result:.width$}").map_err(|_| StorageError::Kind)?;
    } else {
        write!(s, "{d}").map_err(|_| StorageError::Kind)?;
    }
    let mut buf = c.heap.buffer(s.len())?;
    buf.extend(s.encode_utf16());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(buf)?,
    ))))
}

use ruvex_calendar::{PlainDateTime as Stamp, PlainTime as Clock, ZonedDateTime as Zone};
struct Anchor {
    start: Option<Stamp>,
    zone: Option<Zone>,
}
// The outer duration operation and the nested property conversion can
// suspend independently. Keep the nested record rooted in the outer one.
fn prepare_relative(c: &mut Invocation<'_>, v: Slot) -> Step {
    let Value::Object(h) = v else {
        return Ok(Some(v));
    };
    if c.heap.plain_date(h)?.is_some()
        || c.heap.plain_date_time(h)?.is_some()
        || c.heap.zoned_date_time(h)?.is_some()
    {
        return Ok(Some(v));
    }
    let Some(Value::Object(parent)) = c.saved else {
        return Err(TYPE);
    };
    let outer = (c.cursor, c.phase, c.length);
    if let Some(Value::Object(record)) = c.heap.direct_index(parent, 8)? {
        let (Value::Number(cursor), Value::Number(phase), Value::Number(length)) = (
            scratch::slot(c, 9)?,
            scratch::slot(c, 10)?,
            scratch::slot(c, 11)?,
        ) else {
            return Err(TYPE);
        };
        c.saved = Some(Value::Object(record));
        c.cursor = cursor as usize;
        c.phase = phase as u8;
        c.length = length as u64;
    } else {
        c.saved = None;
        c.cursor = 0;
        c.phase = 0;
        c.length = 0;
    }
    let result = plain::bag(
        c,
        h,
        false,
        None,
        Some(Clock::wrapping(0)),
        plain::FieldSet::Relative,
    )?;
    let converted = if let Some((date, time)) = result {
        let zone = scratch::slot(c, 14)?;
        if zone == Value::Undefined {
            plain::make(c, date)?
        } else {
            let offset = match scratch::slot(c, 13)? {
                Value::Number(ns) => ruvex_calendar::ExplicitOffset::Numeric(ns as i64),
                _ => ruvex_calendar::ExplicitOffset::Wall,
            };
            let stamp = Stamp::new(date, time).ok_or(RANGE)?;
            let z = zoned::resolve(c, stamp, zoned::zone(c, zone)?, offset, 0)?.ok_or(RANGE)?;
            zoned::make(c, z.inherit_calendar(date))?
        }
    } else {
        None
    };
    let nested = c.saved;
    c.saved = Some(Value::Object(parent));
    if converted.is_none() {
        scratch::save(c, 8, nested.ok_or(TYPE)?)?;
        scratch::save(c, 9, Value::Number(c.cursor as f64))?;
        scratch::save(c, 10, Value::Number(c.phase.into()))?;
        scratch::save(c, 11, Value::Number(c.length as f64))?;
    }
    (c.cursor, c.phase, c.length) = outer;
    Ok(converted)
}
fn relative_date(c: &mut Invocation<'_>, v: Slot) -> Result<Anchor, Failure> {
    let date = if let Value::Object(h) = v {
        if let Some(z) = c.heap.zoned_date_time(h)? {
            return Ok(Anchor {
                start: Some(z.local()),
                zone: Some(z),
            });
        }
        c.heap
            .plain_date(h)?
            .or(c.heap.plain_date_time(h)?.map(|t| t.date()))
            .ok_or(Failure::Unsupported(Feature::Temporal))?
    } else {
        let text = c.string_units(v).ok_or(TYPE)?;
        if text
            .split(|&u| u == 91)
            .nth(1)
            .is_some_and(|part| !part.contains(&61))
        {
            let z = zoned::input(c, v, false)?.ok_or(TYPE)?;
            return Ok(Anchor {
                start: Some(z.local()),
                zone: Some(z),
            });
        }
        if plain::needs_date_calendar(text)? {
            return Err(Failure::Unsupported(Feature::Temporal));
        }
        ruvex_calendar::PlainDate::parse_iso(text).ok_or(RANGE)?
    };
    Ok(Anchor {
        start: Stamp::new(date, Clock::wrapping(0)),
        zone: None,
    })
}

fn distance(start: Stamp, end: Stamp) -> i128 {
    i128::from(end.date().epoch_day() - start.date().epoch_day()) * i128::from(Clock::DAY)
        + i128::from(end.time().nanos() - start.time().nanos())
}
// Calendar-based shifts are needed even at a fixed offset when the
// relative date uses a calendar whose months are not Gregorian.
fn uses_zone_rules(zone: &Zone) -> bool {
    #[cfg(feature = "temporal-provider")]
    if zone.local().date().calendar_key() != 0 {
        return true;
    }
    zone.name_key().is_some()
}

const TRUNC_MODE: usize = 4;

impl Anchor {
    fn end(&self, d: Span) -> Result<Stamp, Failure> {
        let end = self
            .start
            .ok_or(RANGE)?
            .shift(d, false, false)
            .ok_or(RANGE)?;
        if let Some(z) = self.zone {
            Zone::from_local(end, z.zone()).ok_or(RANGE)?;
        }
        Ok(end)
    }
    fn elapsed(&self, c: &Invocation<'_>, d: Span) -> Result<i128, Failure> {
        if let Some(z) = self.zone.filter(uses_zone_rules) {
            let end = zoned::shift_named(c, z, d, false, false)?;
            return Ok(end.instant().nanoseconds() - z.instant().nanoseconds());
        }
        Ok(distance(self.start.ok_or(RANGE)?, self.end(d)?))
    }
    fn total(&self, c: &Invocation<'_>, d: Span, unit: usize) -> Result<f64, Failure> {
        if let Some(z) = self.zone.filter(uses_zone_rules) {
            if unit >= 4 {
                return Ok(quotient(self.elapsed(c, d)?, FIXED_SCALE[unit - 3]));
            }
            let target = zoned::shift_named(c, z, d, false, false)?;
            return zoned_total(c, z, target, unit);
        }
        let end = self.end(d)?;
        let ns = distance(self.start.ok_or(RANGE)?, end);
        if unit >= 3 {
            return Ok(quotient(ns, FIXED_SCALE[unit - 3]));
        }
        if unit == 2 {
            return Ok(quotient(ns, 7 * i128::from(Clock::DAY)));
        }
        // Measure the remainder against the actual next calendar interval.
        let whole = self
            .start
            .ok_or(RANGE)?
            .difference(end, unit, unit, 1, Trunc, false)
            .ok_or(RANGE)?
            .fields()[unit];
        let boundary = |n| {
            let mut fields = [0; 10];
            fields[unit] = n;
            self.end(Span::new(fields).ok_or(RANGE)?)
        };
        let lower = boundary(whole)?;
        let tail = distance(lower, end);
        if tail == 0 {
            return Ok(whole as f64);
        }
        let width = distance(lower, boundary(whole + ns.signum())?).abs();
        Ok(quotient(whole * width + tail, width))
    }
}

fn zoned_total(c: &Invocation<'_>, z: Zone, target: Zone, unit: usize) -> Result<f64, Failure> {
    let start = z.instant().nanoseconds();
    let end = target.instant().nanoseconds();
    let sign = (end - start).signum();
    if sign == 0 {
        return Ok(0.);
    }
    let local = z.local();
    let stop = target.local();
    let mut n = if unit >= 2 {
        let days = i128::from(stop.date().epoch_day() - local.date().epoch_day());
        if unit == 2 { days / 7 } else { days }
    } else {
        // The bounded correction below accounts for the time of day and
        // offset changes, not years of drift between different calendars.
        plain::date_difference(
            c,
            local.date(),
            stop.date(),
            [unit, 1, TRUNC_MODE, unit],
            false,
        )?[unit]
    };
    if n.signum() != sign {
        n = 0
    }
    let boundary = |n: i128| -> Result<i128, Failure> {
        if n == 0 {
            return Ok(start);
        }
        let mut fields = [0; 10];
        fields[unit] = n;
        Ok(
            zoned::shift_named(c, z, Span::new(fields).ok_or(RANGE)?, false, false)?
                .instant()
                .nanoseconds(),
        )
    };
    // Local offsets differ by less than two days. Bound corrections even
    // for a skipped civil day, without scanning the entire duration.
    for _ in 0..5 {
        let anchor = boundary(n)?;
        let tail = end - anchor;
        if tail == 0 {
            return Ok(n as f64);
        }
        if tail.signum() != sign {
            n -= sign;
            continue;
        }
        let next = boundary(n + sign)?;
        if (end - next).signum() == sign || next == anchor {
            n += sign;
            continue;
        }
        let width = (next - anchor).abs();
        return Ok(quotient(n * width + tail, width));
    }
    Err(RANGE)
}

/// Count whole local days first, then round the residual on the instant
/// timeline. A repeated hour can reverse the order of the wall clocks.
pub(super) fn named_difference(
    c: &mut Invocation<'_>,
    start: Zone,
    end: Zone,
    [largest, inc, mode, smallest]: [usize; 4],
    since: bool,
) -> Step {
    if largest > smallest
        || smallest > 9
        || inc == 0
        || (smallest <= 3 && inc > 1 && largest != smallest)
    {
        return Err(RANGE);
    }
    if smallest > 3 {
        let max = Clock::LIMIT[smallest - 4] as usize;
        if inc >= max || !max.is_multiple_of(inc) {
            return Err(RANGE);
        }
    }
    let rounding = MODES[mode].1;
    let sign = if since { -1 } else { 1 };
    let ns = start.instant().nanoseconds();
    let target = end.instant().nanoseconds();
    let direction = (target - ns).signum();
    if direction == 0 {
        return make(c, Span::new([0; 10]).ok_or(RANGE)?);
    }
    let base = start.local().date();
    let boundary = |days: i128| -> Result<i128, Failure> {
        if days == 0 {
            return Ok(ns);
        }
        let mut fields = [0; 10];
        fields[3] = days;
        Ok(
            zoned::shift_named(c, start, Span::new(fields).ok_or(RANGE)?, false, false)?
                .instant()
                .nanoseconds(),
        )
    };
    let stride = if smallest == 3 { inc as i128 } else { 1 };
    let mut days = i128::from(end.local().date().epoch_day() - base.epoch_day());
    // A backwards difference must not borrow the skipped wall hour.
    if direction < 0 && days < 0 && end.local().time().nanos() > start.local().time().nanos() {
        days += 1;
    }
    days = days / stride * stride;
    if days.signum() != direction {
        days = 0
    }
    let mut clock = [0; 10];
    for _ in 0..5 {
        let anchor = match boundary(days) {
            Err(RANGE)
                if days != 0
                    && days == i128::from(end.local().date().epoch_day() - base.epoch_day()) =>
            {
                days -= direction * stride;
                continue;
            }
            result => result?,
        };
        let tail = target - anchor;
        if tail != 0 && tail.signum() != direction {
            days -= direction * stride;
            continue;
        }
        if smallest < 3 {
            let day = base
                .shift(0, days.try_into().map_err(|_| RANGE)?, false)
                .ok_or(RANGE)?;
            let mut fields = [0; 10];
            fields[..4].copy_from_slice(&plain::date_difference(
                c,
                base,
                day,
                [largest, inc, TRUNC_MODE, smallest],
                false,
            )?);
            let at = |parts| -> Result<Zone, Failure> {
                if parts == [0; 10] {
                    return Ok(start);
                }
                zoned::shift_named(c, start, Span::new(parts).ok_or(RANGE)?, false, false)
            };
            let lower = at(fields)?.instant().nanoseconds();
            if target != lower {
                let mut upper = fields;
                upper[smallest] += direction * inc as i128;
                let next = at(upper)?;
                let width = (next.instant().nanoseconds() - lower).abs();
                if rounding.away(
                    direction * sign > 0,
                    fields[smallest].abs() / inc as i128,
                    (target - lower).abs(),
                    width,
                ) {
                    fields = upper;
                    if largest == 0 && smallest == 1 {
                        // A leap month can keep twelve months short of a
                        // year. Reuse the rounded endpoint, so no lookup
                        // beyond the representable instant range is needed.
                        let years = plain::date_difference(
                            c,
                            base,
                            next.local().date(),
                            [0, 1, TRUNC_MODE, 0],
                            false,
                        )?[0];
                        if years.abs() > fields[0].abs() {
                            fields[0] = years;
                            fields[1] = 0;
                        }
                    }
                }
            }
            return make(c, Span::new(fields.map(|x| x * sign)).ok_or(RANGE)?);
        }
        if smallest == 9 && inc == 1 {
            clock = *Span::elapsed(tail * sign, 4, 1, rounding)
                .ok_or(RANGE)?
                .fields();
        } else if tail != 0 {
            let next = boundary(days + direction * stride)?;
            let width = (next - anchor).abs();
            if tail.abs() >= width {
                days += direction * stride;
                continue;
            }
            if smallest == 3 {
                if rounding.away(direction * sign > 0, days.abs() / stride, tail.abs(), width) {
                    days += direction * stride;
                }
            } else {
                let step = FIXED_SCALE[smallest - 3] * inc as i128;
                let rounded = Span::elapsed(tail * sign, 4, step, rounding).ok_or(RANGE)?;
                let rounded_ns = rounded.time_ns().ok_or(RANGE)?;
                if rounded_ns.abs() >= width {
                    days += direction;
                    clock =
                        *Span::elapsed(rounded_ns - direction * sign * width, 4, step, rounding)
                            .ok_or(RANGE)?
                            .fields();
                } else {
                    clock = *rounded.fields()
                }
            }
        }
        let day = base
            .shift(0, days.try_into().map_err(|_| RANGE)?, false)
            .ok_or(RANGE)?;
        clock[..4].copy_from_slice(&plain::date_difference(
            c,
            base,
            day,
            [largest, 1, TRUNC_MODE, 3],
            since,
        )?);
        return make(c, Span::new(clock).ok_or(RANGE)?);
    }
    Err(RANGE)
}
