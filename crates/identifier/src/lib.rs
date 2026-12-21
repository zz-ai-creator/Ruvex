//! Shared identifier units and RegExp group names.
#![no_std]
extern crate alloc;
use alloc::string::String;
mod unicode;

#[inline]
pub fn start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'$')
}

#[inline(never)]
fn non_ascii(c: char, first: bool) -> bool {
    let i = unicode::RANGES.partition_point(|&v| (v >> 2) <= c as u32);
    unicode::RANGES[i - 1] & if first { 1 } else { 2 } != 0
}

pub fn unit(tail: &str, first: bool) -> Option<(char, usize)> {
    let (c, n) = if let Some(rest) = tail.strip_prefix("\\u") {
        let (cp, width) = escape_value(rest, 4)?;
        (char::from_u32(cp)?, width + 2)
    } else {
        let c = tail.chars().next()?;
        (c, c.len_utf8())
    };
    let valid = if c.is_ascii() {
        start(c as u8) || !first && c.is_ascii_digit()
    } else {
        non_ascii(c, first)
    };
    valid.then_some((c, n))
}

pub fn escape_value(tail: &str, digits: usize) -> Option<(u32, usize)> {
    let (hex, consumed) = if digits == 4 && tail.starts_with('{') {
        let end = tail.find('}')?;
        (&tail[1..end], end + 1)
    } else {
        (tail.get(..digits)?, digits)
    };
    if hex.is_empty() {
        return None;
    }
    let mut value = 0u32;
    for b in hex.bytes() {
        value = value
            .checked_mul(16)?
            .checked_add(char::from(b).to_digit(16)?)?;
        if value > 0x10ffff {
            return None;
        }
    }
    Some((value, consumed))
}

#[derive(Debug, PartialEq, Eq)]
pub enum NameError {
    Invalid,
    Allocation,
}
use NameError::*;
/// Read the identifier after a group opening, including its closing delimiter.
pub fn group_name(tail: &mut &str) -> Result<String, NameError> {
    let mut out = String::new();
    while !tail.starts_with('>') {
        let first = out.is_empty();
        let (c, n) = unit(tail, first)
            .or_else(|| {
                // Two adjacent fixed-width escapes can spell one identifier character.
                let pair = tail.get(..12)?;
                let (a, _) = escape_value(pair.strip_prefix("\\u")?.get(..4)?, 4)?;
                let (b, _) = escape_value(pair.get(6..)?.strip_prefix("\\u")?, 4)?;
                if !(0xd800..=0xdbff).contains(&a) || !(0xdc00..=0xdfff).contains(&b) {
                    return None;
                }
                let c = char::from_u32(0x10000 + (a - 0xd800) * 1024 + b - 0xdc00)?;
                unit(c.encode_utf8(&mut [0; 4]), first)?;
                Some((c, 12))
            })
            .ok_or(Invalid)?;
        out.try_reserve(c.len_utf8()).map_err(|_| Allocation)?;
        out.push(c);
        *tail = &tail[n..];
    }
    if out.is_empty() {
        return Err(Invalid);
    }
    *tail = &tail[1..];
    Ok(out)
}
