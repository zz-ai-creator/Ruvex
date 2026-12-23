//! RelativeTimeFormat shares NumberFormat rounding and cardinal plural rules.
use super::*;
use alloc::vec::Vec;

pub(super) fn format(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(h, brand(c, Method::RelativeCtor)?)?
    else {
        return Err(TYPE);
    };
    let n = if let Some(Value::Number(n)) = c.saved {
        n
    } else {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Number(n));
        n
    };
    let Some(raw) = c.string_step(c.argument(1)?)? else {
        return Ok(None);
    };
    if !n.is_finite() {
        return Err(RANGE);
    }
    let name = ascii(c, raw)?;
    let unit = name.strip_suffix('s').unwrap_or(&name);
    if !matches!(
        unit,
        "second" | "minute" | "hour" | "day" | "week" | "month" | "quarter" | "year"
    ) {
        return Err(RANGE);
    }
    let field = |i| ascii(c, c.heap.direct_index(record, i)?.ok_or(UNKNOWN)?);
    let locale = field(0)?;
    let style = field(1)?;
    let auto = field(2)? == "auto";
    let system = field(3)?;
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    if auto && let Some(text) = provider.relative_pattern(&locale, unit, &style, n, None) {
        return decimal::finish(c, text, split.then_some(&[("literal", text.len())]));
    }
    let opts = crate::DecimalFormat {
        locale: &locale,
        numbering_system: &system,
        unit: None,
        currency: None,
        percent: false,
        notation: "standard",
        compact_long: false,
        increment: 1,
        integer: 1,
        minimum: 0,
        maximum: 3,
        significant: None,
        priority: "auto",
        grouping: "auto",
        sign: "auto",
        rounding: "halfExpand",
        strip: false,
    };
    let number = c.string_step(Value::Number(n.abs()))?.ok_or(UNKNOWN)?;
    let input = ascii(c, number)?;
    let category = provider.plural(opts, false, &input, None).ok_or(UNKNOWN)?;
    let pattern = provider
        .relative_pattern(&locale, unit, &style, n, Some(category))
        .ok_or(UNKNOWN)?;
    let Some((before, after)) = pattern.split_once("{0}") else {
        return decimal::finish(c, pattern, split.then_some(&[("literal", pattern.len())]));
    };
    let mut parts = Vec::new();
    let text = provider
        .decimal(opts, &input, split.then_some(&mut parts))
        .ok_or(RANGE)?;
    if !split {
        return Ok(Some(locale::text(
            c,
            &alloc::format!("{before}{text}{after}"),
        )?));
    }
    let array = c.heap.array()?;
    if !before.is_empty() {
        decimal::add_part(c, array, ("literal", before), None)?;
    }
    decimal::unit_parts(c, array, &text, &parts, unit)?;
    if !after.is_empty() {
        decimal::add_part(c, array, ("literal", after), None)?;
    }
    Ok(Some(Value::Object(array)))
}
