//! Shared locale negotiation and private service records.
use super::*;
use ruvex_heap::{Data, PrivateElement, Prototype, Symbol};
use scratch::dense::{save, slot};

mod dates;
mod decimal;
mod display;
mod duration;
mod list;
mod plural;
mod relative;
mod segment;
const COLLATOR_FIELDS: &[&str] = &[
    "locale",
    "usage",
    "sensitivity",
    "ignorePunctuation",
    "collation",
    "numeric",
    "caseFirst",
];
const COLLATOR_OPTIONS: &[&str] = &[
    "usage",
    "localeMatcher",
    "collation",
    "numeric",
    "caseFirst",
    "sensitivity",
    "ignorePunctuation",
];
const USAGE: u8 = 6;
const NUMERIC: u8 = 7;
const CASE_FIRST: u8 = 8;
const SENSITIVITY: u8 = 9;
const IGNORE: u8 = 10;
const LEFT: u8 = 11;
const RIGHT: u8 = 12;

fn brand(c: &Invocation<'_>, ctor: Method) -> Result<Symbol, Failure> {
    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
    let Value::Symbol(key) = c
        .heap
        .own(registry, &[0, ctor as u16, 0])?
        .ok_or(UNKNOWN)?
        .value
    else {
        return Err(UNKNOWN);
    };
    Ok(key)
}

pub(crate) fn dispatch(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    if matches!(method, Method::NumberFormatCtor | Method::DateTimeCtor)
        && matches!(c.phase, CHAIN | DEFINED)
    {
        return chain(c);
    }
    if matches!(method, Method::NumberGetter | Method::NumberResolved)
        && !unwrap_formatter(c, Method::NumberFormatCtor)?
    {
        return Ok(None);
    }
    if matches!(method, Method::NumberRange | Method::NumberRangeParts) {
        return decimal::range(c, first, method == Method::NumberRangeParts);
    }
    if method == Method::CollatorCompare {
        return compare(c, first);
    }
    if method == Method::CollatorGetter {
        return bound(
            c,
            Method::CollatorCtor,
            Method::CollatorCompare,
            COLLATOR_FIELDS.len(),
            2,
        );
    }
    if method == Method::NumberGetter {
        return bound(
            c,
            Method::NumberFormatCtor,
            Method::NumberFormatValue,
            decimal::FIELDS.len(),
            1,
        );
    }
    if matches!(method, Method::NumberFormatValue | Method::NumberParts) {
        return decimal::format(c, first, method == Method::NumberParts);
    }
    let direct = method == Method::LocaleCompare;
    let collator = direct
        || matches!(
            method,
            Method::CollatorCtor | Method::CollatorSupported | Method::CollatorResolved
        );
    if matches!(method, Method::ListFormatValue | Method::ListParts) {
        return list::format(c, first, method == Method::ListParts);
    }
    if matches!(method, Method::RelativeValue | Method::RelativeParts) {
        return relative::format(c, first, method == Method::RelativeParts);
    }
    if method == Method::DisplayNamesOf {
        return display::of(c, first);
    }
    if matches!(
        method,
        Method::SegmentText
            | Method::SegmentContaining
            | Method::SegmentIterate
            | Method::SegmentNext
    ) {
        return segment::invoke(c, method, first);
    }
    let segmenter = matches!(
        method,
        Method::SegmenterCtor | Method::SegmenterSupported | Method::SegmenterResolved
    );
    let display = matches!(
        method,
        Method::DisplayNamesCtor | Method::DisplayNamesSupported | Method::DisplayNamesResolved
    );
    let relative = matches!(
        method,
        Method::RelativeCtor | Method::RelativeSupported | Method::RelativeResolved
    );
    let list = matches!(
        method,
        Method::ListFormatCtor | Method::ListSupported | Method::ListResolved
    );
    let direct_duration = if method == Method::DurationLocale {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        Some(instant::span::read(c, h)?.ok_or(TYPE)?)
    } else {
        None
    };
    let duration = matches!(
        method,
        Method::DurationLocale
            | Method::DurationFormatCtor
            | Method::DurationSupported
            | Method::DurationResolved
    );
    if matches!(method, Method::DurationFormatValue | Method::DurationParts) {
        return duration::format(c, first, method == Method::DurationParts);
    }
    if matches!(
        method,
        Method::SegmenterCtor
            | Method::DisplayNamesCtor
            | Method::RelativeCtor
            | Method::ListFormatCtor
            | Method::DurationFormatCtor
            | Method::PluralCtor
    ) && !c.construct
    {
        return Err(TYPE);
    }
    if matches!(
        method,
        Method::PluralSelect | Method::PluralRange | Method::PluralResolved
    ) {
        return plural::invoke(c, method, first);
    }
    let plural = matches!(method, Method::PluralCtor | Method::PluralSupported);
    let temporal_date = matches!(
        method,
        Method::InstantLocale
            | Method::PlainToLocaleString
            | Method::CivilToLocaleString
            | Method::ClockToLocaleString
            | Method::YmToLocaleString
            | Method::MdToLocaleString
            | Method::ZoneToLocaleString
    );
    if temporal_date {
        dates::check_receiver(c, method)?;
    }
    let legacy_date = if matches!(
        method,
        Method::DateLocale | Method::DateLocaleDate | Method::DateLocaleTime
    ) {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        let ms = c.heap.date_value(h)?.ok_or(TYPE)?;
        if !ms.is_finite() {
            return Ok(Some(locale::text(c, "Invalid Date")?));
        }
        Some(ms)
    } else {
        None
    };
    let date = legacy_date.is_some()
        || temporal_date
        || matches!(
            method,
            Method::DateTimeCtor
                | Method::DateTimeSupported
                | Method::DateTimeResolved
                | Method::DateTimeGetter
                | Method::DateTimeParts
                | Method::DateTimeValue
        );
    if matches!(method, Method::DateTimeGetter | Method::DateTimeResolved)
        && !unwrap_formatter(c, Method::DateTimeCtor)?
    {
        return Ok(None);
    }
    if method == Method::DateTimeGetter {
        return bound(
            c,
            Method::DateTimeCtor,
            Method::DateTimeValue,
            dates::LEN,
            1,
        );
    }
    if matches!(
        method,
        Method::DateTimeValue
            | Method::DateTimeParts
            | Method::DateTimeRange
            | Method::DateTimeRangeParts
    ) {
        return dates::format(c, first, method);
    }
    let ctor = if segmenter {
        Method::SegmenterCtor
    } else if display {
        Method::DisplayNamesCtor
    } else if relative {
        Method::RelativeCtor
    } else if list {
        Method::ListFormatCtor
    } else if duration {
        Method::DurationFormatCtor
    } else if date {
        Method::DateTimeCtor
    } else if plural {
        Method::PluralCtor
    } else if collator {
        Method::CollatorCtor
    } else {
        Method::NumberFormatCtor
    };
    if matches!(
        method,
        Method::SegmenterResolved
            | Method::DisplayNamesResolved
            | Method::RelativeResolved
            | Method::ListResolved
            | Method::DurationResolved
            | Method::NumberResolved
            | Method::CollatorResolved
            | Method::DateTimeResolved
    ) {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        let Some(PrivateElement::Field(Value::Object(record))) =
            c.heap.private_element(h, brand(c, ctor)?)?
        else {
            return Err(TYPE);
        };
        let result = c.heap.object()?;
        let fields: &[&str] = if segmenter {
            &["locale", "granularity"]
        } else if display {
            display::FIELDS
        } else if relative {
            &["locale", "style", "numeric", "numberingSystem"]
        } else if list {
            &["locale", "type", "style"]
        } else if duration {
            duration::FIELDS
        } else if date {
            dates::FIELDS
        } else if collator {
            COLLATOR_FIELDS
        } else {
            decimal::FIELDS
        };
        for (i, name) in fields.iter().enumerate() {
            let mut key = c.heap.buffer(name.len())?;
            key.extend(name.encode_utf16());
            let value = c.heap.direct_index(record, i as u32)?.ok_or(UNKNOWN)?;
            if value != Value::Undefined {
                c.heap.define_initial(result, key, Data::ordinary(value))?;
            }
        }
        return Ok(Some(Value::Object(result)));
    }
    let scalar = match method {
        Method::NumberLocale => {
            Some(wrappers::call(c, Value::Undefined, Method::NumberValue)?.ok_or(TYPE)?)
        }
        Method::BigIntLocale => {
            Some(wrappers::bigint(c, Value::Undefined, Method::BigIntValue)?.ok_or(TYPE)?)
        }
        _ => None,
    };
    let supported = matches!(
        method,
        Method::NumberSupported
            | Method::CollatorSupported
            | Method::SegmenterSupported
            | Method::DisplayNamesSupported
            | Method::RelativeSupported
            | Method::ListSupported
            | Method::DurationSupported
            | Method::PluralSupported
            | Method::DateTimeSupported
    );
    // Root the canonical array and options through user callbacks.
    if c.output.is_none() || slot(c, 2)? == Value::Undefined {
        // String.prototype.localeCompare coerces both operands before
        // touching the locale list. Preserve them while getters suspend.
        let inputs = if direct && c.output.is_none() {
            let Some(values) = operands(c, c.receiver, 0)? else {
                return Ok(None);
            };
            c.saved = None;
            c.phase = 0;
            Some(values)
        } else {
            None
        };
        let canonical = canonical_into(
            c,
            first,
            if supported {
                6
            } else if date {
                dates::SLOTS
            } else if display {
                10
            } else if list || relative || segmenter {
                8
            } else if duration {
                duration::SLOTS
            } else if direct {
                RIGHT + 1
            } else if collator {
                IGNORE + 1
            } else {
                decimal::SLOTS
            },
        )?;
        if let Some((left, right)) = inputs {
            save(c, LEFT, left)?;
            save(c, RIGHT, right)?;
        }
        if canonical.is_none() {
            return Ok(None);
        }
        let opts = match c.argument(if direct { 2 } else { 1 })? {
            Value::Null => return Err(TYPE),
            Value::Undefined => Value::Null,
            v @ Value::Object(_) => v,
            v if supported
                || (!collator && !plural && !duration && !list && !display && !segmenter) =>
            {
                wrappers::wrap(c, v)?.ok_or(TYPE)?
            }
            _ => return Err(TYPE),
        };
        save(c, 2, opts)?;
        c.phase = 0;
        c.cursor = 0;
        c.saved = None;
    }
    let options: &[&str] = if supported {
        &["localeMatcher"]
    } else if date {
        dates::OPTIONS
    } else if segmenter {
        &["localeMatcher", "granularity"]
    } else if display {
        display::OPTIONS
    } else if relative {
        &["localeMatcher", "numberingSystem", "style", "numeric"]
    } else if list {
        &["localeMatcher", "type", "style"]
    } else if duration {
        duration::OPTIONS
    } else if collator {
        COLLATOR_OPTIONS
    } else if plural {
        plural::OPTIONS
    } else {
        decimal::OPTIONS
    };
    if let Value::Object(opts) = slot(c, 2)?
        && slot(c, 4)? == Value::Undefined
        && c.cursor < options.len()
    {
        let name = options[c.cursor];
        if matches!(name, "currencyDisplay" | "unitDisplay") {
            decimal::validate_style(c, name)?;
        }
        if c.saved.is_none() {
            let Some(v) = c.descriptor_field(opts, name)? else {
                return Ok(None);
            };
            c.saved = Some(v.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(UNKNOWN)?;
        if v != Value::Undefined {
            if method == Method::ZoneToLocaleString && name == "timeZone" {
                return Err(TYPE);
            }
            if date && c.cursor > 0 {
                if !dates::option(c, name, v)? {
                    return Ok(None);
                }
            } else if duration && c.cursor >= 2 {
                if !duration::option(c, v)? {
                    return Ok(None);
                }
            } else if display && c.cursor > 0 {
                if !display::option(c, name, v)? {
                    return Ok(None);
                }
            } else if relative && c.cursor >= 2 {
                let Some(t) = c.string_step(v)? else {
                    return Ok(None);
                };
                if !matches!(
                    (name, ascii(c, t)?.as_str()),
                    ("numeric", "always" | "auto") | ("style", "long" | "short" | "narrow")
                ) {
                    return Err(RANGE);
                }
                save(c, 4 + c.cursor as u8, t)?;
            } else if list && c.cursor > 0 {
                let Some(t) = c.string_step(v)? else {
                    return Ok(None);
                };
                if !matches!(
                    (name, ascii(c, t)?.as_str()),
                    ("type", "conjunction" | "disjunction" | "unit")
                        | ("style", "long" | "short" | "narrow")
                ) {
                    return Err(RANGE);
                }
                save(c, 5 + c.cursor as u8, t)?;
            } else if !collator && c.cursor >= 2 {
                if !decimal::option(c, name, v, plural)? {
                    return Ok(None);
                }
            } else if matches!(name, "numeric" | "ignorePunctuation") {
                save(
                    c,
                    if name == "numeric" { NUMERIC } else { IGNORE },
                    Value::Boolean(c.truthy(v)),
                )?;
            } else {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                let val = ascii(c, s)?;
                match (name, val.as_str()) {
                    ("granularity", "grapheme" | "word" | "sentence") => save(c, 6, s)?,
                    ("type", "cardinal" | "ordinal") => save(c, 3, s)?,
                    ("localeMatcher", "lookup" | "best fit") => {}
                    ("usage", "sort" | "search") => save(c, USAGE, s)?,
                    ("caseFirst", "upper" | "lower" | "false") => save(c, CASE_FIRST, s)?,
                    ("sensitivity", "base" | "accent" | "case" | "variant") => {
                        save(c, SENSITIVITY, s)?
                    }
                    ("collation" | "numberingSystem", x)
                        if x.split('-').all(|p| {
                            (3..=8).contains(&p.len())
                                && p.bytes().all(|b| b.is_ascii_alphanumeric())
                        }) =>
                    {
                        save(c, 3, s)?
                    }
                    _ => return Err(RANGE),
                }
            }
        }
        if display && !supported && name == "type" && v == Value::Undefined {
            return Err(TYPE);
        }
        if duration && !supported && (4..=22).contains(&c.cursor) && c.cursor.is_multiple_of(2) {
            duration::unit(c, c.cursor as u8)?;
        }
        c.cursor += 1;
        c.phase = 0;
        c.saved = None;
        return Ok(None);
    }
    let Value::Object(requested) = slot(c, 1)? else {
        return Err(UNKNOWN);
    };
    let len = c.heap.length(requested)?.ok_or(UNKNOWN)?.value;
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let key = if collator { "co" } else { "nu" };
    if supported {
        if slot(c, 4)? == Value::Undefined {
            let array = c.heap.array()?;
            save(c, 4, Value::Object(array))?;
            c.cursor = 0;
        }
        let Value::Object(result) = slot(c, 4)? else {
            return Err(UNKNOWN);
        };
        if c.cursor >= len as usize {
            return Ok(Some(Value::Object(result)));
        }
        let tag = c
            .heap
            .direct_index(requested, c.cursor as u32)?
            .ok_or(UNKNOWN)?;
        if provider
            .lookup(locale::preference(&ascii(c, tag)?, key).0)
            .is_some()
        {
            standard::append(c.heap, result, tag)?;
        }
        c.cursor += 1;
        return Ok(None);
    }
    if slot(c, 4)? == Value::Undefined {
        c.cursor = 0;
        save(c, 4, Value::Boolean(true))?;
    }
    if c.cursor < len as usize {
        let tag = c
            .heap
            .direct_index(requested, c.cursor as u32)?
            .ok_or(UNKNOWN)?;
        if provider
            .lookup(locale::preference(&ascii(c, tag)?, key).0)
            .is_none()
        {
            c.cursor += 1;
            return Ok(None);
        }
        save(c, 5, tag)?;
    }
    let mut realm = c.heap.realm().ok_or(UNKNOWN)?;
    let mut prototype = None;
    if let Some(target) = c.alternate_target {
        let Some(p) = c.descriptor_field(target, "prototype")? else {
            return Ok(None);
        };
        if let Some(Value::Object(h)) = p {
            prototype = Some(h)
        } else {
            realm = c.heap.realm_of(target)?.ok_or(UNKNOWN)?
        }
    }
    let Value::Object(default) = c
        .heap
        .own(realm.registry, &[0, ctor as u16, 1])?
        .ok_or(UNKNOWN)?
        .value
    else {
        return Err(UNKNOWN);
    };
    let tag = match slot(c, 5)? {
        Value::Undefined => alloc::string::String::from("en"),
        v => ascii(c, v)?,
    };
    let (base, extension) = locale::preference(&tag, key);
    let found = provider.lookup(base).unwrap_or("en");
    let search =
        collator && slot(c, USAGE)? != Value::Undefined && ascii(c, slot(c, USAGE)?)? == "search";
    let values = if search {
        &[][..]
    } else if collator {
        provider.collations(found)
    } else {
        provider.numbering_systems(found)
    };
    let explicit = match slot(c, 3)? {
        Value::Undefined => None,
        v => Some(ascii(c, v)?.to_ascii_lowercase()),
    };
    let accepts = |v: &&str| {
        if collator {
            values.contains(v)
        } else {
            provider.supports_digits(v)
        }
    };
    let ext = extension.filter(|v| !segmenter && !display && !list && !plural && accepts(v));
    let selected = explicit
        .as_deref()
        .filter(accepts)
        .or(ext)
        .unwrap_or(if collator {
            "default"
        } else {
            values.first().copied().unwrap_or("latn")
        });
    let mut name = alloc::string::String::from(found);
    if ext == Some(selected) {
        name.push_str("-u-");
        name.push_str(key);
        name.push('-');
        name.push_str(selected)
    }
    let record;
    if segmenter {
        record = c.heap.array()?;
        let loc = locale::text(c, found)?;
        standard::append(c.heap, record, loc)?;
        let granularity = match slot(c, 6)? {
            Value::Undefined => locale::text(c, "grapheme")?,
            v => v,
        };
        standard::append(c.heap, record, granularity)?;
    } else if display {
        record = c.heap.array()?;
        display::resolve(c, record, found)?;
    } else if relative {
        record = c.heap.array()?;
        let locale = locale::text(c, &name)?;
        standard::append(c.heap, record, locale)?;
        for (i, default) in [(6, "long"), (7, "always")] {
            let value = match slot(c, i)? {
                Value::Undefined => locale::text(c, default)?,
                v => v,
            };
            standard::append(c.heap, record, value)?;
        }
        let system = locale::text(c, selected)?;
        standard::append(c.heap, record, system)?;
    } else if list {
        record = c.heap.array()?;
        let locale = locale::text(c, found)?;
        standard::append(c.heap, record, locale)?;
        for (i, default) in [(6, "conjunction"), (7, "long")] {
            let value = match slot(c, i)? {
                Value::Undefined => locale::text(c, default)?,
                v => v,
            };
            standard::append(c.heap, record, value)?;
        }
    } else if duration {
        record = c.heap.array()?;
        duration::resolve(c, record, &name, selected)?;
        if let Some(span) = direct_duration {
            return duration::render(c, record, span.fields(), false);
        }
    } else if date {
        record = c.heap.array()?;
        let zoned = method == Method::ZoneToLocaleString;
        if zoned {
            let Value::Object(h) = c.receiver else {
                return Err(TYPE);
            };
            let zone = instant::zoned::display_zone(c, c.heap.zoned_date_time(h)?.ok_or(TYPE)?)?;
            let name = locale::text(c, &zone)?;
            save(c, 11, name)?;
        }
        dates::resolve(c, record, found, &tag, method)?;
        if let Some(ms) = legacy_date {
            if (method == Method::DateLocaleDate && slot(c, 25)? != Value::Undefined)
                || (method == Method::DateLocaleTime && slot(c, 24)? != Value::Undefined)
            {
                return Err(TYPE);
            }
            c.saved = None;
            return dates::render(c, record, Value::Number(ms), false, false, false);
        }
        if temporal_date {
            if (matches!(
                method,
                Method::PlainToLocaleString | Method::YmToLocaleString | Method::MdToLocaleString
            ) && slot(c, 25)? != Value::Undefined)
                || (method == Method::ClockToLocaleString && slot(c, 24)? != Value::Undefined)
            {
                return Err(TYPE);
            }
            return dates::render(c, record, c.receiver, false, false, zoned);
        }
    } else if collator {
        let kf = locale::preference(&tag, "kf")
            .1
            .filter(|s| matches!(*s, "upper" | "lower" | "false"));
        let kn = locale::preference(&tag, "kn")
            .1
            .filter(|s| matches!(*s, "" | "true" | "false"));
        let numeric = match slot(c, NUMERIC)? {
            Value::Boolean(v) => v,
            _ => matches!(kn, Some("" | "true")),
        };
        let case_option = match slot(c, CASE_FIRST)? {
            Value::Undefined => None,
            v => Some(ascii(c, v)?),
        };
        let (case_default, ignore_default) = provider.collation_defaults(found);
        let case = case_option.as_deref().or(kf).unwrap_or(case_default);
        for (key, val) in [
            ("kf", kf.filter(|v| *v == case)),
            ("kn", kn.filter(|v| (*v != "false") == numeric)),
        ] {
            if let Some(v) = val {
                if name.len() == found.len() {
                    name.push_str("-u")
                }
                name.push('-');
                name.push_str(key);
                if !v.is_empty() && v != "true" {
                    name.push('-');
                    name.push_str(v)
                }
            }
        }
        let usage = if search { "search" } else { "sort" };
        let ignore = match slot(c, IGNORE)? {
            Value::Undefined => Value::Boolean(ignore_default),
            v => v,
        };
        if direct {
            let sensitivity = match slot(c, SENSITIVITY)? {
                Value::Undefined => None,
                v => Some(ascii(c, v)?),
            };
            let options = crate::Collation {
                locale: &name,
                usage,
                sensitivity: sensitivity.as_deref().unwrap_or("variant"),
                ignore_punctuation: ignore == Value::Boolean(true),
                collation: selected,
                numeric,
                case_first: case,
            };
            return compare_strings(c, slot(c, LEFT)?, slot(c, RIGHT)?, options);
        }
        let sensitivity = match slot(c, SENSITIVITY)? {
            Value::Undefined => locale::text(c, "variant")?,
            v => v,
        };
        record = c.heap.array()?;
        let fields = [
            locale::text(c, &name)?,
            locale::text(c, usage)?,
            sensitivity,
            ignore,
            locale::text(c, selected)?,
            Value::Boolean(numeric),
            locale::text(c, case)?,
        ];
        for v in fields {
            standard::append(c.heap, record, v)?;
        }
    } else {
        record = c.heap.array()?;
        let loc = locale::text(c, &name)?;
        let value = if plural {
            match slot(c, 3)? {
                Value::Undefined => locale::text(c, "cardinal")?,
                v => v,
            }
        } else {
            locale::text(c, selected)?
        };
        standard::append(c.heap, record, loc)?;
        standard::append(c.heap, record, value)?;
        decimal::resolve(c, record)?;
        if let Some(value) = scalar {
            let output = decimal::render(c, record, value, &mut None, false)?;
            return Ok(Some(locale::text(c, &output)?));
        }
    }
    let obj = c.heap.object()?;
    c.heap
        .set_prototype(obj, Prototype::Link(prototype.unwrap_or(default)))?;
    if !c.heap.add_private(
        obj,
        brand(c, ctor)?,
        PrivateElement::Field(Value::Object(record)),
    )? {
        return Err(UNKNOWN);
    }
    if matches!(method, Method::NumberFormatCtor | Method::DateTimeCtor)
        && !c.construct
        && let Value::Object(h) = c.receiver
    {
        c.saved = Some(Value::Object(obj));
        c.output = Some(h);
        c.prototype = Some(default);
        c.phase = CHAIN;
        return chain(c);
    }
    Ok(Some(Value::Object(obj)))
}

const CHAIN: u8 = 240;
const DEFINED: u8 = 241;
const UNWRAP: u8 = 242;

fn legacy_key(c: &Invocation<'_>) -> Result<Symbol, Failure> {
    let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
    let Value::Symbol(s) = c
        .heap
        .own(registry, &[0, Method::NumberFormatCtor as u16, 2])?
        .ok_or(UNKNOWN)?
        .value
    else {
        return Err(UNKNOWN);
    };
    Ok(s)
}

// ChainNumberFormat uses the intrinsic prototype, even for a replaced constructor.
fn chain(c: &mut Invocation<'_>) -> Step {
    if c.phase == DEFINED {
        return if c.callback_result()? == Value::Boolean(true) {
            Ok(Some(c.receiver))
        } else {
            Err(TYPE)
        };
    }
    let Some(found) = c.prototype_step()? else {
        return Ok(None);
    };
    let instance = c.saved.ok_or(UNKNOWN)?;
    if found != Value::Boolean(true) {
        return Ok(Some(instance));
    }
    let key = legacy_key(c)?;
    let descriptor = c.heap.object()?;
    c.heap.set_prototype(descriptor, Prototype::Null)?;
    for (name, value) in [
        ("value", instance),
        ("writable", Value::Boolean(false)),
        ("enumerable", Value::Boolean(false)),
        ("configurable", Value::Boolean(false)),
    ] {
        let mut field = c.heap.buffer(name.len())?;
        field.extend(name.encode_utf16());
        c.heap
            .define_initial(descriptor, field, Data::ordinary(value))?;
    }
    let define = standard::internal_method(c.heap, Method::ReflectDefineProperty)?;
    c.phase = DEFINED;
    c.call_three(
        define,
        Value::Undefined,
        [c.receiver, Value::Symbol(key), Value::Object(descriptor)],
    );
    Ok(None)
}

fn unwrap_formatter(c: &mut Invocation<'_>, ctor: Method) -> Result<bool, Failure> {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    if c.phase == 0 {
        if c.heap.private_element(h, brand(c, ctor)?)?.is_some() {
            return Ok(true);
        }
        let registry = c.heap.realm().ok_or(UNKNOWN)?.registry;
        let Value::Object(proto) = c
            .heap
            .own(registry, &[0, ctor as u16, 1])?
            .ok_or(UNKNOWN)?
            .value
        else {
            return Err(UNKNOWN);
        };
        c.output = Some(h);
        c.prototype = Some(proto);
        c.phase = CHAIN;
    }
    if c.phase == CHAIN {
        let Some(found) = c.prototype_step()? else {
            return Ok(false);
        };
        if found != Value::Boolean(true) {
            return Err(TYPE);
        }
        c.phase = UNWRAP;
    }
    let Some(inner) = c.symbol_field(h, c.receiver, legacy_key(c)?)? else {
        return Ok(false);
    };
    c.receiver = inner.ok_or(TYPE)?;
    Ok(true)
}

fn bound(c: &mut Invocation<'_>, ctor: Method, op: Method, index: usize, arity: u8) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(h, brand(c, ctor)?)?
    else {
        return Err(TYPE);
    };
    if let Some(f) = c.heap.direct_index(record, index as u32)? {
        return Ok(Some(f));
    }
    let code = core::num::NonZeroU16::new(op as u16).ok_or(UNKNOWN)?;
    let f = c.heap.named_builtin(code, alloc::vec::Vec::new(), arity)?;
    if !c.heap.add_private(
        f,
        brand(c, op)?,
        PrivateElement::Field(Value::Object(record)),
    )? {
        return Err(UNKNOWN);
    }
    standard::append(c.heap, record, Value::Object(f))?;
    Ok(Some(Value::Object(f)))
}

fn compare(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Some(PrivateElement::Field(Value::Object(record))) = c
        .heap
        .private_element(c.callee, brand(c, Method::CollatorCompare)?)?
    else {
        return Err(TYPE);
    };
    let Some((left, right)) = operands(c, first, 1)? else {
        return Ok(None);
    };
    let field = |i| c.heap.direct_index(record, i)?.ok_or(UNKNOWN);
    let language = ascii(c, field(0)?)?;
    let usage = ascii(c, field(1)?)?;
    let sensitivity = ascii(c, field(2)?)?;
    let collation = ascii(c, field(4)?)?;
    let case_first = ascii(c, field(6)?)?;
    let options = crate::Collation {
        locale: &language,
        usage: &usage,
        sensitivity: &sensitivity,
        ignore_punctuation: field(3)? == Value::Boolean(true),
        collation: &collation,
        numeric: field(5)? == Value::Boolean(true),
        case_first: &case_first,
    };
    compare_strings(c, left, right, options)
}

fn operands(
    c: &mut Invocation<'_>,
    first: Slot,
    index: u32,
) -> Result<Option<(Slot, Slot)>, Failure> {
    if c.saved.is_none() {
        let Some(left) = c.string_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(left);
        c.phase = 0;
    }
    let Some(right) = c.string_step(c.argument(index)?)? else {
        return Ok(None);
    };
    let left = c.saved.ok_or(UNKNOWN)?;
    Ok(Some((left, right)))
}

fn compare_strings(
    c: &mut Invocation<'_>,
    left: Slot,
    right: Slot,
    options: crate::Collation<'_>,
) -> Step {
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let order = c.with_string_work(left, right, |a, b, work| {
        *work = work
            .checked_sub(1 + a.len() as u64 + b.len() as u64)
            .ok_or(StorageError::Limit)?;
        provider.compare(options, a, b).ok_or(RANGE)
    })?;
    Ok(Some(Value::Number(order as i8 as f64)))
}
