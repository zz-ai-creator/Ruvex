use super::{Error, ErrorKind, Parser, identifier, line_terminator};

mod pattern;
impl Parser<'_> {
    // The opening slash has been consumed under the RegExp lexical goal.
    pub(super) fn regexp(&mut self) -> Result<(), Error> {
        let start = self.pos;
        let invalid = ErrorKind::InvalidToken;
        let mut class = false;
        let mut escaped = false;
        loop {
            let c = self
                .tail()
                .chars()
                .next()
                .ok_or_else(|| self.error(invalid))?;
            if line_terminator(c) {
                return Err(self.error(invalid));
            }
            self.pos += c.len_utf8();
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' => escaped = true,
                '[' => class = true,
                ']' => class = false,
                '/' if !class => break,
                _ => {}
            }
        }
        let end = self.pos - 1;
        let mut seen = 0u16;
        while let Some((c, width)) = identifier::unit(self.tail(), false) {
            let Some(bit) = "uvdgimsy".find(c) else {
                return Err(self.error(invalid));
            };
            let mask = 1 << bit;
            if width != 1 || seen & mask != 0 || (seen | mask) & 3 == 3 {
                return Err(self.error(invalid));
            }
            seen |= mask;
            self.pos += width;
        }
        pattern::check(&self.s[start..end], seen & 3 != 0, seen & 2 != 0)
            .map_err(|kind| self.error(kind))
    }
}

#[cfg(test)]
mod tests {
    use crate::{ErrorKind, Form, parse};

    #[test]
    fn literal_boundaries() {
        for source in [r"/[/]/dgimsuy", r"/[\\\]]/v", r"/a\/b/g", "/=foo/", "/🦊/u"] {
            let t = parse(source).unwrap();
            assert!(matches!(t.nodes[t.root].form, Form::RegExp));
            assert_eq!(t.nodes[t.root].span.in_text(source), Some(source));
        }
        for source in [
            "a / b / c",
            "a /= b",
            "/*comment*/ /a/.test(s)",
            "(/[')]/)",
            "(x = /[)]/) => x",
            "a / /x/.source.length",
        ] {
            assert!(parse(source).is_ok(), "{source}");
        }
    }

    #[test]
    fn invalid_literals() {
        for source in [
            "/x",
            "/[x/",
            "/x\\",
            "/a\n/",
            "/a\\\r/",
            "/[\u{2028}]/",
            "/x/gg",
            "/x/vu",
            "/x/uv",
            "/x/0",
            r"/x/\u0067",
            "/x/π",
            "/x/\u{200d}",
        ] {
            assert!(
                matches!(parse(source),Err(e) if e.kind == ErrorKind::InvalidToken),
                "{source}"
            );
        }
    }
}
