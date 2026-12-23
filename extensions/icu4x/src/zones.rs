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

#[cfg(test)]
mod tests {
    use super::*;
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
