//! PluralRules uses NumberFormat precision without observing unrelated options.
use super::*;
use ruvex_heap::Handle;
pub(super) const OPTIONS: &[&str] = &[
    "localeMatcher",
    "type",
    "notation",
    "compactDisplay",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
];

fn resolved(c: &mut Invocation<'_>, record: Handle, ordinal: bool) -> Step {
    let result = c.heap.object()?;
    for index in [0, 1, 14, 15, 8, 9, 10, 11, 12, 13, 17, 18, 19, 20] {
        let (name, value) = if index == 13 {
            let tag = ascii(c, c.heap.direct_index(record, 0)?.ok_or(UNKNOWN)?)?;
            let categories = c
                .locale_provider
                .ok_or(UNKNOWN)?
                .plural_categories(&tag, ordinal)
                .ok_or(UNKNOWN)?;
            let array = c.heap.array()?;
            for category in categories {
                let value = locale::text(c, category)?;
                standard::append(c.heap, array, value)?;
            }
            ("pluralCategories", Value::Object(array))
        } else {
            let key = if index == 1 {
                "type"
            } else {
                decimal::FIELDS[index]
            };
            (
                key,
                c.heap.direct_index(record, index as u32)?.ok_or(UNKNOWN)?,
            )
        };
        if value != Value::Undefined {
            let mut key = c.heap.buffer(name.len())?;
            key.extend(name.encode_utf16());
            c.heap.define_initial(result, key, Data::ordinary(value))?;
        }
    }
    Ok(Some(Value::Object(result)))
}
fn input(c: &mut Invocation<'_>, n: f64) -> Result<alloc::string::String, Failure> {
    if n == 0. && n.is_sign_negative() {
        return Ok(alloc::string::String::from("-0"));
    }
    let v = c.string_step(Value::Number(n))?.ok_or(UNKNOWN)?;
    ascii(c, v)
}
pub(super) fn invoke(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) =
        c.heap.private_element(h, brand(c, Method::PluralCtor)?)?
    else {
        return Err(TYPE);
    };
    let ordinal = ascii(c, c.heap.direct_index(record, 1)?.ok_or(UNKNOWN)?)? == "ordinal";
    if method == Method::PluralResolved {
        return resolved(c, record, ordinal);
    }
    let range = method == Method::PluralRange;
    let second = if range {
        c.argument(1)?
    } else {
        Value::Undefined
    };
    if range && (first == Value::Undefined || second == Value::Undefined) {
        return Err(TYPE);
    }
    let start = if let Some(Value::Number(n)) = c.saved {
        n
    } else {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Number(n));
        n
    };
    let end = if range {
        let Some(n) = c.number_step(second)? else {
            return Ok(None);
        };
        if n.is_nan() || start.is_nan() {
            return Err(RANGE);
        }
        Some(input(c, n)?)
    } else {
        None
    };
    let start = input(c, start)?;
    let category = decimal::with_options(c, record, |c, mut opts| {
        opts.numbering_system = "latn";
        c.locale_provider
            .ok_or(UNKNOWN)?
            .plural(opts, ordinal, &start, end.as_deref())
            .ok_or(UNKNOWN)
    })?;
    Ok(Some(locale::text(c, category)?))
}
