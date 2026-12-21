//! Structural early errors. Each capture carries the enclosing disjunctions
//! and the alternatives that must be selected to reach its opening paren.
use super::super::{ErrorKind, MAX_DEPTH, escape_value};
use alloc::{string::String, vec::Vec};

mod characters;
mod properties;
type Check<T> = Result<T, ErrorKind>;
use ErrorKind::{Allocation, InvalidToken as Invalid, Limit};

#[derive(Clone, Copy, Default)]
struct Arm {
    group: usize,
    branch: usize,
    assertion: bool,
}
struct Capture {
    name: String,
    offset: usize,
    path: Vec<Arm>,
}

fn name(tail: &mut &str) -> Check<String> {
    ruvex_identifier::group_name(tail).map_err(|e| match e {
        ruvex_identifier::NameError::Invalid => Invalid,
        ruvex_identifier::NameError::Allocation => Allocation,
    })
}

fn modifiers(tail: &mut &str) -> Check<()> {
    let mut minus = false;
    let mut seen = 0;
    while let Some(&b) = tail.as_bytes().first().filter(|b| b.is_ascii()) {
        *tail = &tail[1..];
        match b {
            b':' if seen != 0 => return Ok(()),
            b'-' if !minus => minus = true,
            b'i' | b'm' | b's' => {
                let bit = 1u32 << (b - b'a');
                if seen & bit != 0 {
                    return Err(Invalid);
                }
                seen |= bit;
            }
            _ => return Err(Invalid),
        }
    }
    Err(Invalid)
}

fn digits<'a>(tail: &mut &'a str) -> &'a str {
    let start = *tail;
    *tail = start.trim_start_matches(|c: char| c.is_ascii_digit());
    &start[..start.len() - tail.len()]
}
fn bounds(tail: &mut &str) -> Check<bool> {
    let mut rest = *tail;
    let min = digits(&mut rest);
    if min.is_empty() {
        return Ok(false);
    }
    if let Some(after) = rest.strip_prefix(',') {
        rest = after;
        let max = digits(&mut rest);
        if !max.is_empty() && rest.starts_with('}') {
            let a = min.trim_start_matches('0');
            let b = max.trim_start_matches('0');
            if (a.len(), a) > (b.len(), b) {
                return Err(Invalid);
            }
        }
    }
    if let Some(next) = rest.strip_prefix('}') {
        *tail = next;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(super) fn check(mut tail: &str, unicode: bool, sets: bool) -> Check<()> {
    let mut arms = [Arm::default(); MAX_DEPTH as usize + 1];
    let mut depth = 0;
    let mut class_k = false;
    let mut captures = Vec::new();
    let mut references = Vec::new();
    let mut count = 0;
    let mut highest = 0;
    let mut atom = false;
    while let Some(c) = tail.chars().next() {
        tail = &tail[c.len_utf8()..];
        match c {
            '[' => {
                characters::class(&mut tail, unicode, sets, &mut class_k)?;
                atom = true;
            }
            '(' => {
                let offset = tail.len();
                let mut assertion = false;
                if let Some(rest) = tail.strip_prefix('?') {
                    tail = rest;
                    if tail.starts_with(['=', '!']) {
                        tail = &tail[1..];
                        assertion = unicode;
                    } else if tail.starts_with("<=") || tail.starts_with("<!") {
                        tail = &tail[2..];
                        assertion = true;
                    } else if let Some(rest) = tail.strip_prefix('<') {
                        tail = rest;
                        let name = name(&mut tail)?;
                        count += 1;
                        let mut path = Vec::new();
                        path.try_reserve_exact(depth + 1).map_err(|_| Allocation)?;
                        path.extend_from_slice(&arms[..=depth]);
                        captures.try_reserve(1).map_err(|_| Allocation)?;
                        captures.push(Capture { name, offset, path });
                    } else if let Some(rest) = tail.strip_prefix(':') {
                        tail = rest;
                    } else {
                        modifiers(&mut tail)?;
                    }
                } else {
                    count += 1;
                }
                depth += 1;
                *arms.get_mut(depth).ok_or(Limit)? = Arm {
                    group: offset,
                    branch: 0,
                    assertion,
                };
                atom = false;
            }
            ')' => {
                if depth == 0 {
                    return Err(Invalid);
                }
                atom = !arms[depth].assertion;
                depth -= 1;
            }
            '|' => {
                arms[depth].branch += 1;
                atom = false;
            }
            '^' | '$' => atom = false,
            '\\' => {
                let esc = tail.chars().next().ok_or(Invalid)?;
                atom = !matches!(esc, 'b' | 'B');
                if unicode && esc.is_ascii_digit() {
                    let n = digits(&mut tail);
                    if n.len() > 1 && n.starts_with('0') {
                        return Err(Invalid);
                    }
                    highest = highest.max(n.parse::<usize>().map_err(|_| Invalid)?);
                    continue;
                }
                tail = &tail[esc.len_utf8()..];
                if esc == 'k' {
                    references.try_reserve(1).map_err(|_| Allocation)?;
                    references.push(tail);
                } else if unicode && !matches!(esc, 'b' | 'B') {
                    characters::escape(esc, &mut tail, true, false, sets)?;
                }
            }
            '*' | '+' | '?' | '{' => {
                if c == '{' && !bounds(&mut tail)? {
                    if unicode {
                        return Err(Invalid);
                    }
                    atom = true;
                    continue;
                }
                if !atom {
                    return Err(Invalid);
                }
                tail = tail.strip_prefix('?').unwrap_or(tail);
                atom = false;
            }
            ']' | '}' if unicode => return Err(Invalid),
            _ => atom = true,
        }
    }
    if depth != 0 || highest > count {
        return Err(Invalid);
    }
    captures.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.offset.cmp(&b.offset)));
    // Alternatives occupy contiguous source intervals. A conflict between
    // nonadjacent declarations implies a conflict with an intervening one.
    for pair in captures.windows(2) {
        if pair[0].name == pair[1].name
            && !pair[0]
                .path
                .iter()
                .zip(&pair[1].path)
                .any(|(a, b)| a.group == b.group && a.branch != b.branch)
        {
            return Err(Invalid);
        }
    }
    if unicode || !captures.is_empty() {
        if class_k {
            return Err(Invalid);
        }
        for rest in references {
            let mut rest = rest.strip_prefix('<').ok_or(Invalid)?;
            let key = name(&mut rest)?;
            if captures.binary_search_by(|c| c.name.cmp(&key)).is_err() {
                return Err(Invalid);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_paths() {
        for s in [
            r"(?<x>.)|(?<x>.)",
            r"(?:(?<x>.)|(?:(?<x>.)|(?<x>.)))",
            r"\k<a>(?<\u0061>a)",
            r"(?<\uD801\uDC00>.)\k<𐐀>",
            r"(?<=a)(?<!b)(?:c)",
        ] {
            assert!(check(s, true, false).is_ok(), "{s}");
        }
        for s in [
            r"(?<x>.)((?<x>.))",
            r"(?<x>(?<x>a)|b)",
            r"(?:(?<x>.)|(?<x>.))(?<x>.)",
            r"(?<x>.)\k<y>",
            r"(?<x>.)[\k]",
            r"(?<1>a)",
            r"(?<>)",
            r"(?<a>)(?<\u0061>)",
        ] {
            assert!(matches!(check(s, false, false), Err(Invalid)), "{s}");
        }
    }
    #[test]
    fn assertions_and_bounds() {
        for s in [
            r"\1(.)",
            r"(?:x){0002,03}?",
            r"(?i-ms:a+)",
            r"\u{1f600}+",
            r"[()]*",
            r"(?=x)x",
        ] {
            assert!(check(s, true, false).is_ok(), "{s}");
        }
        for s in [
            r"\2(.)",
            r"x{9007199254740993,9007199254740992}",
            r"(?i-i:a)",
            r"(?mms:)",
            "(?\u{365}:a)",
            r"x???",
            r"(?<=x)*",
            r"\b+",
            r"(?=x)+",
            r"*a",
            r")(",
        ] {
            assert!(matches!(check(s, true, false), Err(Invalid)), "{s}");
        }
        assert!(check(r"(?=x)+\k<foo>\2", false, false).is_ok());
    }
}
