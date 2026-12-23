#![doc = include_str!("../README.md")]
//! Optional Temporal string parsing without system time or implicit I/O.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
pub use ruvex_engine as engine;
use temporal::{Instant, PlainDate, PlainDateTime, PlainTime};

pub struct Temporal;

fn fields(t: PlainTime) -> [i64; 6] {
    [
        t.hour().into(),
        t.minute().into(),
        t.second().into(),
        t.millisecond().into(),
        t.microsecond().into(),
        t.nanosecond().into(),
    ]
}
fn civil(d: PlainDate) -> Option<(i32, u8, u8)> {
    (d.calendar() == &temporal::Calendar::ISO).then(|| (d.year(), d.month(), d.day()))
}
fn duration(fields: &[i128; 10]) -> Option<temporal::Duration> {
    let [
        years,
        months,
        weeks,
        days,
        hours,
        minutes,
        seconds,
        ms,
        us,
        ns,
    ] = *fields;
    temporal::Duration::new(
        years.try_into().ok()?,
        months.try_into().ok()?,
        weeks.try_into().ok()?,
        days.try_into().ok()?,
        hours.try_into().ok()?,
        minutes.try_into().ok()?,
        seconds.try_into().ok()?,
        ms.try_into().ok()?,
        us,
        ns,
    )
    .ok()
}
fn year_month((y, m, d): (i32, u8, u8), id: &str) -> Option<temporal::PlainYearMonth> {
    temporal::PlainYearMonth::try_new(
        y,
        m,
        Some(d),
        temporal::Calendar::try_from_utf8(id.as_bytes()).ok()?,
    )
    .ok()
}
fn padded<const N: usize>(s: &str) -> [u8; N] {
    let mut out = [0; N];
    out[..s.len()].copy_from_slice(s.as_bytes());
    out
}
fn reference_date(ns: i128) -> Option<(i32, u8, u8)> {
    let date = ruvex_calendar::Civil::from_day(ns.div_euclid(86_400_000_000_000).try_into().ok()?)?;
    Some((date.year, date.month, date.day))
}
fn settings(options: &engine::DateDifference) -> Option<temporal::options::DifferenceSettings> {
    use temporal::options::{DifferenceSettings, RoundingIncrement};
    let mut settings = DifferenceSettings::default();
    settings.largest_unit = Some(options.largest.parse().ok()?);
    settings.smallest_unit = Some(options.smallest.parse().ok()?);
    settings.rounding_mode = Some(options.rounding.parse().ok()?);
    settings.increment = Some(RoundingIncrement::try_new(options.increment).ok()?);

    Some(settings)
}
fn project(
    ((y, m, d), [h, min, s, ms, us, ns]): engine::IsoDateTime,
    id: &str,
) -> Option<PlainDateTime> {
    let t = PlainDateTime::try_new_iso(
        y,
        m,
        d,
        h.try_into().ok()?,
        min.try_into().ok()?,
        s.try_into().ok()?,
        ms.try_into().ok()?,
        us.try_into().ok()?,
        ns.try_into().ok()?,
    )
    .ok()?;
    Some(t.with_calendar(temporal::Calendar::try_from_utf8(id.as_bytes()).ok()?))
}
fn coordinates(t: PlainDateTime) -> Option<engine::IsoDateTime> {
    let t = t.with_calendar(temporal::Calendar::ISO);
    Some((civil(t.to_plain_date())?, fields(t.to_plain_time())))
}
impl engine::TemporalProvider for Temporal {
    fn annotated_date_time(&self, text: &[u16]) -> Option<(engine::IsoDateTime, &'static str)> {
        if !ruvex_calendar::valid_annotations(text) {
            return None;
        }
        let t = PlainDateTime::from_utf16(text).ok()?;
        let id = t.calendar().identifier();
        Some((coordinates(t)?, id))
    }
    fn shift_date_time(
        &self,
        start: engine::IsoDateTime,
        id: &str,
        span: &[i128; 10],
        subtract: bool,
        reject: bool,
    ) -> Option<engine::IsoDateTime> {
        use temporal::options::Overflow;
        let start = project(start, id)?;
        let span = duration(span)?;
        let overflow = Some(if reject {
            Overflow::Reject
        } else {
            Overflow::Constrain
        });
        coordinates(
            if subtract {
                start.subtract(&span, overflow)
            } else {
                start.add(&span, overflow)
            }
            .ok()?,
        )
    }
    fn date_time_difference(
        &self,
        start: engine::IsoDateTime,
        end: engine::IsoDateTime,
        id: &str,
        opts: engine::DateDifference,
    ) -> Option<[i128; 10]> {
        let a = project(start, id)?;
        let b = project(end, id)?;
        let settings = settings(&opts)?;
        let d = if opts.since {
            a.since(&b, settings)
        } else {
            a.until(&b, settings)
        }
        .ok()?;
        Some([
            d.years().into(),
            d.months().into(),
            d.weeks().into(),
            d.days().into(),
            d.hours().into(),
            d.minutes().into(),
            d.seconds().into(),
            d.milliseconds().into(),
            d.microseconds(),
            d.nanoseconds(),
        ])
    }

    fn year_month_fields(&self, iso: (i32, u8, u8), id: &str) -> Option<engine::YearMonthFields> {
        let date = year_month(iso, id)?;
        Some(engine::YearMonthFields {
            year: date.year(),
            month: date.month(),
            month_code: padded(date.month_code().as_str()),
            era: date.era().map(|s| padded(s.as_str())),
            era_year: date.era_year(),
            days_in_month: date.days_in_month(),
            days_in_year: date.days_in_year(),
            months_in_year: date.months_in_year(),
            leap: date.in_leap_year(),
        })
    }
    fn project_partial(
        &self,
        (y, m, d): (i32, u8, u8),
        id: &str,
        ym: bool,
    ) -> Option<(i32, u8, u8)> {
        let date = PlainDate::try_new_iso(y, m, d)
            .ok()?
            .with_calendar(temporal::Calendar::try_from_utf8(id.as_bytes()).ok()?);
        let epoch = if ym {
            date.to_plain_year_month().ok()?.epoch_ns_for_utc()
        } else {
            date.to_plain_month_day().ok()?.epoch_ns_for_utc()
        };
        reference_date(epoch.as_i128())
    }
    fn complete_partial(
        &self,
        date: (i32, u8, u8),
        id: &str,
        ym: bool,
        field: Option<i32>,
        era: Option<(&str, i32)>,
    ) -> Option<(i32, u8, u8)> {
        use temporal::{Calendar, fields::CalendarFields};
        let fields = CalendarFields::new();
        let result = if ym {
            year_month(date, id)?
                .to_plain_date(Some(fields.with_day(field?.min(255).try_into().ok()?)))
        } else {
            let (y, m, d) = date;
            let fields = if let Some(year) = field {
                fields.with_year(year)
            } else {
                fields
            };
            let fields = if let Some((name, n)) = era {
                fields
                    .with_era(Some(name.parse().ok()?))
                    .with_era_year(Some(n))
            } else {
                fields
            };
            temporal::PlainMonthDay::new_with_overflow(
                m,
                d,
                Calendar::try_from_utf8(id.as_bytes()).ok()?,
                temporal::options::Overflow::Reject,
                Some(y),
            )
            .ok()?
            .to_plain_date(Some(fields))
        }
        .ok()?;
        civil(result.with_calendar(Calendar::ISO))
    }
    fn partial_reference(&self, text: &[u16], year_month: bool) -> Option<(i32, u8, u8)> {
        let ns = if year_month {
            temporal::PlainYearMonth::from_utf16(text)
                .ok()?
                .epoch_ns_for_utc()
        } else {
            temporal::PlainMonthDay::from_utf16(text)
                .ok()?
                .epoch_ns_for_utc()
        };
        reference_date(ns.as_i128())
    }
    fn shift_year_month(
        &self,
        date: (i32, u8, u8),
        id: &str,
        fields: &[i128; 10],
        subtract: bool,
        reject: bool,
    ) -> Option<(i32, u8, u8)> {
        use temporal::options::Overflow;
        let start = year_month(date, id)?;
        let span = duration(fields)?;
        let overflow = if reject {
            Overflow::Reject
        } else {
            Overflow::Constrain
        };
        let result = if subtract {
            start.subtract(&span, overflow)
        } else {
            start.add(&span, overflow)
        }
        .ok()?;
        reference_date(result.epoch_ns_for_utc().as_i128())
    }
    fn year_month_difference(
        &self,
        start: (i32, u8, u8),
        end: (i32, u8, u8),
        id: &str,
        options: engine::DateDifference,
    ) -> Option<(i128, i128)> {
        let start = year_month(start, id)?;
        let end = year_month(end, id)?;
        let settings = settings(&options)?;
        let span = if options.since {
            start.since(&end, settings)
        } else {
            start.until(&end, settings)
        }
        .ok()?;
        Some((span.years().into(), span.months().into()))
    }
    fn date_difference(
        &self,
        start: (i32, u8, u8),
        end: (i32, u8, u8),
        id: &str,
        options: engine::DateDifference,
    ) -> Option<[i128; 4]> {
        let calendar = temporal::Calendar::try_from_utf8(id.as_bytes()).ok()?;
        let project = |(y, m, d)| {
            Some(
                PlainDate::try_new_iso(y, m, d)
                    .ok()?
                    .with_calendar(calendar.clone()),
            )
        };
        let start = project(start)?;
        let end = project(end)?;
        let settings = settings(&options)?;
        let span = if options.since {
            start.since(&end, settings)
        } else {
            start.until(&end, settings)
        }
        .ok()?;
        Some([span.years(), span.months(), span.weeks(), span.days()].map(i128::from))
    }
    fn shift_date(
        &self,
        (y, m, d): (i32, u8, u8),
        id: &str,
        fields: &[i128; 10],
        subtract: bool,
        reject: bool,
    ) -> Option<(i32, u8, u8)> {
        use temporal::{Calendar, options::Overflow};
        let date = PlainDate::try_new_iso(y, m, d)
            .ok()?
            .with_calendar(Calendar::try_from_utf8(id.as_bytes()).ok()?);
        let duration = duration(fields)?;
        let overflow = Some(if reject {
            Overflow::Reject
        } else {
            Overflow::Constrain
        });
        let shifted = if subtract {
            date.subtract(&duration, overflow)
        } else {
            date.add(&duration, overflow)
        }
        .ok()?;
        civil(shifted.with_calendar(Calendar::ISO))
    }
    fn calendar_name(&self, input: &[u16]) -> Option<&'static str> {
        let text = alloc::string::String::from_utf16(input).ok()?;
        Some(text.parse::<temporal::Calendar>().ok()?.identifier())
    }
    fn partial_from_fields(
        &self,
        id: &str,
        input: engine::DateFields<'_>,
        ym: bool,
    ) -> Option<(i32, u8, u8)> {
        let base = input.base;
        let (fields, overflow) = date_fields(id, input)?;
        let epoch = if ym {
            let result = if let Some(d) = base {
                year_month(d, id)?.with(fields.calendar_fields.into(), Some(overflow))
            } else {
                temporal::PlainYearMonth::from_partial(
                    temporal::partial::PartialYearMonth {
                        calendar: fields.calendar,
                        calendar_fields: fields.calendar_fields.into(),
                    },
                    Some(overflow),
                )
            }
            .ok()?;
            result.epoch_ns_for_utc()
        } else {
            let result = if let Some((y, m, d)) = base {
                temporal::PlainMonthDay::new_with_overflow(
                    m,
                    d,
                    fields.calendar,
                    temporal::options::Overflow::Reject,
                    Some(y),
                )
                .ok()?
                .with(fields.calendar_fields, Some(overflow))
            } else {
                temporal::PlainMonthDay::from_partial(fields, Some(overflow))
            }
            .ok()?;
            result.epoch_ns_for_utc()
        };
        reference_date(epoch.as_i128())
    }
    fn date_from_fields(&self, id: &str, input: engine::DateFields<'_>) -> Option<(i32, u8, u8)> {
        use temporal::Calendar;
        let base = input.base;
        let (fields, overflow) = date_fields(id, input)?;
        let result = if let Some((y, m, d)) = base {
            PlainDate::try_new_iso(y, m, d)
                .ok()?
                .with_calendar(fields.calendar)
                .with(fields.calendar_fields, Some(overflow))
        } else {
            PlainDate::from_partial(fields, Some(overflow))
        }
        .ok()?;
        civil(result.with_calendar(Calendar::ISO))
    }
    fn annotated_date(&self, input: &[u16]) -> Option<(i32, u8, u8, &'static str)> {
        if !ruvex_calendar::valid_annotations(input) {
            return None;
        }
        let d = PlainDate::from_utf16(input).ok()?;
        let iso = d.with_calendar(temporal::Calendar::ISO);
        Some((
            iso.year(),
            iso.month(),
            iso.day(),
            d.calendar().identifier(),
        ))
    }
    fn calendar_fields(
        &self,
        (y, m, d): (i32, u8, u8),
        id: &str,
    ) -> Option<engine::CalendarFields> {
        let calendar = temporal::Calendar::try_from_utf8(id.as_bytes()).ok()?;
        let date = PlainDate::try_new_iso(y, m, d)
            .ok()?
            .with_calendar(calendar);
        Some(engine::CalendarFields {
            year: date.year(),
            month: date.month(),
            day: date.day(),
            month_code: padded(date.month_code().as_str()),
            era: date.era().map(|value| padded(value.as_str())),
            era_year: date.era_year(),
            ordinal: date.day_of_year(),
            week: date.week_of_year(),
            week_year: date.year_of_week(),
            days_in_month: date.days_in_month(),
            days_in_year: date.days_in_year(),
            months_in_year: date.months_in_year(),
            leap: date.in_leap_year(),
        })
    }

    fn instant_ns(&self, input: &[u16]) -> Option<i128> {
        if !ruvex_calendar::valid_annotations(input) {
            return None;
        }
        Some(
            Instant::from_utf16(input)
                .ok()?
                .epoch_nanoseconds()
                .as_i128(),
        )
    }
    fn date(&self, input: &[u16]) -> Option<(i32, u8, u8)> {
        if !ruvex_calendar::valid_annotations(input) {
            return None;
        }
        civil(PlainDate::from_utf16(input).ok()?)
    }
    fn time(&self, input: &[u16]) -> Option<[i64; 6]> {
        if !ruvex_calendar::valid_annotations(input) {
            return None;
        }
        // Basic times can share a prefix with month-day or year-month forms.
        // Disambiguate before delegating extended and T-prefixed forms.
        if matches!(input.get(2), Some(48..=57 | 45)) && !matches!(input.first(), Some(84 | 116)) {
            return ruvex_calendar::PlainTime::parse_iso(input).map(|t| t.fields());
        }
        Some(fields(PlainTime::from_utf16(input).ok()?))
    }
    fn date_time(&self, input: &[u16]) -> Option<((i32, u8, u8), [i64; 6])> {
        if !ruvex_calendar::valid_annotations(input) {
            return None;
        }
        let t = PlainDateTime::from_utf16(input).ok()?;
        Some((civil(t.to_plain_date())?, fields(t.to_plain_time())))
    }
}

fn date_fields(
    id: &str,
    input: engine::DateFields<'_>,
) -> Option<(temporal::partial::PartialDate, temporal::options::Overflow)> {
    let engine::DateFields {
        base: _,
        year,
        month,
        code,
        era,
        day,
        reject,
    } = input;
    use temporal::{Calendar, MonthCode, options::Overflow, partial::PartialDate};
    let code = match code {
        Some(s) => Some(MonthCode::try_from_utf8(s.as_bytes()).ok()?),
        None => None,
    };
    let (era, era_year) = match era {
        Some((name, y)) => (Some(name.parse().ok()?), Some(y)),
        None => (None, None),
    };
    let fields = PartialDate::new()
        .with_calendar(Calendar::try_from_utf8(id.as_bytes()).ok()?)
        .with_year(year)
        .with_era(era)
        .with_era_year(era_year)
        .with_month(month)
        .with_month_code(code)
        .with_day(day);
    let overflow = if reject {
        Overflow::Reject
    } else {
        Overflow::Constrain
    };
    Some((fields, overflow))
}
