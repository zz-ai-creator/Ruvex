//! Unicode CLDR 47, common/bcp47. See UNICODE-LICENSE.txt.
use super::*;
use icu_locale::extensions::{transform, unicode};

pub(super) fn normalize(locale: &mut Locale) -> Option<()> {
    let keywords = &mut locale.extensions.unicode.keywords;
    if !keywords.is_empty() {
        for name in ["ca", "kb", "kc", "kh", "kk", "kn", "ks", "ms", "tz"] {
            let key = name.parse::<unicode::Key>().ok()?;
            let Some(value) = keywords.get_mut(&key) else {
                continue;
            };
            let text = value.to_string();
            let replacement = match (name, text.as_str()) {
                ("ca", "ethiopic-amete-alem") => "ethioaa",
                ("ca", "islamicc") => "islamic-civil",
                ("kb" | "kc" | "kh" | "kk" | "kn", "yes") => "true",
                ("ks", "primary") => "level1",
                ("ks", "tertiary") => "level3",
                ("ms", "imperial") => "uksystem",
                ("tz", zone) => match timezone(zone) {
                    Some(v) => v,
                    None => continue,
                },
                _ => continue,
            };
            *value = replacement.parse().ok()?;
        }
    }
    let fields = &mut locale.extensions.transform.fields;
    let key = "m0".parse::<transform::Key>().ok()?;
    if let Some(value) = fields.get(&key) {
        let alias = match value.to_string().as_str() {
            "names" => "prprname",
            "beta-metsehaf" => "betamets",
            "ies-jes" => "iesjes",
            "tekie-alibekit" => "tekieali",
            _ => return Some(()),
        };
        fields.set(key, alias.parse().ok()?);
    }
    Some(())
}
fn timezone(name: &str) -> Option<&'static str> {
    Some(match name {
        "aqams" => "nzakl",
        "aukns" => "auhba",
        "caffs" => "cawnp",
        "camtr" | "canpg" | "cathu" => "cator",
        "capnt" => "caiql",
        "cayzf" => "caedm",
        "cnckg" | "cnhrb" | "prc" => "cnsha",
        "cnkhg" => "cnurc",
        "cst6cdt" => "uschi",
        "est5edt" => "usnyc",
        "gaza" => "gazastrp",
        "mncoq" => "mnuln",
        "mst7mdt" | "usnavajo" | "navajo" => "usden",
        "mxstis" => "mxtij",
        "pst8pdt" => "uslax",
        "uaozh" | "uauzh" => "uaiev",
        "umjon" | "hst" => "ushnl",
        "cet" | "met" => "bebru",
        "cuba" => "cuhav",
        "egypt" => "egcai",
        "gmt0" => "gmt",
        "eet" => "grath",
        "hongkong" => "hkhkg",
        "eire" => "iedub",
        "iran" => "irthr",
        "iceland" => "isrey",
        "israel" => "jeruslm",
        "jamaica" => "jmkin",
        "japan" => "jptyo",
        "rok" => "krsel",
        "libya" => "lytip",
        "est" => "papty",
        "poland" => "plwaw",
        "portugal" | "wet" => "ptlis",
        "turkey" => "trist",
        "roc" => "twtpe",
        "factory" => "unk",
        "mst" => "usphx",
        "uct" | "zulu" => "utc",
        _ => return None,
    })
}
