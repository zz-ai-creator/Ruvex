#![doc = include_str!("../README.md")]
//! Optional Temporal string parsing without system time or implicit I/O.
#![no_std]
#![forbid(unsafe_code)]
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
impl engine::TemporalProvider for Temporal {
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
