//! Duration options are read in pairs so validation precedes the next getter.
use super::*;
use alloc::{string::String, vec::Vec};
use ruvex_calendar::duration::UNITS;
use ruvex_heap::Handle;
pub(super) const OPTIONS: &[&str] = &[
    "localeMatcher",
    "numberingSystem",
    "style",
    "years",
    "yearsDisplay",
    "months",
    "monthsDisplay",
    "weeks",
    "weeksDisplay",
    "days",
    "daysDisplay",
    "hours",
    "hoursDisplay",
    "minutes",
    "minutesDisplay",
    "seconds",
    "secondsDisplay",
    "milliseconds",
    "millisecondsDisplay",
    "microseconds",
    "microsecondsDisplay",
    "nanoseconds",
    "nanosecondsDisplay",
    "fractionalDigits",
];
pub(super) const FIELDS: &[&str] = &[
    "locale",
    "numberingSystem",
    "style",
    "years",
    "yearsDisplay",
    "months",
    "monthsDisplay",
    "weeks",
    "weeksDisplay",
    "days",
    "daysDisplay",
    "hours",
    "hoursDisplay",
    "minutes",
    "minutesDisplay",
    "seconds",
    "secondsDisplay",
    "milliseconds",
    "millisecondsDisplay",
    "microseconds",
    "microsecondsDisplay",
    "nanoseconds",
    "nanosecondsDisplay",
    "fractionalDigits",
];
pub(super) const SLOTS: u8 = OPTIONS.len() as u8 + 4;
pub(super) fn option(c: &mut Invocation<'_>, v: Slot) -> Result<bool, Failure> {
    let i = c.cursor as u8;
    let value = if i == 23 {
        let Some(n) = c.number_step(v)? else {
            return Ok(false);
        };
        if !(0.0..=9.0).contains(&n) {
            return Err(RANGE);
        }
        Value::Number(n as u8 as f64)
    } else {
        let Some(t) = c.string_step(v)? else {
            return Ok(false);
        };
        let a = ascii(c, t)?;
        let valid = match a.as_str() {
            "digital" => i == 2,
            "long" | "short" | "narrow" => i == 2 || i % 2 == 1,
            "numeric" => i >= 11 && i % 2 == 1,
            "2-digit" => matches!(i, 11 | 13 | 15),
            "always" | "auto" => i >= 4 && i.is_multiple_of(2),
            _ => false,
        };
        if !valid {
            return Err(RANGE);
        }
        t
    };
    save(c, i + 4, value)?;
    Ok(true)
}
fn text_or(c: &Invocation<'_>, i: u8, default: &str) -> Result<String, Failure> {
    match slot(c, i)? {
        Value::Undefined => Ok(String::from(default)),
        v => ascii(c, v),
    }
}
pub(super) fn unit(c: &mut Invocation<'_>, display: u8) -> Result<(), Failure> {
    let n = (display - 4) / 2;
    let base = text_or(c, 6, "short")?;
    let prev = n >= 5 && matches!(text_or(c, display + 1, "")?.as_str(), "numeric" | "2-digit");
    let explicit = slot(c, display + 3)? != Value::Undefined;
    let default = if base == "digital" {
        if n < 4 { "short" } else { "numeric" }
    } else if prev {
        "numeric"
    } else {
        &base
    };
    let style = text_or(c, display + 3, default)?;
    let numeric = matches!(style.as_str(), "numeric" | "2-digit");
    let fractional = n >= 7 && numeric;
    let always = !fractional && (explicit || ((base == "digital" || prev) && (4..=6).contains(&n)));
    let show = text_or(c, display + 4, if always { "always" } else { "auto" })?;
    if (prev && !numeric) || (fractional && show == "always") {
        return Err(RANGE);
    }
    let style = if prev && n <= 6 { "2-digit" } else { &style };
    let value = locale::text(c, style)?;
    save(c, display + 3, value)?;
    let value = locale::text(c, &show)?;
    save(c, display + 4, value)
}
pub(super) fn resolve(
    c: &mut Invocation<'_>,
    record: Handle,
    name: &str,
    system: &str,
) -> Result<(), Failure> {
    if slot(c, 2)? == Value::Null {
        for i in (4..=22).step_by(2) {
            unit(c, i)?
        }
    }
    for s in [name, system] {
        let v = locale::text(c, s)?;
        standard::append(c.heap, record, v)?
    }
    for i in 6..SLOTS {
        let v = match slot(c, i)? {
            Value::Undefined if i == 6 => locale::text(c, "short")?,
            v => v,
        };
        standard::append(c.heap, record, v)?
    }
    Ok(())
}
pub(super) fn format(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let Value::Object(receiver) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) = c
        .heap
        .private_element(receiver, brand(c, Method::DurationFormatCtor)?)?
    else {
        return Err(TYPE);
    };
    let Some(duration) = instant::duration(c, first)? else {
        return Ok(None);
    };
    render(c, record, duration.fields(), split)
}
pub(super) fn render(
    c: &mut Invocation<'_>,
    record: Handle,
    values: &[i128; 10],
    split: bool,
) -> Step {
    let field =
        |c: &Invocation<'_>, i: usize| c.heap.direct_index(record, i as u32)?.ok_or(UNKNOWN);
    let name = ascii(c, field(c, 0)?)?;
    let system = ascii(c, field(c, 1)?)?;
    let base = ascii(c, field(c, 2)?)?;
    let fraction = match field(c, 23)? {
        Value::Number(n) => Some(n as u8),
        _ => None,
    };
    let mut out = String::new();
    let array = if split { Some(c.heap.array()?) } else { None };
    // Adjacent numeric fields form one list element.
    let patterns = c
        .locale_provider
        .ok_or(UNKNOWN)?
        .list_patterns(
            &name,
            "unit",
            if base == "digital" { "short" } else { &base },
        )
        .ok_or(UNKNOWN)?;
    let matches = |i, text: &str| -> Result<bool, Failure> {
        Ok(c.string_units(field(c, i)?)
            .ok_or(UNKNOWN)?
            .iter()
            .copied()
            .eq(text.encode_utf16()))
    };
    let mut visible = [false; 10];
    let mut numeric = [false; 10];
    for (i, &v) in values.iter().enumerate() {
        let style = 3 + 2 * i;
        numeric[i] = matches(style, "numeric")? || matches(style, "2-digit")?;
        let fractional = (6..9).contains(&i) && matches(style + 2, "numeric")?;
        visible[i] = v != 0
            || (fractional && values[i + 1..].iter().any(|x| *x != 0))
            || matches(style + 1, "always")?;
        if fractional {
            break;
        }
    }
    // Numeric hours and seconds need a minute field even if its value is zero.
    if numeric[4] && visible[4] && visible[6] {
        visible[5] = true;
    }
    let mut groups = 0usize;
    let mut previous_clock = false;
    for (&show, &clock) in visible.iter().zip(&numeric) {
        if show {
            if !clock || !previous_clock {
                groups += 1;
            }
            previous_clock = clock;
        }
    }
    let mut group = 0;
    previous_clock = false;
    let mut parts = Vec::new();
    let mut i = 0;
    let mut negative = values.iter().any(|&x| x < 0);
    while i < 10 {
        if !visible[i] {
            i += 1;
            continue;
        }
        let unit = UNITS[i].trim_end_matches('s');
        let style = ascii(c, field(c, 3 + 2 * i)?)?;
        let clock = numeric[i];
        let mut input = alloc::format!("{}", values[i].abs());
        let mut sub = false;

        if (6..9).contains(&i) && ascii(c, field(c, 5 + 2 * i)?)? == "numeric" {
            sub = true;
            let mut scale = 1i128;
            let mut total = values[i].abs();
            for &v in &values[i + 1..] {
                total = total
                    .checked_mul(1000)
                    .and_then(|x| x.checked_add(v.abs()))
                    .ok_or(RANGE)?;
                scale *= 1000;
            }

            input = alloc::format!(
                "{}.{:0width$}",
                total / scale,
                total % scale,
                width = (9 - i) * 3
            );
        }
        i = if sub { 10 } else { i + 1 };

        if negative {
            input.insert(0, '-');
            negative = false;
        }
        if !out.is_empty() {
            let sep = if previous_clock && clock {
                ":"
            } else {
                group += 1;
                patterns[list::join_index(group, groups)].0
            };
            out.push_str(sep);
            if let Some(a) = array {
                decimal::add_part(c, a, ("literal", sep), None)?
            }
        }
        previous_clock = clock;
        let options = crate::DecimalFormat {
            locale: &name,
            numbering_system: &system,
            unit: (!clock).then_some((unit, style.as_str())),
            currency: None,
            percent: false,
            notation: "standard",
            compact_long: false,
            increment: 1,
            integer: if style == "2-digit" { 2 } else { 1 },
            minimum: if sub { fraction.unwrap_or(0) } else { 0 },
            maximum: if sub { fraction.unwrap_or(9) } else { 0 },
            significant: None,
            priority: "auto",
            grouping: if clock { "false" } else { "auto" },
            sign: "auto",
            rounding: "trunc",
            strip: false,
        };
        parts.clear();
        let value = c
            .locale_provider
            .ok_or(UNKNOWN)?
            .decimal(options, &input, split.then_some(&mut parts))
            .ok_or(RANGE)?;
        if value.len() > 4096 - out.len().min(4096) {
            return Err(StorageError::Limit.into());
        }
        out.push_str(&value);
        if let Some(a) = array {
            decimal::unit_parts(c, a, &value, &parts, unit)?;
        }
    }
    for j in (1..groups).rev() {
        let suffix = patterns[list::join_index(j, groups)].1;
        if !suffix.is_empty() {
            out.push_str(suffix);
            if let Some(a) = array {
                decimal::add_part(c, a, ("literal", suffix), None)?;
            }
        }
    }
    Ok(Some(if let Some(a) = array {
        Value::Object(a)
    } else {
        locale::text(c, &out)?
    }))
}
