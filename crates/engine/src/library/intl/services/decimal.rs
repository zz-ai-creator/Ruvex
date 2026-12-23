//! Decimal notation, fraction precision and bound number formatting.
use super::*;
use ruvex_heap::Handle;
pub(super) const FIELDS: &[&str] = &[
    "locale",
    "numberingSystem",
    "style",
    "currency",
    "currencyDisplay",
    "currencySign",
    "unit",
    "unitDisplay",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "useGrouping",
    "notation",
    "compactDisplay",
    "signDisplay",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
];
pub(super) const OPTIONS: &[&str] = &[
    "localeMatcher",
    "numberingSystem",
    "style",
    "currency",
    "currencyDisplay",
    "currencySign",
    "unit",
    "unitDisplay",
    "notation",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
    "compactDisplay",
    "useGrouping",
    "signDisplay",
];
pub(super) const SLOTS: u8 = 25;
const INTEGER: u8 = 13;
const MIN: u8 = 14;
const MAX: u8 = 15;
const SIG_MIN: u8 = 16;
const SIG_MAX: u8 = 17;
const INCREMENT: u8 = 18;
const ROUND: u8 = 19;
const PRIORITY: u8 = 20;
const TRAIL: u8 = 21;
const GROUP: u8 = 23;
const SIGN: u8 = 24;
fn valid_unit(s: &str) -> bool {
    let simple = |x: &str| {
        matches!(
            x,
            "acre"
                | "bit"
                | "byte"
                | "celsius"
                | "centimeter"
                | "day"
                | "degree"
                | "fahrenheit"
                | "fluid-ounce"
                | "foot"
                | "gallon"
                | "gigabit"
                | "gigabyte"
                | "gram"
                | "hectare"
                | "hour"
                | "inch"
                | "kilobit"
                | "kilobyte"
                | "kilogram"
                | "kilometer"
                | "liter"
                | "megabit"
                | "megabyte"
                | "meter"
                | "microsecond"
                | "mile"
                | "mile-scandinavian"
                | "milliliter"
                | "millimeter"
                | "millisecond"
                | "minute"
                | "month"
                | "nanosecond"
                | "ounce"
                | "percent"
                | "petabyte"
                | "pound"
                | "second"
                | "stone"
                | "terabit"
                | "terabyte"
                | "week"
                | "yard"
                | "year"
        )
    };
    match s.split_once("-per-") {
        Some((a, b)) => simple(a) && simple(b),
        None => simple(s),
    }
}
pub(super) fn validate_style(c: &Invocation<'_>, next: &str) -> Result<(), Failure> {
    if slot(c, 6)? != Value::Undefined {
        match ascii(c, slot(c, 6)?)?.as_str() {
            "currency" if next == "currencyDisplay" && slot(c, 7)? == Value::Undefined => {
                return Err(TYPE);
            }
            "unit" if next == "unitDisplay" && slot(c, 10)? == Value::Undefined => {
                return Err(TYPE);
            }
            _ => {}
        }
    }
    Ok(())
}
pub(super) fn option(
    c: &mut Invocation<'_>,
    name: &str,
    v: Slot,
    plural: bool,
) -> Result<bool, Failure> {
    let dest = if plural {
        match name {
            "notation" => 12,
            "compactDisplay" => 22,
            _ => c.cursor as u8 + 9,
        }
    } else {
        c.cursor as u8 + 4
    };
    let value = if dest == INCREMENT {
        let Some(n) = c.number_step(v)? else {
            return Ok(false);
        };
        if !(1.0..=5000.0).contains(&n)
            || !matches!(
                n as u16,
                1 | 2 | 5 | 10 | 20 | 25 | 50 | 100 | 200 | 250 | 500 | 1000 | 2000 | 2500 | 5000
            )
        {
            return Err(RANGE);
        }
        Value::Number(n as u16 as f64)
    } else if matches!(dest, INTEGER | MIN | MAX | SIG_MIN | SIG_MAX) {
        let Some(n) = c.number_step(v)? else {
            return Ok(false);
        };
        let valid = if matches!(dest, INTEGER | SIG_MIN | SIG_MAX) {
            (1.0..=21.0).contains(&n)
        } else {
            (0.0..=100.0).contains(&n)
        };
        if !valid {
            return Err(RANGE);
        }
        Value::Number(n as u8 as f64)
    } else if dest == GROUP && !c.truthy(v) {
        Value::Boolean(false)
    } else if dest == GROUP && v == Value::Boolean(true) {
        locale::text(c, "always")?
    } else {
        let Some(s) = c.string_step(v)? else {
            return Ok(false);
        };
        match (name, ascii(c, s)?.as_str()) {
            ("currency", code)
                if code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                locale::text(c, &code.to_ascii_uppercase())?
            }
            ("unit", unit) if valid_unit(unit) => s,
            ("currencyDisplay", "symbol" | "narrowSymbol" | "code" | "name")
            | ("currencySign", "standard" | "accounting")
            | ("unitDisplay", "short" | "narrow" | "long")
            | ("compactDisplay", "short" | "long")
            | ("roundingPriority", "auto" | "morePrecision" | "lessPrecision")
            | ("style", "decimal" | "currency" | "percent" | "unit")
            | ("notation", "standard" | "scientific" | "engineering" | "compact")
            | ("useGrouping", "auto" | "min2" | "always")
            | ("signDisplay", "auto" | "always" | "never" | "exceptZero" | "negative")
            | (
                "roundingMode",
                "ceil" | "floor" | "trunc" | "expand" | "halfCeil" | "halfFloor" | "halfEven"
                | "halfExpand" | "halfTrunc",
            )
            | ("trailingZeroDisplay", "auto" | "stripIfInteger") => s,
            ("useGrouping", "true" | "false") => Value::Undefined,
            _ => return Err(RANGE),
        }
    };
    save(c, dest, value)?;
    Ok(true)
}
fn default_text(c: &mut Invocation<'_>, index: u8, default: &str) -> Result<Slot, Failure> {
    match slot(c, index)? {
        Value::Undefined => locale::text(c, default),
        v => Ok(v),
    }
}
pub(super) fn resolve(c: &mut Invocation<'_>, record: Handle) -> Result<(), Failure> {
    let style = default_text(c, 6, "decimal")?;
    let notation = default_text(c, 12, "standard")?;
    let kind = ascii(c, style)?;
    let currency = kind == "currency";
    let unit = kind == "unit";
    let compact = ascii(c, notation)? == "compact";
    let increment = match slot(c, INCREMENT)? {
        Value::Number(n) => n,
        _ => 1.0,
    };
    let (low, high) = if currency && ascii(c, notation)? == "standard" {
        let n = f64::from(
            c.locale_provider
                .ok_or(UNKNOWN)?
                .currency_digits(&ascii(c, slot(c, 7)?)?),
        );
        (n, n)
    } else if kind == "percent" {
        (0., 0.)
    } else {
        (0., 3.)
    };
    let high = if increment != 1.0 { low } else { high };
    let min = match slot(c, MIN)? {
        Value::Number(n) => n,
        _ => match slot(c, MAX)? {
            Value::Number(n) => low.min(n),
            _ => low,
        },
    };
    let max = match slot(c, MAX)? {
        Value::Number(n) => n,
        _ => min.max(high),
    };
    let has_sig = slot(c, SIG_MIN)? != Value::Undefined || slot(c, SIG_MAX)? != Value::Undefined;
    let mut priority = default_text(c, PRIORITY, "auto")?;
    let auto = ascii(c, priority)? == "auto";
    let compact_default = compact
        && auto
        && !has_sig
        && slot(c, MIN)? == Value::Undefined
        && slot(c, MAX)? == Value::Undefined;
    if compact_default {
        priority = locale::text(c, "morePrecision")?;
    }
    let both = !auto || compact_default;
    let use_sig = has_sig || both;
    let use_frac = !has_sig || both;
    let sig_min = match slot(c, SIG_MIN)? {
        Value::Number(n) => n,
        _ => 1.0,
    };
    let sig_max = match slot(c, SIG_MAX)? {
        Value::Number(n) => n,
        _ if compact_default => 2.0,
        _ => 21.0,
    };
    let (min, max) = if compact_default {
        (0.0, 0.0)
    } else {
        (min, max)
    };
    if (use_frac && min > max) || sig_min > sig_max {
        return Err(RANGE);
    }
    if increment != 1.0 {
        if use_sig {
            return Err(TYPE);
        }
        if min != max {
            return Err(RANGE);
        }
    }
    let integer = match slot(c, INTEGER)? {
        Value::Number(n) => n,
        _ => 1.0,
    };
    let fields = [
        style,
        if currency {
            slot(c, 7)?
        } else {
            Value::Undefined
        },
        if currency {
            default_text(c, 8, "symbol")?
        } else {
            Value::Undefined
        },
        if currency {
            default_text(c, 9, "standard")?
        } else {
            Value::Undefined
        },
        if unit { slot(c, 10)? } else { Value::Undefined },
        if unit {
            default_text(c, 11, "short")?
        } else {
            Value::Undefined
        },
        Value::Number(integer),
        if use_frac {
            Value::Number(min)
        } else {
            Value::Undefined
        },
        if use_frac {
            Value::Number(max)
        } else {
            Value::Undefined
        },
        if use_sig {
            Value::Number(sig_min)
        } else {
            Value::Undefined
        },
        if use_sig {
            Value::Number(sig_max)
        } else {
            Value::Undefined
        },
        default_text(c, GROUP, if compact { "min2" } else { "auto" })?,
        notation,
        if compact {
            default_text(c, 22, "short")?
        } else {
            Value::Undefined
        },
        default_text(c, SIGN, "auto")?,
        Value::Number(increment),
        default_text(c, ROUND, "halfExpand")?,
        priority,
        default_text(c, TRAIL, "auto")?,
    ];
    for v in fields {
        standard::append(c.heap, record, v)?;
    }
    Ok(())
}
pub(super) fn format(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let (owner, method) = if split {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        (h, Method::NumberFormatCtor)
    } else {
        (c.callee, Method::NumberFormatValue)
    };
    let mut parts = split.then(alloc::vec::Vec::new);
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(owner, brand(c, method)?)?
    else {
        return Err(TYPE);
    };
    let Some(v) = c.primitive_step(first, false)? else {
        return Ok(None);
    };
    let output = render(c, record, v, &mut parts, false)?;
    finish(c, &output, parts.as_deref())
}
pub(super) fn render(
    c: &mut Invocation<'_>,
    record: Handle,
    v: Slot,
    parts: &mut Option<alloc::vec::Vec<(&'static str, usize)>>,
    range: bool,
) -> Result<alloc::string::String, Failure> {
    if matches!(v, Value::String(_)) {
        c.with_string_work(v, v, |units, _, budget| {
            if units.len() > 4096 {
                return Err(StorageError::Limit.into());
            }
            *budget = budget
                .checked_sub(units.len() as u64)
                .ok_or(StorageError::Limit)?;
            Ok(())
        })?;
    }
    let number = match v {
        Value::BigInt { .. } => v,
        _ => Value::Number(c.number_step(v)?.ok_or(UNKNOWN)?),
    };
    if range && matches!(number,Value::Number(n) if n.is_nan()) {
        return Err(RANGE);
    }
    with_options(c, record, |c, opts| {
        let provider = c.locale_provider.ok_or(UNKNOWN)?;
        if matches!(v, Value::String(_))
            && let Ok(raw) = ascii(c, v)
        {
            let trimmed = raw.trim();
            if let Some(value) = provider.decimal(opts, trimmed, parts.as_mut()) {
                return Ok(value);
            }
        }
        let input = if matches!(number,Value::Number(n) if n==0.0 && n.is_sign_negative()) {
            alloc::string::String::from("-0")
        } else {
            let s = c.string_step(number)?.ok_or(UNKNOWN)?;
            ascii(c, s)?
        };
        let output = provider
            .decimal(opts, &input, parts.as_mut())
            .ok_or(RANGE)?;
        Ok(output)
    })
}
pub(super) fn with_options<T>(
    c: &mut Invocation<'_>,
    record: Handle,
    f: impl FnOnce(&mut Invocation<'_>, crate::DecimalFormat<'_>) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let field = |i| c.heap.direct_index(record, i)?.ok_or(UNKNOWN);
    let style = ascii(c, field(2)?)?;
    let notation = ascii(c, field(14)?)?;
    if !matches!(style.as_str(), "decimal" | "percent" | "currency" | "unit") {
        return Err(UNKNOWN);
    }
    let digits = |i| match field(i)? {
        Value::Number(n) => Ok(n as u8),
        _ => Err(UNKNOWN),
    };
    let grouping = match field(13)? {
        Value::Boolean(false) => alloc::string::String::from("false"),
        s => ascii(c, s)?,
    };
    let sign = ascii(c, field(16)?)?;
    let (code, display, unit, width);
    let opts = crate::DecimalFormat {
        locale: &ascii(c, field(0)?)?,
        numbering_system: &ascii(c, field(1)?)?,
        unit: if style == "unit" {
            unit = ascii(c, field(6)?)?;
            width = ascii(c, field(7)?)?;
            Some((&unit, &width))
        } else {
            None
        },
        currency: if style == "currency" {
            code = ascii(c, field(3)?)?;
            display = ascii(c, field(4)?)?;
            Some((&code, &display, ascii(c, field(5)?)? == "accounting"))
        } else {
            None
        },
        percent: style == "percent",
        notation: &notation,
        compact_long: notation == "compact" && ascii(c, field(15)?)? == "long",
        increment: match field(17)? {
            Value::Number(n) => n as u16,
            _ => return Err(UNKNOWN),
        },
        integer: digits(8)?,
        minimum: if field(9)? == Value::Undefined {
            0
        } else {
            digits(9)?
        },
        maximum: if field(10)? == Value::Undefined {
            0
        } else {
            digits(10)?
        },
        significant: if field(11)? == Value::Undefined {
            None
        } else {
            Some((digits(11)?, digits(12)?))
        },
        priority: &ascii(c, field(19)?)?,
        grouping: &grouping,
        sign: &sign,
        rounding: &ascii(c, field(18)?)?,
        strip: ascii(c, field(20)?)? == "stripIfInteger",
    };
    f(c, opts)
}
pub(super) fn finish(
    c: &mut Invocation<'_>,
    output: &str,
    parts: Option<&[(&str, usize)]>,
) -> Step {
    let Some(parts) = parts else {
        return Ok(Some(locale::text(c, output)?));
    };
    if output.len() > 4096 || parts.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let result = c.heap.array()?;
    let mut start = 0;
    for &(kind, end) in parts {
        let piece = output
            .get(start..end)
            .filter(|s| !s.is_empty())
            .ok_or(UNKNOWN)?;
        add_part(c, result, (kind, piece), None)?;
        start = end;
    }
    if start != output.len() {
        return Err(UNKNOWN);
    }
    Ok(Some(Value::Object(result)))
}
type Part<'a> = (&'a str, &'a str);

fn pieces<'a>(
    value: &'a str,
    marks: &[(&'static str, usize)],
) -> Result<alloc::vec::Vec<Part<'a>>, Failure> {
    if value.len() > 4096 || marks.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let mut start = 0;
    let mut out = alloc::vec::Vec::new();
    out.try_reserve_exact(marks.len())
        .map_err(|_| StorageError::Allocation)?;
    for &(kind, end) in marks {
        out.push((
            kind,
            value
                .get(start..end)
                .filter(|s| !s.is_empty())
                .ok_or(UNKNOWN)?,
        ));
        start = end;
    }
    if start != value.len() {
        return Err(UNKNOWN);
    }
    Ok(out)
}

pub(super) fn unit_parts(
    c: &mut Invocation<'_>,
    array: Handle,
    text: &str,
    parts: &[(&str, usize)],
    unit: &str,
) -> Result<(), Failure> {
    let mut start = 0;
    let label = locale::text(c, unit)?;
    for &(kind, end) in parts {
        let piece = text
            .get(start..end)
            .filter(|v| !v.is_empty())
            .ok_or(UNKNOWN)?;
        let obj = c.heap.object()?;
        for (key, value) in [
            ("type", locale::text(c, kind)?),
            ("value", locale::text(c, piece)?),
            ("unit", label),
        ] {
            let mut k = c.heap.buffer(key.len())?;
            k.extend(key.encode_utf16());
            c.heap.define_initial(obj, k, Data::ordinary(value))?;
        }
        standard::append(c.heap, array, Value::Object(obj))?;
        start = end;
    }
    if start != text.len() {
        return Err(UNKNOWN);
    }
    Ok(())
}
pub(super) fn add_part(
    c: &mut Invocation<'_>,
    array: Handle,
    (kind, piece): Part<'_>,
    source: Option<&str>,
) -> Result<(), Failure> {
    let obj = c.heap.object()?;
    for (name, s) in [("type", kind), ("value", piece)]
        .into_iter()
        .chain(source.map(|s| ("source", s)))
    {
        let mut key = c.heap.buffer(name.len())?;
        key.extend(name.encode_utf16());
        let text = locale::text(c, s)?;
        c.heap.define_initial(obj, key, Data::ordinary(text))?;
    }
    standard::append(c.heap, array, Value::Object(obj))?;
    Ok(())
}

pub(super) fn range(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) = c
        .heap
        .private_element(h, brand(c, Method::NumberFormatCtor)?)?
    else {
        return Err(TYPE);
    };
    let second = c.argument(1)?;
    if first == Value::Undefined || second == Value::Undefined {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        let Some(v) = c.primitive_step(first, false)? else {
            return Ok(None);
        };
        if matches!(v, Value::Symbol(_)) {
            return Err(TYPE);
        }
        c.saved = Some(v);
        c.phase = 0;
    }
    let Some(right) = c.primitive_step(second, false)? else {
        return Ok(None);
    };
    let left = c.saved.ok_or(UNKNOWN)?;
    for v in [left, right] {
        if matches!(v, Value::Symbol(_)) {
            return Err(TYPE);
        }
    }
    let mut lm = Some(alloc::vec::Vec::new());
    let mut rm = Some(alloc::vec::Vec::new());
    let l = render(c, record, left, &mut lm, true)?;
    let r = render(c, record, right, &mut rm, true)?;
    let a = pieces(&l, lm.as_deref().ok_or(UNKNOWN)?)?;
    let b = pieces(&r, rm.as_deref().ok_or(UNKNOWN)?)?;
    let field = |i| ascii(c, c.heap.direct_index(record, i)?.ok_or(UNKNOWN)?);
    let (pattern, approx) = c
        .locale_provider
        .ok_or(UNKNOWN)?
        .number_range_patterns(&field(0)?, &field(1)?);
    let array = if split { Some(c.heap.array()?) } else { None };
    let mut output = alloc::string::String::new();
    let mut bytes = 0usize;
    let mut emit = |kind: &str, value: &str, source: &str| -> Result<(), Failure> {
        if value.is_empty() {
            return Ok(());
        }
        bytes = bytes
            .checked_add(value.len())
            .filter(|n| *n <= 4096)
            .ok_or(StorageError::Limit)?;
        if let Some(result) = array {
            add_part(c, result, (kind, value), Some(source))?
        } else {
            output
                .try_reserve(value.len())
                .map_err(|_| StorageError::Allocation)?;
            output.push_str(value);
        }
        Ok(())
    };
    if l == r {
        let (before, after) = approx.split_once("{0}").ok_or(UNKNOWN)?;
        let prefix = before.trim_end();
        emit("approximatelySign", prefix, "shared")?;
        emit("literal", &before[prefix.len()..], "shared")?;
        for (k, v) in a {
            emit(k, v, "shared")?
        }
        let suffix = after.trim_start();
        emit("literal", &after[..after.len() - suffix.len()], "shared")?;
        emit("approximatelySign", suffix, "shared")?;
    } else {
        let separator = pattern
            .strip_prefix("{0}")
            .and_then(|p| p.strip_suffix("{1}"))
            .ok_or(UNKNOWN)?;
        // Collapse matching affixes without sharing any numeric digits.
        let mut head = 0;
        while head < a.len().min(b.len())
            && a[head] == b[head]
            && matches!(
                a[head].0,
                "literal" | "unit" | "currency" | "plusSign" | "percentSign"
            )
        {
            head += 1
        }
        if head == 1 && a[0].0 == "currency" {
            head = 0
        }
        let mut tail = 0;
        while tail + head < a.len().min(b.len()) {
            let part = a[a.len() - 1 - tail];
            if part != b[b.len() - 1 - tail]
                || !matches!(part.0, "literal" | "unit" | "currency" | "percentSign")
            {
                break;
            }
            tail += 1;
        }
        for &(k, v) in &a[..head] {
            emit(k, v, "shared")?
        }
        for &(k, v) in &a[head..a.len() - tail] {
            emit(k, v, "startRange")?
        }
        let spaced = separator.trim() == separator
            && b.get(head)
                .is_some_and(|p| matches!(p.0, "currency" | "minusSign" | "plusSign"));
        if spaced {
            emit("literal", &alloc::format!(" {separator} "), "shared")?
        } else {
            emit("literal", separator, "shared")?
        }
        for &(k, v) in &b[head..b.len() - tail] {
            emit(k, v, "endRange")?
        }
        for &(k, v) in &b[b.len() - tail..] {
            emit(k, v, "shared")?
        }
    }
    if let Some(result) = array {
        Ok(Some(Value::Object(result)))
    } else {
        Ok(Some(locale::text(c, &output)?))
    }
}
