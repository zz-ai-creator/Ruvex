//! Raw tokens decide grammar. Decoded spellings decide binding identity.
use super::*;
use alloc::{borrow::Cow, string::String};
pub(super) use ruvex_identifier::{start, unit};
#[inline(never)]
fn extended(tail: &str, mut n: usize) -> Option<&str> {
    while let Some((_, width)) = unit(&tail[n..], n == 0) {
        n += width;
    }
    if n == 0 || invalid_boundary(&tail[n..]) {
        return None;
    }
    Some(&tail[..n])
}

#[inline(never)]
pub(super) fn prefix(tail: &str) -> Option<&str> {
    let bytes = tail.as_bytes();
    let b = *bytes.first()?;
    if !start(b) {
        return if b.is_ascii() && b != b'\\' {
            None
        } else {
            extended(tail, 0)
        };
    }
    for (i, &b) in bytes.iter().enumerate().skip(1) {
        if !start(b) && !b.is_ascii_digit() {
            return if b.is_ascii() && b != b'\\' {
                Some(&tail[..i])
            } else {
                extended(tail, i)
            };
        }
    }
    Some(tail)
}

pub(super) fn restricted(span: Span, source: &str) -> bool {
    let raw = span.in_text(source).expect("assignment target");
    matches(raw, "eval") || matches(raw, "arguments")
}

fn invalid_boundary(tail: &str) -> bool {
    tail.starts_with('\\')
        || tail.starts_with(|c: char| !c.is_ascii() && !white_space(c) && !line_terminator(c))
}

/// Return the original byte position even for a malformed continuation.
#[cold]
pub(super) fn invalid_offset(s: &str) -> Option<usize> {
    let mut pos = 0;
    while let Some((_, width)) = unit(&s[pos..], pos == 0) {
        pos += width;
    }
    invalid_boundary(&s[pos..]).then_some(pos)
}

pub(super) fn follows_number(s: &str) -> bool {
    match s.as_bytes().first().copied() {
        Some(b) if b.is_ascii() => start(b) || b.is_ascii_digit() || b == b'\\',
        Some(_) => unit(s, true).is_some(),
        None => false,
    }
}

// The caller has already scanned one identifier token, possibly private.
pub(super) fn matches(raw: &str, word: &str) -> bool {
    if raw == word {
        return true;
    }
    if !raw.as_bytes().contains(&b'\\') && !word.as_bytes().contains(&b'\\') {
        return false;
    }
    fn chars(mut rest: &str) -> impl Iterator<Item = char> + '_ {
        core::iter::from_fn(move || {
            if rest.starts_with('#') {
                rest = &rest[1..];
                return Some('#');
            }
            let (c, n) = unit(rest, false)?;
            rest = &rest[n..];
            Some(c)
        })
    }
    chars(raw).eq(chars(word))
}

/// Resolve a validated identifier or private identifier without applying
/// normalization. The source span always refers to the original UTF-8 bytes.
pub fn identifier_value(raw: &str) -> Result<Cow<'_, str>, Error> {
    if !raw.as_bytes().contains(&b'\\') {
        return Ok(Cow::Borrowed(raw));
    }
    decode(raw).map(Cow::Owned)
}

#[inline(never)]
fn decode(raw: &str) -> Result<String, Error> {
    let mut result = String::new();
    result.try_reserve_exact(raw.len()).map_err(|_| Error {
        at: 0,
        kind: ErrorKind::Allocation,
    })?;
    let mut pos = usize::from(raw.starts_with('#'));
    result.push_str(&raw[..pos]);
    let start = pos;
    while pos < raw.len() {
        let (c, width) = unit(&raw[pos..], pos == start).ok_or(Error {
            at: pos as u32,
            kind: ErrorKind::InvalidToken,
        })?;
        result.push(c);
        pos += width;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_categories_apply_to_raw_and_escaped_tokens() {
        for token in [
            "℘",
            "𐐀",
            "a\u{200c}\u{200d}",
            "a\u{301}",
            "α_2",
            "a\u{b7}",
            "\u{11db0}",
        ] {
            assert_eq!(prefix(token), Some(token));
        }
        for token in [
            "🙂",
            "\u{301}",
            "\u{200c}",
            "\u{200d}",
            "0",
            r"\u0030",
            r"\u{D800}",
            r"\uD801\uDC00",
            r"\u{110000}",
            r"a\u{}",
        ] {
            assert!(prefix(token).is_none(), "{token}");
        }
        assert!(matches(r"#\u{10400}", "#𐐀"));
        assert!(!matches("é", r"e\u0301"));
        assert_eq!(prefix("functionπ()"), Some("functionπ"));
        assert_eq!(prefix(r"if\u0078."), Some(r"if\u0078"));
        assert_eq!(prefix("x\u{2028}y"), Some("x"));
    }

    #[test]
    fn strict_shorthand_reads_restricted_names_without_binding_them() {
        for src in [
            "'use strict'; ({eval, arguments})",
            r"'use strict'; ({\u0065val, arg\u0075ments})",
            "'use strict'; [...{arguments}.x] = []",
            "'use strict'; ({...{eval}.x} = {})",
        ] {
            parse_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        }
        for src in [
            "({true})",
            "({false})",
            "({null})",
            "({if})",
            "'use strict'; ({eval} = {})",
            "'use strict'; let {arguments} = {}",
            "'use strict'; ({yield})",
            "({eval = 1})",
        ] {
            assert!(parse_script(src).is_err(), "{src}");
        }
    }

    #[test]
    fn shorthand_reserved_words_are_definite_syntax_errors() {
        for source in [
            "({this})",
            "'use strict'; ({this})",
            "({return})",
            "({class})",
        ] {
            assert_eq!(
                parse_script(source).unwrap_err().kind,
                ErrorKind::InvalidBinding
            );
        }
        parse_script("({this: this, return() {}, class: 1})").unwrap();
    }

    #[test]
    fn invalid_continuations_and_reserved_bindings_have_definite_errors() {
        for s in [
            "var a\u{2e2f};",
            r"var a\u2E2F;",
            r"var a\u003b;",
            "var a🙂;",
        ] {
            let error = parse_script(s).unwrap_err();
            assert_eq!(error.at, 5, "{s}");
            assert_eq!(error.kind, ErrorKind::InvalidToken, "{s}");
        }
        for s in [
            "var false",
            "var void",
            "var enum",
            "var if",
            "var return",
            r"var \u0069f",
        ] {
            assert_eq!(
                parse_script(s).unwrap_err().kind,
                ErrorKind::InvalidBinding,
                "{s}"
            );
        }
        for s in ["var a\u{a0}=1", "let x\u{2028}=1", "var a\u{feff}=2"] {
            assert!(parse_script(s).is_ok(), "{s}");
        }
    }
    #[test]
    fn spelling_does_not_change_source_positions_or_keyword_grammar() {
        let source = r"let \u0061 = 1; a";
        let s = parse_script(source).unwrap();
        let Statement::Declare { name, .. } = s.statements[0] else {
            panic!()
        };
        assert_eq!(name.in_text(source), Some(r"\u0061"));
        assert_eq!(name.utf16_range(source), Some((4, 10)));
        for bad in [
            r"let \u0069f=1",
            r"\u0074rue",
            r"let \u006cet=1",
            r"1\u0061",
            "1α",
            r"'use strict';\u0065val=2",
            r"'use strict';\u0061rguments++",
            r"function f(a,\u0061){'use strict'}",
            r"function f(\u0065val){'use strict'}",
            r"class C{#x;#\u0078;}",
            r"class C{#\u0063onstructor}",
            r"class C{static \u0070rototype(){}}",
            r"class C{x=\u0061rguments}",
            r"class C{constructor(){} \u0063onstructor(){}}",
            r"class C{#x;f(a){return a.#\u0079}}",
            r"class Outer{f(){class C{#x};return this.#\u0078}}",
            r"let \u{20}=2",
            r"let a\u{2d}=3",
        ] {
            assert!(parse_script(bad).is_err(), "{bad}");
        }
        for source in [
            r"let \u0061=42",
            r"let o={\u0069f:1};o.\u0069f",
            r"class C {#if; f(){return this.#\u0069f}}",
        ] {
            assert!(parse_script(source).is_ok(), "{source}");
        }
    }
}
