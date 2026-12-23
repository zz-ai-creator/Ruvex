//! Template expressions lower directly to register operations. The private
//! site table holds pairs of pool indices, never host pointers or source text.
use super::*;

impl Emitter<'_> {
    fn chunk(&mut self, span: Span, raw: bool) -> Result<Option<u16>, Error> {
        let fragment = span
            .in_text(self.source.raw)
            .ok_or(Error::Unsupported(span))?;
        if raw && !self.source.originals.is_empty() {
            let mut units = encode_text(self.source, span, fragment, true)?;
            // Raw template strings still normalize CR and CRLF to LF.
            if fragment.contains('\r') {
                let mut cr = false;
                units.retain_mut(|unit| {
                    let keep = !cr || *unit != 10;
                    cr = *unit == 13;
                    if cr {
                        *unit = 10;
                    }
                    keep
                });
            }
            return self.pool_text(units, span).map(Some);
        }
        let Some(units) = ruvex_syntax::template_units_with_limit(fragment, raw, fragment.len())
            .map_err(Error::Syntax)?
        else {
            return Ok(None);
        };
        self.pool_text(units, span).map(Some)
    }

    fn pool_text(&mut self, units: Vec<u16>, span: Span) -> Result<u16, Error> {
        let id = u16::try_from(self.strings.len()).map_err(|_| Error::Limit(span))?;
        self.strings.try_reserve(1).map_err(|_| Error::Allocation)?;
        self.strings.push(units);
        Ok(id)
    }

    pub(super) fn template(
        &mut self,
        tag: Option<usize>,
        last: usize,
        depth: u16,
        dst: u8,
        span: Span,
    ) -> Result<(), Error> {
        let base = self.reverse.len();
        let mut current = Some(last);
        while let Some(i) = current {
            let Form::Part { previous, .. } = self.nodes[i].form else {
                unreachable!()
            };
            self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.reverse.push(i);
            current = previous;
        }
        if let Some(tag) = tag {
            self.call_target(tag, depth, dst, span, Op::Call)?;
            return self.tagged(base, depth, dst, span);
        }
        while self.reverse.len() > base {
            let node = self.nodes[self.reverse.pop().expect("template fragment")];
            let Form::Part { value, .. } = node.form else {
                unreachable!()
            };
            if let Some(expr) = value {
                let r = self.emit(expr, depth + 1)?;
                // Coerce before evaluating the next substitution. Addition
                // alone would request the default hint instead of string.
                self.words.push(Op::ToText.abc(r, r, 0));
                self.words.push(Op::Plus.abc(dst, dst, r));
                if node.span.start != node.span.end {
                    let id = self
                        .chunk(node.span, false)?
                        .ok_or(Error::Unsupported(span))?;
                    self.words.push(Op::Text.indexed(r, id));
                    self.words.push(Op::Plus.abc(dst, dst, r));
                }
            } else {
                let id = self
                    .chunk(node.span, false)?
                    .ok_or(Error::Unsupported(span))?;
                self.words.push(Op::Text.indexed(dst, id));
            }
        }
        Ok(())
    }

    fn tagged(&mut self, base: usize, depth: u16, dst: u8, span: Span) -> Result<(), Error> {
        let count = self.reverse.len() - base;
        let mut table = Vec::new();
        table
            .try_reserve_exact(count * 2)
            .map_err(|_| Error::Allocation)?;
        for i in (base..self.reverse.len()).rev() {
            let part = self.nodes[self.reverse[i]].span;
            let raw = self.chunk(part, true)?.expect("raw spelling");
            // Only an invalid escape aliases the raw slot. Equal strings
            // still receive two distinct indices.
            let cooked = self.chunk(part, false)?.unwrap_or(raw);
            table.extend([raw, cooked]);
        }
        let site = self.pool_text(table, span)?;
        self.reverse.pop();
        let args = self
            .region
            .name(depth + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        let list = count + usize::from(args) > 256;
        let mut offset = depth + 2;
        if list {
            offset += 1;
            self.words.push(Op::NewArray.abc(args, 0, 0));
        }
        let first = self
            .region
            .name(offset, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::TemplateObject.indexed(first, site));
        if list {
            self.words.push(Op::Append.abc(args, first, 0));
        }
        while self.reverse.len() > base {
            let i = self.reverse.pop().expect("substitution");
            let Form::Part {
                value: Some(expr), ..
            } = self.nodes[i].form
            else {
                unreachable!()
            };
            if !list {
                offset += 1;
            }
            let r = self.emit(expr, offset)?;
            if list {
                self.words.push(Op::Append.abc(args, r, 0));
            }
        }
        self.words.push(if list {
            Op::CallList.abc(dst, dst, args)
        } else {
            Op::Call.abc(dst, dst, count as u8)
        });
        Ok(())
    }
}
