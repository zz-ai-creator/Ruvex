//! Named identifiers and fixed offsets for Intl date formatting.
use super::lists::ZONE_NAMES;
use alloc::string::String;

fn minutes(name: &str) -> Option<i16> {
    let pair = |a: u8, b: u8| {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            Some(i16::from((a - b'0') * 10 + (b - b'0')))
        } else {
            None
        }
    };
    let (sign, rest) = name.as_bytes().split_first()?;
    let sign = match sign {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = match *rest {
        [a, b] => (pair(a, b)?, 0),
        [a, b, c, d] | [a, b, b':', c, d] => (pair(a, b)?, pair(c, d)?),
        _ => return None,
    };
    (h < 24 && m < 60).then_some(sign * (h * 60 + m))
}

fn identifiers(name: &str) -> Option<(&'static str, &'static str)> {
    if name.len() > 64 || !name.is_ascii() {
        return None;
    }
    let i = ZONE_NAMES
        .binary_search_by(|(alias, _)| {
            alias
                .bytes()
                .map(|b| b.to_ascii_lowercase())
                .cmp(name.bytes().map(|b| b.to_ascii_lowercase()))
        })
        .ok()?;
    let (alias, primary) = ZONE_NAMES[i];
    // CLDR also preserves retired spellings that are absent from the pinned tzdb.
    tzdb_data::find_tz(alias.as_bytes())?;
    Some((alias, primary))
}
fn named(name: &str) -> Option<&'static str> {
    identifiers(name).map(|(_, primary)| primary)
}

pub(super) fn canonical(name: &str) -> Option<String> {
    if let Some(m) = minutes(name) {
        let sign = if m < 0 { '-' } else { '+' };
        return Some(alloc::format!(
            "{sign}{:02}:{:02}",
            m.abs() / 60,
            m.abs() % 60
        ));
    }
    identifiers(name).map(|(id, _)| String::from(id))
}

pub(super) fn offset(name: &str, unix_seconds: i64) -> Option<i32> {
    if let Some(m) = minutes(name) {
        return Some(i32::from(m) * 60);
    }
    let zone = tzdb_data::find_tz(named(name)?.as_bytes())?;
    Some(zone.find_local_time_type(unix_seconds).ok()?.ut_offset())
}

fn transition_day(year: i32, rule: &tz::timezone::RuleDay) -> Option<i64> {
    use ruvex_calendar::{Civil, days_in_month, leap};
    use tz::timezone::RuleDay;
    let first = |month| {
        Civil {
            year,
            month,
            day: 1,
        }
        .epoch_day()
    };
    match rule {
        RuleDay::Julian1WithoutLeap(day) => {
            Some(first(1)? + i64::from(day.get()) - 1 + i64::from(leap(year) && day.get() >= 60))
        }
        RuleDay::Julian0WithLeap(day) => Some(first(1)? + i64::from(day.get())),
        RuleDay::MonthWeekDay(day) => {
            let month = day.month();
            let start = first(month)?;
            let weekday = (start + 4).rem_euclid(7);
            let mut offset =
                (i64::from(day.week_day()) - weekday).rem_euclid(7) + 7 * i64::from(day.week() - 1);
            if offset >= i64::from(days_in_month(year, month)) {
                offset -= 7;
            }
            Some(start + offset)
        }
    }
}

pub(super) fn transition(name: &str, bound: i64, forward: bool) -> Option<i64> {
    let zone = tzdb_data::find_tz(named(name)?.as_bytes())?;
    let table = zone.transitions();
    let last = table.last().map(|t| t.unix_leap_time());
    let changes = |at: i64| -> Option<bool> {
        let offset = |t| zone.find_local_time_type(t).ok().map(|v| v.ut_offset());
        Some(offset(at.checked_sub(1)?)? != offset(at)?)
    };
    if forward {
        let i = table.partition_point(|t| t.unix_leap_time() < bound);
        for transition in &table[i..] {
            let at = transition.unix_leap_time();
            if changes(at)? {
                return Some(at);
            }
        }
    }
    // The POSIX tail applies only after the last explicit TZif entry.
    // Include adjacent years for southern-hemisphere and out-of-day rules.
    if let Some(tz::timezone::TransitionRule::Alternate(rule)) = zone.extra_rule()
        && (forward || last.is_none_or(|t| bound > t))
    {
        let pivot = if forward {
            last.map_or(bound, |t| bound.max(t))
        } else {
            bound
        };
        let y = ruvex_calendar::Civil::from_day(pivot.div_euclid(86400))?.year;
        let mut best = None;
        for year in y.checked_sub(1)?..=y.checked_add(1)? {
            for (day, seconds, offset) in [
                (
                    rule.dst_start(),
                    rule.dst_start_time(),
                    rule.std().ut_offset(),
                ),
                (rule.dst_end(), rule.dst_end_time(), rule.dst().ut_offset()),
            ] {
                let at =
                    transition_day(year, day)? * 86400 + i64::from(seconds) - i64::from(offset);
                if last.is_some_and(|t| at <= t) || (if forward { at < bound } else { at > bound })
                {
                    continue;
                }
                if best.is_none_or(|b| if forward { at < b } else { at > b }) && changes(at)? {
                    best = Some(at)
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    if !forward {
        let i = table.partition_point(|t| t.unix_leap_time() <= bound);
        for transition in table[..i].iter().rev() {
            let at = transition.unix_leap_time();
            if changes(at)? {
                return Some(at);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transition_queries_skip_metadata_only_changes() {
        let mut offsets = 0;
        let mut metadata = 0;
        for &(name, primary) in ZONE_NAMES {
            if name != primary {
                continue;
            }
            let Some(zone) = tzdb_data::find_tz(primary.as_bytes()) else {
                continue;
            };
            for row in zone.transitions() {
                let t = row.unix_leap_time();
                if !(-8640000000000..=8640000000000).contains(&t) {
                    continue;
                }
                let before = zone.find_local_time_type(t - 1).unwrap().ut_offset();
                let after = zone.find_local_time_type(t).unwrap().ut_offset();
                let changed = before != after;
                if changed {
                    offsets += 1
                } else {
                    metadata += 1
                }
                for forward in [false, true] {
                    assert_eq!(
                        transition(name, t, forward) == Some(t),
                        changed,
                        "{name} at {t}"
                    );
                }
            }
        }
        assert!(offsets > 0 && metadata > 0);
    }

    #[test]
    fn known_names_round_trip() {
        assert_eq!(tzdb_data::VERSION, "2025b");
        // The pinned tzdb links these aliases to zones outside their CLDR
        // territory. Check both histories instead of silently substituting
        // the raw link target for the resolved primary identifier.
        let historic_links = [
            ("Africa/Asmera", "Africa/Asmara"),
            ("Africa/Timbuktu", "Africa/Bamako"),
            ("America/Coral_Harbour", "America/Atikokan"),
            ("America/Virgin", "America/St_Thomas"),
            ("Antarctica/South_Pole", "Antarctica/McMurdo"),
            ("Iceland", "Atlantic/Reykjavik"),
            ("Pacific/Ponape", "Pacific/Pohnpei"),
            ("Pacific/Truk", "Pacific/Chuuk"),
            ("Pacific/Yap", "Pacific/Chuuk"),
        ];
        for &name in tzdb_data::TZ_NAMES {
            let primary = named(name).expect(name);
            assert_eq!(canonical(name).as_deref(), Some(name));
            assert_eq!(named(primary), Some(primary), "{name}");
            let original = tzdb_data::find_tz(name.as_bytes()).unwrap();
            for timestamp in [
                -8640000000000,
                -2208988800,
                0,
                1710054000,
                1730613600,
                8640000000000,
            ] {
                let raw = original
                    .find_local_time_type(timestamp)
                    .unwrap()
                    .ut_offset();
                let expected = tzdb_data::find_tz(primary.as_bytes())
                    .unwrap()
                    .find_local_time_type(timestamp)
                    .unwrap()
                    .ut_offset();
                assert_eq!(
                    offset(name, timestamp),
                    Some(expected),
                    "{name} at {timestamp}"
                );
                assert_eq!(
                    raw != expected,
                    timestamp < 0 && historic_links.contains(&(name, primary)),
                    "{name} at {timestamp}"
                );
            }
        }
    }
    #[test]
    fn supported_values_are_primary() {
        for &zone in crate::lists::ZONES {
            assert_eq!(super::canonical(zone).as_deref(), Some(zone));
        }
    }

    #[test]
    fn canonical_names_and_transitions() {
        for (input, want) in [
            ("us/EASTERN", "US/Eastern"),
            ("asia/calcutta", "Asia/Calcutta"),
            ("Etc/GMT", "Etc/GMT"),
            ("GMT", "GMT"),
            ("-00", "+00:00"),
            ("+0545", "+05:45"),
            ("-23:59", "-23:59"),
        ] {
            assert_eq!(canonical(input).as_deref(), Some(want));
        }
        for invalid in [
            "",
            "Etc/Unknown",
            "+24",
            "-1460",
            "UTC+1",
            "+00:00:00",
            "-1",
            "Z",
            " America/New_York",
            "../UTC",
            "−01",
        ] {
            assert_eq!(canonical(invalid), None, "{invalid}");
        }
        assert_eq!(offset("America/New_York", 1710053999), Some(-18000));
        assert_eq!(offset("US/Eastern", 1710054000), Some(-14400));
        assert_eq!(offset("Etc/GMT+5", 0), Some(-18000));
        assert_eq!(offset("+0545", -1), Some(20700));
    }
}
