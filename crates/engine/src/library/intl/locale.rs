//! Branded locale objects and resumable option conversion.
use super::*;
use alloc::{string::String, vec::Vec};
use ruvex_heap::{PrivateElement, Prototype, Symbol};
use scratch::dense::{begin, save, slot};

const OPTIONS: [(&str, &str); 11] = [
    ("language", ""),
    ("script", ""),
    ("region", ""),
    ("variants", ""),
    ("calendar", "ca"),
    ("collation", "co"),
    ("firstDayOfWeek", "fw"),
    ("hourCycle", "hc"),
    ("caseFirst", "kf"),
    ("numeric", "kn"),
    ("numberingSystem", "nu"),
];

fn internal(c: &Invocation<'_>, index: u16) -> Result<Slot, Failure> {
    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
    Ok(c.heap
        .own(registry, &[0, Method::LocaleCtor as u16, index])?
        .ok_or(UNKNOWN)?
        .value)
}
fn brand(c: &Invocation<'_>) -> Result<Symbol, Failure> {
    let Value::Symbol(s) = internal(c, 0)? else {
        return Err(UNKNOWN);
    };
    Ok(s)
}
pub(super) fn unwrap_locale(c: &Invocation<'_>, v: Slot) -> Result<Slot, Failure> {
    if let Value::Object(h) = v
        && let Some(PrivateElement::Field(text)) = c.heap.private_element(h, brand(c)?)?
    {
        return Ok(text);
    }
    Ok(v)
}
pub(super) fn text(c: &mut Invocation<'_>, s: &str) -> Result<Slot, Failure> {
    if s.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let mut buf = c.heap.buffer(s.len())?;
    buf.extend(s.encode_utf16());
    Ok(Value::String(PayloadKey::Dynamic(c.heap.insert(buf)?)))
}
fn normalize(c: &mut Invocation<'_>, s: &str) -> Result<Slot, Failure> {
    if s.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let tag = c
        .locale_provider
        .ok_or(UNKNOWN)?
        .canonicalize(s)
        .ok_or(RANGE)?;
    text(c, &tag)
}

fn script(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic())
}
fn region(s: &str) -> bool {
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
        || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
}
fn extension(parts: &[&str], key: &str) -> (usize, usize, bool) {
    let end = parts.iter().position(|x| *x == "x").unwrap_or(parts.len());
    let Some(u) = parts[..end].iter().position(|x| *x == "u") else {
        return (end, end, false);
    };
    let mut i = u + 1;
    while i < end && parts[i].len() != 1 {
        if parts[i] == key {
            let mut j = i + 1;
            while j < end && parts[j].len() > 2 {
                j += 1;
            }
            return (i, j, true);
        }
        i += 1;
    }
    (i, i, true)
}
fn variant_range(parts: &[&str]) -> core::ops::Range<usize> {
    let mut i = 1 + usize::from(parts.get(1).is_some_and(|s| script(s)));
    i += usize::from(parts.get(i).is_some_and(|s| region(s)));
    let end = parts[i..]
        .iter()
        .position(|s| s.len() == 1)
        .map_or(parts.len(), |n| i + n);
    i..end
}
fn update(tag: &str, index: usize, value: &str) -> Result<String, Failure> {
    let mut parts: Vec<_> = tag.split('-').collect();
    let (name, key) = OPTIONS[index];
    let value = match (key, value) {
        ("fw", "0" | "7") => "sun",
        ("fw", "1") => "mon",
        ("fw", "2") => "tue",
        ("fw", "3") => "wed",
        ("fw", "4") => "thu",
        ("fw", "5") => "fri",
        ("fw", "6") => "sat",
        _ => value,
    };
    let valid = match name {
        "language" => {
            matches!(value.len(), 2 | 3 | 5..=8) && value.bytes().all(|b| b.is_ascii_alphabetic())
        }
        "script" => script(value),
        "region" => region(value),
        "variants" => value.split('-').all(|s| {
            ((5..=8).contains(&s.len()) || s.len() == 4 && s.as_bytes()[0].is_ascii_digit())
                && s.bytes().all(|b| b.is_ascii_alphanumeric())
        }),
        "hourCycle" => matches!(value, "h11" | "h12" | "h23" | "h24"),
        "caseFirst" => matches!(value, "upper" | "lower" | "false"),
        _ => value
            .split('-')
            .all(|s| (3..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())),
    };
    if !valid {
        return Err(RANGE);
    }
    let has_script = parts.get(1).is_some_and(|s| script(s));
    match name {
        "language" => parts[0] = value,
        "variants" => {
            parts.splice(variant_range(&parts), [value]);
        }
        "script" => {
            if has_script {
                parts[1] = value
            } else {
                parts.insert(1, value)
            }
        }
        "region" => {
            let i = 1 + usize::from(has_script);
            if parts.get(i).is_some_and(|s| region(s)) {
                parts[i] = value
            } else {
                parts.insert(i, value)
            }
        }
        _ => {
            let (a, b, exists) = extension(&parts, key);
            parts.splice(
                a..b,
                [(!exists).then_some("u"), Some(key), Some(value)]
                    .into_iter()
                    .flatten(),
            );
        }
    }
    Ok(parts.join("-"))
}

pub(crate) fn construct(c: &mut Invocation<'_>, first: Slot) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.output.is_none() {
        let mut proto = internal(c, 1)?;
        if let Some(target) = c.alternate_target {
            let Some(p) = c.descriptor_field(target, "prototype")? else {
                return Ok(None);
            };
            if let Some(v @ Value::Object(_)) = p {
                proto = v;
            } else {
                let registry = c.heap.realm_of(target)?.ok_or(UNKNOWN)?.registry;
                proto = c
                    .heap
                    .own(registry, &[0, Method::LocaleCtor as u16, 1])?
                    .ok_or(UNKNOWN)?
                    .value;
            }
        }
        if !matches!(first, Value::Object(_) | Value::String(_)) {
            return Err(TYPE);
        }
        let input = unwrap_locale(c, first)?;
        begin(c, 3)?;
        save(c, 0, proto)?;
        save(c, 1, input)?;
    }
    if c.cursor == 0 {
        let Some(v) = c.string_step(slot(c, 1)?)? else {
            return Ok(None);
        };
        let tag = ascii(c, v)?;
        let options = match c.argument(1)? {
            Value::Null => return Err(TYPE),
            v @ (Value::Object(_) | Value::Undefined) => v,
            v => wrappers::wrap(c, v)?.ok_or(TYPE)?,
        };
        let canonical = normalize(c, &tag)?;
        save(c, 1, canonical)?;
        save(c, 2, options)?;
        c.cursor = 1;
        c.phase = 0;
    }
    if let Value::Object(opts) = slot(c, 2)?
        && c.cursor <= OPTIONS.len()
    {
        let i = c.cursor - 1;
        if c.saved.is_none() {
            let Some(v) = c.descriptor_field(opts, OPTIONS[i].0)? else {
                return Ok(None);
            };
            c.saved = Some(v.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(UNKNOWN)?;
        if v != Value::Undefined {
            let value = if OPTIONS[i].1 == "kn" {
                String::from(if c.truthy(v) { "true" } else { "false" })
            } else {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                ascii(c, s)?
            };
            let tag = update(&ascii(c, slot(c, 1)?)?, i, &value)?;
            let new = normalize(c, &tag)?;
            save(c, 1, new)?;
        }
        c.cursor += 1;
        c.saved = None;
        c.phase = 0;
        return Ok(None);
    }
    instance(c, slot(c, 0)?, slot(c, 1)?)
}

fn instance(c: &mut Invocation<'_>, prototype: Slot, tag: Slot) -> Step {
    let Value::Object(proto) = prototype else {
        return Err(UNKNOWN);
    };
    let h = c.heap.object()?;
    c.heap.set_prototype(h, Prototype::Link(proto))?;
    if !c
        .heap
        .add_private(h, brand(c)?, PrivateElement::Field(tag))?
    {
        return Err(UNKNOWN);
    }
    Ok(Some(Value::Object(h)))
}

// Borrow both the base and the Unicode type, including multisegment types.
pub(super) fn preference<'a>(tag: &'a str, key: &str) -> (&'a str, Option<&'a str>) {
    let mut base = tag;
    let mut unicode = false;
    let mut offset: usize = 0;
    let mut start: Option<usize> = None;
    for part in tag.split('-') {
        if part.len() <= 2
            && let Some(from) = start
        {
            return (base, Some(tag[from..offset - 1].trim_start_matches('-')));
        }
        if part.len() == 1 {
            if base.len() == tag.len() {
                base = &tag[..offset.saturating_sub(1)];
            }
            if part == "x" {
                break;
            }
            unicode = part == "u";
        } else if unicode && part == key {
            start = Some(offset + part.len());
        }
        offset += part.len() + 1;
    }
    (base, start.map(|from| tag[from..].trim_start_matches('-')))
}

pub(crate) fn get(c: &mut Invocation<'_>, method: Method) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(tag)) = c.heap.private_element(h, brand(c)?)? else {
        return Err(TYPE);
    };
    if method == Method::LocaleToString {
        return Ok(Some(tag));
    }
    let s = ascii(c, tag)?;
    if method == Method::LocaleTextInfo {
        let direction = match c.locale_provider.ok_or(UNKNOWN)?.right_to_left(&s) {
            Some(true) => text(c, "rtl")?,
            Some(false) => text(c, "ltr")?,
            None => Value::Undefined,
        };
        let h = c.heap.object()?;
        let mut name = c.heap.buffer(9)?;
        name.extend("direction".encode_utf16());
        c.heap
            .define_initial(h, name, ruvex_heap::Data::ordinary(direction))?;
        return Ok(Some(Value::Object(h)));
    }
    if matches!(method, Method::LocaleMaximize | Method::LocaleMinimize) {
        let expanded = c
            .locale_provider
            .ok_or(UNKNOWN)?
            .likely_subtags(&s, method == Method::LocaleMinimize);
        let result = match expanded {
            Some(ref v) if *v != s => text(c, v)?,
            _ => tag,
        };
        return instance(c, internal(c, 1)?, result);
    }
    if method == Method::LocaleZones {
        let Some(area) = region_part(&s) else {
            return Ok(Some(Value::Undefined));
        };
        return list(c, c.locale_provider.ok_or(UNKNOWN)?.time_zones(area));
    }
    if matches!(method, Method::LocaleCollations | Method::LocaleNumbers) {
        let collations = method == Method::LocaleCollations;
        let (base, preferred) = preference(&s, if collations { "co" } else { "nu" });
        if let Some(value) = preferred {
            return list(c, &[value]);
        }
        let provider = c.locale_provider.ok_or(UNKNOWN)?;
        return list(
            c,
            if collations {
                provider.collations(base)
            } else {
                provider.numbering_systems(base)
            },
        );
    }
    let parts: Vec<_> = s.split('-').collect();
    if matches!(
        method,
        Method::LocaleCalendars | Method::LocaleHourCycles | Method::LocaleWeekInfo
    ) {
        return regional(c, method, &s, &parts);
    }
    let has_script = parts.get(1).is_some_and(|x| script(x));
    let val = match method {
        Method::LocaleBaseName => {
            let end = parts
                .iter()
                .position(|x| x.len() == 1)
                .unwrap_or(parts.len());
            return Ok(Some(text(c, &parts[..end].join("-"))?));
        }
        Method::LocaleLanguage => Some(parts[0]),
        Method::LocaleVariants => {
            let r = variant_range(&parts);
            if r.is_empty() {
                None
            } else {
                return Ok(Some(text(c, &parts[r].join("-"))?));
            }
        }
        Method::LocaleScript => parts.get(1).copied().filter(|x| script(x)),
        Method::LocaleRegion => parts
            .get(1 + usize::from(has_script))
            .copied()
            .filter(|x| region(x)),
        _ => {
            let key = match method {
                Method::LocaleFirstDay => "fw",
                Method::LocaleCalendar => "ca",
                Method::LocaleCollation => "co",
                Method::LocaleHourCycle => "hc",
                Method::LocaleCaseFirst => "kf",
                Method::LocaleNumeric => "kn",
                Method::LocaleNumberingSystem => "nu",
                _ => return Err(UNKNOWN),
            };
            let (a, b, _) = extension(&parts, key);
            if method == Method::LocaleNumeric {
                return Ok(Some(Value::Boolean(b == a + 1)));
            }
            if a == b {
                None
            } else {
                return Ok(Some(text(c, &parts[a + 1..b].join("-"))?));
            }
        }
    };
    Ok(Some(match val {
        Some(s) => text(c, s)?,
        None => Value::Undefined,
    }))
}

fn keyword<'a>(parts: &[&'a str], key: &str) -> Option<&'a str> {
    let (a, b, _) = extension(parts, key);
    (b == a + 2).then(|| parts[a + 1])
}
fn list(c: &mut Invocation<'_>, values: &[&str]) -> Step {
    if values.len() > 256 {
        return Err(StorageError::Limit.into());
    }
    let h = c.heap.array()?;
    for &v in values {
        let item = text(c, v)?;
        standard::append(c.heap, h, item)?;
    }
    Ok(Some(Value::Object(h)))
}
fn region_part(tag: &str) -> Option<&str> {
    let mut parts = tag.split('-').skip(1);
    let first = parts.next()?;
    let candidate = if script(first) { parts.next()? } else { first };
    region(candidate).then_some(candidate)
}
fn subdivision(value: &str) -> Option<&str> {
    let n = if value.as_bytes().first()?.is_ascii_digit() {
        3
    } else {
        2
    };
    let prefix = value.get(..n)?;
    (region(prefix) && (1..=4).contains(&(value.len() - n))).then_some(prefix)
}
fn regional(c: &mut Invocation<'_>, method: Method, tag: &str, parts: &[&str]) -> Step {
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let explicit = keyword(parts, "rg")
        .and_then(|s| s.strip_suffix("zzzz"))
        .filter(|s| region(s))
        .or_else(|| region_part(tag))
        .or_else(|| keyword(parts, "sd").and_then(subdivision));
    let likely = if explicit.is_none() {
        provider.likely_subtags(tag, false)
    } else {
        None
    };
    let area = explicit
        .or_else(|| likely.as_deref().and_then(region_part))
        .unwrap_or("001");
    let mut bytes = [0; 3];
    let upper = &mut bytes[..area.len()];
    upper.copy_from_slice(area.as_bytes());
    upper.make_ascii_uppercase();
    let prefs = provider.preferences(parts[0], core::str::from_utf8(upper).map_err(|_| UNKNOWN)?);
    let list = c.heap.array()?;
    if method == Method::LocaleWeekInfo {
        let first = keyword(parts, "fw")
            .and_then(|key| {
                ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
                    .iter()
                    .position(|&d| d == key)
            })
            .map_or(prefs.first_day, |i| i as u8 + 1);
        let (start, end) = prefs.weekend;
        if [first, start, end].iter().any(|n| !(1..=7).contains(n)) {
            return Err(UNKNOWN);
        }
        for i in 1..=7 {
            if if start <= end {
                (start..=end).contains(&i)
            } else {
                i >= start || i <= end
            } {
                standard::append(c.heap, list, Value::Number(f64::from(i)))?;
            }
        }
        let h = c.heap.object()?;
        for (key, v) in [
            ("firstDay", Value::Number(f64::from(first))),
            ("weekend", Value::Object(list)),
        ] {
            let mut name = c.heap.buffer(key.len())?;
            name.extend(key.encode_utf16());
            c.heap
                .define_initial(h, name, ruvex_heap::Data::ordinary(v))?;
        }
        return Ok(Some(Value::Object(h)));
    }
    let (key, values) = if method == Method::LocaleCalendars {
        ("ca", prefs.calendars)
    } else {
        ("hc", core::slice::from_ref(&prefs.hour_cycle))
    };
    let (a, b, _) = extension(parts, key);
    let preferred = if b > a + 1 {
        Some(parts[a + 1..b].join("-"))
    } else {
        None
    };
    for item in preferred.as_deref().into_iter().chain(
        values
            .iter()
            .copied()
            .filter(|&item| Some(item) != preferred.as_deref()),
    ) {
        let value = text(c, item)?;
        standard::append(c.heap, list, value)?;
    }
    Ok(Some(Value::Object(list)))
}
