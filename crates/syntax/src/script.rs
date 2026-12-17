//! Script statements in source order. Braces delimit lexical scopes even for
//! empty blocks. Every binding retains its own initializer and source span.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Var,
    Let,
    Const,
}

#[derive(Clone, Copy, Debug)]
pub enum EnumerationTarget {
    Binding(Kind, Span),
    Place(usize),
}

#[derive(Clone, Copy, Debug)]
pub enum Statement {
    Enter,
    Exit,
    Declare {
        kind: Kind,
        name: Span,
        init: Option<usize>,
    },
    Expression(usize),
    Return(Option<usize>),
    If(usize),
    Else,
    EndIf,
    Switch(usize),
    Case(Option<usize>),
    Break(Span),
    Continue(Span),
    Loop {
        test: Option<usize>,
        step: Option<usize>,
        per_iteration: bool,
    },
    EndLoop(Option<usize>),
    Enumerate {
        target: EnumerationTarget,
        source: usize,
    },
    EndEnumeration,
    EndSwitch,
    Throw(usize),
    Try {
        handler: bool,
        cleanup: bool,
    },
    Catch,
    BindCatch(Option<Span>),
    Finally,
    EndTry,
    Function {
        name: Span,
        index: usize,
    },
}

#[derive(Debug)]
pub struct Script {
    /// Includes the bodies of nested functions.
    pub enumerates: bool,
    pub functions: Vec<Function>,
    pub nodes: Vec<Node>,
    pub statements: Vec<Statement>,
    pub strict: bool,
}

fn add(out: &mut Vec<Statement>, stmt: Statement, p: &Parser<'_>) -> Result<(), Error> {
    out.try_reserve(1)
        .map_err(|_| p.error(ErrorKind::Allocation))?;
    out.push(stmt);
    Ok(())
}

fn start(c: u8) -> bool {
    c.is_ascii_alphabetic() || matches!(c, b'_' | b'$')
}

pub(super) fn identifier_prefix(tail: &str) -> Option<&str> {
    if !start(*tail.as_bytes().first()?) {
        return None;
    }
    let n = tail
        .bytes()
        .take_while(|&b| start(b) || b.is_ascii_digit())
        .count();
    let rest = &tail[n..];
    // Do not mistake a partial spelling for a keyword.
    if rest.starts_with('\\')
        || rest.starts_with(|c: char| !c.is_ascii() && !line_terminator(c) && !white_space(c))
    {
        return None;
    }
    Some(&tail[..n])
}

impl Parser<'_> {
    pub(super) fn identifier(&mut self, literal: bool) -> Result<Form, Error> {
        let name = identifier_prefix(self.tail()).ok_or_else(|| self.primary_error())?;
        match name {
            "true" | "false" | "null" if literal => {
                self.pos += name.len();
                return Ok(Form::Literal);
            }
            "true" | "false" | "null" | "break" | "case" | "catch" | "class" | "const"
            | "continue" | "debugger" | "default" | "delete" | "do" | "else" | "enum"
            | "export" | "extends" | "finally" | "for" | "function" | "if" | "import" | "in"
            | "instanceof" | "new" | "return" | "super" | "switch" | "this" | "throw" | "try"
            | "typeof" | "var" | "void" | "while" | "with" => {
                return Err(self.error(ErrorKind::Expected));
            }
            "implements" | "interface" | "let" | "package" | "private" | "protected" | "public"
            | "static" | "yield"
                if self.strict =>
            {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            "eval" | "arguments" if self.strict && !literal => {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            _ => {}
        }
        self.pos += name.len();
        Ok(Form::Name)
    }
    pub(super) fn assignment(&mut self) -> bool {
        !self.tail().starts_with("==") && !self.tail().starts_with("=>") && self.take("=")
    }

    fn declaration(&mut self, list_item: bool) -> Result<Option<Kind>, Error> {
        let kind = match identifier_prefix(self.tail()) {
            Some("var") => Kind::Var,
            Some("const") => Kind::Const,
            Some("let") => Kind::Let,
            _ => return Ok(None),
        };
        let before = (self.pos, self.newline_at);
        self.pos += if kind == Kind::Const { 5 } else { 3 };
        self.skip()?;
        if kind == Kind::Let
            && !self.strict
            && (matches!(identifier_prefix(self.tail()), Some("in" | "instanceof"))
                || (!list_item
                    && self.newline_at == Some(self.pos)
                    && identifier_prefix(self.tail()).is_some()))
        {
            // A bare non-strict let can be an expression. In a single-statement
            // position a newline may terminate it before the next identifier.
            (self.pos, self.newline_at) = before;
            return Ok(None);
        }
        if kind == Kind::Let && identifier_prefix(self.tail()).is_none() {
            if self.tail().starts_with(['[', '{', '\\']) {
                return Err(self.error(ErrorKind::Expected));
            }
            // Plain 'let' remains an identifier in non-strict code.
            (self.pos, self.newline_at) = before;
            return Ok(None);
        }
        Ok(Some(kind))
    }
    fn bindings(
        &mut self,
        kind: Kind,
        out: &mut Vec<Statement>,
        allow_in: bool,
    ) -> Result<(), Error> {
        loop {
            self.skip()?;
            let start = self.pos as u32;
            self.identifier(false)?;
            let name = Span {
                start,
                end: self.pos as u32,
            };
            if kind != Kind::Var && name.in_text(self.s) == Some("let") {
                return Err(Error {
                    at: start,
                    kind: ErrorKind::InvalidBinding,
                });
            }
            self.skip()?;
            let init = if self.assignment() {
                Some(self.relation_expr(0, 0, allow_in)?)
            } else if kind == Kind::Const
                && (allow_in || identifier_prefix(self.tail()) != Some("in"))
            {
                let err = if self.tail().is_empty() || self.tail().starts_with([',', ';', '}']) {
                    ErrorKind::InvalidBinding
                } else {
                    ErrorKind::Expected
                };
                return Err(self.error(err));
            } else {
                None
            };
            add(out, Statement::Declare { kind, name, init }, self)?;
            if !self.take(",") {
                return Ok(());
            }
        }
    }
}

pub fn parse_script(s: &str) -> Result<Script, Error> {
    let mut p = Parser::new(s)?;
    let statements = body(&mut p)?;
    Ok(Script {
        enumerates: p.enumerates,
        functions: p.functions,
        nodes: p.nodes,
        statements,
        strict: p.strict,
    })
}
pub(super) fn body(p: &mut Parser<'_>) -> Result<Vec<Statement>, Error> {
    let mut statements = Vec::new();
    p.statement_list(&mut statements, true)?;
    Ok(statements)
}

impl Parser<'_> {
    fn statement_list(&mut self, out: &mut Vec<Statement>, body: bool) -> Result<(), Error> {
        let mut prologue = body;
        loop {
            self.skip()?;
            if self.pos == self.s.len() {
                return if body && self.level == 0 {
                    Ok(())
                } else {
                    Err(self.error(ErrorKind::Expected))
                };
            }
            if self.take("}") {
                return if !body || self.level != 0 {
                    Ok(())
                } else {
                    Err(self.error(ErrorKind::Expected))
                };
            }
            let start = self.pos;
            if body && identifier_prefix(self.tail()) == Some("function") {
                let n = self.function(start as u32, 0, FunctionKind::Declaration)?;
                let Form::Function(index) = self.nodes[n].form else {
                    unreachable!()
                };
                let name = self.functions[index].name.expect("declaration");
                add(out, Statement::Function { name, index }, self)?;
                prologue = false;
                continue;
            }
            let expr = self.statement(out, true)?;
            if prologue {
                let Some(index) = expr else {
                    prologue = false;
                    continue;
                };
                let node = self.nodes[index];
                prologue = matches!(node.form, Form::String) && node.span.start as usize == start;
                if prologue
                    && matches!(
                        node.span.in_text(self.s),
                        Some("'use strict'" | "\"use strict\"")
                    )
                {
                    self.strict = true;
                    self.own_strict = true;
                }
            }
        }
    }
    fn expect_token(&mut self, t: &str) -> Result<(), Error> {
        self.skip()?;
        if self.take(t) {
            Ok(())
        } else {
            Err(self.error(ErrorKind::Expected))
        }
    }
    fn block(
        &mut self,
        out: &mut Vec<Statement>,
        catch: Option<Option<Span>>,
    ) -> Result<(), Error> {
        self.expect_token("{")?;
        add(out, Statement::Enter, self)?;
        if let Some(name) = catch {
            add(out, Statement::BindCatch(name), self)?;
        }
        self.statement_list(out, false)?;
        add(out, Statement::Exit, self)
    }

    fn conditional_statement(&mut self, out: &mut Vec<Statement>) -> Result<(), Error> {
        self.pos += 2;
        self.expect_token("(")?;
        let test = self.sequence(0, true)?;
        self.expect_token(")")?;
        add(out, Statement::If(test), self)?;
        self.statement(out, false)?;
        self.skip()?;
        if identifier_prefix(self.tail()) == Some("else") {
            self.pos += 4;
            add(out, Statement::Else, self)?;
            self.statement(out, false)?;
        }
        add(out, Statement::EndIf, self)
    }

    fn enumeration(
        &mut self,
        out: &mut Vec<Statement>,
        target: EnumerationTarget,
    ) -> Result<(), Error> {
        self.enumerates = true;
        self.pos += 2;
        let source = self.sequence(0, true)?;
        self.expect_token(")")?;
        add(out, Statement::Enumerate { target, source }, self)?;
        self.statement(out, false)?;
        add(out, Statement::EndEnumeration, self)?;
        if matches!(
            target,
            EnumerationTarget::Binding(Kind::Let | Kind::Const, _)
        ) {
            add(out, Statement::Exit, self)?;
        }
        Ok(())
    }

    fn iteration(&mut self, out: &mut Vec<Statement>, keyword: &str) -> Result<(), Error> {
        self.pos += keyword.len();
        let mut scope = false;
        let mut per_iteration = false;
        let mut step = None;
        let test = match keyword {
            "for" => {
                self.expect_token("(")?;
                self.skip()?;
                if let Some(kind) = self.declaration(true)? {
                    scope = kind != Kind::Var;
                    per_iteration = kind == Kind::Let;
                    if scope {
                        add(out, Statement::Enter, self)?
                    }
                    let start = out.len();
                    self.bindings(kind, out, false)?;
                    self.skip()?;
                    if identifier_prefix(self.tail()) == Some("in") {
                        let [Statement::Declare { name, init, .. }] = out[start..] else {
                            return Err(self.error(ErrorKind::InvalidBinding));
                        };
                        if init.is_some() {
                            // Sloppy var initializers depend on Annex B.
                            return Err(self.error(if kind == Kind::Var && !self.strict {
                                ErrorKind::Expected
                            } else {
                                ErrorKind::InvalidBinding
                            }));
                        }
                        return self.enumeration(out, EnumerationTarget::Binding(kind, name));
                    }
                } else if !self.tail().starts_with(';') {
                    let init = self.sequence(0, false)?;
                    self.skip()?;
                    if identifier_prefix(self.tail()) == Some("in") {
                        let place = self.nodes[init];
                        match place.form {
                            Form::Name
                                if self.strict
                                    && matches!(
                                        place.span.in_text(self.s),
                                        Some("eval" | "arguments")
                                    ) =>
                            {
                                return Err(self.error(ErrorKind::InvalidBinding));
                            }
                            Form::Name | Form::Property { .. } => {}
                            _ => return Err(self.error(ErrorKind::Expected)),
                        }
                        return self.enumeration(out, EnumerationTarget::Place(init));
                    }
                    add(out, Statement::Expression(init), self)?;
                }
                self.expect_token(";")?;
                self.skip()?;
                let condition = if self.take(";") {
                    None
                } else {
                    let condition = self.sequence(0, true)?;
                    self.expect_token(";")?;
                    Some(condition)
                };
                self.skip()?;
                if !self.take(")") {
                    step = Some(self.sequence(0, true)?);
                    self.expect_token(")")?;
                }
                condition
            }
            "while" => {
                self.expect_token("(")?;
                let expr = self.sequence(0, true)?;
                self.expect_token(")")?;
                Some(expr)
            }
            _ => None,
        };
        add(
            out,
            Statement::Loop {
                test,
                step,
                per_iteration,
            },
            self,
        )?;
        self.statement(out, false)?;
        let tail = if keyword == "do" {
            self.skip()?;
            if identifier_prefix(self.tail()) != Some("while") {
                return Err(self.error(ErrorKind::Expected));
            }
            self.pos += 5;
            self.expect_token("(")?;
            let expr = self.sequence(0, true)?;
            self.expect_token(")")?;
            self.skip()?;
            // The trailing do-while semicolon can be inserted on the same line.
            self.take(";");
            Some(expr)
        } else {
            None
        };
        add(out, Statement::EndLoop(tail), self)?;
        if scope {
            add(out, Statement::Exit, self)?
        }
        Ok(())
    }

    fn selection(&mut self, out: &mut Vec<Statement>) -> Result<(), Error> {
        self.pos += 6;
        self.expect_token("(")?;
        let input = self.sequence(0, true)?;
        self.expect_token(")")?;
        self.expect_token("{")?;
        add(out, Statement::Switch(input), self)?;
        add(out, Statement::Enter, self)?;
        let mut fallback = false;
        let mut started = false;
        loop {
            self.skip()?;
            if self.take("}") {
                break;
            }
            let test = match identifier_prefix(self.tail()) {
                Some("case") => {
                    self.pos += 4;
                    Some(self.sequence(0, true)?)
                }
                Some("default") => {
                    if fallback {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                    self.pos += 7;
                    fallback = true;
                    None
                }
                _ if started && self.pos < self.s.len() => {
                    self.statement(out, true)?;
                    continue;
                }
                _ => return Err(self.error(ErrorKind::Expected)),
            };
            self.expect_token(":")?;
            started = true;
            add(out, Statement::Case(test), self)?;
        }
        add(out, Statement::Exit, self)?;
        add(out, Statement::EndSwitch, self)
    }

    fn protected_statement(&mut self, out: &mut Vec<Statement>) -> Result<(), Error> {
        self.pos += 3;
        let start = out.len();
        add(
            out,
            Statement::Try {
                handler: false,
                cleanup: false,
            },
            self,
        )?;
        self.block(out, None)?;
        self.skip()?;
        let handler = identifier_prefix(self.tail()) == Some("catch");
        if handler {
            self.pos += 5;
            self.skip()?;
            let name = if self.take("(") {
                self.skip()?;
                let start = self.pos as u32;
                self.identifier(false)?;
                let span = Span {
                    start,
                    end: self.pos as u32,
                };
                self.expect_token(")")?;
                Some(span)
            } else {
                None
            };
            add(out, Statement::Catch, self)?;
            self.block(out, Some(name))?;
            self.skip()?;
        }
        let cleanup = identifier_prefix(self.tail()) == Some("finally");
        if cleanup {
            self.pos += 7;
            add(out, Statement::Finally, self)?;
            self.block(out, None)?;
        }
        if !handler && !cleanup {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        out[start] = Statement::Try { handler, cleanup };
        add(out, Statement::EndTry, self)
    }

    // A single statement after an if cannot introduce a lexical declaration.
    // The recursive budget is shared with expressions and function bodies.
    fn statement(
        &mut self,
        out: &mut Vec<Statement>,
        list_item: bool,
    ) -> Result<Option<usize>, Error> {
        self.skip()?;
        if self.take(";") {
            return Ok(None);
        }
        let keyword = identifier_prefix(&self.s[self.pos..]);
        if self.tail().starts_with('{')
            || matches!(
                keyword,
                Some("if" | "try" | "switch" | "for" | "do" | "while")
            )
        {
            if self.nesting >= MAX_DEPTH {
                return Err(self.error(ErrorKind::Limit));
            }
            self.nesting += 1;
            match keyword {
                Some("if") => self.conditional_statement(out)?,
                Some("try") => self.protected_statement(out)?,
                Some("switch") => self.selection(out)?,
                Some(kind @ ("for" | "do" | "while")) => self.iteration(out, kind)?,
                _ => self.block(out, None)?,
            }
            self.nesting -= 1;
            return Ok(None);
        }
        let mut expression = None;
        if self.level > 0 && keyword == Some("return") {
            self.pos += 6;
            self.skip()?;
            let value = if self.newline_at == Some(self.pos) || self.tail().starts_with([';', '}'])
            {
                None
            } else {
                Some(self.sequence(0, true)?)
            };
            add(out, Statement::Return(value), self)?;
        } else if let Some(kind @ ("break" | "continue")) = keyword {
            let start = self.pos as u32;
            self.pos += kind.len();
            self.skip()?;
            if self.newline_at != Some(self.pos) && identifier_prefix(self.tail()).is_some() {
                return Err(self.error(ErrorKind::Expected));
            }
            let name = Span {
                start,
                end: start + kind.len() as u32,
            };
            add(
                out,
                if kind == "continue" {
                    Statement::Continue(name)
                } else {
                    Statement::Break(name)
                },
                self,
            )?;
        } else if keyword == Some("throw") {
            self.pos += 5;
            self.skip()?;
            if self.newline_at == Some(self.pos)
                || self.tail().is_empty()
                || self.tail().starts_with([';', '}'])
            {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            let value = self.sequence(0, true)?;
            add(out, Statement::Throw(value), self)?;
        } else if let Some(kind) = self.declaration(list_item)? {
            if !list_item && kind != Kind::Var {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.bindings(kind, out, true)?;
        } else {
            if keyword == Some("function") {
                return Err(self.error(ErrorKind::Expected));
            }
            let index = self.sequence(0, true)?;
            add(out, Statement::Expression(index), self)?;
            expression = Some(index);
        }
        if self.take(";")
            || self.pos == self.s.len()
            || self.tail().starts_with('}')
            || (self.newline_at == Some(self.pos) && !self.tail().starts_with(['(', '[', '`', '.']))
        {
            return Ok(expression);
        }
        Err(self.error(ErrorKind::Trailing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iteration_grammar_and_head_boundaries() {
        for s in [
            "for(;;);",
            "for(let i=0,j=1;i<j;i++,j--){}",
            "for (x=('x' in o);;);",
            "for (const i=0;;) break",
            "do{}while(0) x=1",
            "for(;true;)if(1) continue\nx=1",
            "while(false)do;while(true)",
        ] {
            assert!(parse_script(s).is_ok(), "{s}");
        }
        for s in [
            "for(let i=0 i<3;i++){}",
            "for(x in y;;);",
            "for(let x=k in a;;);",
            "for(;;)let x",
            "do{}",
            "do{}while()",
            "while(){}",
            "for(; ;)continue target",
        ] {
            assert!(parse_script(s).is_err(), "{s}");
        }
    }
    #[test]
    fn enumeration_metadata_reaches_the_root() {
        assert!(
            parse_script("function f(){return ()=>{for(let k in x){}}}")
                .unwrap()
                .enumerates
        );
        assert!(parse("()=>{for(const k in x){} }").unwrap().enumerates);
        assert!(
            !parse_script("function f(){return 'x' in {}} for(;;)break")
                .unwrap()
                .enumerates
        );
    }

    #[test]
    fn single_statements_and_automatic_semicolons() {
        for src in [
            "if (0) let // newline\nx=1",
            "if(true) let\nx=1",
            "var let=0; if(1) let in {}",
            "if(1) if(0) ; else ; else ;",
            "try{throw 'x'}catch{}finally{}",
            "try{}finally{}",
            "if(1){'use strict';var let=1}",
        ] {
            assert!(parse_script(src).is_ok(), "{src}")
        }
        for src in [
            "throw /*\n*/ 1",
            "throw\u{2028}42",
            "throw;",
            "throw",
            "if (x) const y=1",
            "if(x)let a=1",
            "try{}",
            "try{}catch(){}",
            "if(1){else",
            "else 1",
        ] {
            assert!(parse_script(src).is_err(), "{src}")
        }
        let s = "if(1)".repeat(128);
        assert_eq!(parse_script(&s).unwrap_err().kind, ErrorKind::Limit);
    }
}
