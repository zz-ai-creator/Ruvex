//! Validate display-name options and canonicalize codes before provider lookup.
use super::*;
use ruvex_heap::Handle;

pub(super) const OPTIONS: &[&str] = &[
    "localeMatcher",
    "style",
    "type",
    "fallback",
    "languageDisplay",
];
pub(super) const FIELDS: &[&str] = &["locale", "style", "type", "fallback", "languageDisplay"];

pub(super) fn option(c: &mut Invocation<'_>, name: &str, v: Slot) -> Result<bool, Failure> {
    let Some(t) = c.string_step(v)? else {
        return Ok(false);
    };
    if !matches!(
        (name, ascii(c, t)?.as_str()),
        (
            "type",
            "language" | "region" | "script" | "currency" | "calendar" | "dateTimeField"
        ) | ("style", "long" | "short" | "narrow")
            | ("fallback", "code" | "none")
            | ("languageDisplay", "dialect" | "standard")
    ) {
        return Err(RANGE);
    }
    save(c, 5 + c.cursor as u8, t)?;
    Ok(true)
}
pub(super) fn resolve(c: &mut Invocation<'_>, record: Handle, tag: &str) -> Result<(), Failure> {
    let kind = slot(c, 7)?;
    if kind == Value::Undefined {
        return Err(TYPE);
    }
    let language = ascii(c, kind)? == "language";
    let loc = locale::text(c, tag)?;
    standard::append(c.heap, record, loc)?;
    for (i, default) in [(6, "long"), (7, ""), (8, "code"), (9, "dialect")] {
        let value = if i == 9 && !language {
            Value::Undefined
        } else {
            match slot(c, i)? {
                Value::Undefined => locale::text(c, default)?,
                v => v,
            }
        };
        standard::append(c.heap, record, value)?;
    }
    Ok(())
}
pub(super) fn of(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) = c
        .heap
        .private_element(h, brand(c, Method::DisplayNamesCtor)?)?
    else {
        return Err(TYPE);
    };
    let Some(t) = c.string_step(first)? else {
        return Ok(None);
    };
    let mut code = ascii(c, t)?;
    let field = |i| ascii(c, c.heap.direct_index(record, i)?.ok_or(UNKNOWN)?);
    let kind = field(2)?;
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let alpha = code.bytes().all(|b| b.is_ascii_alphabetic());
    match kind.as_str() {
        "language"
            if code
                .split('-')
                .all(|p| p.len() > 1 && p.bytes().all(|b| b.is_ascii_alphanumeric())) =>
        {
            code = provider.canonicalize(&code).ok_or(RANGE)?;
        }
        "region"
            if (code.len() == 2 && alpha)
                || (code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit())) =>
        {
            code.make_ascii_uppercase()
        }
        "script" if code.len() == 4 && alpha => {
            code.make_ascii_lowercase();
            code[..1].make_ascii_uppercase();
        }
        "currency" if code.len() == 3 && alpha => code.make_ascii_uppercase(),
        "calendar"
            if code.split('-').all(|p| {
                (3..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric())
            }) =>
        {
            code.make_ascii_lowercase()
        }
        "dateTimeField"
            if matches!(
                code.as_str(),
                "era"
                    | "year"
                    | "quarter"
                    | "month"
                    | "weekOfYear"
                    | "weekday"
                    | "day"
                    | "dayPeriod"
                    | "hour"
                    | "minute"
                    | "second"
                    | "timeZoneName"
            ) => {}
        _ => return Err(RANGE),
    }
    let name = provider.display_name(
        &field(0)?,
        &kind,
        &code,
        &field(1)?,
        kind == "language" && field(4)? == "dialect",
    );
    if name.is_none() && field(3)? == "none" {
        return Ok(Some(Value::Undefined));
    }
    Ok(Some(locale::text(c, name.as_deref().unwrap_or(&code))?))
}
