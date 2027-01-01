//! Unicode locale identifier syntax for provider-free case conversion.
//! The caller bounds the ASCII input at 4096 bytes and folds it to lowercase.
use super::{Failure, RANGE, StorageError};

fn alpha(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn language_id(parts: &mut [&str]) -> Result<usize, Failure> {
    let first = parts.first().ok_or(RANGE)?;
    if !matches!(first.len(), 2 | 3 | 5..=8) || !alpha(first) {
        return Err(RANGE);
    }
    let mut i = 1;
    if parts.get(i).is_some_and(|s| s.len() == 4 && alpha(s)) {
        i += 1;
    }
    if parts.get(i).is_some_and(|s| {
        s.len() == 2 && alpha(s) || s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit())
    }) {
        i += 1;
    }
    let start = i;
    while parts
        .get(i)
        .is_some_and(|s| s.len() >= 5 || s.len() == 4 && s.as_bytes()[0].is_ascii_digit())
    {
        i += 1;
    }
    // Order is immaterial to case selection. Sort only the borrowed variant
    // references to detect repeats without a quadratic scan.
    let variants = &mut parts[start..i];
    variants.sort_unstable();
    if variants.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(RANGE);
    }
    Ok(i)
}

fn transformed(parts: &mut [&str]) -> Result<(), Failure> {
    let mut i = if alpha(parts[0]) {
        language_id(parts)?
    } else {
        0
    };
    while i < parts.len() {
        let key = parts[i].as_bytes();
        if key.len() != 2 || !key[0].is_ascii_alphabetic() || !key[1].is_ascii_digit() {
            return Err(RANGE);
        }
        i += 1;
        let start = i;
        while i < parts.len() && parts[i].len() >= 3 {
            i += 1;
        }
        if start == i {
            return Err(RANGE);
        }
    }
    Ok(())
}

pub(super) fn language(tag: &str) -> Result<&str, Failure> {
    let mut parts = alloc::vec::Vec::new();
    parts
        .try_reserve(tag.len() / 2 + 1)
        .map_err(|_| StorageError::Allocation)?;
    for s in tag.split('-') {
        if !(1..=8).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(RANGE);
        }
        parts.push(s);
    }
    let mut i = language_id(&mut parts)?;
    let mut seen = 0u64;
    while i < parts.len() {
        let singleton = parts[i];
        if singleton.len() != 1 {
            return Err(RANGE);
        }
        let bit = 1u64
            << char::from(singleton.as_bytes()[0])
                .to_digit(36)
                .ok_or(RANGE)?;
        if seen & bit != 0 {
            return Err(RANGE);
        }
        seen |= bit;
        i += 1;
        if singleton == "x" && i < parts.len() {
            break;
        }
        let start = i;
        while i < parts.len() && parts[i].len() != 1 {
            i += 1;
        }
        if start == i {
            return Err(RANGE);
        }
        let body = &mut parts[start..i];
        match singleton {
            "u" if body
                .iter()
                .any(|s| s.len() == 2 && !s.as_bytes()[1].is_ascii_alphabetic()) =>
            {
                return Err(RANGE);
            }
            "t" => transformed(body)?,
            _ => {}
        }
    }
    Ok(match parts[0] {
        "aze" | "azj" => "az",
        "tur" => "tr",
        "lit" => "lt",
        other => other,
    })
}
