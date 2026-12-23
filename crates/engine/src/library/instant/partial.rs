//! ISO year-month and month-day values retain the reference date internally.
use super::*;
use ruvex_calendar::{Civil, PlainDate as Day, days_in_month, leap};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);
fn validate(d: Civil, ym: bool) -> Result<Civil, Failure> {
    d.epoch_day().ok_or(RANGE)?;
    if ym {
        if !((-271821, 4)..=(275760, 9)).contains(&(d.year, d.month)) {
            return Err(RANGE);
        }
    } else {
        Day::new(d).ok_or(RANGE)?;
    }
    Ok(d)
}
fn make(c: &mut Invocation<'_>, d: Civil, ym: bool) -> Step {
    make_key(c, d, ym, 0)
}
pub(super) fn make_key(c: &mut Invocation<'_>, d: Civil, ym: bool, key: u8) -> Step {
    validate(d, ym)?;
    let h = if ym {
        let p = standard::year_month_prototype(c.heap)?;
        c.heap.year_month_object(p, d, key)?
    } else {
        let p = standard::month_day_prototype(c.heap)?;
        c.heap.month_day_object(p, d, key)?
    };
    Ok(Some(Value::Object(h)))
}
pub(super) fn from_date(c: &mut Invocation<'_>, mut d: Civil, ym: bool) -> Step {
    if ym {
        d.day = 1
    } else {
        d.year = 1972
    }
    make(c, d, ym)
}
fn read(c: &Invocation<'_>, h: ruvex_heap::Handle, ym: bool) -> Result<Option<Civil>, Failure> {
    Ok(if ym {
        c.heap.year_month(h)?
    } else {
        c.heap.month_day(h)?
    })
}
fn input(
    c: &mut Invocation<'_>,
    v: Slot,
    ym: bool,
    options: bool,
    base: Option<(Civil, u8)>,
) -> Result<Option<(Civil, u8)>, Failure> {
    if let Value::Object(h) = v {
        if let Some(d) = read(c, h, ym)? {
            if base.is_some() {
                return Err(TYPE);
            }
            if options && plain::overflow(c)?.is_none() {
                return Ok(None);
            }
            return Ok(Some((d, c.heap.partial_calendar(h)?.ok_or(TYPE)?)));
        }
        if base.is_some()
            && (c.heap.plain_date(h)?.is_some()
                || c.heap.plain_date_time(h)?.is_some()
                || c.heap.zoned_date_time(h)?.is_some())
        {
            return Err(TYPE);
        }
        let set = if ym {
            plain::FieldSet::YearMonth
        } else {
            plain::FieldSet::MonthDay
        };
        #[cfg(feature = "temporal-provider")]
        let set = match base {
            Some((_, k)) if k != 0 => plain::FieldSet::PartialReplacement(ym, k),
            _ => set,
        };
        let Some((date, _)) = plain::civil_fields(c, h, options, base.map(|p| p.0), None, set)?
        else {
            return Ok(None);
        };
        let k = match scratch::slot(c, 1)? {
            Value::Number(k) => k as u8,
            _ => 0,
        };
        return validate(date, ym).map(|d| Some((d, k)));
    }
    if base.is_some() {
        return Err(TYPE);
    }
    let s = c.string_units(v).ok_or(TYPE)?;
    // A reduced ISO form cannot designate a non-ISO calendar. Only a
    // complete date can require calendar conversion by the runtime.
    if let Err(pending) = plain::calendar_support(s) {
        let base = s.split(|&u| u == u16::from(b'[')).next().unwrap_or(s);
        if Day::parse_iso(base).is_some() {
            #[cfg(feature = "temporal-provider")]
            if let Some(provider) = c.temporal_provider {
                let key = plain::projection::key(plain::annotation(s).ok_or(RANGE)?)?;
                let (year, month, day) = provider.partial_reference(s, ym).ok_or(RANGE)?;
                if options && plain::overflow(c)?.is_none() {
                    return Ok(None);
                }
                return Ok(Some((validate(Civil { year, month, day }, ym)?, key)));
            }
            return Err(pending);
        }
        return Err(RANGE);
    }
    let mut d = Civil::partial_iso(s, ym).ok_or(RANGE)?;
    if ym {
        d.day = 1
    } else {
        d.year = 1972
    }
    if options && plain::overflow(c)?.is_none() {
        return Ok(None);
    }
    validate(d, ym).map(|d| Some((d, 0)))
}
fn first(c: &mut Invocation<'_>, v: Slot) -> Result<Option<(Civil, u8)>, Failure> {
    if let Some(h) = c.output {
        return Ok(read(c, h, true)?.zip(c.heap.partial_calendar(h)?));
    }
    let Some(a) = input(c, v, true, false, None)? else {
        return Ok(None);
    };
    let Some(Value::Object(h)) = make_key(c, a.0, true, a.1)? else {
        return Err(TYPE);
    };
    c.output = Some(h);
    c.phase = 0;
    c.saved = None;
    c.cursor = 0;
    c.length = 0;
    Ok(Some(a))
}
fn construct(c: &mut Invocation<'_>, ym: bool) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        scratch::begin(c, c.callee)?
    }
    #[cfg(feature = "temporal-provider")]
    let mut key = 0;
    #[cfg(not(feature = "temporal-provider"))]
    let key = 0;
    while c.cursor < 3 {
        if c.cursor == 2 {
            let calendar = c.argument(2)?;
            if calendar != Value::Undefined {
                let name = c.string_units(calendar).ok_or(TYPE)?;
                if !Day::iso_id(name) {
                    #[cfg(feature = "temporal-provider")]
                    if c.temporal_provider.is_some() {
                        key = plain::projection::key(name)?;
                    } else {
                        plain::calendar_support(name)?;
                        return Err(RANGE);
                    }
                    #[cfg(not(feature = "temporal-provider"))]
                    {
                        plain::calendar_support(name)?;
                        return Err(RANGE);
                    }
                }
            }
        }
        let v = c.argument([0, 1, 3][c.cursor])?;
        let n = if c.cursor == 2 && v == Value::Undefined {
            if ym { 1. } else { 1972. }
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
    let mut parts = [0; 3];
    for (i, p) in parts.iter_mut().enumerate() {
        let Value::Number(n) = scratch::slot(c, i as u8 + 1)? else {
            return Err(TYPE);
        };
        *p = n as i32;
    }
    if !ym {
        parts.rotate_right(1)
    }
    let [year, m, d] = parts;
    make_key(
        c,
        Civil {
            year,
            month: m.try_into().map_err(|_| RANGE)?,
            day: d.try_into().map_err(|_| RANGE)?,
        },
        ym,
        key,
    )
}
pub(in crate::library) fn invoke(
    c: &mut Invocation<'_>,
    method: Method,
    arg: Slot,
    ym: bool,
) -> Step {
    use Method::*;
    match method {
        PlainMonthDay | PlainYearMonth => return construct(c, ym),
        YmFrom | MdFrom => {
            let Some(d) = input(c, arg, ym, true, None)? else {
                return Ok(None);
            };
            return make_key(c, d.0, ym, d.1);
        }
        YmCompare => {
            let Some((a, _)) = first(c, arg)? else {
                return Ok(None);
            };
            let Some((b, _)) = input(c, c.argument(1)?, true, false, None)? else {
                return Ok(None);
            };
            return Ok(Some(Value::Number(
                (a.year, a.month, a.day).cmp(&(b.year, b.month, b.day)) as i8 as f64,
            )));
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let date = read(c, h, ym)?.ok_or(TYPE)?;
    let key = c.heap.partial_calendar(h)?.ok_or(TYPE)?;
    let Civil { year, month, day } = date;
    #[cfg(feature = "temporal-provider")]
    if key != 0 {
        let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
        if matches!(method, YmCalendarId | MdCalendarId) {
            return plain::text(c, format_args!("{id}"));
        }
        if matches!(method, MdDay | MdMonthCode) {
            let field = if method == MdDay {
                PlainDay
            } else {
                PlainMonthCode
            };
            return plain::date_method(
                c,
                Day::new(date).ok_or(RANGE)?.with_calendar_key(key),
                field,
                arg,
            );
        }
        if matches!(
            method,
            YmEra
                | YmEraYear
                | YmYear
                | YmMonth
                | YmMonthsInYear
                | YmDaysInMonth
                | YmDaysInYear
                | YmInLeapYear
                | YmMonthCode
        ) {
            let f = c
                .temporal_provider
                .ok_or(PENDING)?
                .year_month_fields((year, month, day), id)
                .ok_or(RANGE)?;
            let n = match method {
                YmEra => {
                    return match f.era {
                        Some(bytes) => plain::projection::ascii(c, &bytes),
                        None => Ok(Some(Value::Undefined)),
                    };
                }
                YmEraYear => f.era_year,
                YmYear => Some(f.year),
                YmMonth => Some(f.month.into()),
                YmMonthsInYear => Some(f.months_in_year.into()),
                YmDaysInMonth => Some(f.days_in_month.into()),
                YmDaysInYear => Some(f.days_in_year.into()),
                YmInLeapYear => return Ok(Some(Value::Boolean(f.leap))),
                YmMonthCode => return plain::projection::ascii(c, &f.month_code),
                _ => return Err(PENDING),
            };
            return Ok(Some(
                n.map_or(Value::Undefined, |n| Value::Number(n.into())),
            ));
        }
    }
    let n = match method {
        YmEra | YmEraYear => return Ok(Some(Value::Undefined)),
        YmYear => year,
        YmMonth => month.into(),
        MdDay => day.into(),
        YmMonthsInYear => 12,
        YmDaysInMonth => days_in_month(year, month).into(),
        YmDaysInYear => 365 + i32::from(leap(year)),
        YmInLeapYear => return Ok(Some(Value::Boolean(leap(year)))),
        YmCalendarId | MdCalendarId => return plain::text(c, format_args!("iso8601")),
        YmMonthCode | MdMonthCode => return plain::text(c, format_args!("M{month:02}")),
        YmValueOf | MdValueOf => return Err(TYPE),
        YmAdd | YmSubtract => {
            let Some((duration, _reject)) = plain::shift_options(c, arg)? else {
                return Ok(None);
            };
            let fields = duration.fields();
            if fields[2..].iter().any(|&v| v != 0) {
                return Err(RANGE);
            }
            #[cfg(feature = "temporal-provider")]
            if key != 0 {
                let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
                let (year, month, day) = c
                    .temporal_provider
                    .ok_or(PENDING)?
                    .shift_year_month(
                        (year, month, day),
                        id,
                        fields,
                        method == YmSubtract,
                        _reject,
                    )
                    .ok_or(RANGE)?;
                return make_key(c, Civil { year, month, day }, true, key);
            }
            Day::new(Civil { day: 1, ..date }).ok_or(RANGE)?;
            let sign = if method == YmSubtract { -1 } else { 1 };
            let index =
                i128::from(year) * 12 + i128::from(month) - 1 + sign * (fields[0] * 12 + fields[1]);
            let year = index.div_euclid(12).try_into().map_err(|_| RANGE)?;
            return make(
                c,
                Civil {
                    year,
                    month: (index.rem_euclid(12) + 1) as u8,
                    day: 1,
                },
                true,
            );
        }
        YmUntil | YmSince => {
            let Some((other, other_key)) = first(c, arg)? else {
                return Ok(None);
            };
            if key != other_key {
                return Err(RANGE);
            }
            if c.saved.is_none() {
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 1.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?
                }
            }
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 { 0 } else { largest };
            if largest > smallest || smallest > 1 {
                return Err(RANGE);
            }
            let mut fields = [0; 10];
            #[cfg(feature = "temporal-provider")]
            if key != 0 {
                let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
                let units = ruvex_calendar::duration::UNITS;
                let opts = crate::DateDifference {
                    largest: units[largest],
                    smallest: units[smallest],
                    increment: inc as u32,
                    rounding: MODES[mode].0,
                    since: method == YmSince,
                };
                (fields[0], fields[1]) = c
                    .temporal_provider
                    .ok_or(PENDING)?
                    .year_month_difference(
                        (year, month, day),
                        (other.year, other.month, other.day),
                        id,
                        opts,
                    )
                    .ok_or(RANGE)?;
                return span::make(
                    c,
                    ruvex_calendar::duration::Duration::new(fields).ok_or(RANGE)?,
                );
            }
            if (year, month) != (other.year, other.month) {
                let start = Day::new(Civil { day: 1, ..date }).ok_or(RANGE)?;
                let end = Day::new(Civil { day: 1, ..other }).ok_or(RANGE)?;
                if inc != 1 || smallest == 0 {
                    // Calendar rounding needs both bounding dates even at an exact multiple.
                    let delta = i64::from(start.months_until(end).0);
                    let step = inc as i64 * if smallest == 0 { 12 } else { 1 };
                    let base = if largest == 0 && smallest == 1 {
                        delta / 12 * 12
                    } else {
                        0
                    };
                    let near = base + (delta - base) / step * step;
                    start
                        .shift(near + delta.signum() * step, 0, false)
                        .ok_or(RANGE)?;
                }
                let diff = start
                    .difference(
                        end,
                        largest,
                        smallest,
                        inc as u32,
                        MODES[mode].1,
                        method == YmSince,
                    )
                    .ok_or(RANGE)?;
                fields[..2].copy_from_slice(&diff[..2]);
            }
            return span::make(
                c,
                ruvex_calendar::duration::Duration::new(fields).ok_or(RANGE)?,
            );
        }
        YmEquals | MdEquals => {
            return Ok(input(c, arg, ym, false, None)?.map(|d| Value::Boolean((date, key) == d)));
        }
        YmWith | MdWith => {
            let Some(result) = input(c, arg, ym, true, Some((date, key)))? else {
                return Ok(None);
            };
            return make_key(c, result.0, ym, result.1);
        }
        YmToPlainDate | MdToPlainDate => {
            let Value::Object(obj) = arg else {
                return Err(TYPE);
            };
            #[cfg(feature = "temporal-provider")]
            if !ym && plain::projection::has_era(key) {
                return complete_month_day(c, obj, date, key);
            }
            if c.saved.is_none() {
                let Some(field) = c.descriptor_field(obj, if ym { "day" } else { "year" })? else {
                    return Ok(None);
                };
                c.saved = Some(field.unwrap_or(Value::Undefined))
            }
            let v = c.saved.ok_or(TYPE)?;
            if v == Value::Undefined {
                return Err(TYPE);
            }
            let Some(n) = c.number_step(v)? else {
                return Ok(None);
            };
            if !n.is_finite() || ym && n < 1. {
                return Err(RANGE);
            }
            #[cfg(feature = "temporal-provider")]
            if key != 0 {
                let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
                let (year, month, day) = c
                    .temporal_provider
                    .ok_or(PENDING)?
                    .complete_partial((year, month, day), id, ym, Some(n as i32), None)
                    .ok_or(RANGE)?;
                return plain::make(
                    c,
                    Day::new(Civil { year, month, day })
                        .ok_or(RANGE)?
                        .with_calendar_key(key),
                );
            }
            let year = if ym { year } else { n as i32 };
            let day = if ym { n as u8 } else { day }.min(days_in_month(year, month));
            return plain::make(c, Day::new(Civil { year, month, day }).ok_or(RANGE)?);
        }
        YmToString | MdToString | YmToJSON | MdToJSON | YmToLocaleString | MdToLocaleString => {
            let display = if matches!(method, YmToString | MdToString) {
                let Some(mode) = plain::option(
                    c,
                    arg,
                    "calendarName",
                    &["auto", "never", "always", "critical"],
                )?
                else {
                    return Ok(None);
                };
                mode
            } else {
                0
            };
            if key == 0 && !ym && display < 2 {
                return plain::text(c, format_args!("{month:02}-{day:02}"));
            }
            let suffix = match display {
                2 => "[u-ca=iso8601]",
                3 => "[!u-ca=iso8601]",
                _ => "",
            };
            let mut buf = alloc::string::String::new();
            buf.try_reserve_exact(16)
                .map_err(|_| StorageError::Allocation)?;
            use core::fmt::Write;
            if (0..=9999).contains(&year) {
                write!(buf, "{year:04}")
            } else {
                write!(buf, "{year:+07}")
            }
            .map_err(|_| StorageError::Kind)?;
            #[cfg(feature = "temporal-provider")]
            if key != 0 {
                let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
                if display == 1 {
                    return plain::text(c, format_args!("{buf}-{month:02}-{day:02}"));
                }
                let mark = if display == 3 { "!" } else { "" };
                return plain::text(
                    c,
                    format_args!("{buf}-{month:02}-{day:02}[{mark}u-ca={id}]"),
                );
            }
            if display >= 2 {
                return plain::text(c, format_args!("{buf}-{month:02}-{day:02}{suffix}"));
            }
            return plain::text(c, format_args!("{buf}-{month:02}"));
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(n.into())))
}

#[cfg(feature = "temporal-provider")]
fn complete_month_day(
    c: &mut Invocation<'_>,
    obj: ruvex_heap::Handle,
    date: Civil,
    key: u8,
) -> Step {
    if c.saved.is_none() {
        scratch::begin(c, obj)?
    }
    let names = ["era", "eraYear", "year"];
    while c.cursor < names.len() {
        let slot = c.cursor as u8 + 1;
        if c.phase == 0 {
            let Some(field) = c.descriptor_field(obj, names[c.cursor])? else {
                return Ok(None);
            };
            scratch::save(c, slot, field.unwrap_or(Value::Undefined))?;
            c.phase = 1;
        }
        let v = scratch::slot(c, slot)?;
        if v != Value::Undefined {
            let converted = if c.cursor == 0 {
                let Some(text) = c.string_step(v)? else {
                    return Ok(None);
                };
                text
            } else {
                let Some(n) = c.number_step(v)? else {
                    return Ok(None);
                };
                if !n.is_finite() {
                    return Err(RANGE);
                }
                Value::Number(n)
            };
            scratch::save(c, slot, converted)?;
        }
        c.phase = 0;
        c.cursor += 1;
    }
    let mut buf = [0u8; 19];
    let era = match (scratch::slot(c, 1)?, scratch::slot(c, 2)?) {
        (Value::Undefined, Value::Undefined) => None,
        (text @ Value::String(_), Value::Number(n)) => {
            let units = c.string_units(text).ok_or(TYPE)?;
            let dst = buf.get_mut(..units.len()).ok_or(RANGE)?;
            for (b, u) in dst.iter_mut().zip(units) {
                *b = u8::try_from(*u).map_err(|_| RANGE)?;
            }
            Some((core::str::from_utf8(dst).map_err(|_| RANGE)?, n as i32))
        }
        _ => return Err(TYPE),
    };
    let y = match scratch::slot(c, 3)? {
        Value::Number(n) => Some(n as i32),
        _ if era.is_some() => None,
        _ => return Err(TYPE),
    };
    let id = *plain::projection::IDS.get(key as usize).ok_or(RANGE)?;
    let (year, month, day) = c
        .temporal_provider
        .ok_or(PENDING)?
        .complete_partial((date.year, date.month, date.day), id, false, y, era)
        .ok_or(RANGE)?;
    plain::make(
        c,
        Day::new(Civil { year, month, day })
            .ok_or(RANGE)?
            .with_calendar_key(key),
    )
}
