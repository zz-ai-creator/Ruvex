//! Character escapes and class ranges. Keep lone surrogate values in u32.
use super::{Check, Invalid, Limit, MAX_DEPTH, escape_value};

fn take(tail: &mut &str) -> Check<char> {
    let c = tail.chars().next().ok_or(Invalid)?;
    *tail = &tail[c.len_utf8()..];
    Ok(c)
}

// None denotes a character set, which cannot be a Unicode range endpoint.
pub(super) fn escape(
    esc: char,
    tail: &mut &str,
    unicode: bool,
    class: bool,
    sets: bool,
) -> Check<Option<u32>> {
    let value = match esc {
        'd' | 'D' | 's' | 'S' | 'w' | 'W' => return Ok(None),
        'p' | 'P' if unicode => {
            let (body, next) = tail
                .strip_prefix('{')
                .and_then(|s| s.split_once('}'))
                .ok_or(Invalid)?;
            use super::properties::*;
            let valid = match body.split_once('=') {
                Some(("gc" | "General_Category", v)) => GC.binary_search(&v).is_ok(),
                Some(("sc" | "scx" | "Script" | "Script_Extensions", v)) => {
                    SC.binary_search(&v).is_ok()
                }
                Some(_) => false,
                None => {
                    BINARY.binary_search(&body).is_ok()
                        || GC.binary_search(&body).is_ok()
                        || (sets && esc == 'p' && STRINGS.binary_search(&body).is_ok())
                }
            };
            if !valid {
                return Err(Invalid);
            }
            *tail = next;
            return Ok(None);
        }
        '0' if unicode && !tail.starts_with(|c: char| c.is_ascii_digit()) => 0,
        '0'..='7' if !unicode && class => {
            let mut n = esc as u32 - '0' as u32;
            for _ in 0..if n < 4 { 2 } else { 1 } {
                let Some(&b @ b'0'..=b'7') = tail.as_bytes().first() else {
                    break;
                };
                n = n * 8 + u32::from(b - b'0');
                *tail = &tail[1..];
            }
            n
        }
        'b' if class => 8,
        'f' => 12,
        'n' => 10,
        'r' => 13,
        't' => 9,
        'v' => 11,
        'c' => {
            if tail.starts_with(|c: char| {
                c.is_ascii_alphabetic() || (!unicode && class && (c.is_ascii_digit() || c == '_'))
            }) {
                take(tail)? as u32 % 32
            } else if unicode {
                return Err(Invalid);
            } else {
                // Annex B reinterprets a malformed control escape as a literal backslash.
                return Ok(Some('\\' as u32));
            }
        }
        'x' | 'u' => {
            let width = if esc == 'x' { 2 } else { 4 };
            let braced = esc == 'u' && tail.starts_with('{');
            let Some((mut cp, n)) = escape_value(tail, width).filter(|_| unicode || !braced) else {
                return if unicode {
                    Err(Invalid)
                } else {
                    Ok(Some(esc as u32))
                };
            };
            *tail = &tail[n..];
            if unicode
                && !braced
                && (0xd800..=0xdbff).contains(&cp)
                && let Some(rest) = tail.strip_prefix("\\u").filter(|s| !s.starts_with('{'))
                && let Some((low, 4)) = escape_value(rest, 4)
                && (0xdc00..=0xdfff).contains(&low)
            {
                cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
                *tail = &rest[4..];
            }
            cp
        }
        c if !unicode
            || "^$\\.*+?()[]{}|/".contains(c)
            || (class && (c == '-' || sets && "!#%&,:;<=>@~\u{60}".contains(c))) =>
        {
            c as u32
        }
        _ => return Err(Invalid),
    };
    Ok(Some(value))
}

fn endpoint(
    tail: &mut &str,
    pending: &mut Option<u32>,
    unicode: bool,
    sets: bool,
    k: &mut bool,
) -> Check<Option<u32>> {
    if let Some(low) = pending.take() {
        return Ok(Some(low));
    }
    let c = take(tail)?;
    let value = if c == '\\' {
        let esc = take(tail)?;
        *k |= esc == 'k';
        if !unicode
            && esc == 'c'
            && !tail.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            *pending = Some('c' as u32);
        }
        escape(esc, tail, unicode, true, sets)?
    } else {
        if sets && reserved(c, tail) {
            return Err(Invalid);
        }
        Some(c as u32)
    };
    if !unicode && let Some(cp @ 0x10000..) = value {
        *pending = Some(0xdc00 + ((cp - 0x10000) & 1023));
        return Ok(Some(0xd800 + ((cp - 0x10000) >> 10)));
    }
    Ok(value)
}

pub(super) fn class(tail: &mut &str, unicode: bool, sets: bool, k: &mut bool) -> Check<()> {
    let mut pending = None;
    if sets {
        return set_expression(tail);
    }
    *tail = tail.strip_prefix('^').unwrap_or(tail);
    loop {
        if pending.is_none()
            && let Some(rest) = tail.strip_prefix(']')
        {
            *tail = rest;
            return Ok(());
        }
        let from = endpoint(tail, &mut pending, unicode, sets, k)?;
        if pending.is_none() && tail.starts_with('-') && !tail.starts_with("-]") {
            *tail = &tail[1..];
            let to = endpoint(tail, &mut pending, unicode, sets, k)?;
            match (from, to) {
                (Some(a), Some(b)) if a > b => return Err(Invalid),
                (Some(_), Some(_)) => {}
                _ if unicode => return Err(Invalid),
                _ => {}
            }
        }
    }
}

fn reserved(c: char, rest: &str) -> bool {
    "()[]{}/-|".contains(c) || ("!#$%&*+,.:;<=>?@^~\u{60}".contains(c) && rest.starts_with(c))
}

fn strings(tail: &mut &str) -> Check<bool> {
    *tail = tail.strip_prefix("\\q{").ok_or(Invalid)?;
    let mut multiple = false;
    let mut len = 0;
    loop {
        let c = take(tail)?;
        match c {
            '|' | '}' => {
                multiple |= len != 1;
                if c == '}' {
                    return Ok(multiple);
                }
                len = 0;
            }
            '\\' => {
                let e = take(tail)?;
                escape(e, tail, true, true, true)?.ok_or(Invalid)?;
                len += 1;
            }
            _ if reserved(c, tail) => return Err(Invalid),
            _ => len += 1,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Operation {
    #[default]
    First,
    Union,
    Intersection,
    Subtraction,
}

#[derive(Default, Clone, Copy)]
struct Set {
    negative: bool,
    operation: Operation,
    has_operand: bool,
    may_contain_strings: bool,
}

impl Set {
    fn open(tail: &mut &str) -> Self {
        let negative = tail.starts_with('^');
        *tail = tail.strip_prefix('^').unwrap_or(tail);
        Self {
            negative,
            ..Self::default()
        }
    }
    fn add(&mut self, strings: bool, range: bool) -> Check<()> {
        use Operation::*;
        if range {
            if !matches!(self.operation, First | Union) {
                return Err(Invalid);
            }
            self.operation = Union;
        }
        self.may_contain_strings = match self.operation {
            First | Union => self.may_contain_strings || strings,
            Subtraction => self.may_contain_strings,
            Intersection => self.may_contain_strings && strings,
        };
        self.has_operand = true;
        Ok(())
    }
    fn separator(&mut self, tail: &mut &str) -> Check<()> {
        use Operation::*;
        let next = if tail.starts_with("&&") {
            if tail.starts_with("&&&") {
                return Err(Invalid);
            }
            Intersection
        } else if tail.starts_with("--") {
            Subtraction
        } else {
            Union
        };
        if self.operation != First && self.operation != next {
            return Err(Invalid);
        }
        if next != Union {
            *tail = &tail[2..];
        }
        self.operation = next;
        self.has_operand = false;
        Ok(())
    }
}

// Explicit frames keep deeply nested set operations off the native call stack.
fn set_expression(tail: &mut &str) -> Check<()> {
    let mut frames = [Set::default(); MAX_DEPTH as usize];
    let mut depth = 0;
    frames[0] = Set::open(tail);
    loop {
        let state = &mut frames[depth];
        if let Some(rest) = tail.strip_prefix(']') {
            if (!state.has_operand && state.operation != Operation::First)
                || (state.negative && state.may_contain_strings)
            {
                return Err(Invalid);
            }
            *tail = rest;
            if depth == 0 {
                return Ok(());
            }
            let strings = state.may_contain_strings;
            depth -= 1;
            frames[depth].add(strings, false)?;
            continue;
        }
        if state.has_operand {
            state.separator(tail)?;
        }
        if let Some(rest) = tail.strip_prefix('[') {
            *tail = rest;
            depth += 1;
            *frames.get_mut(depth).ok_or(Limit)? = Set::open(tail);
        } else if tail.starts_with("\\q{") {
            state.add(strings(tail)?, false)?;
        } else {
            let string_property = tail
                .strip_prefix("\\p{")
                .and_then(|s| s.split_once('}'))
                .is_some_and(|(v, _)| super::properties::STRINGS.binary_search(&v).is_ok());
            let from = endpoint(tail, &mut None, true, true, &mut false)?;
            let range = tail.starts_with('-') && !tail.starts_with("--");
            if range {
                *tail = &tail[1..];
                let to = endpoint(tail, &mut None, true, true, &mut false)?;
                if from.ok_or(Invalid)? > to.ok_or(Invalid)? {
                    return Err(Invalid);
                }
            }
            state.add(string_property, range)?;
        }
    }
}

#[test]
fn unicode_sets() {
    for s in [
        r"[[a-z]&&[b-d]]",
        r"[a--b--c]",
        r"[^\q{ab}&&a]",
        r"[\q{abc|d}]",
        r"[\&\!\-]",
    ] {
        assert!(super::check(s, true, true).is_ok(), "{s}");
    }
    for s in [
        r"[a--]",
        r"[&&a]",
        r"[a&&&b]",
        r"[a&&b--c]",
        r"[a-z&&b]",
        r"[a&&bc]",
        r"[a&&b-c]",
        r"[!!]",
        r"[^\q{ab}]",
        r"[^\q{a|bc}&&\q{ab}]",
        r"[\q{a-}]",
    ] {
        assert!(super::check(s, true, true).is_err(), "{s}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    #[test]
    fn unicode_escapes() {
        for s in [
            r"\u{10ffff}",
            r"\uD800",
            r"\cZ\x0F\0",
            r"\p{Script=Greek}",
            r"[\b\-]",
            r"\uD801\uDC00",
        ] {
            assert!(check(s, true, false).is_ok(), "{s}");
        }
        for s in [
            r"\u{110000}",
            r"\u{D800",
            r"\xF",
            r"\a",
            r"\c_",
            r"\-",
            r"[\B]",
            r"[\1]",
            r"[\00]",
            r"\p",
            r"\π",
        ] {
            assert!(check(s, true, false).is_err(), "{s}");
        }
    }
    #[test]
    fn endpoints() {
        for s in [
            r"[-a-]",
            r"[\x61-\u007a]",
            r"[\uD801\uDC00-𐐁]",
            r"[🚀-🦊]",
            r"[\0-\cZ]",
        ] {
            assert!(check(s, true, false).is_ok(), "{s}");
        }
        for s in [
            r"[z-a]",
            r"[a-\d]",
            r"[\D-\s]",
            r"[\p{L}-z]",
            r"[\uD801\uDC01-𐐀]",
            r"[\u{10000}-\uFFFF]",
        ] {
            assert!(check(s, true, false).is_err(), "{s}");
        }
        assert!(check(r"[\d-a][\c0-\x40]", false, false).is_ok());
        assert!(check(r"[\141-\140]", false, false).is_err());
        assert!(check("[𐐀-𐐁]", false, false).is_err());
        assert!(check(r"[[a-z]--[aeiou]]", true, true).is_ok());
        assert!(check(r"[\q{a|ab}&&\q{ab}]", true, true).is_ok());
    }
}

#[test]
fn property_names() {
    for s in [
        r"\p{Lu}",
        r"\p{gc=Number}",
        r"\P{Script=Latn}",
        r"\p{scx=Han}",
        r"\p{Alpha}",
    ] {
        assert!(super::check(s, true, false).is_ok(), "{s}");
    }
    for s in [
        r"\p{ascii}",
        r"\p{ASCII=T}",
        r"\p{sc=}",
        r"\p{Script}",
        r"\P{Basic_Emoji}",
        r"[^\p{Basic_Emoji}]",
    ] {
        assert!(super::check(s, true, true).is_err(), "{s}");
    }
    assert!(super::check(r"\p{Basic_Emoji}", true, true).is_ok());
    assert!(super::check(r"\p{Basic_Emoji}", true, false).is_err());
}
