//! Date and time option conversion shared by the standalone ISO fallback
//! and provider-backed localized rendering.
use super::*;
use scratch::dense::{save, slot};

pub(super) const OPTIONS: &[&str] = &[
    "localeMatcher",
    "calendar",
    "numberingSystem",
    "hour12",
    "hourCycle",
    "timeZone",
    "weekday",
    "era",
    "year",
    "month",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "fractionalSecondDigits",
    "timeZoneName",
    "formatMatcher",
    "dateStyle",
    "timeStyle",
];
pub(super) const SLOTS: u8 = 6 + OPTIONS.len() as u8;

pub(super) fn check_receiver(c: &Invocation<'_>, method: Method) -> Result<(), Failure> {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let valid = match method {
        Method::YmToLocaleString => c.heap.year_month(h)?.is_some(),
        Method::MdToLocaleString => c.heap.month_day(h)?.is_some(),
        Method::ZoneToLocaleString => c.heap.zoned_date_time(h)?.is_some(),
        Method::InstantLocale => c.heap.instant_value(h)?.is_some(),
        Method::PlainToLocaleString => c.heap.plain_date(h)?.is_some(),
        Method::CivilToLocaleString => c.heap.plain_date_time(h)?.is_some(),
        Method::ClockToLocaleString => c.heap.plain_time(h)?.is_some(),
        _ => false,
    };
    valid.then_some(()).ok_or(TYPE)
}

pub(super) fn option(
    c: &mut Invocation<'_>,
    method: Method,
    name: &str,
    v: Slot,
) -> Result<bool, Failure> {
    let value = if name == "hour12" {
        Value::Boolean(c.truthy(v))
    } else if name == "fractionalSecondDigits" {
        let Some(n) = c.number_step(v)? else {
            return Ok(false);
        };
        if !(1.0..=3.0).contains(&n) {
            return Err(RANGE);
        }
        Value::Number(n as u8 as f64)
    } else {
        let Some(s) = c.string_step(v)? else {
            return Ok(false);
        };
        let text = ascii(c, s)?;
        match (name, text.as_str()) {
            ("calendar" | "numberingSystem", t)
                if t.split('-').all(|p| {
                    (3..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric())
                }) =>
            {
                #[cfg(feature = "intl")]
                if c.locale_provider.is_some() {
                    let lower = t.to_ascii_lowercase();
                    let canonical = match (name, lower.as_str()) {
                        ("calendar", "islamicc") => "islamic-civil",
                        ("calendar", "ethiopic-amete-alem") => "ethioaa",
                        _ => lower.as_str(),
                    };
                    let tag = locale::text(c, canonical)?;
                    save(c, 6 + c.cursor as u8, tag)?;
                    return Ok(true);
                }
                s
            }
            ("timeZone", _) => {
                #[cfg(feature = "intl")]
                if let Some(provider) = c.locale_provider {
                    let name = provider.canonical_time_zone(&text).ok_or(RANGE)?;
                    let zone = locale::text(c, &name)?;
                    save(c, 6 + c.cursor as u8, zone)?;
                    return Ok(true);
                }
                let units = c.string_units(s).ok_or(TYPE)?;
                if method == Method::InstantLocale {
                    Value::Number(instant::zoned::instant_offset(c, units)?.into())
                } else {
                    // Plain values have no instant to project. Check the spelling
                    // without requiring regional data or shifting their fields.
                    if !ruvex_calendar::valid_zone_identifier(units) {
                        return Err(RANGE);
                    }
                    s
                }
            }
            ("localeMatcher", "lookup" | "best fit")
            | ("hourCycle", "h11" | "h12" | "h23" | "h24")
            | ("weekday" | "era" | "dayPeriod" | "month", "narrow" | "short" | "long")
            | ("year" | "month" | "day" | "hour" | "minute" | "second", "numeric" | "2-digit")
            | (
                "timeZoneName",
                "short" | "long" | "shortOffset" | "longOffset" | "shortGeneric" | "longGeneric",
            )
            | ("formatMatcher", "basic" | "best fit")
            | ("dateStyle" | "timeStyle", "full" | "long" | "medium" | "short") => s,
            _ => return Err(RANGE),
        }
    };
    save(c, 6 + c.cursor as u8, value)?;
    Ok(true)
}

pub(super) fn check_styles(c: &Invocation<'_>, method: Method) -> Result<(), Failure> {
    let date = slot(c, 24)? != Value::Undefined;
    let time = slot(c, 25)? != Value::Undefined;
    if date && method == Method::ClockToLocaleString
        || time
            && matches!(
                method,
                Method::PlainToLocaleString | Method::YmToLocaleString | Method::MdToLocaleString
            )
    {
        return Err(TYPE);
    }
    if date || time {
        // Component slots run from weekday through timeZoneName.
        for i in 12..=22 {
            if slot(c, i)? != Value::Undefined {
                return Err(TYPE);
            }
        }
    }
    Ok(())
}

pub(in crate::library) fn validate(
    c: &mut Invocation<'_>,
    method: Method,
    first: Slot,
) -> Result<bool, Failure> {
    check_receiver(c, method)?;
    if c.output.is_none() || slot(c, 2)? == Value::Undefined {
        if canonical_into(c, first, SLOTS)?.is_none() {
            return Ok(false);
        }
        let opts = match c.argument(1)? {
            Value::Null => return Err(TYPE),
            Value::Undefined => Value::Null,
            v @ Value::Object(_) => v,
            v => wrappers::wrap(c, v)?.ok_or(TYPE)?,
        };
        save(c, 2, opts)?;
        c.phase = 0;
        c.cursor = 0;
        c.saved = None;
    }
    if let Value::Object(opts) = slot(c, 2)?
        && let Some(&name) = OPTIONS.get(c.cursor)
    {
        if c.saved.is_none() {
            let Some(v) = c.descriptor_field(opts, name)? else {
                return Ok(false);
            };
            c.saved = Some(v.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(UNKNOWN)?;
        if v != Value::Undefined {
            if method == Method::ZoneToLocaleString && name == "timeZone" {
                return Err(TYPE);
            }
            if !option(c, method, name, v)? {
                return Ok(false);
            }
        }
        c.cursor += 1;
        c.phase = 0;
        c.saved = None;
        return Ok(false);
    }
    check_styles(c, method)?;
    Ok(true)
}
