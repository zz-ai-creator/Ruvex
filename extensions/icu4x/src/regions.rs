//! Unicode CLDR 48, common/supplemental/supplementalData.xml.
//! Calendar preferences, preferred hour formats and week data.
//! See UNICODE-LICENSE.txt.
use crate::engine::RegionPreferences;
pub fn preferences(language: &str, region: &str) -> RegionPreferences<'static> {
    let hour_cycle = match (language, region) {
        ("ar", "001") => "h12",
        ("en", "001") => "h12",
        ("fr", "CA") => "h23",
        ("ku", "SY") => "h23",
        _ => match region {
            "419" | "AE" | "AG" | "AL" | "AR" | "AS" | "AU" | "BB" | "BD" | "BH" | "BM" | "BN"
            | "BO" | "BS" | "BT" | "CA" | "CL" | "CO" | "CR" | "CU" | "CY" | "DJ" | "DM" | "DO"
            | "DZ" | "EC" | "EG" | "EH" | "ER" | "ET" | "FJ" | "FM" | "GD" | "GH" | "GM" | "GR"
            | "GT" | "GU" | "GY" | "HK" | "HN" | "IN" | "IQ" | "JM" | "JO" | "KH" | "KI" | "KN"
            | "KP" | "KR" | "KW" | "KY" | "LB" | "LC" | "LR" | "LS" | "LY" | "MH" | "MO" | "MP"
            | "MR" | "MW" | "MX" | "MY" | "NA" | "NI" | "NZ" | "OM" | "PA" | "PE" | "PG" | "PH"
            | "PK" | "PR" | "PS" | "PW" | "PY" | "QA" | "SA" | "SB" | "SD" | "SG" | "SL" | "SO"
            | "SS" | "SV" | "SY" | "SZ" | "TC" | "TD" | "TN" | "TO" | "TT" | "TW" | "UM" | "US"
            | "UY" | "VC" | "VE" | "VG" | "VI" | "VU" | "WS" | "YE" | "ZM" => "h12",
            _ => "h23",
        },
    };
    RegionPreferences {
        hour_cycle,
        calendars: match region {
            "TH" => &["buddhist", "gregory"],
            "CN" | "CX" | "HK" | "MO" | "SG" => &["gregory", "chinese"],
            "EG" => &[
                "gregory",
                "coptic",
                "islamic",
                "islamic-civil",
                "islamic-tbla",
            ],
            "KR" => &["gregory", "dangi"],
            "ET" => &["gregory", "ethiopic"],
            "IL" => &[
                "gregory",
                "hebrew",
                "islamic",
                "islamic-civil",
                "islamic-tbla",
            ],
            "IN" => &["gregory", "indian"],
            "BD" | "DJ" | "DZ" | "EH" | "ER" | "ID" | "IQ" | "JO" | "KM" | "LB" | "LY" | "MA"
            | "MR" | "MY" | "NE" | "OM" | "PK" | "PS" | "SD" | "SY" | "TD" | "TN" | "YE" => {
                &["gregory", "islamic", "islamic-civil", "islamic-tbla"]
            }
            "AL" | "AZ" | "MV" | "TJ" | "TM" | "TR" | "UZ" | "XK" => {
                &["gregory", "islamic-civil", "islamic-tbla"]
            }
            "AE" | "BH" | "KW" | "QA" => &[
                "gregory",
                "islamic-umalqura",
                "islamic",
                "islamic-civil",
                "islamic-tbla",
            ],
            "SA" => &["gregory", "islamic-umalqura", "islamic", "islamic-rgsa"],
            "JP" => &["gregory", "japanese"],
            "TW" => &["gregory", "roc", "chinese"],
            "AF" | "IR" => &[
                "persian",
                "gregory",
                "islamic",
                "islamic-civil",
                "islamic-tbla",
            ],
            _ => &["gregory"],
        },
        first_day: match region {
            "MV" => 5,
            "AF" | "BH" | "DJ" | "DZ" | "EG" | "IQ" | "IR" | "JO" | "KW" | "LY" | "OM" | "QA"
            | "SD" | "SY" => 6,
            "AG" | "AS" | "BD" | "BR" | "BS" | "BT" | "BW" | "BZ" | "CA" | "CO" | "DM" | "DO"
            | "ET" | "GT" | "GU" | "HK" | "HN" | "ID" | "IL" | "IN" | "IS" | "JM" | "JP" | "KE"
            | "KH" | "KR" | "LA" | "MH" | "MM" | "MO" | "MT" | "MX" | "MZ" | "NI" | "NP" | "PA"
            | "PE" | "PH" | "PK" | "PR" | "PT" | "PY" | "SA" | "SG" | "SV" | "TH" | "TT" | "TW"
            | "UM" | "US" | "VE" | "VI" | "WS" | "YE" | "ZA" | "ZW" => 7,
            _ => 1,
        },
        weekend: (
            match region {
                "AF" => 4,
                "BH" | "DZ" | "EG" | "IL" | "IQ" | "IR" | "JO" | "KW" | "LY" | "OM" | "QA"
                | "SA" | "SD" | "SY" | "YE" => 5,
                "IN" | "UG" => 7,
                _ => 6,
            },
            match region {
                "AF" | "IR" => 5,
                "BH" | "DZ" | "EG" | "IL" | "IQ" | "JO" | "KW" | "LY" | "OM" | "QA" | "SA"
                | "SD" | "SY" | "YE" => 6,
                _ => 7,
            },
        ),
    }
}
