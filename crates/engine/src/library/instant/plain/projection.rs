//! Calendar-aware PlainDate projection with task-local provider data.
use super::*;
pub(in crate::library::instant) const IDS: &[&str] = &[
    "iso8601",
    "buddhist",
    "chinese",
    "coptic",
    "dangi",
    "ethioaa",
    "ethiopic",
    "gregory",
    "hebrew",
    "indian",
    "islamic-civil",
    "islamic-tbla",
    "islamic-umalqura",
    "japanese",
    "persian",
    "roc",
];
pub(in crate::library::instant) fn key(units: &[u16]) -> Result<u8, Failure> {
    let matches = |id: &str| {
        id.len() == units.len()
            && units
                .iter()
                .zip(id.bytes())
                .all(|(&a, b)| a < 128 && (a as u8).eq_ignore_ascii_case(&b))
    };
    let alias = if matches("islamicc") {
        Some("islamic-civil")
    } else if matches("ethiopic-amete-alem") {
        Some("ethioaa")
    } else {
        None
    };
    IDS.iter()
        .position(|&id| alias.map_or_else(|| matches(id), |a| a == id))
        .map(|i| i as u8)
        .ok_or(RANGE)
}
pub(in crate::library::instant) fn calendar_key(
    c: &Invocation<'_>,
    units: &[u16],
) -> Result<u8, Failure> {
    if let Ok(k) = key(units) {
        return Ok(k);
    }
    let name = c
        .temporal_provider
        .ok_or(PENDING)?
        .calendar_name(units)
        .ok_or(RANGE)?;
    IDS.iter()
        .position(|&id| id == name)
        .map(|n| n as u8)
        .ok_or(PENDING)
}
pub(in crate::library::instant) fn has_era(k: u8) -> bool {
    !matches!(
        IDS.get(k as usize),
        Some(&"chinese" | &"dangi" | &"iso8601") | None
    )
}
pub(super) fn bag_date(
    c: &Invocation<'_>,
    k: u8,
    base: Option<Civil>,
    reject: bool,
    zoned: bool,
    partial: Option<bool>,
) -> Result<Civil, Failure> {
    let id = IDS.get(k as usize).ok_or(PENDING)?;
    let year = match scratch::slot(c, 5)? {
        Value::Number(n) => Some(n as i32),
        _ => None,
    };
    let number = |slot| match scratch::slot(c, slot)? {
        Value::Number(n) => Ok::<_, Failure>(Some(n as u8)),
        _ => Ok(None),
    };
    let month = number(3)?;
    let day = if partial == Some(true) {
        None
    } else {
        number(2)?
    };
    let mut era_buf = [0u8; 19];
    let era = if matches!(*id, "chinese" | "dangi") {
        None
    } else {
        let first = if zoned { 17 } else { 13 };
        match (scratch::slot(c, first)?, scratch::slot(c, first + 1)?) {
            (Value::Undefined, Value::Undefined) => None,
            (Value::String(key), Value::Number(y)) => {
                let units = c.string_units(Value::String(key)).ok_or(TYPE)?;
                let dst = era_buf.get_mut(..units.len()).ok_or(RANGE)?;
                for (b, &u) in dst.iter_mut().zip(units) {
                    *b = u8::try_from(u).map_err(|_| RANGE)?;
                }
                Some((core::str::from_utf8(dst).map_err(|_| RANGE)?, y as i32))
            }
            _ => return Err(TYPE),
        }
    };
    if base.is_none()
        && ((partial != Some(true) && day.is_none())
            || (partial != Some(false) && year.is_none() && era.is_none()))
    {
        return Err(TYPE);
    }
    let mut buf = [0u8; 4];
    let code = scratch::slot(c, 4)?;
    let code = if code == Value::Undefined {
        None
    } else {
        let s = c.string_units(code).ok_or(TYPE)?;
        let b = buf.get_mut(..s.len()).ok_or(RANGE)?;
        for (dst, u) in b.iter_mut().zip(s) {
            *dst = u8::try_from(*u).map_err(|_| RANGE)?;
        }
        Some(core::str::from_utf8(b).map_err(|_| RANGE)?)
    };
    if base.is_none() && month.is_none() && code.is_none() {
        return Err(TYPE);
    }
    if partial == Some(false) && month.is_some() && year.is_none() && era.is_none() {
        return Err(TYPE);
    }
    let provider = c.temporal_provider.ok_or(PENDING)?;
    let fields = crate::DateFields {
        base: base.map(|d| (d.year, d.month, d.day)),
        year,
        month,
        code,
        era,
        day,
        reject,
    };
    let (year, month, day) = match partial {
        Some(ym) => provider.partial_from_fields(id, fields, ym),
        None => provider.date_from_fields(id, fields),
    }
    .ok_or(RANGE)?;
    Ok(Civil { year, month, day })
}
pub(super) fn parse(c: &Invocation<'_>, units: &[u16]) -> Result<Day, Failure> {
    let (year, month, day, id) = c
        .temporal_provider
        .ok_or(PENDING)?
        .annotated_date(units)
        .ok_or(RANGE)?;
    let k = IDS.iter().position(|&name| name == id).ok_or(PENDING)?;
    Ok(Day::new(Civil { year, month, day })
        .ok_or(RANGE)?
        .with_calendar_key(k as u8))
}
pub(in crate::library::instant) fn ascii(c: &mut Invocation<'_>, bytes: &[u8]) -> Step {
    let s = core::str::from_utf8(bytes)
        .map_err(|_| PENDING)?
        .trim_end_matches(char::from(0));
    text(c, format_args!("{s}"))
}
pub(super) fn invoke(c: &mut Invocation<'_>, d: Day, method: Method, arg: Slot) -> Step {
    use Method::*;
    let id = IDS.get(d.calendar_key() as usize).ok_or(PENDING)?;
    match method {
        PlainToYearMonth | PlainToMonthDay => {
            let ym = method == PlainToYearMonth;
            let Civil { year, month, day } = d.civil();
            let (year, month, day) = c
                .temporal_provider
                .ok_or(PENDING)?
                .project_partial((year, month, day), id, ym)
                .ok_or(RANGE)?;
            return partial::make_key(c, Civil { year, month, day }, ym, d.calendar_key());
        }
        PlainWith => {
            let Value::Object(h) = arg else {
                return Err(TYPE);
            };
            let Some((date, _)) = civil_fields(
                c,
                h,
                true,
                Some(d.civil()),
                None,
                FieldSet::Replacement(d.calendar_key()),
            )?
            else {
                return Ok(None);
            };
            return make(
                c,
                Day::new(date)
                    .ok_or(RANGE)?
                    .with_calendar_key(d.calendar_key()),
            );
        }
        PlainAdd | PlainSubtract => {
            let Some((span, reject)) = shift_options(c, arg)? else {
                return Ok(None);
            };
            let iso = d.civil();
            let (year, month, day) = c
                .temporal_provider
                .ok_or(PENDING)?
                .shift_date(
                    (iso.year, iso.month, iso.day),
                    id,
                    span.fields(),
                    method == PlainSubtract,
                    reject,
                )
                .ok_or(RANGE)?;
            return make(
                c,
                Day::new(Civil { year, month, day })
                    .ok_or(RANGE)?
                    .with_calendar_key(d.calendar_key()),
            );
        }
        PlainCalendarId => return text(c, format_args!("{id}")),
        PlainValueOf => return Err(TYPE),
        PlainCombine => return civil::combine(c, d, arg),
        PlainWithCalendar => {
            if let Value::Object(h) = arg
                && let Some(other) = c.heap.plain_date(h)?
            {
                return make(c, d.with_calendar_key(other.calendar_key()));
            }
            let units = c.string_units(arg).ok_or(TYPE)?;
            let k = if Day::iso_calendar(units) {
                0
            } else {
                calendar_key(c, units)?
            };
            return make(c, d.with_calendar_key(k));
        }
        PlainEquals => return Ok(input(c, arg, false)?.map(|other| Value::Boolean(d == other))),
        PlainToJSON | PlainToString => {
            let mode = if method == PlainToJSON {
                0
            } else {
                let Some(mode) = option(
                    c,
                    arg,
                    "calendarName",
                    &["auto", "never", "always", "critical"],
                )?
                else {
                    return Ok(None);
                };
                mode
            };
            if mode == 1 {
                return text(c, format_args!("{d}"));
            }
            let mark = if mode == 3 { "!" } else { "" };
            return text(c, format_args!("{d}[{mark}u-ca={id}]"));
        }
        _ => {}
    }
    let iso = d.civil();
    let f = c
        .temporal_provider
        .ok_or(PENDING)?
        .calendar_fields((iso.year, iso.month, iso.day), id)
        .ok_or(RANGE)?;
    let n = match method {
        PlainYear => Some(f.year),
        PlainMonth => Some(f.month.into()),
        PlainDay => Some(f.day.into()),
        PlainMonthCode => return ascii(c, &f.month_code),
        PlainEra => {
            return match f.era {
                Some(bytes) => ascii(c, &bytes),
                None => Ok(Some(Value::Undefined)),
            };
        }
        PlainEraYear => f.era_year,
        PlainDayOfWeek => Some(d.weekday().into()),
        PlainDayOfYear => Some(f.ordinal.into()),
        PlainWeekOfYear => f.week.map(i32::from),
        PlainYearOfWeek => f.week_year,
        PlainDaysInYear => Some(f.days_in_year.into()),
        PlainDaysInWeek => Some(7),
        PlainDaysInMonth => Some(f.days_in_month.into()),
        PlainMonthsInYear => Some(f.months_in_year.into()),
        PlainInLeapYear => return Ok(Some(Value::Boolean(f.leap))),
        _ => return Err(PENDING),
    };
    Ok(Some(
        n.map_or(Value::Undefined, |v| Value::Number(v.into())),
    ))
}
