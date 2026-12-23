//! Format an instant using the provider's time zone database and ICU field data.
use alloc::{string::String, vec::Vec};
use core::fmt::{self, Write};
use icu_datetime::{
    DateTimeFormatter,
    fieldbag::DateTimeFieldBag,
    input::{Date, Time, UtcOffset, ZonedDateTime},
    parts,
};
use icu_time::zone::{IanaParserBorrowed, ZoneNameTimestamp};
use writeable::{Part, PartsWrite, Writeable};

#[path = "period_data.rs"]
mod periods;

fn flexible(
    locale: &str,
    skeleton: &str,
    start: [i32; 7],
    end: Option<[i32; 7]>,
    sink: &mut Sink<'_>,
) -> Option<()> {
    let (base, prefs) = locale.split_once("-u-ca-")?;
    let (pattern, rules) =
        periods::lookup(base).or_else(|| periods::lookup(base.split('-').next()?))?;
    let width = skeleton.matches('B').count().checked_sub(3)?;
    let hour = skeleton.contains(['h', 'K']);
    let pattern = if hour { pattern } else { "B" };
    let digits = super::lists::digits(prefs.split_once("-nu-")?.1)?;
    let select = |fields: [i32; 7]| {
        let minute = fields[3] * 60 + fields[4];
        let (_, _, labels) = rules.iter().find(|&&(a, b, _)| {
            if a == b {
                minute == a && fields[5] == 0 && fields[6] == 0
            } else if a < b {
                (a..b).contains(&minute)
            } else {
                minute >= a || minute < b
            }
        })?;
        let h = if hour { fields[3] % 12 } else { 0 };
        Some((h, *labels.get(width)?))
    };
    let a = select(start)?;
    let b = select(end.unwrap_or(start))?;
    for (index, (h, label)) in [a, b].into_iter().enumerate() {
        if index == 1 {
            if a == b {
                break;
            }
            sink.kind = "literal";
            sink.source = "shared";
            sink.write_str(" – ").ok()?;
        }
        sink.source = if a == b {
            "shared"
        } else if index == 0 {
            "startRange"
        } else {
            "endRange"
        };
        for ch in pattern.chars() {
            match ch {
                'h' => {
                    sink.kind = "hour";
                    let h = if h == 0 && skeleton.contains('h') {
                        12
                    } else {
                        h as usize
                    };
                    if h >= 10 || skeleton.contains("hh") || skeleton.contains("KK") {
                        sink.write_char(digits[usize::from(h >= 10)]).ok()?
                    }
                    sink.write_char(digits[h % 10]).ok()?;
                }
                'B' => {
                    sink.kind = "dayPeriod";
                    sink.write_str(label).ok()?
                }
                _ => {
                    sink.kind = "literal";
                    sink.write_char(ch).ok()?
                }
            }
        }
    }
    Some(())
}

struct Sink<'a> {
    output: String,
    parts: Option<&'a mut Vec<(&'static str, usize, &'static str)>>,
    kind: &'static str,
    source: &'static str,
    fixed_zero: bool,
    arabic_decimal: bool,
    english_period: bool,
    german_short_weekday: bool,
    minute_second: bool,
    visible: bool,
    years: [Option<String>; 2],
    midnight: [bool; 2],
    midnight_digits: Option<&'static [char; 10]>,
}
impl Write for Sink<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.is_empty() || !self.visible {
            return Ok(());
        }
        if text.len() > 4096 - self.output.len() {
            return Err(fmt::Error);
        }
        self.output
            .try_reserve(text.len())
            .map_err(|_| fmt::Error)?;
        self.output.push_str(text);
        if let Some(parts) = self.parts.as_mut() {
            if let Some((kind, end, source)) = parts.last_mut()
                && *kind == self.kind
                && *source == self.source
            {
                *end = self.output.len()
            } else {
                parts.try_reserve(1).map_err(|_| fmt::Error)?;
                parts.push((self.kind, self.output.len(), self.source));
            }
        }
        Ok(())
    }
}
impl PartsWrite for Sink<'_> {
    type SubPartsWrite = Self;
    fn with_part(
        &mut self,
        part: Part,
        mut f: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let old = self.kind;
        let source = self.source;
        self.source = match part {
            parts::RANGE_START => "startRange",
            parts::RANGE_END => "endRange",
            _ => source,
        };
        self.kind = match part {
            parts::YEAR => "year",
            parts::RELATED_YEAR => "relatedYear",
            parts::YEAR_NAME => "yearName",
            parts::MONTH => "month",
            parts::DAY => "day",
            parts::ERA => "era",
            parts::WEEKDAY => "weekday",
            parts::DAY_PERIOD => "dayPeriod",
            parts::HOUR => "hour",
            parts::MINUTE => "minute",
            parts::SECOND => "second",
            parts::TIME_ZONE_NAME => "timeZoneName",
            icu_decimal::parts::FRACTION if old == "second" => "fractionalSecond",
            icu_decimal::parts::DECIMAL if old == "second" => "literal",
            _ => old,
        };
        // ICU can widen an ms skeleton to an hms pattern. Use field
        // boundaries to retain the locale's digits and internal punctuation.
        if self.minute_second && part == parts::MINUTE {
            self.visible = true;
        }
        if self.minute_second && matches!(part, parts::RANGE_START | parts::RANGE_END) {
            self.visible = false;
        }
        // Keep the English day-period separator consistent across digit sets.
        if self.english_period && part == parts::DAY_PERIOD && self.output.ends_with('\u{202f}') {
            self.output.pop();
            self.output.push(' ');
            if let Some((_, end, _)) = self.parts.as_mut().and_then(|p| p.last_mut()) {
                *end = self.output.len();
            }
        }
        let index = usize::from(self.source == "endRange");
        let start = self.output.len();
        let result =
            if self.arabic_decimal && part == icu_decimal::parts::DECIMAL && old == "second" {
                self.write_char('\u{66b}')
            } else if part == parts::HOUR
                && self.midnight[index]
                && let Some(digits) = self.midnight_digits
            {
                self.write_char(digits[2])?;
                self.write_char(digits[4])
            } else if part == parts::YEAR
                && let Some(year) = self.years[index].take()
            {
                let result = self.write_str(&year);
                self.years[index] = Some(year);
                result
            } else {
                f(self)
            };
        // A combined wide-month pattern can widen an abbreviated weekday.
        // German in-date abbreviations have a period, unlike standalone labels.
        if self.german_short_weekday
            && part == parts::WEEKDAY
            && result.is_ok()
            && matches!(
                &self.output[start..],
                "Montag"
                    | "Dienstag"
                    | "Mittwoch"
                    | "Donnerstag"
                    | "Freitag"
                    | "Samstag"
                    | "Sonntag"
            )
        {
            self.output.truncate(start + 2);
            self.output.push('.');
            if let Some((_, end, _)) = self.parts.as_mut().and_then(|p| p.last_mut()) {
                *end = self.output.len();
            }
        }
        // ICU emits a signed zero for a fixed offset. Preserve the
        // localized zone prefix and keep the part boundary in sync.
        if self.fixed_zero
            && part == parts::TIME_ZONE_NAME
            && result.is_ok()
            && let Some((prefix, digits)) = self.output[start..].split_once('+')
            && !prefix.trim().is_empty()
            && matches!(digits, "0" | "00" | "00:00" | "0:00")
        {
            self.output.truncate(start + prefix.trim_end().len());
            if let Some((_, end, _)) = self.parts.as_mut().and_then(|p| p.last_mut()) {
                *end = self.output.len();
            }
        }
        if self.minute_second {
            if part == parts::SECOND || part == parts::RANGE_END {
                self.visible = false;
            }
            if part == parts::RANGE_START {
                self.visible = true;
            }
        }
        self.kind = old;
        self.source = source;
        result
    }
}
// ICU may fall back to two complete endpoints. Compact only recognized
// patterns, keeping its separator, localized digits and byte boundaries.
fn compact_range(sink: &mut Sink<'_>, same_month: bool, same_date: bool, named: bool) {
    let Some(parts) = sink.parts.as_deref_mut() else {
        return;
    };
    let n = parts.len() / 2;
    if n == 0
        || parts.len() != 2 * n + 1
        || parts[n].2 != "shared"
        || parts[n].0 != "literal"
        || !parts[..n]
            .iter()
            .zip(&parts[n + 1..])
            .all(|(a, b)| a.2 == "startRange" && b.2 == "endRange" && a.0 == b.0)
    {
        return;
    }
    let (prefix, suffix) = if same_date
        && parts[0].0 == "month"
        && let Some(hour) = parts[..n].iter().position(|p| p.0 == "hour")
        && hour > 0
        && parts[..hour].iter().any(|p| p.0 == "day")
    {
        (hour, 0)
    } else if named
        && parts[..n]
            .iter()
            .map(|p| p.0)
            .eq(["month", "literal", "day", "literal", "year"])
    {
        (if same_month { 2 } else { 0 }, 2)
    } else {
        return;
    };
    let left = parts[n - suffix - 1].1;
    let right = parts[n + prefix].1;
    if sink.output[left..parts[n - 1].1] != sink.output[parts[2 * n - suffix].1..]
        || (prefix != 0 && sink.output[..parts[prefix - 1].1] != sink.output[parts[n].1..right])
    {
        return;
    }
    for p in &mut parts[..prefix] {
        p.2 = "shared";
    }
    for p in &mut parts[2 * n + 1 - suffix..] {
        p.2 = "shared";
    }
    // Remove the repeated prefix on the right before shifting the separator.
    sink.output.replace_range(parts[n].1..right, "");
    sink.output.replace_range(left..parts[n - 1].1, "");
    let removed = parts[n - 1].1 - left;
    parts[n].1 -= removed;
    let removed = right - parts[n].1;
    for p in &mut parts[n + 1 + prefix..] {
        p.1 -= removed;
    }
    parts.drain(n + 1..n + 1 + prefix);
    parts.drain(n - suffix..n);
}

pub(super) fn format(
    locale: &str,
    zone: &str,
    start: (i64, [i32; 7]),
    end: Option<(i64, [i32; 7])>,
    skeleton: &str,
    mut parts: Option<&mut Vec<(&'static str, usize, &'static str)>>,
) -> Option<String> {
    // Preserve leap days and weekdays outside ICU's ISO year bounds.
    // Keep the original timestamp for zone rules and replace only the year part.
    let mut start = start;
    let mut end = end;
    let mut years = [None, None];
    let first = start.1[0];
    let last = end.map_or(first, |e| e.1[0]);
    // ICU can expand a two-digit year outside its default century window.
    // Only derive the displayed year directly for ISO and Gregorian calendars.
    let short_year = skeleton.contains("yy")
        && matches!(
            locale
                .split_once("-u-ca-")
                .and_then(|(_, p)| p.split('-').next()),
            Some("gregory" | "iso8601")
        );
    if short_year || first.unsigned_abs() > 9999 || last.unsigned_abs() > 9999 {
        let (_, prefs) = locale.split_once("-u-ca-")?;
        if !matches!(prefs.split('-').next()?, "gregory" | "iso8601") {
            return None;
        }
        let digits = super::lists::digits(prefs.split_once("-nu-")?.1)?;
        let mut mapped = [first, last];
        for (i, y) in [first, last].into_iter().enumerate() {
            if i == 1 && end.is_none() {
                break;
            }
            if y.unsigned_abs() > 9999 {
                let mut proxy = y % 400 + 8000 * y.signum();
                if i == 1 && first == last {
                    proxy = mapped[0]
                } else if proxy == mapped[1 - i] {
                    proxy += 400 * y.signum()
                }
                mapped[i] = proxy;
            } else if !short_year {
                continue;
            }
            let year = y.unsigned_abs() + u32::from(y < 0);
            let number = if skeleton.contains("yy") {
                alloc::format!("{:02}", year % 100)
            } else {
                alloc::format!("{year}")
            };
            years[i] = Some(
                number
                    .bytes()
                    .map(|b| digits[usize::from(b - b'0')])
                    .collect(),
            );
        }
        start.1[0] = mapped[0];
        if let Some(e) = end.as_mut() {
            e.1[0] = mapped[1]
        }
    }
    let minute_second = skeleton.contains('m')
        && skeleton.contains('s')
        && skeleton.bytes().all(|b| matches!(b, b'm' | b's' | b'S'));
    if let Some(p) = parts.as_mut() {
        p.clear()
    }
    let named = skeleton.contains("MMM") && !skeleton.contains("MMMMM");
    let compact = end
        .filter(|_| {
            first == last
                && matches!(locale.split("-u-").next(), Some("en" | "en-US"))
                && (named || skeleton.contains(['k', 'K', 'h', 'H']))
        })
        .map(|e| (start.1[1] == e.1[1], start.1[..3] == e.1[..3]));
    let mut scratch = Vec::new();
    let parts = if compact.is_some() {
        Some(parts.unwrap_or(&mut scratch))
    } else {
        parts
    };
    let mut sink = Sink {
        output: String::new(),
        parts,
        kind: "literal",
        source: "shared",
        arabic_decimal: locale.ends_with("-nu-arab") || locale.ends_with("-nu-arabext"),
        english_period: locale.starts_with("en-"),
        german_short_weekday: locale.starts_with("de-")
            && skeleton.contains('d')
            && skeleton.matches('E').count() == 1,
        fixed_zero: zone == "+00:00" || zone == "-00:00",
        minute_second,
        visible: !minute_second,
        years,
        midnight: [start.1[3] == 0, end.is_some_and(|e| e.1[3] == 0)],
        midnight_digits: if skeleton.contains('k') {
            Some(super::lists::digits(locale.split_once("-nu-")?.1)?)
        } else {
            None
        },
    };
    if skeleton.contains('B')
        && skeleton.bytes().all(|x| matches!(x, b'B' | b'h' | b'K'))
        && flexible(locale, skeleton, start.1, end.map(|e| e.1), &mut sink).is_some()
    {
        return Some(sink.output);
    }
    // ICU supports h23 patterns. Render hour 24 at midnight in the part sink.
    let adjusted;
    let locale = if skeleton.contains('k') {
        adjusted = locale.replace("-hc-h24-", "-hc-h23-");
        adjusted.as_str()
    } else {
        locale
    };
    let locale = locale.parse::<super::Locale>().ok()?;
    let normalized;
    let pattern = if skeleton.contains(['K', 'k']) {
        normalized = skeleton
            .chars()
            .map(|ch| match ch {
                'K' => 'h',
                'k' => 'H',
                _ => ch,
            })
            .collect::<String>();
        normalized.as_str()
    } else {
        skeleton
    };
    let set = DateTimeFieldBag::try_from_skeleton(pattern)
        .ok()?
        .to_composite_field_set();
    let input = |(seconds, fields): (i64, [i32; 7])| {
        let [y, m, d, h, min, s, ms] = fields;
        let date = Date::try_new_iso(y, m.try_into().ok()?, d.try_into().ok()?).ok()?;
        let time = Time::try_new(
            h.try_into().ok()?,
            min.try_into().ok()?,
            s.try_into().ok()?,
            u32::try_from(ms).ok()?.checked_mul(1000000)?,
        )
        .ok()?;
        let offset = UtcOffset::try_from_seconds(super::zones::offset(zone, seconds)?).ok()?;
        let zone = IanaParserBorrowed::new()
            .parse(zone)
            .with_offset(Some(offset))
            .with_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(seconds));
        Some(ZonedDateTime { date, time, zone })
    };
    let precision = match skeleton.matches('S').count() {
        0 => 1000,
        1 => 100,
        2 => 10,
        _ => 1,
    };
    let visible = |mut fields: [i32; 7]| {
        fields[6] -= fields[6] % precision;
        if minute_second {
            fields[..4].fill(0);
        }
        fields
    };
    let end = end.filter(|e| {
        visible(e.1) != visible(start.1)
            || (skeleton.contains(['z', 'v', 'O'])
                && super::zones::offset(zone, start.0) != super::zones::offset(zone, e.0))
    });
    let start = input(start)?;
    if let Some(end) = end {
        let formatter =
            icu_datetime::range::DateRangeFormatter::try_new(locale.into(), set).ok()?;
        formatter
            .format(&start, &input(end)?)
            .write_to_parts(&mut sink)
            .ok()?;
    } else {
        let formatter = DateTimeFormatter::try_new(locale.into(), set).ok()?;
        formatter.format(&start).write_to_parts(&mut sink).ok()?;
    }
    if let Some((same_month, same_date)) = compact {
        compact_range(&mut sink, same_month, same_date, named);
    }
    Some(sink.output)
}
