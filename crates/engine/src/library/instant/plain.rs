//! ISO civil dates have no implicit time zone or wall clock.
use super::*;
use ruvex_calendar::{Civil, PlainDate as Day, days_in_month, duration::Duration as Span, leap};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);

pub(super) fn make(c: &mut Invocation<'_>, d: Day) -> Step {
    let p = standard::plain_date_prototype(c.heap)?;
    Ok(Some(Value::Object(c.heap.plain_date_object(p, d)?)))
}

pub(super) fn text(c: &mut Invocation<'_>, args: core::fmt::Arguments<'_>) -> Step {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    s.try_reserve_exact(64)
        .map_err(|_| StorageError::Allocation)?;
    s.write_fmt(args).map_err(|_| StorageError::Kind)?;
    let mut buf = c.heap.buffer(s.len())?;
    buf.extend(s.encode_utf16());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(buf)?,
    ))))
}

pub(super) fn annotation(units: &[u16]) -> Option<&[u16]> {
    units.split(|&x| x == 91).skip(1).find_map(|a| {
        let part = a.strip_prefix(&[33]).unwrap_or(a);
        part.strip_prefix(&b"u-ca=".map(u16::from))?
            .split(|&v| v == 93)
            .next()
    })
}
fn calendar_like_needs_provider(units: &[u16]) -> bool {
    provider_calendar_id(annotation(units).unwrap_or(units))
}

// An unrecognized or malformed date must fail before consulting an optional
// calendar. Reduced year-month and month-day forms only allow ISO.
pub(super) fn needs_date_calendar(text: &[u16]) -> Result<bool, Failure> {
    if !annotation(text).is_some_and(provider_calendar_id) {
        return Ok(false);
    }
    let base = text.split(|&u| u == u16::from(b'[')).next().unwrap_or(text);
    if Day::parse_iso(base).is_none() || !ruvex_calendar::valid_annotations(text) {
        return Err(RANGE);
    }
    Ok(true)
}

// Constructor arguments are identifiers, not calendar-like date strings.
// Only a bare, recognized identifier can require an optional provider.
pub(super) fn calendar_id_key(_c: &Invocation<'_>, name: &[u16]) -> Result<u8, Failure> {
    #[cfg(feature = "temporal-provider")]
    if _c.temporal_provider.is_some() {
        return projection::key(name);
    }
    if provider_calendar_id(name) {
        return Err(PENDING);
    }
    Day::iso_id(name).then_some(0).ok_or(RANGE)
}

pub(super) fn constructor_calendar(c: &Invocation<'_>, value: Slot) -> Result<u8, Failure> {
    if value == Value::Undefined {
        return Ok(0);
    }
    calendar_id_key(c, c.string_units(value).ok_or(TYPE)?)
}

fn provider_calendar_id(name: &[u16]) -> bool {
    [
        "buddhist",
        "chinese",
        "coptic",
        "dangi",
        "ethioaa",
        "ethiopic-amete-alem",
        "ethiopic",
        "gregory",
        "hebrew",
        "indian",
        "islamic",
        "islamic-civil",
        "islamicc",
        "islamic-tbla",
        "islamic-umalqura",
        "japanese",
        "persian",
        "roc",
    ]
    .iter()
    .any(|id| {
        name.iter()
            .map(|&x| if (65..=90).contains(&x) { x + 32 } else { x })
            .eq(id.bytes().map(u16::from))
    })
}
pub(super) fn calendar_like(c: &Invocation<'_>, v: Slot) -> Result<(), Failure> {
    if let Value::Object(h) = v
        && (c.heap.year_month(h)?.is_some()
            || c.heap.month_day(h)?.is_some()
            || c.heap.plain_date(h)?.is_some()
            || c.heap
                .plain_date_time(h)?
                .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
                .is_some())
    {
        return Ok(());
    }
    let name = c.string_units(v).ok_or(TYPE)?;
    if calendar_like_needs_provider(name) {
        return Err(PENDING);
    }
    Day::iso_calendar(name).then_some(()).ok_or(RANGE)
}

#[cfg(feature = "temporal-provider")]
pub(super) mod projection;
pub(super) fn parse(c: &Invocation<'_>, value: Slot) -> Result<Day, Failure> {
    if let Value::Object(h) = value {
        return c
            .heap
            .plain_date(h)?
            .or(c
                .heap
                .plain_date_time(h)?
                .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
                .map(|t| t.date()))
            .ok_or(PENDING);
    }
    let units = c.string_units(value).ok_or(TYPE)?;
    if needs_date_calendar(units)? {
        #[cfg(feature = "temporal-provider")]
        return projection::parse(c, units);
        #[cfg(not(feature = "temporal-provider"))]
        return Err(PENDING);
    }
    #[cfg(feature = "temporal-provider")]
    if let Some(p) = c.temporal_provider {
        let (year, month, day) = p.date(units).ok_or(RANGE)?;
        return Day::new(Civil { year, month, day }).ok_or(RANGE);
    }
    Day::parse_iso(units).ok_or(RANGE)
}

fn construct(c: &mut Invocation<'_>) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        scratch::begin(c, c.callee)?;
    }
    while c.cursor < 3 {
        let Some(n) = c.number_step(c.argument(c.cursor as u32)?)? else {
            return Ok(None);
        };
        if !n.is_finite() {
            return Err(RANGE);
        }
        scratch::save(c, c.cursor as u8 + 1, Value::Number(n))?;
        c.cursor += 1;
    }
    let _key = constructor_calendar(c, c.argument(3)?)?;
    let mut fields = [0; 3];
    for (i, v) in fields.iter_mut().enumerate() {
        let Value::Number(n) = scratch::slot(c, i as u8 + 1)? else {
            return Err(StorageError::Kind.into());
        };
        *v = n as i32;
    }
    let [year, m, d] = fields;
    let date = Day::new(Civil {
        year,
        month: m.try_into().map_err(|_| RANGE)?,
        day: d.try_into().map_err(|_| RANGE)?,
    })
    .ok_or(RANGE)?;
    #[cfg(feature = "temporal-provider")]
    let date = date.with_calendar_key(_key);
    make(c, date)
}

fn shifted(d: Day, s: Span, negative: bool, reject: bool) -> Result<Day, Failure> {
    let [y, m, w, day, ..] = *s.fields();
    let mut clock = *s.fields();
    clock[..4].fill(0);
    let carry = Span::new(clock).and_then(|x| x.time_ns()).ok_or(RANGE)? / 86400000000000;
    let sign = if negative { -1 } else { 1 };
    d.shift(
        ((y * 12 + m) * sign).try_into().map_err(|_| RANGE)?,
        ((w * 7 + day + carry) * sign)
            .try_into()
            .map_err(|_| RANGE)?,
        reject,
    )
    .ok_or(RANGE)
}

pub(super) fn option(
    c: &mut Invocation<'_>,
    opts: Slot,
    key: &str,
    choices: &[&str],
) -> Result<Option<usize>, Failure> {
    if opts == Value::Undefined {
        return Ok(Some(0));
    }
    let Value::Object(h) = opts else {
        return Err(TYPE);
    };
    if c.phase == 0 {
        let Some(v) = c.descriptor_field(h, key)? else {
            return Ok(None);
        };
        c.saved = Some(v.unwrap_or(Value::Undefined));
        c.phase = 1;
    }
    let v = c.saved.ok_or(TYPE)?;
    if v == Value::Undefined {
        return Ok(Some(0));
    }
    let Some(s) = c.string_step(v)? else {
        return Ok(None);
    };
    let units = c.string_units(s).ok_or(TYPE)?;
    Ok(Some(
        choices
            .iter()
            .position(|name| matches_text(units, name))
            .ok_or(RANGE)?,
    ))
}

pub(super) fn overflow(c: &mut Invocation<'_>) -> Result<Option<bool>, Failure> {
    let opts = c.argument(1)?;
    Ok(option(c, opts, "overflow", &["constrain", "reject"])?.map(|n| n == 1))
}

// Preserve each property before conversion so a suspended guest getter or
// valueOf cannot cause any preceding observable operation to be repeated.
fn input(c: &mut Invocation<'_>, value: Slot, options: bool) -> Result<Option<Day>, Failure> {
    fields(c, value, options, None)
}
fn fields(
    c: &mut Invocation<'_>,
    value: Slot,
    options: bool,
    base: Option<Civil>,
) -> Result<Option<Day>, Failure> {
    let Value::Object(h) = value else {
        if base.is_some() {
            return Err(TYPE);
        }
        return parse(c, value).map(Some);
    };
    if let Some(d) = c.heap.plain_date(h)?.or(c
        .heap
        .plain_date_time(h)?
        .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
        .map(|dt| dt.date()))
    {
        if base.is_some() {
            return Err(TYPE);
        }
        return Ok(Some(d));
    }
    Ok(bag(c, h, options, base, None, FieldSet::Date)?.map(|(d, _)| d))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldSet {
    #[cfg(feature = "temporal-provider")]
    Replacement(u8),
    #[cfg(feature = "temporal-provider")]
    ZonedReplacement(u8),
    #[cfg(feature = "temporal-provider")]
    PartialReplacement(bool, u8),
    Date,
    Relative,
    Zoned,
    YearMonth,
    MonthDay,
}
// Each field has a stable scratch slot. The traversal follows observable
// property order, independent of the layout of the converted values.
pub(super) fn bag(
    c: &mut Invocation<'_>,
    h: ruvex_heap::Handle,
    options: bool,
    base: Option<Civil>,
    clock: Option<ruvex_calendar::PlainTime>,
    zone_field: FieldSet,
) -> Result<Option<(Day, ruvex_calendar::PlainTime)>, Failure> {
    let Some((date, time)) = civil_fields(c, h, options, base, clock, zone_field)? else {
        return Ok(None);
    };
    let date = Day::new(date).ok_or(RANGE)?;
    #[cfg(feature = "temporal-provider")]
    if let Value::Number(k) = scratch::slot(c, 1)?
        && matches!(
            zone_field,
            FieldSet::Date
                | FieldSet::Zoned
                | FieldSet::Relative
                | FieldSet::Replacement(_)
                | FieldSet::ZonedReplacement(_)
        )
    {
        return Ok(Some((date.with_calendar_key(k as u8), time)));
    }
    Ok(Some((date, time)))
}
pub(super) fn civil_fields(
    c: &mut Invocation<'_>,
    h: ruvex_heap::Handle,
    options: bool,
    base: Option<Civil>,
    clock: Option<ruvex_calendar::PlainTime>,
    zone_field: FieldSet,
) -> Result<Option<(Civil, ruvex_calendar::PlainTime)>, Failure> {
    use ruvex_calendar::PlainTime;
    #[cfg(feature = "temporal-provider")]
    let replacing = matches!(
        zone_field,
        FieldSet::Replacement(_) | FieldSet::ZonedReplacement(_) | FieldSet::PartialReplacement(..)
    );
    #[cfg(not(feature = "temporal-provider"))]
    let replacing = false;
    #[cfg(feature = "temporal-provider")]
    let partial = match zone_field {
        FieldSet::YearMonth => Some(true),
        FieldSet::MonthDay => Some(false),
        FieldSet::PartialReplacement(ym, _) => Some(ym),
        _ => None,
    };
    let zoned = matches!(zone_field, FieldSet::Zoned | FieldSet::Relative);
    #[cfg(feature = "temporal-provider")]
    let zoned = zoned || matches!(zone_field, FieldSet::ZonedReplacement(_));
    if base.is_some()
        && (c.heap.year_month(h)?.is_some()
            || c.heap.month_day(h)?.is_some()
            || c.heap.plain_time(h)?.is_some())
    {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        scratch::begin(c, h)?
    }
    fn read_clock(
        c: &Invocation<'_>,
        clock: Option<PlainTime>,
        reject: bool,
    ) -> Result<PlainTime, Failure> {
        let mut time = clock.unwrap_or_else(|| PlainTime::wrapping(0));
        if clock.is_some() {
            let mut fields = time.fields();
            for (i, value) in fields.iter_mut().enumerate() {
                if let Value::Number(n) = scratch::slot(c, 7 + i as u8)? {
                    *value = if reject {
                        n as i64
                    } else {
                        (n as i64).clamp(0, PlainTime::LIMIT[i] - 1)
                    };
                }
            }
            time = PlainTime::new(fields).ok_or(RANGE)?;
        }
        Ok(time)
    }
    let keys = [
        "calendar",
        "day",
        "month",
        "monthCode",
        "year",
        "overflow",
        "hour",
        "minute",
        "second",
        "millisecond",
        "microsecond",
        "nanosecond",
        "offset",
        "timeZone",
        "disambiguation",
        "offset",
        "era",
        "eraYear",
    ];
    #[cfg(not(feature = "temporal-provider"))]
    let year_month = zone_field == FieldSet::YearMonth;
    #[cfg(feature = "temporal-provider")]
    let year_month = partial == Some(true);
    let order: &[usize] = if year_month {
        &[0, 16, 17, 2, 3, 4, 5]
    } else if zoned && base.is_some() {
        &[0, 1, 16, 17, 6, 10, 9, 7, 2, 3, 11, 12, 8, 4, 14, 15, 5]
    } else if zoned {
        &[0, 1, 16, 17, 6, 10, 9, 7, 2, 3, 11, 12, 8, 13, 4, 14, 15, 5]
    } else if clock.is_some() {
        &[0, 1, 16, 17, 6, 10, 9, 7, 2, 3, 11, 8, 4, 5]
    } else {
        &[0, 1, 16, 17, 2, 3, 4, 5]
    };
    let count = if options {
        order.len()
    } else {
        order.len() - if zoned { 3 } else { 1 }
    };
    while c.cursor < count {
        let i = order[c.cursor];
        // Zoned records keep era fields beyond the time zone and option slots.
        let slot = if matches!(i, 16 | 17) {
            #[cfg(feature = "temporal-provider")]
            let read =
                matches!(scratch::slot(c,1)?,Value::Number(k) if projection::has_era(k as u8));
            #[cfg(not(feature = "temporal-provider"))]
            let read = false;
            if !read {
                c.cursor += 1;
                continue;
            }
            if zoned { i as u8 + 1 } else { (i - 3) as u8 }
        } else {
            i as u8 + 1
        };
        if i == if zoned { 14 } else { 5 }
            && let Some(old) = base
            && c.phase == 0
        {
            if c.length == 0 {
                return Err(TYPE);
            }
            // The provider merges calendar fields after option conversion.
            if !replacing {
                // A supplied month or monthCode replaces both original month fields.
                for (index, n) in [
                    (2, i32::from(old.day)),
                    (5, old.year),
                    (3, i32::from(old.month)),
                ] {
                    if index == 2 && zone_field == FieldSet::YearMonth {
                        continue;
                    }
                    if scratch::slot(c, index)? == Value::Undefined
                        && (index != 3 || scratch::slot(c, 4)? == Value::Undefined)
                    {
                        scratch::save(c, index, Value::Number(n.into()))?;
                    }
                }
            }
        }
        if c.phase == 0 {
            let obj = if matches!(i, 5 | 14 | 15) {
                match c.argument(1)? {
                    Value::Object(handle) => Some(handle),
                    Value::Undefined => None,
                    _ => return Err(TYPE),
                }
            } else {
                Some(h)
            };
            let v = if let Some(handle) = obj {
                let Some(field) = c.descriptor_field(handle, keys[i])? else {
                    return Ok(None);
                };
                field.unwrap_or(Value::Undefined)
            } else {
                Value::Undefined
            };
            scratch::save(c, slot, v)?;
            c.phase = 1;
        }
        if i == 0 && base.is_some() {
            if scratch::slot(c, slot)? != Value::Undefined {
                return Err(TYPE);
            }
            let Some(zone) = c.descriptor_field(h, "timeZone")? else {
                return Ok(None);
            };
            if !matches!(zone, None | Some(Value::Undefined)) {
                return Err(TYPE);
            }
        }
        #[cfg(feature = "temporal-provider")]
        if i == 0
            && let FieldSet::Replacement(key)
            | FieldSet::ZonedReplacement(key)
            | FieldSet::PartialReplacement(_, key) = zone_field
        {
            scratch::save(c, slot, Value::Number(key.into()))?;
            c.phase = 0;
            c.cursor += 1;
            continue;
        }
        let v = scratch::slot(c, slot)?;
        if i == 13 && zone_field == FieldSet::Zoned && v == Value::Undefined {
            return Err(TYPE);
        }
        if v != Value::Undefined {
            if ((1..=12).contains(&i) && i != 5) || i >= 16 {
                c.length = 1;
            }
            match i {
                0 => {
                    #[cfg(feature = "temporal-provider")]
                    if (matches!(
                        zone_field,
                        FieldSet::Date | FieldSet::Zoned | FieldSet::Relative
                    ) || partial.is_some())
                        && c.temporal_provider.is_some()
                        && let Some(s) = c.string_units(v)
                        && calendar_like_needs_provider(s)
                    {
                        let k = projection::calendar_key(c, s)?;
                        scratch::save(c, slot, Value::Number(k.into()))?;
                    } else {
                        calendar_like(c, v)?;
                    }
                    #[cfg(not(feature = "temporal-provider"))]
                    calendar_like(c, v)?;
                }
                3 => {
                    let Some(text) = c.primitive_step(v, true)? else {
                        return Ok(None);
                    };
                    let units = c.string_units(text).ok_or(TYPE)?;
                    if !matches!(units, [77, 48..=57, 48..=57] | [77, 48..=57, 48..=57, 76]) {
                        return Err(RANGE);
                    }
                    scratch::save(c, slot, text)?;
                }
                13 => {
                    zoned::zone(c, v)?;
                }
                12 | 14 | 15 => {
                    let converted = if i == 12 {
                        c.primitive_step(v, true)?
                    } else {
                        c.string_step(v)?
                    };
                    let Some(text) = converted else {
                        return Ok(None);
                    };
                    let key = c.string_units(text).ok_or(TYPE)?;
                    if i == 12 {
                        let offset = ruvex_calendar::ExplicitOffset::numeric(key).ok_or(RANGE)?;
                        scratch::save(c, slot, Value::Number(offset as f64))?;
                    } else {
                        let names = if i == 14 {
                            ["compatible", "earlier", "later", "reject"]
                        } else {
                            ["reject", "prefer", "ignore", "use"]
                        };
                        let index = names
                            .iter()
                            .position(|s| matches_text(key, s))
                            .ok_or(RANGE)?;
                        scratch::save(c, slot, Value::Number(index as f64))?;
                    }
                }
                5 | 16 => {
                    let Some(text) = c.string_step(v)? else {
                        return Ok(None);
                    };
                    scratch::save(c, slot, text)?;
                }
                _ => {
                    let Some(n) = c.number_step(v)? else {
                        return Ok(None);
                    };
                    if !n.is_finite() || (matches!(i, 1 | 2) && n < 1.0) {
                        return Err(RANGE);
                    }
                    // A month-day uses the supplied year only for leap-day
                    // regulation. Reduce before narrowing even for large Numbers.
                    let n = if i == 4
                        && zone_field == FieldSet::MonthDay
                        && !matches!(scratch::slot(c, 1)?, Value::Number(_))
                    {
                        n % 400.0
                    } else {
                        n
                    };
                    scratch::save(c, slot, Value::Number((n as i64) as f64))?;
                }
            }
        }
        c.phase = 0;
        c.cursor += 1;
    }
    let reject = if options && scratch::slot(c, 6)? != Value::Undefined {
        let key = c.string_units(scratch::slot(c, 6)?).ok_or(TYPE)?;
        if matches_text(key, "reject") {
            true
        } else if matches_text(key, "constrain") {
            false
        } else {
            return Err(RANGE);
        }
    } else {
        false
    };
    #[cfg(feature = "temporal-provider")]
    if (matches!(
        zone_field,
        FieldSet::Date | FieldSet::Zoned | FieldSet::Relative
    ) || partial.is_some()
        || replacing)
        && let Value::Number(k) = scratch::slot(c, 1)?
    {
        let date = projection::bag_date(c, k as u8, base, reject, zoned, partial)?;
        return Ok(Some((date, read_clock(c, clock, reject)?)));
    }
    let y = match scratch::slot(c, 5)? {
        Value::Number(n) => n,
        _ if zone_field == FieldSet::MonthDay => 1972.,
        _ => return Err(TYPE),
    };
    let day = if zone_field == FieldSet::YearMonth {
        1.
    } else if let Value::Number(n) = scratch::slot(c, 2)? {
        n
    } else {
        return Err(TYPE);
    };
    let mut month = match scratch::slot(c, 3)? {
        Value::Number(n) => Some(n as i32),
        _ => None,
    };
    let code = scratch::slot(c, 4)?;
    if code != Value::Undefined {
        let [77, a @ 48..=57, b @ 48..=57] = c.string_units(code).ok_or(TYPE)? else {
            return Err(RANGE);
        };
        let m = i32::from((a - 48) * 10 + b - 48);
        if !(1..=12).contains(&m) || month.is_some_and(|n| n != m) {
            return Err(RANGE);
        }
        month = Some(m);
    }
    let m = month.ok_or(TYPE)?;
    let year = y as i32;
    let month = m.min(12) as u8;
    let last = days_in_month(year, month);
    if reject && (m > 12 || day > f64::from(last)) {
        return Err(RANGE);
    }
    let date = Civil {
        year: if zone_field == FieldSet::MonthDay {
            1972
        } else {
            year
        },
        month,
        day: (day as u8).min(last),
    };
    let time = read_clock(c, clock, reject)?;
    Ok(Some((date, time)))
}

// Root the converted first operand before reading a second operand or options.
fn first_date(c: &mut Invocation<'_>, arg: Slot) -> Result<Option<Day>, Failure> {
    if !matches!(arg, Value::Object(_)) {
        return parse(c, arg).map(Some);
    }
    let a = if let Some(h) = c.output {
        c.heap.plain_date(h)?.ok_or(TYPE)?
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
        a
    };
    Ok(Some(a))
}

pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    match method {
        PlainDate => return construct(c),
        PlainFrom => {
            if let Value::Object(h) = arg
                && c.heap.plain_date(h)?.is_none()
                && c.heap
                    .plain_date_time(h)?
                    .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
                    .is_none()
            {
                let Some(d) = input(c, arg, true)? else {
                    return Ok(None);
                };
                return make(c, d);
            }
            let d = parse(c, arg)?;
            if overflow(c)?.is_none() {
                return Ok(None);
            }
            return make(c, d);
        }
        PlainCompare => {
            let Some(a) = first_date(c, arg)? else {
                return Ok(None);
            };
            let Some(b) = input(c, c.argument(1)?, false)? else {
                return Ok(None);
            };
            return Ok(Some(Value::Number(
                a.epoch_day().cmp(&b.epoch_day()) as i8 as f64
            )));
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let d = c.heap.plain_date(h)?.ok_or(TYPE)?;
    date_method(c, d, method, arg)
}
pub(super) fn date_method(c: &mut Invocation<'_>, d: Day, method: Method, arg: Slot) -> Step {
    use Method::*;
    #[cfg(feature = "temporal-provider")]
    if (d.calendar_key() != 0 && !matches!(method, PlainUntil | PlainSince | PlainZone))
        || (method == PlainWithCalendar
            && c.temporal_provider.is_some()
            && c.string_units(arg).is_some())
    {
        return projection::invoke(c, d, method, arg);
    }
    let Civil { year, month, day } = d.civil();
    let n = match method {
        PlainEra | PlainEraYear => return Ok(Some(Value::Undefined)),
        PlainYear => year,
        PlainMonth => month.into(),
        PlainDay => day.into(),
        PlainCalendarId => return text(c, format_args!("iso8601")),
        PlainMonthCode => return text(c, format_args!("M{month:02}")),
        PlainDayOfWeek => d.weekday().into(),
        PlainDayOfYear => d.ordinal().into(),
        PlainWeekOfYear => d.week().1.into(),
        PlainYearOfWeek => d.week().0,
        PlainDaysInYear => 365 + i32::from(leap(year)),
        PlainDaysInWeek => 7,
        PlainDaysInMonth => days_in_month(year, month).into(),
        PlainMonthsInYear => 12,
        PlainInLeapYear => return Ok(Some(Value::Boolean(leap(year)))),
        PlainValueOf => return Err(TYPE),
        PlainZone => return zoned::from_date(c, d, arg),
        PlainToYearMonth | PlainToMonthDay => {
            return partial::from_date(c, d.civil(), method == PlainToYearMonth);
        }
        PlainCombine => return civil::combine(c, d, arg),
        PlainWithCalendar => {
            calendar_like(c, arg)?;
            return make(c, d);
        }
        PlainWith => {
            let Some(date) = fields(c, arg, true, Some(d.civil()))? else {
                return Ok(None);
            };
            return make(c, date);
        }
        PlainEquals => return Ok(input(c, arg, false)?.map(|other| Value::Boolean(d == other))),
        PlainToJSON | PlainToLocaleString | PlainToString => {
            if method == PlainToString {
                let Some(display) = option(
                    c,
                    arg,
                    "calendarName",
                    &["auto", "never", "always", "critical"],
                )?
                else {
                    return Ok(None);
                };
                if display >= 2 {
                    let mark = if display == 3 { "!" } else { "" };
                    return text(c, format_args!("{d}[{mark}u-ca=iso8601]"));
                }
            }
            return text(c, format_args!("{d}"));
        }
        PlainAdd | PlainSubtract => {
            let Some((s, reject)) = shift_options(c, arg)? else {
                return Ok(None);
            };
            return make(c, shifted(d, s, method == PlainSubtract, reject)?);
        }
        PlainUntil | PlainSince => {
            let Some(other) = first_date(c, arg)? else {
                return Ok(None);
            };
            #[cfg(feature = "temporal-provider")]
            if d.calendar_key() != other.calendar_key() {
                return Err(RANGE);
            }
            if c.saved.is_none() {
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 3.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?;
                }
            }
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 {
                smallest.min(3)
            } else {
                largest
            };
            let mut fields = [0; 10];
            fields[..4].copy_from_slice(&date_difference(
                c,
                d,
                other,
                [largest, inc, mode, smallest],
                method == PlainSince,
            )?);
            return span::make(c, Span::new(fields).ok_or(RANGE)?);
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(n.into())))
}

// Named zones resolve the time remainder separately, but their whole dates
// must use the same calendar arithmetic as PlainDate.until and .since.
pub(super) fn date_difference(
    _c: &Invocation<'_>,
    start: Day,
    end: Day,
    [largest, inc, mode, smallest]: [usize; 4],
    since: bool,
) -> Result<[i128; 4], Failure> {
    let increment = inc.try_into().map_err(|_| RANGE)?;
    #[cfg(feature = "temporal-provider")]
    if start.calendar_key() != 0 {
        const UNITS: [&str; 4] = ["year", "month", "week", "day"];
        let options = crate::DateDifference {
            largest: UNITS.get(largest).ok_or(RANGE)?,
            smallest: UNITS.get(smallest).ok_or(RANGE)?,
            increment,
            rounding: MODES[mode].0,
            since,
        };
        let iso = |date: Day| {
            let v = date.civil();
            (v.year, v.month, v.day)
        };
        let id = projection::IDS
            .get(start.calendar_key() as usize)
            .ok_or(PENDING)?;
        return _c
            .temporal_provider
            .ok_or(PENDING)?
            .date_difference(iso(start), iso(end), id, options)
            .ok_or(RANGE);
    }
    start
        .difference(end, largest, smallest, increment, MODES[mode].1, since)
        .ok_or(RANGE)
}

pub(super) fn shift_options(
    c: &mut Invocation<'_>,
    arg: Slot,
) -> Result<Option<(Span, bool)>, Failure> {
    let s = if let Some(h) = c.output {
        span::read(c, h)?.ok_or(TYPE)?
    } else {
        let Some(s) = duration(c, arg)? else {
            return Ok(None);
        };
        if c.argument(1)? == Value::Undefined {
            return Ok(Some((s, false)));
        }
        // Keep the converted duration rooted while option getters run.
        let Some(Value::Object(h)) = span::make(c, s)? else {
            return Err(TYPE);
        };
        c.output = Some(h);
        c.phase = 0;
        c.saved = None;
        s
    };
    let Some(reject) = overflow(c)? else {
        return Ok(None);
    };
    Ok(Some((s, reject)))
}
