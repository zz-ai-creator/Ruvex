//! Exact epoch conversion at the Temporal boundary.
use super::*;
use ruvex_calendar::Instant as Time;
use ruvex_heap::PayloadKey;
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

pub(super) fn now(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    if method == NowZoneId {
        return plain::text(c, format_args!("UTC"));
    }
    let zone = if method == NowInstant || matches!(arg, Value::Undefined) {
        zoned::Id::Fixed(None)
    } else {
        zoned::zone(c, arg)?
    };
    let read = c
        .wall_clock
        .ok_or(Failure::Unsupported(Feature::HostBinding))?;
    let instant = Time::from_milliseconds(read()).ok_or(RANGE)?;
    if method == NowInstant {
        return create(c, instant);
    }
    let z = zone.at(c, instant)?;
    match method {
        NowDate => plain::make(c, z.local().date()),
        NowTime => clock::make(c, z.local().time()),
        NowDateTime => civil::make(c, z.local()),
        NowZoned => zoned::make(c, z),
        _ => unreachable!(),
    }
}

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
            if let Some(t) = c
                .heap
                .instant_value(h)?
                .or(c.heap.zoned_date_time(h)?.map(|z| z.instant()))
            {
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
    #[cfg(feature = "temporal-provider")]
    if let Some(p) = c.temporal_provider {
        return Ok(Some(
            p.instant_ns(units)
                .and_then(Time::from_nanoseconds)
                .ok_or(RANGE)?,
        ));
    }
    Ok(Some(Time::parse_iso(units).ok_or(RANGE)?))
}
pub(super) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    match method {
        Instant if !c.construct => return Err(TYPE),
        Instant | InstantNs => {
            let Some(t) = epoch(c, arg)? else {
                return Ok(None);
            };
            return create(c, t);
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
        InstantAdd | InstantSubtract => {
            let Some(duration) = duration(c, arg)? else {
                return Ok(None);
            };
            let ns = duration.time_ns().ok_or(RANGE)?;
            create(
                c,
                t.checked_add(if method == InstantSubtract { -ns } else { ns })
                    .ok_or(RANGE)?,
            )
        }
        InstantSince | InstantUntil => span::difference(c, t, arg, method == InstantSince),
        InstantRound => round(c, t, arg),
        InstantZone => zoned::from_instant(c, t, arg),
        InstantValue => Err(TYPE),
        InstantString => stringify(c, t, arg),
        InstantLocale if c.output.is_some() => {
            let offset = match scratch::dense::slot(c, 11)? {
                Value::Number(seconds) => Some(seconds as i32),
                Value::Undefined => None,
                _ => return Err(UNKNOWN),
            };
            if let Some(cycle) = HourCycle::requested(c)? {
                let minutes = offset.map(|v| (v / 60) as i16);
                let local = ruvex_calendar::ZonedDateTime::new(t, minutes)
                    .ok_or(RANGE)?
                    .local();
                let date = local.date();
                let clock = cycle.display(local.time());
                return match minutes {
                    Some(m) => plain::text(c, format_args!("{date} {clock} {}", zoned::Offset(m))),
                    None => plain::text(c, format_args!("{date} {clock} Z")),
                };
            }
            render(c, t, None, offset)
        }
        InstantLocale | InstantJSON => render(c, t, None, None),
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
    if step == 0 || !86400000000000u64.is_multiple_of(step) {
        return Err(RANGE);
    }
    create(c, t.round(step, mode).ok_or(RANGE)?)
}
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
fn round(c: &mut Invocation<'_>, t: Time, arg: Slot) -> Step {
    let Some((unit, inc, mode)) = round_options(c, arg)? else {
        return Ok(None);
    };
    rounded(c, t, unit, inc, mode)
}
fn round_options(
    c: &mut Invocation<'_>,
    arg: Slot,
) -> Result<Option<(Slot, u64, ruvex_calendar::Rounding)>, Failure> {
    if matches!(arg, Value::String(_)) {
        return Ok(Some((arg, 1, HalfExpand)));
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
                return Ok(Some((s, c.length, MODES[c.cursor].1)));
            }
        }
        c.saved = None;
        c.phase += 1;
    }
}

fn render(c: &mut Invocation<'_>, t: Time, precision: Option<i8>, offset: Option<i32>) -> Step {
    let mut text = alloc::string::String::new();
    text.try_reserve_exact(40)
        .map_err(|_| StorageError::Allocation)?;
    t.write_iso_seconds(&mut text, precision, offset)
        .map_err(|_| StorageError::Kind)?;
    let mut units = c.heap.buffer(text.len())?;
    units.extend(text.encode_utf16());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}

fn display_offset(c: &Invocation<'_>, value: Slot, instant: Time) -> Result<i32, Failure> {
    if let Value::Object(h) = value {
        let z = c.heap.zoned_date_time(h)?.ok_or(TYPE)?;
        return Ok((zoned::Id::of(z).at(c, instant)?.offset_ns() / 1_000_000_000) as i32);
    }
    let text = c.string_units(value).ok_or(TYPE)?;
    if let Ok(minutes) = offset_minutes(text) {
        return Ok(i32::from(minutes) * 60);
    }
    #[cfg(feature = "intl")]
    if let Some(provider) = c.locale_provider {
        let name = ruvex_calendar::iso_zone(text).unwrap_or(text);
        let mut bytes = [0u8; 64];
        let id = bytes.get_mut(..name.len()).ok_or(RANGE)?;
        for (dst, &unit) in id.iter_mut().zip(name) {
            *dst = u8::try_from(unit).map_err(|_| RANGE)?;
            if !dst.is_ascii() {
                return Err(RANGE);
            }
        }
        return provider
            .time_zone_offset(
                core::str::from_utf8(id).map_err(|_| RANGE)?,
                instant.milliseconds().div_euclid(1000),
            )
            .filter(|seconds| seconds.unsigned_abs() < 86400)
            .ok_or(RANGE);
    }
    let z = zoned::zone(c, value)?.at(c, instant)?;
    Ok((z.offset_ns() / 1_000_000_000) as i32)
}

fn offset_minutes(text: &[u16]) -> Result<i16, Failure> {
    let text = if let Some(zone) = ruvex_calendar::iso_zone(text) {
        if matches!(zone, [90] | [122]) {
            return Ok(0);
        }
        zone
    } else {
        text
    };
    if ["UTC", "Etc/UTC", "Etc/GMT", "GMT"].iter().any(|name| {
        name.len() == text.len()
            && name
                .bytes()
                .zip(text)
                .all(|(b, &v)| v < 128 && b.eq_ignore_ascii_case(&(v as u8)))
    }) {
        return Ok(0);
    }
    let sign = match text.first() {
        Some(43) => 1,
        Some(45) => -1,
        _ => return Err(RANGE),
    };
    let pair = |a: u16, b: u16| -> Result<i16, Failure> {
        if !(48..=57).contains(&a) || !(48..=57).contains(&b) {
            return Err(RANGE);
        }
        Ok(((a - 48) * 10 + b - 48) as i16)
    };
    let (h, m) = match text {
        [_, a, b] => (pair(*a, *b)?, 0),
        [_, a, b, d, e] | [_, a, b, 58, d, e] => (pair(*a, *b)?, pair(*d, *e)?),
        _ => return Err(RANGE),
    };
    if h >= 24 || m >= 60 {
        return Err(RANGE);
    }
    Ok(sign * (h * 60 + m))
}

// The option getter and its conversion may each suspend. Keep the getter
// result rooted until conversion commits, and defer unit validation.
fn stringify(c: &mut Invocation<'_>, t: Time, arg: Slot) -> Step {
    format_options(c, IsoTarget::Point(t), arg)
}
enum IsoTarget<'a> {
    Civil(ruvex_calendar::PlainDateTime, civil::Annotation),
    Point(Time),
    Clock(ruvex_calendar::PlainTime),
    Span(&'a ruvex_calendar::duration::Duration),
}
fn format_options(c: &mut Invocation<'_>, target: IsoTarget<'_>, arg: Slot) -> Step {
    if arg == Value::Undefined {
        return match target {
            IsoTarget::Civil(t, annotation) => plain::text(c, format_args!("{t}{annotation}")),
            IsoTarget::Clock(t) => plain::text(c, format_args!("{t}")),
            IsoTarget::Point(t) => render(c, t, None, None),
            IsoTarget::Span(d) => span::format(c, *d, None, Trunc),
        };
    }
    let Value::Object(options) = arg else {
        return Err(TYPE);
    };
    const FIELDS: [&str; 4] = [
        "fractionalSecondDigits",
        "roundingMode",
        "smallestUnit",
        "timeZone",
    ];
    const AUTO: u64 = 10;
    const MINUTE: u64 = 11;
    const INVALID: u64 = 12;
    loop {
        if c.phase == 3 && matches!(target, IsoTarget::Clock(_) | IsoTarget::Civil(..)) {
            let step = match c.length {
                AUTO => 1,
                MINUTE => 60_000_000_000,
                0..=9 => 10i64.pow(9 - c.length as u32),
                _ => return Err(RANGE),
            };
            let mode = MODES[c.cursor].1;
            let (date, time, annotation) = match target {
                IsoTarget::Clock(t) => {
                    let rounded = Time::from_nanoseconds(t.nanos().into())
                        .and_then(|v| v.round(step as u64, mode))
                        .ok_or(RANGE)?;
                    (
                        None,
                        ruvex_calendar::PlainTime::wrapping(rounded.nanoseconds()),
                        civil::Annotation::NONE,
                    )
                }
                IsoTarget::Civil(t, annotation) => {
                    let rounded = t.round(step, mode).ok_or(RANGE)?;
                    (Some(rounded.date()), rounded.time(), annotation)
                }
                _ => return Err(TYPE),
            };
            let display = ClockDisplay {
                time,
                precision: match c.length {
                    AUTO => None,
                    MINUTE => Some(-1),
                    n => Some(n as i8),
                },
            };
            return if let Some(d) = date {
                plain::text(c, format_args!("{d}T{display}{annotation}"))
            } else {
                plain::text(c, format_args!("{display}"))
            };
        }
        if c.phase == 3
            && let IsoTarget::Span(d) = target
        {
            let precision = match c.length {
                AUTO => None,
                0..=9 => Some(c.length as usize),
                _ => return Err(RANGE),
            };
            return span::format(c, *d, precision, MODES[c.cursor].1);
        }
        if c.saved.is_none() {
            let Some(field) = c.descriptor_field(options, FIELDS[c.phase as usize])? else {
                return Ok(None);
            };
            c.saved = Some(field.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(StorageError::Kind)?;
        match c.phase {
            0 => {
                c.length = match v {
                    Value::Undefined => AUTO,
                    Value::Number(n) if (0.0..10.0).contains(&n) => n as u64,
                    Value::Number(_) => return Err(RANGE),
                    _ => {
                        let Some(s) = c.string_step(v)? else {
                            return Ok(None);
                        };
                        if !matches_text(c.string_units(s).ok_or(TYPE)?, "auto") {
                            return Err(RANGE);
                        }
                        AUTO
                    }
                };
            }
            1 => {
                let mode = if v == Value::Undefined {
                    Trunc
                } else {
                    let Some(s) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    let text = c.string_units(s).ok_or(TYPE)?;
                    MODES
                        .iter()
                        .find(|(name, _)| matches_text(text, name))
                        .ok_or(RANGE)?
                        .1
                };
                c.cursor = MODES
                    .iter()
                    .position(|&(_, m)| m == mode)
                    .ok_or(StorageError::Kind)?;
            }
            2 if v != Value::Undefined => {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                let unit = c.string_units(s).ok_or(TYPE)?;
                c.length = precision_for_unit(unit);
            }
            2 => {}
            _ => {
                let (precision, step) = match c.length {
                    INVALID => return Err(RANGE),
                    AUTO => (None, 1),
                    MINUTE => (Some(-1), 60_000_000_000),
                    n => (Some(n as i8), 10u64.pow(9 - n as u32)),
                };
                let IsoTarget::Point(t) = target else {
                    return Err(TYPE);
                };
                let rounded = t.round(step, MODES[c.cursor].1).ok_or(RANGE)?;
                let offset = if v == Value::Undefined {
                    None
                } else {
                    Some(display_offset(c, v, rounded)?)
                };
                return render(c, rounded, precision, offset);
            }
        }
        c.phase += 1;
        c.saved = None;
    }
}

pub(super) mod civil;
pub(super) mod clock;
pub(super) mod partial;
pub(super) mod plain;
#[cfg(all(feature = "temporal-provider", feature = "intl"))]
pub(super) fn calendar_id(d: ruvex_calendar::PlainDate) -> &'static str {
    calendar_name(d.calendar_key())
}
#[cfg(all(feature = "temporal-provider", feature = "intl"))]
pub(super) fn calendar_name(key: u8) -> &'static str {
    plain::projection::IDS[key as usize]
}
pub(super) mod span;
pub(super) fn duration(
    c: &mut Invocation<'_>,
    arg: Slot,
) -> Result<Option<ruvex_calendar::duration::Duration>, Failure> {
    use ruvex_calendar::duration::Duration;
    let Value::Object(h) = arg else {
        return Ok(Some(
            Duration::parse(c.string_units(arg).ok_or(TYPE)?).ok_or(RANGE)?,
        ));
    };
    if let Some(d) = span::read(c, h)? {
        return Ok(Some(d));
    }
    bag(c, h, [0; 10])
}
fn bag(
    c: &mut Invocation<'_>,
    h: ruvex_heap::Handle,
    mut fields: [i128; 10],
) -> Result<Option<ruvex_calendar::duration::Duration>, Failure> {
    use ruvex_calendar::duration::{Duration, UNITS};
    // Read named properties in observable alphabetical order. Persist both
    // the getter result and converted fields across guest calls.
    const ORDER: [usize; 10] = [3, 4, 8, 7, 5, 1, 9, 6, 2, 0];
    if c.saved.is_none() {
        scratch::begin(c, h)?;
    }
    while c.cursor < ORDER.len() {
        let index = ORDER[c.cursor];
        if c.phase == 0 {
            let Some(v) = c.descriptor_field(h, UNITS[index])? else {
                return Ok(None);
            };
            scratch::save(c, 1, v.unwrap_or(Value::Undefined))?;
            c.phase = 1;
        }
        let v = scratch::slot(c, 1)?;
        let n = if v == Value::Undefined {
            fields[index] as f64
        } else {
            let Some(n) = c.number_step(v)? else {
                return Ok(None);
            };
            if n as i128 as f64 != n {
                return Err(RANGE);
            }
            c.length = 1;
            n
        };
        scratch::save(c, c.cursor as u8 + 2, Value::Number(n))?;
        c.cursor += 1;
        c.phase = 0;
    }
    if c.length == 0 {
        return Err(TYPE);
    }
    for (pos, &index) in ORDER.iter().enumerate() {
        let Value::Number(n) = scratch::slot(c, pos as u8 + 2)? else {
            return Err(StorageError::Kind.into());
        };
        fields[index] = n as i128;
    }
    Ok(Some(Duration::new(fields).ok_or(RANGE)?))
}

// Only explicitly requested cycles change standalone display. Keep the
// underlying ISO date and wall time intact, including for hour 24.
struct HourCycle {
    twelve: bool,
    one_based: bool,
    pad: bool,
    fractional_digits: Option<u8>,
}
impl HourCycle {
    fn requested(c: &Invocation<'_>) -> Result<Option<Self>, Failure> {
        if c.output.is_none() {
            return Ok(None);
        }
        // Both options have already been read and validated in property order.
        let (twelve, one_based) = match scratch::dense::slot(c, 9)? {
            Value::Boolean(v) => (v, v),
            _ => {
                let value = scratch::dense::slot(c, 10)?;
                if value == Value::Undefined {
                    return Ok(None);
                }
                let id = c.string_units(value).ok_or(TYPE)?;
                (
                    matches_text(id, "h11") || matches_text(id, "h12"),
                    matches_text(id, "h12") || matches_text(id, "h24"),
                )
            }
        };
        let width = scratch::dense::slot(c, 18)?;
        let pad = if width == Value::Undefined {
            !twelve
        } else {
            matches_text(c.string_units(width).ok_or(TYPE)?, "2-digit")
        };
        let fractional_digits = match scratch::dense::slot(c, 21)? {
            Value::Number(n) => Some(n as u8),
            _ => None,
        };
        Ok(Some(Self {
            fractional_digits,
            twelve,
            one_based,
            pad,
        }))
    }

    fn display(self, time: ruvex_calendar::PlainTime) -> impl core::fmt::Display {
        LocalClock(self, time)
    }
}
struct LocalClock(HourCycle, ruvex_calendar::PlainTime);
impl core::fmt::Display for LocalClock {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Self(cycle, time) = self;
        let [hour, minute, second, ..] = time.fields();
        let modulus = if cycle.twelve { 12 } else { 24 };
        let mut h = hour % modulus;
        if h == 0 && cycle.one_based {
            h = modulus;
        }
        let width = if cycle.pad { 2 } else { 1 };
        write!(f, "{h:0width$}:{minute:02}:{second:02}")?;
        let mut fraction = time.nanos() % 1_000_000_000;
        if let Some(n) = cycle.fractional_digits {
            let digits = n as usize;
            fraction /= 10i64.pow(9 - u32::from(n));
            write!(f, ".{fraction:0digits$}")?;
        } else if fraction != 0 {
            let mut digits = 9;
            while fraction % 10 == 0 {
                fraction /= 10;
                digits -= 1;
            }
            write!(f, ".{fraction:0digits$}")?;
        }
        if cycle.twelve {
            f.write_str(if hour < 12 { " AM" } else { " PM" })?;
        }
        Ok(())
    }
}

struct ClockDisplay {
    time: ruvex_calendar::PlainTime,
    precision: Option<i8>,
}
impl core::fmt::Display for ClockDisplay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let [h, m, s, ..] = self.time.fields();
        match self.precision {
            None => self.time.fmt(f),
            Some(-1) => write!(f, "{h:02}:{m:02}"),
            Some(0) => write!(f, "{h:02}:{m:02}:{s:02}"),
            Some(n) => {
                let width = n as usize;
                let frac = self.time.nanos() % 1_000_000_000 / 10i64.pow(9 - n as u32);
                write!(f, "{h:02}:{m:02}:{s:02}.{frac:0width$}")
            }
        }
    }
}

pub(super) mod zoned;
fn epoch(c: &mut Invocation<'_>, arg: Slot) -> Result<Option<Time>, Failure> {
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
    Ok(Some(
        Time::from_nanoseconds(if negative { -n } else { n }).ok_or(RANGE)?,
    ))
}

// 0..9 are fractional digits, 10 is automatic, 11 minutes, 12 invalid.
fn precision_for_unit(unit: &[u16]) -> u64 {
    let unit = unit.strip_suffix(&[115]).unwrap_or(unit);
    [
        ("minute", 11),
        ("second", 0),
        ("millisecond", 3),
        ("microsecond", 6),
        ("nanosecond", 9),
    ]
    .into_iter()
    .find(|(name, _)| matches_text(unit, name))
    .map_or(12, |(_, d)| d)
}
