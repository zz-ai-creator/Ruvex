//! Resumable CanonicalizeLocaleList for string casing and optional provider services.
use super::*;
use ruvex_heap::PayloadKey;

const NEXT: u8 = 7;
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

mod case_tag;
pub(super) mod date_options;
#[cfg(feature = "intl")]
mod locale;
#[cfg(feature = "intl")]
pub(super) mod services;
#[cfg(feature = "intl")]
pub(super) use locale::{construct, get};

#[cfg(feature = "intl")]
pub(super) fn supported_values(c: &mut Invocation<'_>, first: Slot) -> Step {
    const KEYS: [&str; 6] = [
        "calendar",
        "collation",
        "currency",
        "numberingSystem",
        "timeZone",
        "unit",
    ];
    if c.output.is_none() {
        let Some(value) = c.string_step(first)? else {
            return Ok(None);
        };
        let units = c.string_units(value).ok_or(TYPE)?;
        c.phase = KEYS
            .iter()
            .position(|key| units.iter().copied().eq(key.encode_utf16()))
            .ok_or(RANGE)? as u8;
        c.output = Some(c.heap.array()?);
        c.cursor = 0;
    }
    let array = c.output.ok_or(UNKNOWN)?;
    let provider = c.locale_provider.ok_or(UNKNOWN)?;
    let items = provider.supported_values(KEYS[c.phase as usize]);
    for item in items.iter().skip(c.cursor).take(8) {
        let value = locale::text(c, item)?;
        standard::append(c.heap, array, value)?;
        c.cursor += 1;
    }
    Ok((c.cursor == items.len()).then_some(Value::Object(array)))
}

fn ascii(c: &Invocation<'_>, value: Slot) -> Result<alloc::string::String, Failure> {
    let units = c.string_units(value).ok_or(TYPE)?;
    if units.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    let mut tag = alloc::string::String::new();
    tag.try_reserve(units.len())
        .map_err(|_| StorageError::Allocation)?;
    for &u in units {
        if u > 127 {
            return Err(RANGE);
        }
        tag.push(u as u8 as char);
    }
    Ok(tag)
}

fn append(c: &mut Invocation<'_>, value: Slot) -> Result<(), Failure> {
    let tag = ascii(c, value)?;
    #[cfg(feature = "intl")]
    if let Some(provider) = c.locale_provider {
        let canonical = provider.canonicalize(&tag).ok_or(RANGE)?;
        return append_tag(c, value, &canonical);
    }
    // Without a provider only TransformCase uses this list. Validate every
    // entry, but retain only the first language needed by SpecialCasing.
    let Value::Object(array) = scratch::dense::slot(c, 1)? else {
        return Err(UNKNOWN);
    };
    let mut tag = tag;
    tag.make_ascii_lowercase();
    let language = case_tag::language(&tag)?;
    if c.heap.length(array)?.ok_or(UNKNOWN)?.value == 0 {
        return append_tag(c, value, language);
    }
    c.with_string_work(value, value, |units, _, budget| {
        *budget = budget
            .checked_sub(units.len() as u64)
            .ok_or(StorageError::Limit)?;
        Ok(())
    })
}

fn append_tag(c: &mut Invocation<'_>, value: Slot, canonical: &str) -> Result<(), Failure> {
    let Value::Object(array) = scratch::dense::slot(c, 1)? else {
        return Err(UNKNOWN);
    };
    let n = c.heap.length(array)?.ok_or(UNKNOWN)?.value;
    if canonical.len() > 4096 {
        return Err(StorageError::Limit.into());
    }
    c.with_string_work(value, value, |units, _, budget| {
        let cost = units.len() as u64 + u64::from(n) * (canonical.len() as u64 + 1);
        *budget = budget.checked_sub(cost).ok_or(StorageError::Limit)?;
        Ok(())
    })?;
    for i in 0..n {
        if let Some(existing) = c.heap.direct_index(array, i)?
            && c.string_units(existing)
                .is_some_and(|s| s.iter().copied().eq(canonical.encode_utf16()))
        {
            return Ok(());
        }
    }
    let mut text = c.heap.buffer(canonical.len())?;
    text.extend(canonical.encode_utf16());
    let key = c.heap.insert(text)?;
    standard::append(c.heap, array, Value::String(PayloadKey::Dynamic(key)))?;
    Ok(())
}

#[cfg(feature = "intl")]
pub(super) fn canonical(c: &mut Invocation<'_>, first: Slot) -> Step {
    canonical_into(c, first, 2)
}
fn unwrap_locale(c: &Invocation<'_>, value: Slot) -> Result<Slot, Failure> {
    #[cfg(feature = "intl")]
    if c.locale_provider.is_some() {
        return locale::unwrap_locale(c, value);
    }
    let _ = c;
    Ok(value)
}

pub(super) fn canonical_into(c: &mut Invocation<'_>, first: Slot, count: u8) -> Step {
    if c.output.is_none() {
        let source = match unwrap_locale(c, first)? {
            Value::Null => return Err(TYPE),
            v @ (Value::Object(_) | Value::String(_) | Value::Undefined) => v,
            _ => wrappers::wrap(c, first)?.ok_or(TYPE)?,
        };
        scratch::dense::begin(c, count)?;
        scratch::dense::save(c, 0, source)?;
        let array = c.heap.array()?;
        scratch::dense::save(c, 1, Value::Object(array))?;
    }
    let result = scratch::dense::slot(c, 1)?;
    let source = scratch::dense::slot(c, 0)?;
    if matches!(source, Value::String(_)) {
        append(c, source)?;
        return Ok(Some(result));
    }
    let Value::Object(input) = source else {
        return Ok(Some(result));
    };
    if c.phase < NEXT && c.length == 0 {
        if c.saved.is_none() {
            let Some(len) = c.read_from(source, None)? else {
                return Ok(None);
            };
            c.saved = Some(len);
        }
        let Some(n) = c.number_step(c.saved.ok_or(UNKNOWN)?)? else {
            return Ok(None);
        };
        c.length = (n as u64).min((1u64 << 53) - 1);
        c.phase = NEXT;
        c.saved = None;
    }
    if c.cursor as u64 >= c.length {
        return Ok(Some(result));
    }
    if c.phase == NEXT {
        let Some(item) = c.present_field(input, c.cursor as u64)? else {
            return Ok(None);
        };
        let Some(value) = item else {
            c.cursor += 1;
            return Ok(None);
        };
        if !matches!(value, Value::Object(_) | Value::String(_)) {
            return Err(TYPE);
        }
        c.saved = Some(unwrap_locale(c, value)?);
        c.phase = 0;
    }
    let Some(v) = c.string_step(c.saved.ok_or(UNKNOWN)?)? else {
        return Ok(None);
    };
    append(c, v)?;
    c.saved = None;
    c.phase = NEXT;
    c.cursor += 1;
    Ok(None)
}
