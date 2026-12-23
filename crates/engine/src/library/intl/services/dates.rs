//! Intl.DateTimeFormat options, private state and bound formatting.
use super::*;
use alloc::string::String;
use ruvex_heap::Handle;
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
pub(super) const FIELDS: &[&str] = &[
    "locale",
    "calendar",
    "numberingSystem",
    "timeZone",
    "hourCycle",
    "hour12",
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
    "dateStyle",
    "timeStyle",
];
pub(super) const LEN: usize = FIELDS.len() + 3;

pub(super) fn option(c: &mut Invocation<'_>, name: &str, v: Slot) -> Result<bool, Failure> {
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
                let lower = t.to_ascii_lowercase();
                let canonical = match (name, lower.as_str()) {
                    ("calendar", "islamicc") => "islamic-civil",
                    ("calendar", "ethiopic-amete-alem") => "ethioaa",
                    _ => lower.as_str(),
                };
                locale::text(c, canonical)?
            }
            ("timeZone", t) => {
                let name = c
                    .locale_provider
                    .ok_or(UNKNOWN)?
                    .canonical_time_zone(t)
                    .ok_or(RANGE)?;
                locale::text(c, &name)?
            }
            ("hourCycle", "h11" | "h12" | "h23" | "h24")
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
fn text_option(c: &Invocation<'_>, i: u8) -> Result<Option<String>, Failure> {
    match slot(c, 6 + i)? {
        Value::Undefined => Ok(None),
        v => Ok(Some(ascii(c, v)?)),
    }
}
fn width(s: &str) -> usize {
    match s {
        "2-digit" => 2,
        "short" => 3,
        "long" => 4,
        "narrow" => 5,
        _ => 1,
    }
}
pub(super) fn resolve(
    c: &mut Invocation<'_>,
    record: Handle,
    base: &str,
    tag: &str,
    method: Method,
) -> Result<(), Failure> {
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let likely = provider
        .likely_subtags(base, false)
        .unwrap_or_else(|| String::from(base));
    let region = likely
        .split('-')
        .skip(1)
        .find(|x| x.len() == 2 || x.len() == 3)
        .unwrap_or("001");
    let prefs = provider.preferences(base.split('-').next().unwrap_or(""), region);
    let ca = text_option(c, 1)?;
    let nu = text_option(c, 2)?;
    let hc = text_option(c, 4)?;
    let zone = text_option(c, 5)?.unwrap_or_else(|| String::from("UTC"));
    let mut name = String::from(base);
    let mut requested =
        |key: &str, explicit: Option<&str>, default: &str, accept: &dyn Fn(&str) -> bool| {
            let ext = locale::preference(tag, key).1.filter(|x| accept(x));
            let selected = explicit.filter(|x| accept(x)).or(ext).unwrap_or(default);
            if ext == Some(selected) {
                if name == base {
                    name.push_str("-u")
                }
                name.push('-');
                name.push_str(key);
                name.push('-');
                name.push_str(selected)
            }
            String::from(selected)
        };
    let calendar = requested(
        "ca",
        ca.as_deref(),
        prefs.calendars.first().copied().unwrap_or("gregory"),
        &|x| {
            matches!(
                x,
                "gregory"
                    | "iso8601"
                    | "japanese"
                    | "buddhist"
                    | "hebrew"
                    | "chinese"
                    | "coptic"
                    | "dangi"
                    | "ethiopic"
                    | "ethioaa"
                    | "persian"
                    | "indian"
                    | "roc"
                    | "islamic-civil"
                    | "islamic-umalqura"
                    | "islamic-tbla"
            )
        },
    );
    let cycle = match slot(c, 9)? {
        Value::Boolean(true) => String::from(if prefs.hour_cycle == "h11" || region == "JP" {
            "h11"
        } else {
            "h12"
        }),
        Value::Boolean(false) => String::from("h23"),
        _ => requested("hc", hc.as_deref(), prefs.hour_cycle, &|x| {
            matches!(x, "h11" | "h12" | "h23" | "h24")
        }),
    };
    let system = requested(
        "nu",
        nu.as_deref(),
        provider
            .numbering_systems(base)
            .first()
            .copied()
            .unwrap_or("latn"),
        &|x| provider.supports_digits(x),
    );
    let mut fields = [Value::Undefined; FIELDS.len()];
    for (i, t) in [&name, &calendar, &system, &zone].iter().enumerate() {
        fields[i] = locale::text(c, t)?
    }
    for (field, index) in fields[6..=16].iter_mut().zip(12..=22) {
        *field = slot(c, index)?
    }
    fields[17] = slot(c, 24)?;
    fields[18] = slot(c, 25)?;
    let date = text_option(c, 18)?;
    let time = text_option(c, 19)?;
    let mut skeleton = String::new();
    let hour = match cycle.as_str() {
        "h11" => 'K',
        "h12" => 'h',
        "h24" => 'k',
        _ => 'H',
    };
    let mut defaults = Value::Undefined;
    let mut has_hour = fields[12] != Value::Undefined;
    if date.is_some() || time.is_some() {
        if fields[6..17].iter().any(|x| *x != Value::Undefined) {
            return Err(TYPE);
        }
        if let Some(style) = date {
            skeleton.push_str(match style.as_str() {
                "full" => "yMMMMEEEEd",
                "long" => "yMMMMd",
                "medium" => "yMMMd",
                _ => "yyMd",
            })
        }
        if let Some(style) = time {
            has_hour = true;
            skeleton.push(hour);
            skeleton.push_str(match style.as_str() {
                "full" => "mmsszzzz",
                "long" => "mmssz",
                "medium" => "mmss",
                _ => "mm",
            });
        }
    } else {
        let want_date = method != Method::DateLocaleTime;
        let want_time = method != Method::DateLocaleDate;
        let missing_date = [6, 8, 9, 10].iter().all(|&i| fields[i] == Value::Undefined);
        let missing_time = fields[11..=15].iter().all(|v| *v == Value::Undefined);
        if (!want_date || missing_date) && (!want_time || missing_time) {
            let numeric = locale::text(c, "numeric")?;
            if want_date {
                fields[8..11].fill(numeric);
            }
            if matches!(method, Method::DateLocale | Method::DateLocaleTime) {
                fields[12..15].fill(numeric);
                has_hour = true;
            } else {
                defaults = locale::text(c, &String::from(hour))?;
            }
        }
        for (i, ch) in [
            (7, 'G'),
            (8, 'y'),
            (9, 'M'),
            (10, 'd'),
            (6, 'E'),
            (11, 'B'),
            (12, hour),
            (13, 'm'),
            (14, 's'),
            (15, 'S'),
            (16, 'z'),
        ] {
            let v = fields[i];
            if v == Value::Undefined {
                continue;
            }
            if let Value::Number(n) = v {
                skeleton.extend(core::iter::repeat_n(ch, n as usize));
                continue;
            }
            let style = ascii(c, v)?;
            if i == 16 {
                skeleton.push_str(match style.as_str() {
                    "short" => "z",
                    "long" => "zzzz",
                    "shortOffset" => "O",
                    "longOffset" => "OOOO",
                    "shortGeneric" => "v",
                    _ => "vvvv",
                })
            } else {
                let width = if matches!(ch, 'E' | 'G') && style == "short" {
                    1
                } else {
                    width(&style)
                };
                skeleton.extend(core::iter::repeat_n(ch, width))
            }
        }
    }
    if has_hour {
        fields[4] = locale::text(c, &cycle)?;
        fields[5] = Value::Boolean(matches!(hour, 'h' | 'K'))
    }
    for v in fields {
        standard::append(c.heap, record, v)?
    }
    standard::append(c.heap, record, defaults)?;
    let prefs = alloc::format!("{base}-u-ca-{calendar}-hc-{cycle}-nu-{system}");
    for s in [&prefs, &skeleton] {
        let v = locale::text(c, s)?;
        standard::append(c.heap, record, v)?
    }
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Legacy,
    Instant,
    Date,
    Time,
    Stamp,
    MonthDay,
    YearMonth,
    Zoned,
}

fn temporal(c: &Invocation<'_>, v: Slot) -> Result<Option<(Input, i64)>, Failure> {
    let Value::Object(h) = v else { return Ok(None) };
    if let Some(i) = c.heap.instant_value(h)? {
        return Ok(Some((
            Input::Instant,
            i.nanoseconds().div_euclid(1_000_000) as i64,
        )));
    }
    if let Some(d) = c.heap.plain_date(h)? {
        return Ok(Some((Input::Date, i64::from(d.epoch_day()) * 86_400_000)));
    }
    if let Some(t) = c.heap.plain_time(h)? {
        return Ok(Some((Input::Time, t.nanos() / 1_000_000)));
    }
    if let Some(dt) = c.heap.plain_date_time(h)? {
        return Ok(Some((
            Input::Stamp,
            i64::from(dt.date().epoch_day()) * 86_400_000 + dt.time().nanos() / 1_000_000,
        )));
    }
    if let Some(d) = c.heap.year_month(h)? {
        return Ok(Some((
            Input::YearMonth,
            d.epoch_day().ok_or(RANGE)? * 86_400_000,
        )));
    }
    if let Some(d) = c.heap.month_day(h)? {
        return Ok(Some((
            Input::MonthDay,
            d.epoch_day().ok_or(RANGE)? * 86_400_000,
        )));
    }
    if c.heap.zoned_date_time(h)?.is_some() {
        // Reject only after converting both range arguments in order.
        return Ok(Some((Input::Zoned, 0)));
    }
    Ok(None)
}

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
pub(super) fn format(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    let split = matches!(method, Method::DateTimeParts | Method::DateTimeRangeParts);
    let range = matches!(method, Method::DateTimeRange | Method::DateTimeRangeParts);
    let (h, key) = if range || split {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        (h, Method::DateTimeCtor)
    } else {
        (c.callee, Method::DateTimeValue)
    };
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(h, brand(c, key)?)?
    else {
        return Err(TYPE);
    };
    render(c, record, first, range, split, false)
}
pub(super) fn render(
    c: &mut Invocation<'_>,
    record: ruvex_heap::Handle,
    first: Slot,
    range: bool,
    split: bool,
    direct_zoned: bool,
) -> Step {
    let second = if range {
        c.argument(1)?
    } else {
        Value::Undefined
    };
    if range && (first == Value::Undefined || second == Value::Undefined) {
        return Err(TYPE);
    }
    let a = if direct_zoned {
        let Value::Object(h) = first else {
            return Err(TYPE);
        };
        let z = c.heap.zoned_date_time(h)?.ok_or(TYPE)?;
        #[cfg(feature = "temporal-provider")]
        if z.local().date().calendar_key() != 0 {
            let selected = ascii(c, c.heap.direct_index(record, 1)?.ok_or(UNKNOWN)?)?;
            if instant::calendar_id(z.local().date()) != selected {
                return Err(RANGE);
            }
        }
        Some((Input::Instant, z.instant().milliseconds()))
    } else {
        temporal(c, first)?
    };
    let kind = a.map_or(Input::Legacy, |x| x.0);
    let start = if let Some((_, ms)) = a {
        ms as f64
    } else if let Some(Value::Number(n)) = c.saved {
        n
    } else if first == Value::Undefined {
        c.wall_clock
            .ok_or(Failure::Unsupported(Feature::HostBinding))?() as f64
    } else {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Number(n));
        n
    };
    let end = if range {
        if let Some((other, ms)) = temporal(c, second)? {
            if other != kind {
                return Err(TYPE);
            }
            Some(ms as f64)
        } else {
            let Some(n) = c.number_step(second)? else {
                return Ok(None);
            };
            if kind != Input::Legacy {
                return Err(TYPE);
            }
            Some(n)
        }
    } else {
        None
    };
    let field = |i: usize| ascii(c, c.heap.direct_index(record, i as u32)?.ok_or(UNKNOWN)?);
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    if kind == Input::Zoned {
        return Err(TYPE);
    }
    #[cfg(feature = "temporal-provider")]
    if matches!(kind, Input::Date | Input::Stamp) {
        let calendar = field(1)?;
        for value in [first, second] {
            if let Value::Object(h) = value
                && let Some(date) = c
                    .heap
                    .plain_date(h)?
                    .or(c.heap.plain_date_time(h)?.map(|t| t.date()))
                && date.calendar_key() != 0
                && instant::calendar_id(date) != calendar
            {
                return Err(RANGE);
            }
        }
    }
    if matches!(kind, Input::MonthDay | Input::YearMonth) {
        let calendar = field(1)?;
        #[cfg(feature = "temporal-provider")]
        for value in [first, second] {
            if let Value::Object(h) = value
                && let Some(k) = c.heap.partial_calendar(h)?
                && instant::calendar_name(k) != calendar
            {
                return Err(RANGE);
            }
        }
        #[cfg(not(feature = "temporal-provider"))]
        if calendar != "iso8601" {
            return Err(RANGE);
        }
    }
    let plain = !matches!(kind, Input::Legacy | Input::Instant);
    let zone = if plain {
        String::from("UTC")
    } else {
        field(3)?
    };
    let mut skeleton = field(LEN - 1)?;
    if kind != Input::Legacy {
        let defaults = c
            .heap
            .direct_index(record, (LEN - 3) as u32)?
            .ok_or(UNKNOWN)?;
        if defaults != Value::Undefined
            && matches!(kind, Input::Time | Input::Instant | Input::Stamp)
        {
            if kind == Input::Time {
                skeleton.clear()
            }
            skeleton.push_str(&ascii(c, defaults)?);
            skeleton.push_str("ms");
            if direct_zoned && !skeleton.contains(['z', 'v', 'O']) {
                skeleton.push('z');
            }
        }
        if plain {
            skeleton.retain(|ch| match ch {
                'z' | 'O' | 'v' => false,
                'G' | 'y' => !matches!(kind, Input::Time | Input::MonthDay),
                'M' => kind != Input::Time,
                'd' => !matches!(kind, Input::Time | Input::YearMonth),
                'E' => matches!(kind, Input::Date | Input::Stamp),
                _ => matches!(kind, Input::Stamp | Input::Time),
            });
            if skeleton.is_empty() {
                return Err(TYPE);
            }
        }
    }
    let endpoint = |n: f64| -> Result<_, Failure> {
        let n = if plain { n } else { ruvex_calendar::clip(n) };
        if !n.is_finite() {
            return Err(RANGE);
        }
        let ms = n as i64;
        let sec = ms.div_euclid(1000);
        let offset = provider.time_zone_offset(&zone, sec).ok_or(RANGE)?;
        let [y, m, d, h, min, s, ms, _] =
            ruvex_calendar::fields(ms + i64::from(offset) * 1000).ok_or(RANGE)?;
        Ok((sec, [y, m + 1, d, h, min, s, ms]))
    };
    let mut parts = split.then(alloc::vec::Vec::new);
    let output = provider
        .date_time(
            &field(LEN - 2)?,
            &zone,
            endpoint(start)?,
            end.map(endpoint).transpose()?,
            &skeleton,
            parts.as_mut(),
        )
        .ok_or(RANGE)?;
    let Some(parts) = parts else {
        return Ok(Some(locale::text(c, &output)?));
    };
    if output.len() > 4096 || parts.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let result = c.heap.array()?;
    let mut pos = 0;
    for (kind, end, source) in parts {
        let piece = output
            .get(pos..end)
            .filter(|s| !s.is_empty())
            .ok_or(UNKNOWN)?;
        decimal::add_part(c, result, (kind, piece), range.then_some(source))?;
        pos = end;
    }
    if pos != output.len() {
        return Err(UNKNOWN);
    }
    Ok(Some(Value::Object(result)))
}
