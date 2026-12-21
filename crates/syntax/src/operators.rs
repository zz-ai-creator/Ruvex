//! Operators that follow an operand. Recognize the longest token before
//! testing precedence, including assignment and conditional expressions.
use super::identifier;

pub(super) enum Infix {
    Binary(&'static str, u8),
    Assign(Option<&'static str>),
    Conditional,
}

pub(super) fn infix(tail: &str, allow_in: bool) -> Option<Infix> {
    use Infix::*;
    let bytes = tail.as_bytes();
    let first = *bytes.first()?;
    let next = bytes.get(1).copied().unwrap_or(0);
    let (op, rank) = match first {
        b'?' if next == b'?' => ("??", 1),
        b'?' => return Some(Conditional),
        b'|' if next == b'|' => ("||", 1),
        b'&' if next == b'&' => ("&&", 2),
        b'|' => ("|", 3),
        b'^' => ("^", 4),
        b'&' => ("&", 5),
        b'=' if next == b'=' => {
            return Some(Binary(
                if bytes.get(2) == Some(&b'=') {
                    "==="
                } else {
                    "=="
                },
                6,
            ));
        }
        b'=' if next != b'>' => return Some(Assign(None)),
        b'!' if next == b'=' => {
            return Some(Binary(
                if bytes.get(2) == Some(&b'=') {
                    "!=="
                } else {
                    "!="
                },
                6,
            ));
        }
        b'i' => {
            return match identifier::prefix(tail) {
                Some("in") if allow_in => Some(Binary("in", 7)),
                Some("instanceof") => Some(Binary("instanceof", 7)),
                _ => None,
            };
        }
        b'<' if next == b'<' => ("<<", 8),
        b'>' if next == b'>' => (
            if bytes.get(2) == Some(&b'>') {
                ">>>"
            } else {
                ">>"
            },
            8,
        ),
        b'<' => return Some(Binary(if next == b'=' { "<=" } else { "<" }, 7)),
        b'>' => return Some(Binary(if next == b'=' { ">=" } else { ">" }, 7)),
        b'+' => ("+", 9),
        b'-' => ("-", 9),
        b'*' if next == b'*' => ("**", 11),
        b'*' => ("*", 10),
        b'/' => ("/", 10),
        b'%' => ("%", 10),
        _ => return None,
    };
    Some(if bytes.get(op.len()) == Some(&b'=') {
        Assign(Some(op))
    } else {
        Binary(op, rank)
    })
}

#[cfg(test)]
mod tests {
    use crate::parse_script;

    #[test]
    fn grouping_controls_short_circuit_grammar() {
        for source in [
            "a??b||c",
            "a&&b??c",
            "a??b&&c",
            "a||b??c",
            "a?.b=1",
            "a?.b.c++",
            "++a?.[x]",
            "a?.b ??= 1",
            "(a?.b) ||= 2",
            "[a?.b]=v",
            "new a?.b()",
            "new a.b?.()",
            "a?.",
            "a?.[]",
            "a?.(,)",
            "a?.b\u{60}text\u{60}",
            "class C{#x; m(o){delete o?.#x}}",
            "class C extends B{m(){super?.x}}",
        ] {
            assert!(parse_script(source).is_err(), "{source}");
        }
        for source in [
            "(a??b)||c",
            "a??(b&&c)",
            "a&&(b??c)",
            "(a||b)??c",
            "x??=y||=z&&=5",
            "a??b?c:d",
            "a?.5:b",
            "(a?.b).c++",
            "new (a?.b)()",
            "new A()?.x",
            "class C extends a?.b{}",
            "o?.if?.(a)?.[b].c",
        ] {
            assert!(parse_script(source).is_ok(), "{source}");
        }
    }
}

#[cfg(test)]
mod diagnostics {
    use crate::{ErrorKind, parse_script};
    #[test]
    fn reject_invalid_references_before_execution() {
        for s in [
            "test() &&= missing()",
            "42 ??= f()",
            "(a + b) ||= 42",
            "let a=null; a?.b\n`tag`",
            "a?. /*c*/ `tag`",
            "class C {constructor(){super()?.x}}",
            "class C extends Object{f(){super?.x}}",
            "0,[{set a(v) {}}?.a=1]=[]",
            "for([{set a(v) {}}?.a=1] of []){}",
        ] {
            let err = parse_script(s).unwrap_err();
            assert!(
                matches!(
                    err.kind,
                    ErrorKind::InvalidToken | ErrorKind::InvalidBinding
                ),
                "{s}: {err:?}"
            );
        }
    }
}
