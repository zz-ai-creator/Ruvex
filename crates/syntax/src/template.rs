//! Template chunks exclude the delimiters. Only substitutions re-enter the
//! ordinary expression grammar, including comma expressions and nested tags.
use super::*;

impl Parser<'_> {
    pub(super) fn template_segment(&mut self) -> Result<(), Error> {
        while let Some(c) = self.tail().chars().next() {
            if c == '`' || self.tail().starts_with("${") {
                return Ok(());
            }
            self.pos += c.len_utf8();
            if c == '\\' {
                let escaped = self
                    .tail()
                    .chars()
                    .next()
                    .ok_or_else(|| self.error(ErrorKind::InvalidToken))?;
                self.pos += escaped.len_utf8();
            }
        }
        Err(self.error(ErrorKind::InvalidToken))
    }

    pub(super) fn template(
        &mut self,
        start: u32,
        depth: u16,
        tag: Option<usize>,
    ) -> Result<usize, Error> {
        let mut previous = None;
        let mut value = None;
        loop {
            let begin = self.pos;
            self.template_segment()?;
            if tag.is_none() && !decode(&self.s[begin..self.pos], false, None)? {
                return Err(Error {
                    kind: ErrorKind::InvalidToken,
                    at: begin as u32,
                });
            }
            let last = self.push(begin as u32, Form::Part { previous, value })?;
            if self.take("`") {
                return self.push(start, Form::Template { tag, last });
            }
            self.pos += 2;
            self.skip()?;
            if self.tail().starts_with('}') || self.tail().is_empty() {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            previous = Some(last);
            value = Some(self.sequence(depth + 1, true)?);
            self.skip()?;
            if !self.take("}") {
                return Err(self.error(
                    if self.tail().is_empty() || self.tail().starts_with(';') {
                        ErrorKind::InvalidToken
                    } else {
                        ErrorKind::Expected
                    },
                ));
            }
        }
    }
}

/// Decode a delimiter-free fragment. Invalid escapes have no cooked value,
/// but the raw spelling remains available to a tag.
pub fn template_units(fragment: &str, raw: bool) -> Result<Option<Vec<u16>>, Error> {
    template_units_with_limit(fragment, raw, MAX_BYTES)
}

/// Decode a template fragment within a caller-selected source byte limit.
pub fn template_units_with_limit(
    fragment: &str,
    raw: bool,
    limit: usize,
) -> Result<Option<Vec<u16>>, Error> {
    let mut units = Vec::new();
    if fragment.len() > limit.min(MAX_EXTENDED_BYTES) {
        return Err(Error {
            at: 0,
            kind: ErrorKind::Limit,
        });
    }
    units.try_reserve_exact(fragment.len()).map_err(|_| Error {
        at: 0,
        kind: ErrorKind::Allocation,
    })?;
    Ok(decode(fragment, raw, Some(&mut units))?.then_some(units))
}

fn decode(fragment: &str, raw: bool, mut output: Option<&mut Vec<u16>>) -> Result<bool, Error> {
    // The enclosing parser or the public decoder already admitted this span.
    let mut p = Parser::bounded(fragment, fragment.len())?;
    // Template escapes never admit legacy decimal or octal forms.
    p.strict = true;
    while let Some(c) = p.tail().chars().next() {
        p.pos += c.len_utf8();
        let value = match c {
            '\r' => {
                p.take("\n");
                10
            }
            '\\' if !raw => match p.escape_unit() {
                Ok(Some(unit)) => unit,
                Ok(None) => continue,
                Err(_) => return Ok(false),
            },
            _ => c as u32,
        };
        if let Some(units) = output.as_deref_mut() {
            Parser::push_unit(units, value)
        }
    }
    Ok(true)
}
