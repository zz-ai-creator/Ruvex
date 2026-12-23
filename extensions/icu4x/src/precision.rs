//! Shared decimal precision for number formatting and plural operands.
use super::{Locale, engine::DecimalFormat};
use fixed_decimal::{Decimal, SignedRoundingMode as R, UnsignedRoundingMode as U};
use icu_plurals::{PluralCategory as Category, PluralRules, PluralRulesWithRanges};
pub(super) fn parse(input: &str) -> Option<(Decimal, bool)> {
    // ECMAScript includes an explicit plus for positive exponents.
    let normalized;
    let input = if let Some(i) = input.find("e+").or_else(|| input.find("E+")) {
        normalized = alloc::format!("{}e{}", &input[..i], &input[i + 2..]);
        &*normalized
    } else {
        input
    };
    let special = matches!(input, "NaN" | "Infinity" | "-Infinity");
    let number = match input {
        "NaN" => Decimal::from(0),
        "Infinity" => Decimal::from(1),
        "-Infinity" => Decimal::from(-1),
        _ => input.parse::<Decimal>().ok()?,
    };
    // Bound exponent expansion before computing signed digit positions.
    if !(-4096..=4096).contains(&number.absolute.nonzero_magnitude_start()) {
        return None;
    }

    Some((number, special))
}
pub(super) fn round(opts: &DecimalFormat<'_>, number: &mut Decimal) -> i16 {
    let mode = match opts.rounding {
        "ceil" => R::Ceil,
        "floor" => R::Floor,
        "trunc" => R::Unsigned(U::Trunc),
        "expand" => R::Unsigned(U::Expand),
        "halfCeil" => R::HalfCeil,
        "halfFloor" => R::HalfFloor,
        "halfEven" => R::Unsigned(U::HalfEven),
        "halfTrunc" => R::Unsigned(U::HalfTrunc),
        _ => R::Unsigned(U::HalfExpand),
    };

    use fixed_decimal::RoundingIncrement::*;
    let (shift, increment) = match opts.increment {
        1 => (0, MultiplesOf1),
        2 => (0, MultiplesOf2),
        5 => (0, MultiplesOf5),
        25 => (0, MultiplesOf25),
        10 => (1, MultiplesOf1),
        20 => (1, MultiplesOf2),
        50 => (1, MultiplesOf5),
        250 => (1, MultiplesOf25),
        100 => (2, MultiplesOf1),
        200 => (2, MultiplesOf2),
        500 => (2, MultiplesOf5),
        2500 => (2, MultiplesOf25),
        1000 => (3, MultiplesOf1),
        2000 => (3, MultiplesOf2),
        5000 => (3, MultiplesOf5),
        _ => (0, MultiplesOf1),
    };
    let fixed = shift - i16::from(opts.maximum);
    let mut padding = -i16::from(opts.minimum);
    if let Some((minimum, maximum)) = opts.significant {
        let mut rounded = (*number).clone();
        let precision = rounded.absolute.nonzero_magnitude_start() + 1 - i16::from(maximum);
        rounded.round_with_mode(precision, mode);
        let magnitude = rounded.absolute.nonzero_magnitude_start();
        let fixed_more_precise = fixed < magnitude + 1 - i16::from(maximum);
        let use_fixed = match opts.priority {
            "morePrecision" => fixed_more_precise,
            "lessPrecision" => !fixed_more_precise,
            _ => false,
        };
        if use_fixed {
            number.round_with_mode_and_increment(fixed, mode, increment);
        } else {
            *number = rounded;
            padding = (magnitude + 1 - i16::from(minimum)).min(0);
        }
    } else {
        number.round_with_mode_and_increment(fixed, mode, increment);
    }
    padding
}
pub(super) fn pad(opts: &DecimalFormat<'_>, number: &mut Decimal, padding: i16) {
    number.absolute.trim_start();
    number.absolute.trim_end();
    number.absolute.pad_start(i16::from(opts.integer));
    number.absolute.pad_end(padding);
    if opts.strip {
        number.absolute.trim_end_if_integer();
    }
}
fn name(category: Category) -> &'static str {
    match category {
        Category::Zero => "zero",
        Category::One => "one",
        Category::Two => "two",
        Category::Few => "few",
        Category::Many => "many",
        Category::Other => "other",
    }
}
fn rules(locale: &str, ordinal: bool) -> Option<PluralRules> {
    let prefs = locale.parse::<Locale>().ok()?.into();
    if ordinal {
        PluralRules::try_new_ordinal(prefs).ok()
    } else {
        PluralRules::try_new_cardinal(prefs).ok()
    }
}
pub(super) struct Supplement {
    pub categories: &'static [&'static str],
    pub select: fn(icu_plurals::RawPluralOperands) -> Category,
}
pub(super) fn categories(locale: &str, ordinal: bool) -> Option<alloc::vec::Vec<&'static str>> {
    if let Some(extra) = super::lists::supplement(locale.split('-').next()?, ordinal) {
        let mut result = alloc::vec::Vec::new();
        result.try_reserve_exact(extra.categories.len()).ok()?;
        result.extend_from_slice(extra.categories);
        return Some(result);
    }
    let rules = rules(locale, ordinal)?;
    let mut result = alloc::vec::Vec::new();
    result.try_reserve_exact(6).ok()?;
    for category in [
        Category::Zero,
        Category::One,
        Category::Two,
        Category::Few,
        Category::Many,
        Category::Other,
    ] {
        if rules.categories().any(|c| c == category) {
            result.push(name(category))
        }
    }
    Some(result)
}
pub(super) fn scale(
    opts: &DecimalFormat<'_>,
    number: &mut Decimal,
    compact: Option<&icu_decimal::CompactDecimalFormatter>,
) -> i16 {
    let scientific = matches!(opts.notation, "scientific" | "engineering");
    let engineering = opts.notation == "engineering";
    let magnitude = number.absolute.nonzero_magnitude_start();
    let mut exponent = if let Some(fmt) = compact {
        i16::from(fmt.compact_exponent_for_magnitude(magnitude))
    } else if engineering {
        magnitude - magnitude.rem_euclid(3)
    } else if scientific {
        magnitude
    } else {
        0
    };
    number.absolute.multiply_pow10(-exponent);
    let mut padding = round(opts, number);
    let step = if engineering { 3 } else { 1 };
    if scientific && number.absolute.nonzero_magnitude_start() >= step {
        exponent += step;
        number.absolute.multiply_pow10(-step);
        padding = round(opts, number);
    }
    if let Some(fmt) = compact {
        let next =
            i16::from(fmt.compact_exponent_for_magnitude(
                exponent + number.absolute.nonzero_magnitude_start(),
            ));
        if next > exponent {
            number.absolute.multiply_pow10(exponent - next);
            exponent = next;
            padding = round(opts, number);
        }
    }
    pad(opts, number, padding);

    exponent
}
pub(super) fn plural(
    opts: &DecimalFormat<'_>,
    ordinal: bool,
    start: &str,
    end: Option<&str>,
) -> Option<&'static str> {
    let rules = rules(opts.locale, ordinal)?;
    let compact = if opts.notation == "compact" {
        use icu_decimal::{CompactDecimalFormatter, options::CompactDecimalFormatterOptions};
        let prefs = opts.locale.parse::<Locale>().ok()?.into();
        let options = CompactDecimalFormatterOptions::default();
        Some(
            if opts.compact_long {
                CompactDecimalFormatter::try_new_long(prefs, options)
            } else {
                CompactDecimalFormatter::try_new_short(prefs, options)
            }
            .ok()?,
        )
    } else {
        None
    };
    let extra = super::lists::supplement(opts.locale.split('-').next()?, ordinal);
    let operand = |s: &str| {
        let (mut n, special) = parse(s)?;
        if special {
            return Some((Category::Other, None));
        }
        let exponent = scale(opts, &mut n, compact.as_ref());
        let operands = icu_plurals::PluralOperands::from_significand_and_exponent(
            &n.absolute,
            if compact.is_some() {
                u8::try_from(exponent).ok()?
            } else {
                0
            },
        );
        Some((
            match &extra {
                Some(data) => (data.select)(operands.into()),
                None => rules.category_for(operands),
            },
            Some((n.absolute, exponent)),
        ))
    };
    let (a, left) = operand(start)?;
    let Some(end) = end else { return Some(name(a)) };
    let (b, right) = operand(end)?;
    if left.is_some() && left == right && start.starts_with('-') == end.starts_with('-') {
        return Some(name(a));
    }
    let prefs = opts.locale.parse::<Locale>().ok()?.into();
    let ranges = PluralRulesWithRanges::try_new_with_rules(prefs, rules).ok()?;
    Some(name(ranges.resolve_range(a, b)))
}
