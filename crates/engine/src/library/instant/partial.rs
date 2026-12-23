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
    validate(d, ym)?;
    let h = if ym {
        let p = standard::year_month_prototype(c.heap)?;
        c.heap.year_month_object(p, d)?
    } else {
        let p = standard::month_day_prototype(c.heap)?;
        c.heap.month_day_object(p, d)?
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
    base: Option<Civil>,
) -> Result<Option<Civil>, Failure> {
    if let Value::Object(h) = v {
        if let Some(d) = read(c, h, ym)? {
            if base.is_some() {
                return Err(TYPE);
            }
            if options && plain::overflow(c)?.is_none() {
                return Ok(None);
            }
            return Ok(Some(d));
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
        let Some((date, _)) = plain::civil_fields(c, h, options, base, None, set)? else {
            return Ok(None);
        };
        return validate(date, ym).map(Some);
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
    validate(d, ym).map(Some)
}
fn first(c: &mut Invocation<'_>, v: Slot) -> Result<Option<Civil>, Failure> {
    if let Some(h) = c.output {
        return read(c, h, true);
    }
    let Some(a) = input(c, v, true, false, None)? else {
        return Ok(None);
    };
    let Some(Value::Object(h)) = make(c, a, true)? else {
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
    while c.cursor < 3 {
        if c.cursor == 2 {
            let calendar = c.argument(2)?;
            if calendar != Value::Undefined {
                let name = c.string_units(calendar).ok_or(TYPE)?;
                plain::calendar_support(name)?;
                if !Day::iso_id(name) {
                    return Err(RANGE);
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
    make(
        c,
        Civil {
            year,
            month: m.try_into().map_err(|_| RANGE)?,
            day: d.try_into().map_err(|_| RANGE)?,
        },
        ym,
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
            return make(c, d, ym);
        }
        YmCompare => {
            let Some(a) = first(c, arg)? else {
                return Ok(None);
            };
            let Some(b) = input(c, c.argument(1)?, true, false, None)? else {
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
    let Civil { year, month, day } = date;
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
            let Some((duration, _)) = plain::shift_options(c, arg)? else {
                return Ok(None);
            };
            let fields = duration.fields();
            if fields[2..].iter().any(|&v| v != 0) {
                return Err(RANGE);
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
            let Some(other) = first(c, arg)? else {
                return Ok(None);
            };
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
            return Ok(input(c, arg, ym, false, None)?.map(|d| Value::Boolean(date == d)));
        }
        YmWith | MdWith => {
            let Some(result) = input(c, arg, ym, true, Some(date))? else {
                return Ok(None);
            };
            return make(c, result, ym);
        }
        YmToPlainDate | MdToPlainDate => {
            let Value::Object(obj) = arg else {
                return Err(TYPE);
            };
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
            if !ym && display < 2 {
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
            if display >= 2 {
                return plain::text(c, format_args!("{buf}-{month:02}-{day:02}{suffix}"));
            }
            return plain::text(c, format_args!("{buf}-{month:02}"));
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(n.into())))
}
