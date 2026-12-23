//! CLDR 48 relative time patterns. See UNICODE-LICENSE.txt.
use super::affixes;

// Columns 0..6 hold literal offsets -2..3. The next two groups contain
// cardinal forms for past and future, in zero, one, two, few, many, other order.
fn form(locale: &str, unit: &str, style: &str, column: usize) -> Option<&'static str> {
    let mut key = [0; 16];
    let field = key.get_mut(..unit.len())?;
    field.copy_from_slice(unit.as_bytes());
    let widths: &[&str] = match style {
        "narrow" => &["-narrow", "-short", ""],
        "short" => &["-short", ""],
        _ => &[""],
    };
    for suffix in widths {
        let n = unit.len() + suffix.len();
        key.get_mut(unit.len()..n)?
            .copy_from_slice(suffix.as_bytes());
        let name = core::str::from_utf8(&key[..n]).ok()?;
        let mut tag = locale;
        loop {
            if let Some(value) = affixes::find(include_str!("relative.tsv"), tag, name)
                .and_then(|row| row.split('\t').nth(column))
                .filter(|s| !s.is_empty())
            {
                return Some(value);
            }
            if tag == "root" {
                break;
            }
            tag = affixes::parent(tag);
        }
    }
    None
}

pub(super) fn pattern(
    locale: &str,
    unit: &str,
    style: &str,
    value: f64,
    category: Option<&str>,
) -> Option<&'static str> {
    let tag = super::lists::data_tag(locale.split("-u-").next()?);
    let Some(category) = category else {
        return if (-2.0..=3.0).contains(&value) && value as i8 as f64 == value {
            form(tag, unit, style, (value as i8 + 2) as usize)
        } else {
            None
        };
    };
    let offset = if value.is_sign_negative() { 6 } else { 12 };
    let index = match category {
        "zero" => 0,
        "one" => 1,
        "two" => 2,
        "few" => 3,
        "many" => 4,
        _ => 5,
    };
    form(tag, unit, style, offset + index).or_else(|| form(tag, unit, style, offset + 5))
}
