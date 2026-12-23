//! Zoned timestamps with UTC or a fixed offset in whole minutes.
use super::*;
use ruvex_calendar::{PlainDateTime as Stamp, PlainTime as Clock, ZonedDateTime as Zone};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);
pub(super) fn make(c: &mut Invocation<'_>, z: Zone) -> Step {
    let proto = standard::zoned_date_time_prototype(c.heap)?;
    Ok(Some(Value::Object(
        c.heap.zoned_date_time_object(proto, z)?,
    )))
}
fn identifier(s: &[u16]) -> Result<Option<i16>, Failure> {
    if s.contains(&91) || s.first().is_some_and(|u| (48..=57).contains(u)) {
        return Err(RANGE);
    }
    if matches!(s.first(), Some(43 | 45)) {
        return offset_minutes(s).map(Some);
    }
    offset_minutes(s)?;
    Ok(None)
}
pub(super) fn zone(c: &Invocation<'_>, v: Slot) -> Result<Option<i16>, Failure> {
    if let Value::Object(h) = v {
        return Ok(c.heap.zoned_date_time(h)?.ok_or(TYPE)?.zone());
    }
    let s = c.string_units(v).ok_or(TYPE)?;
    let name = ruvex_calendar::iso_zone(s).unwrap_or(s);
    if matches!(name, [90] | [122]) && name.len() != s.len() {
        return Ok(None);
    }
    identifier(name)
}
pub(super) fn from_instant(c: &mut Invocation<'_>, t: Time, arg: Slot) -> Step {
    make(c, Zone::new(t, zone(c, arg)?).ok_or(RANGE)?)
}
pub(super) fn from_local(c: &mut Invocation<'_>, t: Stamp, arg: Slot) -> Step {
    let z = zone(c, arg)?;
    if plain::option(
        c,
        c.argument(1)?,
        "disambiguation",
        &["compatible", "earlier", "later", "reject"],
    )?
    .is_none()
    {
        return Ok(None);
    }
    make(c, Zone::from_local(t, z).ok_or(RANGE)?)
}
pub(super) fn from_date(
    c: &mut Invocation<'_>,
    date: ruvex_calendar::PlainDate,
    arg: Slot,
) -> Step {
    let midnight = Clock::wrapping(0);
    let (id, time) = if let Value::Object(h) = arg {
        // Keep the original zone and plainTime rooted while their getters and
        // subsequent time-field conversions can yield to guest code.
        if c.output.is_none() {
            if c.saved.is_none() {
                let Some(value) = c.descriptor_field(h, "timeZone")? else {
                    return Ok(None);
                };
                let value = value.unwrap_or(Value::Undefined);
                if value == Value::Undefined {
                    let id = zone(c, arg)?;
                    return make(
                        c,
                        Zone::from_local(Stamp::new(date, midnight).ok_or(RANGE)?, id)
                            .ok_or(RANGE)?,
                    );
                }
                zone(c, value)?;
                scratch::begin(c, h)?;
                scratch::save(c, 1, value)?;
            }
            let Some(time) = c.descriptor_field(h, "plainTime")? else {
                return Ok(None);
            };
            scratch::save(c, 2, time.unwrap_or(Value::Undefined))?;
            let Some(Value::Object(record)) = c.saved.take() else {
                return Err(TYPE);
            };
            c.output = Some(record);
        }
        let record = c.output.ok_or(TYPE)?;
        let id = zone(c, c.heap.direct_index(record, 1)?.ok_or(TYPE)?)?;
        let value = c.heap.direct_index(record, 2)?.ok_or(TYPE)?;
        let time = if value == Value::Undefined {
            midnight
        } else {
            let Some(t) = clock::input(c, value, None, false)? else {
                return Ok(None);
            };
            t
        };
        (id, time)
    } else {
        (zone(c, arg)?, midnight)
    };
    let local = Stamp::new(date, time).ok_or(RANGE)?;
    make(c, Zone::from_local(local, id).ok_or(RANGE)?)
}

fn transition(c: &mut Invocation<'_>, arg: Slot) -> Step {
    let direction = if let Value::Object(h) = arg {
        if c.saved.is_none() {
            let Some(field) = c.descriptor_field(h, "direction")? else {
                return Ok(None);
            };
            c.saved = Some(field.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(TYPE)?;
        if v == Value::Undefined {
            return Err(RANGE);
        }
        let Some(key) = c.string_step(v)? else {
            return Ok(None);
        };
        key
    } else {
        arg
    };
    let key = c.string_units(direction).ok_or(TYPE)?;
    if !matches_text(key, "next") && !matches_text(key, "previous") {
        return Err(RANGE);
    }
    // UTC and fixed-offset identifiers have no transition in either direction.
    Ok(Some(Value::Null))
}
fn options(c: &mut Invocation<'_>) -> Result<Option<u64>, Failure> {
    let opts = c.argument(1)?;
    while c.cursor < 3 {
        let (name, choices): (&str, &[&str]) = match c.cursor {
            0 => (
                "disambiguation",
                &["compatible", "earlier", "later", "reject"],
            ),
            1 => ("offset", &["reject", "prefer", "ignore", "use"]),
            _ => ("overflow", &["constrain", "reject"]),
        };
        let Some(index) = plain::option(c, opts, name, choices)? else {
            return Ok(None);
        };
        if c.cursor == 1 {
            c.length = index as u64
        }
        c.cursor += 1;
        c.saved = None;
        c.phase = 0;
    }
    Ok(Some(c.length))
}
pub(super) fn input(c: &mut Invocation<'_>, v: Slot, opts: bool) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ZonedInput;
    if let Value::Object(h) = v {
        let Some(z) = c.heap.zoned_date_time(h)? else {
            return bag(c, h, opts, None);
        };
        if opts && options(c)?.is_none() {
            return Ok(None);
        }
        return Ok(Some(z));
    }
    let text = c.string_units(v).ok_or(TYPE)?;
    plain::calendar_support(text)?;
    let ZonedInput {
        local,
        offset: explicit,
        identifier: name,
    } = ZonedInput::parse(text).ok_or(RANGE)?;
    let id = identifier(name)?;
    let policy = if opts {
        let Some(p) = options(c)? else {
            return Ok(None);
        };
        p
    } else {
        0
    };
    resolve(local, id, explicit, policy)
}
fn bag(
    c: &mut Invocation<'_>,
    h: ruvex_heap::Handle,
    opts: bool,
    base: Option<Zone>,
) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ExplicitOffset;
    if base.is_some()
        && (c.heap.plain_date(h)?.is_some()
            || c.heap.plain_date_time(h)?.is_some()
            || c.heap.zoned_date_time(h)?.is_some())
    {
        return Err(TYPE);
    }
    let local = base.map(Zone::local);
    let Some((date, time)) = plain::bag(
        c,
        h,
        opts,
        local.map(|x| x.date().civil()),
        Some(local.map_or(Clock::wrapping(0), Stamp::time)),
        plain::FieldSet::Zoned,
    )?
    else {
        return Ok(None);
    };
    let id = if let Some(z) = base {
        z.zone()
    } else {
        zone(c, scratch::slot(c, 14)?)?
    };
    let explicit = match scratch::slot(c, 13)? {
        Value::Number(n) => ExplicitOffset::Numeric(n as i64),
        _ => base.map_or(ExplicitOffset::Wall, |z| {
            ExplicitOffset::Numeric(z.offset_ns())
        }),
    };
    let policy = if opts && let Value::Number(n) = scratch::slot(c, 16)? {
        n as u64
    } else {
        u64::from(base.is_some())
    };
    resolve(Stamp::new(date, time).ok_or(RANGE)?, id, explicit, policy)
}
pub(super) fn resolve(
    local: Stamp,
    id: Option<i16>,
    explicit: ruvex_calendar::ExplicitOffset,
    policy: u64,
) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ExplicitOffset;
    let zone_ns = i64::from(id.unwrap_or(0)) * 60_000_000_000;
    // Matching an explicit offset against candidate instants first
    // requires the local epoch day to be in the instant search range.
    if matches!(explicit, ExplicitOffset::Numeric(_))
        && policy < 2
        && local.date().epoch_day() < -100_000_000
    {
        return Err(RANGE);
    }
    let offset = match explicit {
        ExplicitOffset::Wall => zone_ns,
        ExplicitOffset::Utc => 0,
        ExplicitOffset::Numeric(n) if policy == 3 => n,
        ExplicitOffset::Numeric(n) if policy == 0 && n != zone_ns => return Err(RANGE),
        ExplicitOffset::Numeric(_) => zone_ns,
    };
    let time =
        Time::from_civil_time(local.date().civil(), local.time().nanos(), offset).ok_or(RANGE)?;
    Zone::new(time, id).map(Some).ok_or(RANGE)
}
struct Offset(i16);
impl core::fmt::Display for Offset {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let sign = if self.0 < 0 { '-' } else { '+' };
        let n = self.0.unsigned_abs();
        write!(f, "{sign}{:02}:{:02}", n / 60, n % 60)
    }
}
pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    if method == ZoneFrom {
        let Some(z) = input(c, arg, true)? else {
            return Ok(None);
        };
        return make(c, z);
    }
    if method == ZoneCompare {
        let a = if let Some(h) = c.output {
            c.heap.zoned_date_time(h)?.ok_or(TYPE)?
        } else {
            let Some(a) = input(c, arg, false)? else {
                return Ok(None);
            };
            let Some(Value::Object(h)) = make(c, a)? else {
                return Err(TYPE);
            };
            c.output = Some(h);
            c.saved = None;
            c.cursor = 0;
            c.phase = 0;
            c.length = 0;
            a
        };
        let Some(b) = input(c, c.argument(1)?, false)? else {
            return Ok(None);
        };
        return Ok(Some(Value::Number(
            a.instant().cmp(&b.instant()) as i8 as f64
        )));
    }
    if method == ZonedDateTime {
        if !c.construct {
            return Err(TYPE);
        }
        let Some(t) = epoch(c, arg)? else {
            return Ok(None);
        };
        let z = identifier(c.string_units(c.argument(1)?).ok_or(TYPE)?)?;
        let calendar = c.argument(2)?;
        if calendar != Value::Undefined {
            let name = c.string_units(calendar).ok_or(TYPE)?;
            plain::calendar_support(name)?;
            if !ruvex_calendar::PlainDate::iso_id(name) {
                return Err(RANGE);
            }
        }
        return make(c, Zone::new(t, z).ok_or(RANGE)?);
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let z = c.heap.zoned_date_time(h)?.ok_or(TYPE)?;
    let local = z.local();
    let offset = Offset(z.zone().unwrap_or(0));
    let index = match method {
        ZoneTransition => return transition(c, arg),
        ZoneRound => {
            let Some((rounded, day)) = civil::round_local(c, local, arg)? else {
                return Ok(None);
            };
            if day {
                z.day_bounds().ok_or(RANGE)?;
            }
            return make(c, Zone::from_local(rounded, z.zone()).ok_or(RANGE)?);
        }
        ZoneUntil | ZoneSince => {
            let other = if let Some(h) = c.output {
                c.heap.zoned_date_time(h)?.ok_or(TYPE)?
            } else {
                let Some(other) = input(c, arg, false)? else {
                    return Ok(None);
                };
                let Some(Value::Object(handle)) = make(c, other)? else {
                    return Err(TYPE);
                };
                c.output = Some(handle);
                c.cursor = 0;
                c.phase = 0;
                c.length = 0;
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 9.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?
                }
                other
            };
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 {
                smallest.min(4)
            } else {
                largest
            };
            // Calendar differences use the shared wall clock. For smaller units
            // project both instants onto UTC so offsets never affect elapsed time.
            let (start, end) = if largest < 4 {
                if z.zone() != other.zone() {
                    return Err(RANGE);
                }
                (local, other.local())
            } else {
                (
                    Zone::new(z.instant(), None).ok_or(RANGE)?.local(),
                    Zone::new(other.instant(), None).ok_or(RANGE)?.local(),
                )
            };
            if largest < 4 && !(smallest == 9 && inc == 1) {
                z.rounding_bounds(other, largest, smallest, inc as u32)
                    .ok_or(RANGE)?;
            }
            let result = start
                .difference(
                    end,
                    largest,
                    smallest,
                    inc as u32,
                    MODES[mode].1,
                    method == ZoneSince,
                )
                .ok_or(RANGE)?;
            return span::make(c, result);
        }
        ZoneWith => {
            let Value::Object(handle) = arg else {
                return Err(TYPE);
            };
            let Some(result) = bag(c, handle, true, Some(z))? else {
                return Ok(None);
            };
            return make(c, result);
        }
        ZoneEquals => return Ok(input(c, arg, false)?.map(|v| Value::Boolean(v == z))),
        ZoneAdd | ZoneSubtract => {
            let Some((span, reject)) = plain::shift_options(c, arg)? else {
                return Ok(None);
            };
            let result = local
                .shift(span, method == ZoneSubtract, reject)
                .ok_or(RANGE)?;
            return make(c, Zone::from_local(result, z.zone()).ok_or(RANGE)?);
        }
        ZoneWithPlainTime => {
            let time = if arg == Value::Undefined {
                Clock::wrapping(0)
            } else {
                let Some(t) = clock::input(c, arg, None, false)? else {
                    return Ok(None);
                };
                t
            };
            let result = Stamp::new(local.date(), time).ok_or(RANGE)?;
            return make(c, Zone::from_local(result, z.zone()).ok_or(RANGE)?);
        }
        ZoneCalendarId => return plain::date_method(c, local.date(), PlainCalendarId, arg),
        ZoneEra => return plain::date_method(c, local.date(), PlainEra, arg),
        ZoneEraYear => return plain::date_method(c, local.date(), PlainEraYear, arg),
        ZoneYear => return plain::date_method(c, local.date(), PlainYear, arg),
        ZoneMonth => return plain::date_method(c, local.date(), PlainMonth, arg),
        ZoneMonthCode => return plain::date_method(c, local.date(), PlainMonthCode, arg),
        ZoneDay => return plain::date_method(c, local.date(), PlainDay, arg),
        ZoneDayOfWeek => return plain::date_method(c, local.date(), PlainDayOfWeek, arg),
        ZoneDayOfYear => return plain::date_method(c, local.date(), PlainDayOfYear, arg),
        ZoneWeekOfYear => return plain::date_method(c, local.date(), PlainWeekOfYear, arg),
        ZoneYearOfWeek => return plain::date_method(c, local.date(), PlainYearOfWeek, arg),
        ZoneDaysInWeek => return plain::date_method(c, local.date(), PlainDaysInWeek, arg),
        ZoneDaysInMonth => return plain::date_method(c, local.date(), PlainDaysInMonth, arg),
        ZoneDaysInYear => return plain::date_method(c, local.date(), PlainDaysInYear, arg),
        ZoneMonthsInYear => return plain::date_method(c, local.date(), PlainMonthsInYear, arg),
        ZoneInLeapYear => return plain::date_method(c, local.date(), PlainInLeapYear, arg),
        ZoneHour => 0,
        ZoneMinute => 1,
        ZoneSecond => 2,
        ZoneMillisecond => 3,
        ZoneMicrosecond => 4,
        ZoneNanosecond => 5,

        ZoneEpochMilliseconds => return Ok(Some(Value::Number(z.instant().milliseconds() as f64))),
        ZoneEpochNanoseconds => return as_bigint(c, z.instant()),
        ZoneOffsetNanoseconds => return Ok(Some(Value::Number(z.offset_ns() as f64))),
        ZoneHoursInDay => {
            let (start, end) = z.day_bounds().ok_or(RANGE)?;
            let ns = end.nanoseconds() - start.nanoseconds();
            return Ok(Some(Value::Number(ns as f64 / 3_600_000_000_000.)));
        }
        ZoneOffset => return plain::text(c, format_args!("{offset}")),
        ZoneTimeZoneId => {
            return if z.zone().is_some() {
                plain::text(c, format_args!("{offset}"))
            } else {
                plain::text(c, format_args!("UTC"))
            };
        }
        ZoneToInstant => return create(c, z.instant()),
        ZoneToPlainTime => return clock::make(c, local.time()),
        ZoneToPlainDate => return plain::make(c, local.date()),
        ZoneToPlainDateTime => return civil::make(c, local),
        ZoneWithTimeZone => return from_instant(c, z.instant(), arg),
        ZoneWithCalendar => {
            plain::calendar_like(c, arg)?;
            return make(c, z);
        }
        ZoneStartOfDay => {
            let midnight = Stamp::new(local.date(), Clock::wrapping(0)).ok_or(RANGE)?;
            return make(c, Zone::from_local(midnight, z.zone()).ok_or(RANGE)?);
        }
        ZoneValueOf => return Err(TYPE),
        ZoneToString | ZoneToJSON | ZoneToLocaleString => {
            return format_zone(
                c,
                z,
                if method == ZoneToString {
                    arg
                } else {
                    Value::Undefined
                },
            );
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(local.time().fields()[index] as f64)))
}

struct Suffix {
    zone: Option<i16>,
    calendar: usize,
    offset: bool,
    name: usize,
}
impl core::fmt::Display for Suffix {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let offset = Offset(self.zone.unwrap_or(0));
        if self.offset {
            write!(f, "{offset}")?;
        }
        if self.name != 1 {
            f.write_str(if self.name == 2 { "[!" } else { "[" })?;
            if self.zone.is_none() {
                f.write_str("UTC")?
            } else {
                write!(f, "{offset}")?
            }
            f.write_str("]")?;
        }
        match self.calendar {
            2 => f.write_str("[u-ca=iso8601]"),
            3 => f.write_str("[!u-ca=iso8601]"),
            _ => Ok(()),
        }
    }
}

fn format_zone(c: &mut Invocation<'_>, z: Zone, arg: Slot) -> Step {
    const KEYS: [&str; 6] = [
        "calendarName",
        "fractionalSecondDigits",
        "offset",
        "roundingMode",
        "smallestUnit",
        "timeZoneName",
    ];
    let mut values = [0usize, 10, 0, 4, 10, 0];
    if arg != Value::Undefined {
        let Value::Object(h) = arg else {
            return Err(TYPE);
        };
        if c.saved.is_none() {
            scratch::begin(c, h)?
        }
        while c.cursor < KEYS.len() {
            let i = c.cursor;
            if c.phase == 0 {
                let Some(field) = c.descriptor_field(h, KEYS[i])? else {
                    return Ok(None);
                };
                scratch::save(c, 1, field.unwrap_or(Value::Undefined))?;
                c.phase = 1;
            }
            let v = scratch::slot(c, 1)?;
            let n = if v == Value::Undefined {
                values[i]
            } else if let (1, Value::Number(n)) = (i, v) {
                if !(0.0..10.0).contains(&n) {
                    return Err(RANGE);
                }
                n as usize
            } else {
                let Some(text) = c.string_step(v)? else {
                    return Ok(None);
                };
                let key = c.string_units(text).ok_or(TYPE)?;
                let choice =
                    |names: &[&str]| names.iter().position(|s| matches_text(key, s)).ok_or(RANGE);
                match i {
                    0 => choice(&["auto", "never", "always", "critical"])?,
                    1 => {
                        choice(&["auto"])?;
                        10
                    }
                    2 => choice(&["auto", "never"])?,
                    3 => MODES
                        .iter()
                        .position(|(s, _)| matches_text(key, s))
                        .ok_or(RANGE)?,
                    4 => precision_for_unit(key) as usize,
                    _ => choice(&["auto", "never", "critical"])?,
                }
            };
            scratch::save(c, i as u8 + 2, Value::Number(n as f64))?;
            c.cursor += 1;
            c.phase = 0;
        }
        for (i, n) in values.iter_mut().enumerate() {
            let Value::Number(v) = scratch::slot(c, i as u8 + 2)? else {
                return Err(TYPE);
            };
            *n = v as usize;
        }
    }
    let [calendar, digits, offset, mode, unit, name] = values;
    let (precision, step) = match if unit == 10 { digits } else { unit } {
        10 => (None, 1),
        11 => (Some(-1), 60_000_000_000),
        n @ 0..=9 => (Some(n as i8), 10u64.pow(9 - n as u32)),
        _ => return Err(RANGE),
    };
    // Round the instant before applying the offset, including at midnight.
    let t = z.instant().round(step, MODES[mode].1).ok_or(RANGE)?;
    let local = Zone::new(t, z.zone()).ok_or(RANGE)?.local();
    let date = local.date();
    let clock = ClockDisplay {
        time: local.time(),
        precision,
    };
    let suffix = Suffix {
        zone: z.zone(),
        calendar,
        offset: offset == 0,
        name,
    };
    plain::text(c, format_args!("{date}T{clock}{suffix}"))
}
