//! Optional ICU4X locale services for the Ruvex interpreter.
//!
//! Enable `intl-bundled` for built-in locale data. Configure resources and
//! imports before installing the service on each task. Supports
//! `Intl.getCanonicalLocales` and core `Intl.Locale` operations.
//!
//! ```
//! # #[cfg(feature = "intl-bundled")] {
//! use ruvex_icu4x::{Icu4x, engine::{compile_script, Progress, Task, Value}};
//! let program = compile_script("Intl.getCanonicalLocales('en-us')[0] === 'en-US'").unwrap();
//! let mut task = Task::start(&program, 1 << 18).unwrap();
//! task.enable_intl(&Icu4x).unwrap();
//! assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Boolean(true)));
//! # }
//! ```
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(feature = "intl-bundled")]
mod affixes;
mod aliases;
#[cfg(feature = "intl-bundled")]
mod breaks;
#[cfg(feature = "intl-bundled")]
mod dates;
#[cfg(feature = "intl-bundled")]
mod digits;
#[cfg(feature = "intl-bundled")]
mod joins;
#[cfg(feature = "intl-bundled")]
mod lists;
#[cfg(feature = "intl-bundled")]
mod lookup;
#[cfg(feature = "intl-bundled")]
mod names;
#[cfg(feature = "intl-bundled")]
mod parts;
#[cfg(feature = "intl-bundled")]
mod precision;
#[cfg(feature = "intl-bundled")]
mod regions;
#[cfg(feature = "intl-bundled")]
mod relative;
#[cfg(feature = "intl-bundled")]
mod zones;
use alloc::string::{String, ToString};
use icu_locale::LocaleCanonicalizer;
use icu_locale::{Locale, LocaleExpander};
pub use ruvex_engine as engine;

#[cfg(feature = "intl-bundled")]
pub struct Icu4x;

#[cfg(feature = "intl-bundled")]
impl engine::LocaleProvider for Icu4x {
    fn supported_values(&self, key: &str) -> &[&str] {
        match key {
            "calendar" => &[
                "buddhist",
                "chinese",
                "coptic",
                "dangi",
                "ethioaa",
                "ethiopic",
                "gregory",
                "hebrew",
                "indian",
                "islamic-civil",
                "islamic-tbla",
                "islamic-umalqura",
                "iso8601",
                "japanese",
                "persian",
                "roc",
            ],
            "collation" => lists::COLLATIONS,
            "currency" => lists::CURRENCIES,
            "numberingSystem" => lists::NUMBERING,
            "timeZone" => lists::ZONES,
            "unit" => lists::UNITS,
            _ => &[],
        }
    }
    fn relative_pattern(
        &self,
        locale: &str,
        unit: &str,
        style: &str,
        value: f64,
        category: Option<&str>,
    ) -> Option<&'static str> {
        relative::pattern(locale, unit, style, value, category)
    }
    fn display_name(
        &self,
        locale: &str,
        kind: &str,
        code: &str,
        style: &str,
        dialect: bool,
    ) -> Option<alloc::borrow::Cow<'static, str>> {
        names::display(locale, kind, code, style, dialect)
    }
    fn next_segment(
        &self,
        _locale: &str,
        granularity: &str,
        input: &[u16],
        work: &mut u64,
    ) -> Option<(usize, bool)> {
        breaks::next(input, granularity, work)
    }
    fn list_patterns(
        &self,
        locale: &str,
        kind: &str,
        style: &str,
    ) -> Option<&'static [(&'static str, &'static str); 4]> {
        let index = match kind {
            "conjunction" => 0,
            "disjunction" => 3,
            "unit" => 6,
            _ => return None,
        };
        let width = match style {
            "long" => 0,
            "short" => 1,
            "narrow" => 2,
            _ => return None,
        };
        Some(&joins::lookup(locale.split("-u-").next()?)[index + width])
    }
    fn lookup<'a>(&self, base: &'a str) -> Option<&'a str> {
        lookup::prefix(base)
    }
    fn collation_defaults(&self, base: &str) -> (&str, bool) {
        // CLDR 48 common/collation standard rules: caseFirst and alternate.
        match base.split('-').next() {
            Some("cu" | "da" | "mt") => ("upper", false),
            Some("th") => ("false", true),
            _ => ("false", false),
        }
    }
    fn number_range_patterns(&self, locale: &str, system: &str) -> (&str, &str) {
        let tag = lists::data_tag(locale.split("-u-").next().unwrap_or(locale));
        let pattern = |kind: &str| {
            affixes::lookup(tag, &alloc::format!("{system}:{kind}"))
                .or_else(|| affixes::lookup(tag, &alloc::format!("latn:{kind}")))
        };
        (
            pattern("range").unwrap_or("{0}\u{2013}{1}"),
            pattern("approximately").unwrap_or("~{0}"),
        )
    }
    // CLDR 48 supplementalData currency fractions, excluding cash overrides.
    fn currency_digits(&self, code: &str) -> u8 {
        match code {
            "ADP" | "AFN" | "ALL" | "BIF" | "BYR" | "CLP" | "COP" | "DJF" | "ESP" | "GNF"
            | "HUF" | "IDR" | "IQD" | "IRR" | "ISK" | "ITL" | "JPY" | "KMF" | "KPW" | "KRW"
            | "LAK" | "LBP" | "LUF" | "MGA" | "MGF" | "MMK" | "MRO" | "PKR" | "PYG" | "RSD"
            | "RWF" | "SLL" | "SOS" | "STD" | "SYP" | "TMM" | "TRL" | "UGX" | "UYI" | "VND"
            | "VUV" | "XAF" | "XOF" | "XPF" | "YER" | "ZMK" | "ZWD" => 0,
            "BHD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
            "CLF" | "UYW" => 4,
            _ => 2,
        }
    }
    fn plural(
        &self,
        opts: engine::DecimalFormat<'_>,
        ordinal: bool,
        start: &str,
        end: Option<&str>,
    ) -> Option<&'static str> {
        precision::plural(&opts, ordinal, start, end)
    }
    fn plural_categories(
        &self,
        locale: &str,
        ordinal: bool,
    ) -> Option<alloc::vec::Vec<&'static str>> {
        precision::categories(locale, ordinal)
    }
    fn decimal(
        &self,
        opts: engine::DecimalFormat<'_>,
        input: &str,
        parts: Option<&mut alloc::vec::Vec<(&'static str, usize)>>,
    ) -> Option<String> {
        use fixed_decimal::{Decimal, SignDisplay};
        use icu_decimal::{
            DecimalFormatter,
            options::{DecimalFormatterOptions, GroupingStrategy},
        };
        let mut locale = opts.locale.parse::<Locale>().ok()?;
        locale
            .extensions
            .unicode
            .keywords
            .set("nu".parse().ok()?, opts.numbering_system.parse().ok()?);
        let mut config = DecimalFormatterOptions::default();
        config.grouping_strategy = Some(match opts.grouping {
            "always" => GroupingStrategy::Always,
            "min2" => GroupingStrategy::Min2,
            "false" => GroupingStrategy::Never,
            _ => GroupingStrategy::Auto,
        });
        let data = digits::Data(lists::digits(opts.numbering_system)?);
        let formatter =
            DecimalFormatter::try_new_unstable(&data, locale.clone().into(), config).ok()?;
        let (mut number, special) = precision::parse(input)?;
        if opts.percent {
            number.absolute.multiply_pow10(2);
        }
        let compact = if opts.notation == "compact" && !special {
            use icu_decimal::{CompactDecimalFormatter, options::CompactDecimalFormatterOptions};
            let mut options = CompactDecimalFormatterOptions::default();
            options.grouping_strategy = config.grouping_strategy;
            let prefs = locale.clone().into();
            Some(
                if opts.compact_long {
                    CompactDecimalFormatter::try_new_long_unstable(&data, prefs, options)
                } else {
                    CompactDecimalFormatter::try_new_short_unstable(&data, prefs, options)
                }
                .ok()?,
            )
        } else {
            None
        };
        let scientific = matches!(opts.notation, "scientific" | "engineering");
        let exponent = precision::scale(&opts, &mut number, compact.as_ref());
        number.apply_sign_display(match opts.sign {
            "always" => SignDisplay::Always,
            "never" => SignDisplay::Never,
            "exceptZero" => SignDisplay::ExceptZero,
            "negative" => SignDisplay::Negative,
            _ => SignDisplay::Auto,
        });
        if special {
            // Only the localized sign is needed. Do not retain fraction padding.
            number.absolute = Decimal::from(1).absolute;
        }
        let unit = if let Some(settings) = opts.unit {
            let tag = lists::data_tag(opts.locale.split("-u-").next()?);
            let category = if special {
                icu_plurals::PluralCategory::Other
            } else {
                icu_plurals::PluralRules::try_new_cardinal(locale.clone().into())
                    .ok()?
                    .category_for(&number)
            };
            Some(affixes::Unit::new(tag, settings, category)?)
        } else {
            None
        };
        let currency = if let Some(settings) = opts.currency {
            let tag = lists::data_tag(opts.locale.split("-u-").next()?);
            let pattern =
                affixes::Currency::new(tag, opts.numbering_system, settings, number.sign)?;
            number.sign = fixed_decimal::Sign::None;
            Some(pattern)
        } else {
            None
        };
        let formatted = formatter.format(&number);
        if unit.is_none()
            && currency.is_none()
            && compact.is_none()
            && !special
            && !opts.percent
            && !scientific
            && parts.is_none()
        {
            return Some(formatted.to_string());
        }
        let symbols = lists::symbols(
            lists::data_tag(opts.locale.split("-u-").next()?),
            opts.numbering_system,
        );
        let mut sink = parts::Sink::new(parts, opts.percent.then_some(symbols));
        if let Some(pattern) = &unit {
            pattern.before(&mut sink).ok()?;
        }
        if let Some(pattern) = &currency {
            pattern.before(&mut sink).ok()?
        }
        let finish = |mut sink: parts::Sink<'_>| {
            if let Some(pattern) = &currency {
                pattern.after(&mut sink).ok()?
            }
            if let Some(pattern) = &unit {
                pattern.after(&mut sink).ok()?;
            }
            sink.finish()
        };
        if special {
            sink.special = Some(if input == "NaN" {
                ("nan", symbols[4])
            } else {
                ("infinity", symbols[5])
            });
            sink.mantissa(&formatted)?;
            return finish(sink);
        }
        if let Some(fmt) = &compact {
            let value = fmt.format_with_exponent(&number, exponent as u8).ok()?;
            sink.compact = true;
            sink.mantissa(&value)?;
            return finish(sink);
        }
        sink.mantissa(&formatted)?;
        if scientific {
            let mut plain = DecimalFormatterOptions::default();
            plain.grouping_strategy = Some(GroupingStrategy::Never);
            let exp_formatter =
                DecimalFormatter::try_new_unstable(&data, locale.into(), plain).ok()?;
            let power = Decimal::from(exponent);
            sink.exponent(symbols[3], &exp_formatter.format(&power))?;
        }
        finish(sink)
    }
    fn compare(
        &self,
        opts: engine::Collation<'_>,
        left: &[u16],
        right: &[u16],
    ) -> Option<core::cmp::Ordering> {
        use icu_collator::{
            Collator, CollatorPreferences,
            options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
            preferences::{CollationCaseFirst, CollationNumericOrdering},
        };
        let mut locale = opts.locale.parse::<Locale>().ok()?;
        let kind = if opts.usage == "search" {
            // CLDR 48 common/collation/de.xml imports phonebook ordering for
            // search. The baked tailoring data does not include search tables.
            match locale.id.language.as_str() {
                "de" => "phonebk",
                _ => "search",
            }
        } else {
            opts.collation
        };
        if kind != "default" {
            let value = kind
                .parse::<icu_locale::extensions::unicode::Value>()
                .ok()?;
            locale
                .extensions
                .unicode
                .keywords
                .set("co".parse().ok()?, value);
        }
        let mut prefs = CollatorPreferences::from(locale);
        prefs.numeric_ordering = Some(if opts.numeric {
            CollationNumericOrdering::True
        } else {
            CollationNumericOrdering::False
        });
        prefs.case_first = Some(match opts.case_first {
            "upper" => CollationCaseFirst::Upper,
            "lower" => CollationCaseFirst::Lower,
            _ => CollationCaseFirst::False,
        });
        let mut config = CollatorOptions::default();
        config.strength = Some(match opts.sensitivity {
            "base" | "case" => Strength::Primary,
            "accent" => Strength::Secondary,
            _ => Strength::Tertiary,
        });
        config.case_level = Some(if opts.sensitivity == "case" {
            CaseLevel::On
        } else {
            CaseLevel::Off
        });
        config.alternate_handling = Some(if opts.ignore_punctuation {
            AlternateHandling::Shifted
        } else {
            AlternateHandling::NonIgnorable
        });
        Some(
            Collator::try_new(prefs, config)
                .ok()?
                .compare_utf16(left, right),
        )
    }
    fn collations(&self, base: &str) -> &[&str] {
        lookup::prefix(base)
            .map(lists::data_tag)
            .map_or(&["emoji", "eor"], lists::collations)
    }
    fn supports_digits(&self, system: &str) -> bool {
        lists::digits(system).is_some()
    }
    fn numbering_systems(&self, base: &str) -> &[&str] {
        lookup::prefix(base)
            .map(lists::data_tag)
            .map_or(&["latn"], lists::numbering_systems)
    }
    fn date_time(
        &self,
        locale: &str,
        zone: &str,
        start: (i64, [i32; 7]),
        end: Option<(i64, [i32; 7])>,
        skeleton: &str,
        parts: Option<&mut alloc::vec::Vec<(&'static str, usize, &'static str)>>,
    ) -> Option<String> {
        dates::format(locale, zone, start, end, skeleton, parts)
    }
    fn canonical_time_zone(&self, name: &str) -> Option<String> {
        zones::canonical(name)
    }
    fn time_zone_offset(&self, name: &str, unix_seconds: i64) -> Option<i32> {
        zones::offset(name, unix_seconds)
    }
    fn time_zone_transition(&self, name: &str, second: i64, forward: bool) -> Option<i64> {
        zones::transition(name, second, forward)
    }
    fn zone_identifiers(&self) -> &'static [(&'static str, &'static str)] {
        lists::ZONE_NAMES
    }
    fn time_zones(&self, region: &str) -> &[&str] {
        lists::time_zones(region)
    }
    fn preferences(&self, language: &str, region: &str) -> engine::RegionPreferences<'_> {
        regions::preferences(language, region)
    }
    fn canonicalize(&self, tag: &str) -> Option<String> {
        canonicalize(&LocaleCanonicalizer::new_extended(), tag)
    }
    fn right_to_left(&self, tag: &str) -> Option<bool> {
        if tag.split('-').next() == Some("und") {
            let mut id = tag.parse::<Locale>().ok()?.id;
            if id.script.is_none() {
                maximize(&LocaleExpander::new_extended(), &mut id);
                return right_to_left(
                    &icu_locale::LocaleDirectionality::new_extended(),
                    &id.to_string(),
                );
            }
        }
        right_to_left(&icu_locale::LocaleDirectionality::new_extended(), tag)
    }
    fn likely_subtags(&self, tag: &str, minimize: bool) -> Option<String> {
        likely_subtags(&LocaleExpander::new_extended(), tag, minimize)
    }
}

/// Determine script direction without assuming a default for unknown scripts.
pub fn right_to_left(provider: &icu_locale::LocaleDirectionality, tag: &str) -> Option<bool> {
    let mut parts = tag.split('-');
    let lang = parts.next()?;
    let id = if lang.len() > 3 {
        let mut id = icu_locale::LanguageIdentifier::UNKNOWN;
        id.script = Some(parts.next()?.parse().ok()?);
        id
    } else {
        tag.parse::<Locale>().ok()?.id
    };
    if id.script.is_some_and(|script| script.as_str() == "Zzzz") {
        return None;
    }
    match provider.get(&id)? {
        icu_locale::Direction::LeftToRight => Some(false),
        icu_locale::Direction::RightToLeft => Some(true),
        _ => None,
    }
}

// ICU4X may leave und unresolved after the region lookup. Use the
// CLDR root script for the final fallback, keeping any explicit region.
fn maximize(expander: &LocaleExpander, id: &mut icu_locale::LanguageIdentifier) {
    expander.maximize(id);
    if id.language == icu_locale::subtags::Language::UNKNOWN && id.script.is_none() {
        id.script = Some(icu_locale::subtags::script!("Latn"));
        expander.maximize(id);
    }
}

/// Expand or minimize the language identifier, preserving all extensions.
pub fn likely_subtags(expander: &LocaleExpander, tag: &str, minimize: bool) -> Option<String> {
    let mut locale = tag.parse::<Locale>().ok()?;
    maximize(expander, &mut locale.id);
    if minimize {
        expander.minimize(&mut locale.id);
    }
    Some(locale.to_string())
}

/// Use a canonicalizer constructed with the caller's ICU4X data provider.
pub fn canonicalize(provider: &LocaleCanonicalizer, tag: &str) -> Option<String> {
    if !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let language = tag.split('-').next()?;
    // ICU4X stores primary languages in three bytes. Longer Unicode
    // language subtags have no language aliases. Preserve them verbatim.
    let long = (5..=8).contains(&language.len());
    let substitute;
    let input = if long {
        if !language.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        substitute = alloc::format!("und{}", &tag[language.len()..]);
        substitute.as_str()
    } else {
        tag
    };
    let mut locale = input.parse::<Locale>().ok()?;
    provider.canonicalize(&mut locale);
    aliases::normalize(&mut locale)?;
    let mut result = locale.to_string();
    if long {
        let end = result.find('-').unwrap_or(result.len());
        result.replace_range(..end, &language.to_ascii_lowercase());
    }
    Some(result)
}
