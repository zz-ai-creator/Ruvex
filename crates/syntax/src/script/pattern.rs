//! Flat binding steps share their declaration records with scope analysis.
//! An initializer may follow a nested pattern in source but runs before it.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Declaration(Kind),
    Parameter,
    Assign,
}

#[derive(Clone, Copy, Debug)]
pub enum Pattern {
    Array,
    Object { rest: bool },
    End,
    Elision,
    Rest,
    Property(usize),
    Target(Option<usize>),
    WriteName { target: Span, infer: bool },
    WriteProperty { base: usize, key: usize },
}

impl Parser<'_> {
    pub(super) fn binding_name(&mut self, kind: Option<Kind>) -> Result<Span, Error> {
        let start = self.pos as u32;
        self.identifier(false)?;
        let name = Span {
            start,
            end: self.pos as u32,
        };
        if matches!(kind, Some(Kind::Let | Kind::Const))
            && identifier::matches(name.in_text(self.s).expect("binding"), "let")
        {
            return Err(Error {
                at: start,
                kind: ErrorKind::InvalidBinding,
            });
        }
        Ok(name)
    }

    pub(crate) fn parameter_pattern(&mut self) -> Result<(Vec<Statement>, bool), Error> {
        let mut steps = Vec::new();
        let expressions = self.binding_pattern(Mode::Parameter, &mut steps, 0)?;
        Ok((steps, expressions))
    }

    pub(super) fn binding_pattern(
        &mut self,
        mode: Mode,
        out: &mut Vec<Statement>,
        depth: u16,
    ) -> Result<bool, Error> {
        let mut expressions = false;
        if self.nesting + depth >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        let array = self.take("[");
        if !array {
            self.expect_token("{")?;
        }
        let begin = out.len();
        let close = if array { "]" } else { "}" };
        add(
            out,
            Statement::Pattern(if array {
                Pattern::Array
            } else {
                Pattern::Object { rest: false }
            }),
            self,
        )?;
        loop {
            self.skip()?;
            if self.take(close) {
                break;
            }
            if array && self.take(",") {
                add(out, Statement::Pattern(Pattern::Elision), self)?;
                continue;
            }
            let rest = self.take("...");
            if rest {
                if !array {
                    out[begin] = Statement::Pattern(Pattern::Object { rest: true });
                }
                add(out, Statement::Pattern(Pattern::Rest), self)?;
            } else if !array {
                expressions |= self.tail().starts_with('[');
                let key = self.binding_key(depth)?;
                add(out, Statement::Pattern(Pattern::Property(key)), self)?;
            }
            self.skip()?;
            let target = out.len();
            add(out, Statement::Pattern(Pattern::Target(None)), self)?;
            if self.tail().starts_with(['[', '{'])
                && (!matches!(mode, Mode::Assign) || self.nested_target()?)
            {
                if rest && !array {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                expressions |= self.binding_pattern(mode, out, depth + 1)?;
            } else if matches!(mode, Mode::Assign) {
                let step = self.assignment_target(depth)?;
                add(out, Statement::Pattern(step), self)?;
            } else {
                let kind = match mode {
                    Mode::Declaration(k) => Some(k),
                    Mode::Parameter => None,
                    Mode::Assign => unreachable!(),
                };
                let name = self.binding_name(kind)?;
                add(
                    out,
                    Statement::Declare {
                        kind: kind.unwrap_or(Kind::Let),
                        name,
                        init: None,
                    },
                    self,
                )?;
            }
            self.skip()?;
            if rest {
                if self.tail().starts_with([',', '=']) {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                self.expect_token(close)?;
                break;
            }
            if self.assignment() {
                let value = self.expr(0, depth + 1)?;
                expressions = true;
                out[target] = Statement::Pattern(Pattern::Target(Some(value)));
                self.skip()?;
            }
            if !self.take(",") {
                self.expect_token(close)?;
                break;
            }
        }
        add(out, Statement::Pattern(Pattern::End), self)?;
        Ok(expressions)
    }

    fn binding_key(&mut self, depth: u16) -> Result<usize, Error> {
        let at = self.pos as u32;
        let key = if self.take("[") {
            let key = self.expr(0, depth + 1)?;
            self.expect_token("]")?;
            key
        } else if self.tail().starts_with(['\'', '"']) {
            self.quoted(None)?;
            self.push(at, Form::String)?
        } else if let Some(name) = identifier_prefix(self.tail()) {
            self.pos += name.len();
            let key = self.push(at, Form::Key)?;
            self.skip()?;
            if !self.take(":") {
                if !self.tail().starts_with([',', '}', '=']) {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                // A shorthand key must itself be a valid identifier, even
                // when the assignment target parser accepts expressions.
                self.pos = at as usize;
                self.identifier(false)?;
                self.pos = at as usize;
            }
            return Ok(key);
        } else if self.tail().starts_with('#') {
            return Err(self.error(ErrorKind::InvalidToken));
        } else if self.tail().starts_with('.')
            || self
                .tail()
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit)
        {
            let form = self.numeric_token()?;
            self.push(at, form)?
        } else {
            return Err(self.error(ErrorKind::Expected));
        };
        // Only identifiers can form shorthand binding properties.
        self.skip()?;
        if !self.take(":") {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        Ok(key)
    }
}

// Delimiter lookahead disambiguates a pattern from a literal before parsing
// shorthand defaults. Skip comments and strings with the normal lexer.
// No expressions are speculatively parsed and no nodes are rolled back.
impl Parser<'_> {
    pub(crate) fn after_group(
        &mut self,
        check: impl FnOnce(&mut Self) -> bool,
    ) -> Result<bool, Error> {
        let saved = (self.pos, self.newline_at);
        let mut depth = 0;
        let mut substitutions = [0; MAX_DEPTH as usize];
        let mut active = 0;
        let mut operand = true;
        let mut found = false;
        while let Some(&c) = self.s.as_bytes().get(self.pos) {
            let previous = operand;
            operand = b"([{,:;?=!~+-*/%^&|<>".contains(&c);
            match c {
                b'+' | b'-' if self.s.as_bytes().get(self.pos + 1) == Some(&c) => {
                    operand = previous;
                    self.pos += 2;
                }
                _ if c.is_ascii_whitespace() => {
                    operand = previous;
                    self.pos += 1;
                }
                b'\'' | b'"' => self.quoted(None)?,
                b'/' if self.tail().starts_with("//") || self.tail().starts_with("/*") => {
                    operand = previous;
                    self.skip()?
                }
                b'/' if previous => {
                    self.pos += 1;
                    self.regexp()?;
                    operand = false;
                }
                b'`' | b'}' if c == b'`' || (active > 0 && substitutions[active - 1] == depth) => {
                    if c == b'}' {
                        active -= 1;
                        depth -= 1;
                    }
                    self.pos += 1;
                    self.template_segment()?;
                    if self.take("${") {
                        depth += 1;
                        *substitutions
                            .get_mut(active)
                            .ok_or_else(|| self.error(ErrorKind::Limit))? = depth;
                        operand = true;
                        active += 1;
                    } else {
                        self.pos += 1;
                    }
                }
                b'[' | b'{' | b'(' => {
                    depth += 1;
                    self.pos += 1;
                }
                b']' | b'}' | b')' => {
                    self.pos += 1;
                    depth -= 1;
                    if depth == 0 {
                        self.skip()?;
                        found = check(self);
                        break;
                    }
                }
                _ => self.pos += 1,
            }
        }
        (self.pos, self.newline_at) = saved;
        Ok(found)
    }

    pub(crate) fn pattern_ahead(&mut self, header: bool) -> Result<bool, Error> {
        self.after_group(|p| {
            if header {
                matches!(identifier_prefix(p.tail()), Some("in" | "of"))
            } else {
                p.assignment()
            }
        })
    }

    fn nested_target(&mut self) -> Result<bool, Error> {
        self.after_group(|p| !p.tail().starts_with(['.', '[', '(']) && !p.tail().starts_with("?."))
    }

    pub(crate) fn assignment_pattern(&mut self, depth: u16) -> Result<usize, Error> {
        let start = self.pos as u32;
        let mut steps = Vec::new();
        self.binding_pattern(Mode::Assign, &mut steps, depth)?;
        let first = self.nodes.len();
        for step in steps {
            let Statement::Pattern(step) = step else {
                unreachable!("assignment step")
            };
            self.push(start, Form::PatternStep(step))?;
        }
        Ok(first)
    }

    fn assignment_target(&mut self, depth: u16) -> Result<Pattern, Error> {
        let start = self.pos as u32;
        let index = self.expr(12, depth + 1)?;
        let node = self.nodes[index];
        match node.form {
            Form::Property { base, key } => Ok(Pattern::WriteProperty { base, key }),
            Form::Name if !self.strict || !identifier::restricted(node.span, self.s) => {
                Ok(Pattern::WriteName {
                    target: node.span,
                    infer: node.span.start == start,
                })
            }
            _ => Err(Error {
                at: start,
                kind: ErrorKind::InvalidBinding,
            }),
        }
    }
}
