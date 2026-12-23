//! Script statements in source order. Braces delimit lexical scopes even for
//! empty blocks. Every binding retains its own initializer and source span.
use super::*;
pub mod modules;
mod pattern;
pub use pattern::Pattern;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Var,
    Let,
    Const,
}

#[derive(Clone, Copy, Debug)]
pub enum EnumerationTarget {
    Binding(Kind, Span),
    Pattern(Kind, usize),
    Place(usize),
    Assignment { start: usize, end: usize },
}

#[derive(Clone, Copy, Debug)]
pub enum Statement {
    Enter,
    Resource(bool, bool),
    Release(bool, Option<usize>),
    Exit,
    Declare {
        kind: Kind,
        name: Span,
        init: Option<usize>,
    },
    Pattern(Pattern),
    Unpack {
        start: usize,
        source: usize,
    },
    Expression(usize),
    Return(Option<usize>),
    With(usize),
    EndWith,
    If(usize),
    Else,
    EndIf,
    Switch(usize),
    Case(Option<usize>),
    Label,
    EndLabel,
    LabelJump {
        target: u16,
        advance: bool,
    },
    Break(Span),
    Continue(Span),
    Loop {
        test: Option<usize>,
        step: Option<usize>,
        per_iteration: bool,
    },
    EndLoop(Option<usize>),
    Enumerate {
        values: bool,
        asynchronous: bool,
        target: EnumerationTarget,
        source: usize,
    },
    EndEnumeration {
        values: bool,
        asynchronous: bool,
    },
    EndSwitch,
    Throw(usize),
    Try {
        handler: bool,
        cleanup: bool,
    },
    Catch,
    BindCatch(Option<Span>),
    CatchPattern {
        start: usize,
        nodes_end: usize,
    },
    Finally,
    EndTry,
    Function {
        block: bool,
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

pub(super) use super::identifier::prefix as identifier_prefix;

impl Parser<'_> {
    pub(super) fn identifier(&mut self, literal: bool) -> Result<Form, Error> {
        self.identifier_context(literal, self.await_reserved)
    }
    pub(super) fn identifier_context(
        &mut self,
        literal: bool,
        await_reserved: bool,
    ) -> Result<Form, Error> {
        let raw = identifier_prefix(&self.s[self.pos..]).ok_or_else(|| self.primary_error())?;
        self.consume_identifier(raw, literal, await_reserved)
    }
    pub(super) fn consume_identifier(
        &mut self,
        raw: &str,
        literal: bool,
        await_reserved: bool,
    ) -> Result<Form, Error> {
        let width = raw.len();
        if width == 1 {
            self.pos += 1;
            return Ok(Form::Name);
        }
        let name = identifier_value(raw)?;
        let escaped = name.len() != width;
        match name.as_ref() {
            "true" | "false" | "null" if literal && !escaped => {
                self.pos += width;
                return Ok(Form::Literal);
            }
            "true" | "false" | "null" | "break" | "case" | "catch" | "class" | "const"
            | "continue" | "debugger" | "default" | "delete" | "do" | "else" | "enum"
            | "export" | "extends" | "finally" | "for" | "function" | "if" | "import" | "in"
            | "instanceof" | "new" | "return" | "super" | "switch" | "this" | "throw" | "try"
            | "typeof" | "var" | "void" | "while" | "with" => {
                return Err(self.error(
                    if escaped
                        || !literal
                        || matches!(
                            name.as_ref(),
                            "case"
                                | "catch"
                                | "debugger"
                                | "default"
                                | "finally"
                                | "in"
                                | "instanceof"
                        )
                    {
                        ErrorKind::InvalidBinding
                    } else {
                        ErrorKind::Expected
                    },
                ));
            }
            "yield" if self.yield_reserved => return Err(self.error(ErrorKind::InvalidBinding)),
            "await" if await_reserved || self.module => {
                return Err(self.error(ErrorKind::InvalidBinding));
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
        self.pos += width;
        Ok(Form::Name)
    }
    pub(super) fn assignment(&mut self) -> bool {
        !self.tail().starts_with("==") && !self.tail().starts_with("=>") && self.take("=")
    }

    fn declaration(
        &mut self,
        list_item: bool,
        keyword: Option<&str>,
    ) -> Result<Option<Kind>, Error> {
        let kind = match keyword {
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
                    && (identifier_prefix(self.tail()).is_some() || self.tail().starts_with('{'))))
        {
            // A bare non-strict let can be an expression. In a single-statement
            // position a newline may terminate it before the next identifier.
            (self.pos, self.newline_at) = before;
            return Ok(None);
        }
        if kind == Kind::Let && identifier_prefix(self.tail()).is_none() {
            if self.tail().starts_with(['[', '{']) {
                return Ok(Some(kind));
            }
            if self.tail().starts_with('\\') {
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
        let list = out.len();
        loop {
            self.skip()?;
            if self.tail().starts_with(['[', '{']) {
                let start = out.len();
                self.binding_pattern(pattern::Mode::Declaration(kind), out, 0)?;
                self.skip()?;
                if !self.assignment() {
                    if !allow_in
                        && list == start
                        && matches!(identifier_prefix(self.tail()), Some("in" | "of"))
                    {
                        return Ok(());
                    }
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                let source = self.relation_expr(0, 0, allow_in)?;
                add(out, Statement::Unpack { start, source }, self)?;
                if !self.take(",") {
                    return Ok(());
                }
                continue;
            }
            if self.tail().starts_with("++") || self.tail().starts_with("--") {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let name = self.binding_name(Some(kind))?;
            self.skip()?;
            let init = if self.assignment() {
                Some(self.relation_expr(0, 0, allow_in)?)
            } else if (!allow_in || self.newline_at != Some(self.pos))
                && (operators::infix(self.tail(), allow_in).is_some()
                    || self.tail().starts_with("++")
                    || self.tail().starts_with("--"))
            {
                return Err(self.error(ErrorKind::InvalidBinding));
            } else if kind == Kind::Const
                && (allow_in || !matches!(identifier_prefix(self.tail()), Some("in" | "of")))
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
    parse_eval_script(s, false)
}
/// Inherited strictness does not insert a directive or shift source offsets.
pub fn parse_eval_script(s: &str, strict: bool) -> Result<Script, Error> {
    parse_scoped_eval(
        s,
        EvalContext {
            strict,
            ..EvalContext::default()
        },
    )
}
#[derive(Default, Clone, Copy)]
pub struct EvalContext {
    pub strict: bool,
    pub new_target: bool,
    pub super_property: bool,
    pub super_call: bool,
    pub field: bool,
}
pub fn parse_scoped_eval(s: &str, context: EvalContext) -> Result<Script, Error> {
    parse_lexical_eval(s, context, core::iter::empty())
}
pub fn parse_lexical_eval<'a>(
    s: &str,
    context: EvalContext,
    names: impl Iterator<Item = &'a str>,
) -> Result<Script, Error> {
    parse_bounded(s, context, names, MAX_BYTES)
}

/// Set the byte budget for one script. The absolute ceiling is 256 KiB.
/// Nesting, syntax node and binding limits remain unchanged.
pub fn parse_script_with_limit(s: &str, limit: usize) -> Result<Script, Error> {
    parse_bounded(s, EvalContext::default(), core::iter::empty(), limit)
}
fn parse_bounded<'a>(
    s: &str,
    context: EvalContext,
    names: impl Iterator<Item = &'a str>,
    limit: usize,
) -> Result<Script, Error> {
    let mut p = Parser::bounded(s, limit)?;
    p.strict = context.strict;
    p.new_target = context.new_target;
    p.super_property = context.super_property;
    p.super_call = context.super_call;
    let statements = body(&mut p)?;
    if context.field
        && let Some(at) = crate::classes::invalid_field_arguments(s, &p.nodes, &p.functions)
    {
        return Err(Error {
            at,
            kind: ErrorKind::InvalidBinding,
        });
    }
    p.check_private_with(names)?;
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
        let mut resources = Vec::new();
        loop {
            self.skip()?;
            if self.pos == self.s.len() {
                return if body && self.level == 0 {
                    self.release_resources(out, resources)
                } else {
                    Err(self.error(ErrorKind::Expected))
                };
            }
            if self.take("}") {
                return if !body || self.level != 0 {
                    self.release_resources(out, resources)
                } else {
                    Err(self.error(ErrorKind::Expected))
                };
            }
            let start = self.pos;
            if body
                && (identifier_prefix(self.tail()) == Some("function")
                    || self.async_function_ahead()?)
            {
                let n = self.function(start as u32, 0, FunctionKind::Declaration)?;
                let Form::Function(index) = self.nodes[n].form else {
                    unreachable!()
                };
                let name = self.functions[index].name.expect("declaration");
                add(
                    out,
                    Statement::Function {
                        name,
                        index,
                        block: false,
                    },
                    self,
                )?;
                prologue = false;
                continue;
            }
            if self.resources(out, &mut resources, !body || self.level != 0, false)? {
                prologue = false;
                continue;
            }
            let expr = self.statement_at(out, true, Some(!body))?;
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
                    if let Some(at) = self.legacy_escape {
                        return Err(Error {
                            at,
                            kind: ErrorKind::InvalidToken,
                        });
                    }
                    self.strict = true;
                    self.own_strict = true;
                }
            }
        }
    }
    // Recognize a contextual declaration only when a BindingIdentifier
    // follows without a line terminator. Calls and assignments remain ordinary.
    fn resources(
        &mut self,
        out: &mut Vec<Statement>,
        pending: &mut Vec<(usize, bool)>,
        allowed: bool,
        header: bool,
    ) -> Result<bool, Error> {
        let asynchronous = match identifier_prefix(self.tail()) {
            Some("using") => false,
            Some("await") => true,
            _ => return Ok(false),
        };
        let saved = (self.pos, self.newline_at, self.trailing);
        if asynchronous {
            self.pos += 5;
            self.skip()?;
            if self.newline_at == Some(self.pos) || identifier_prefix(self.tail()) != Some("using")
            {
                (self.pos, self.newline_at, self.trailing) = saved;
                return Ok(false);
            }
        }
        self.pos += 5;
        self.skip()?;
        if self.newline_at != Some(self.pos)
            && (self.tail().starts_with('{') || self.tail().starts_with("[]"))
        {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        if self.newline_at == Some(self.pos)
            || matches!(
                identifier_prefix(self.tail()),
                None | Some("in" | "instanceof")
            )
        {
            (self.pos, self.newline_at, self.trailing) = saved;
            return Ok(false);
        }
        if !allowed || (asynchronous && !self.async_body) {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        loop {
            let name = self.binding_name(Some(Kind::Const))?;
            self.skip()?;
            if !self.assignment() {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let init = self.relation_expr(0, 0, !header)?;
            pending
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            pending.push((out.len(), asynchronous));
            add(out, Statement::Resource(asynchronous, false), self)?;
            add(
                out,
                Statement::Declare {
                    kind: Kind::Const,
                    name,
                    init: Some(init),
                },
                self,
            )?;
            add(
                out,
                Statement::Try {
                    handler: false,
                    cleanup: true,
                },
                self,
            )?;
            if !self.take(",") {
                break;
            }
            self.skip()?;
            if matches!(
                identifier_prefix(self.tail()),
                None | Some("in" | "instanceof")
            ) {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
        }
        if header {
            if !self.tail().starts_with(';') {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            return Ok(true);
        }
        if !self.take(";")
            && !self.tail().is_empty()
            && !self.tail().starts_with('}')
            && self.newline_at != Some(self.pos)
        {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        Ok(true)
    }
    fn release_resources(
        &self,
        out: &mut Vec<Statement>,
        pending: Vec<(usize, bool)>,
    ) -> Result<(), Error> {
        let shared = pending.len() > 1 && pending.iter().any(|&(_, a)| a);
        if shared {
            let (index, asynchronous) = pending[0];
            out[index] = Statement::Resource(asynchronous, true);
        }
        for (offset, (_, asynchronous)) in pending.into_iter().enumerate().rev() {
            add(out, Statement::Finally, self)?;
            add(
                out,
                Statement::Release(asynchronous, shared.then_some(offset)),
                self,
            )?;
            add(out, Statement::EndTry, self)?;
        }
        Ok(())
    }
    fn expect_token(&mut self, t: &str) -> Result<(), Error> {
        self.skip()?;
        if self.take(t) {
            Ok(())
        } else if matches!(t, "(" | ";" | "{" | ":") || (t == ")" && self.tail().starts_with(';')) {
            // Control headers require an opening parenthesis. Classic for
            // separators never participate in automatic semicolon insertion.
            Err(self.error(ErrorKind::InvalidToken))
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
        asynchronous: bool,
        target: EnumerationTarget,
    ) -> Result<(), Error> {
        self.enumerate_resources(out, asynchronous, target, None)
    }
    fn enumerate_resources(
        &mut self,
        out: &mut Vec<Statement>,
        asynchronous: bool,
        target: EnumerationTarget,
        resource: Option<bool>,
    ) -> Result<(), Error> {
        let values = identifier_prefix(self.tail()) == Some("of");
        if asynchronous && !values {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        self.enumerates |= !values;
        self.pos += 2;
        let source = if values {
            let source = self.relation_expr(0, 0, true)?;
            self.skip()?;
            if self.tail().starts_with(',') {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            source
        } else {
            self.sequence(0, true)?
        };
        self.expect_token(")")?;
        add(
            out,
            Statement::Enumerate {
                values,
                asynchronous,
                target,
                source,
            },
            self,
        )?;
        if let Some(a) = resource {
            add(out, Statement::Resource(a, false), self)?;
            add(
                out,
                Statement::Try {
                    handler: false,
                    cleanup: true,
                },
                self,
            )?;
        }
        self.statement(out, false)?;
        if let Some(a) = resource {
            add(out, Statement::Finally, self)?;
            add(out, Statement::Release(a, None), self)?;
            add(out, Statement::EndTry, self)?;
        }
        add(
            out,
            Statement::EndEnumeration {
                values,
                asynchronous,
            },
            self,
        )?;
        if matches!(
            target,
            EnumerationTarget::Binding(Kind::Let | Kind::Const, _)
                | EnumerationTarget::Pattern(Kind::Let | Kind::Const, _)
        ) {
            add(out, Statement::Exit, self)?;
        }
        Ok(())
    }

    // An initializer permits a resource named of in a classic loop. Only
    // "await using of of" can declare a resource named of here.
    fn resource_head(&mut self) -> Result<Option<bool>, Error> {
        let asynchronous = match identifier_prefix(self.tail()) {
            Some("await") if self.async_body => true,
            Some("using") => false,
            _ => return Ok(None),
        };
        let saved = (self.pos, self.newline_at, self.trailing);
        let result = self.resource_prefix(asynchronous);
        (self.pos, self.newline_at, self.trailing) = saved;
        result
    }

    fn resource_prefix(&mut self, asynchronous: bool) -> Result<Option<bool>, Error> {
        if asynchronous {
            self.pos += 5;
            self.skip()?;
            if self.newline_at == Some(self.pos) || identifier_prefix(self.tail()) != Some("using")
            {
                return Ok(None);
            }
        }
        self.pos += 5;
        self.skip()?;
        if self.newline_at == Some(self.pos) {
            return Ok(None);
        }
        let Some(binding) = identifier_prefix(&self.s[self.pos..]) else {
            return Ok(None);
        };
        if matches!(binding, "in" | "instanceof") {
            return Ok(None);
        }
        self.pos += binding.len();
        self.skip()?;
        if !asynchronous && binding == "of" {
            return Ok((self.tail().starts_with('=')
                && !self.tail().starts_with("==")
                && !self.tail().starts_with("=>"))
            .then_some(false));
        }
        if identifier_prefix(self.tail()) == Some("of") {
            return Ok(Some(true));
        }
        if self.tail().starts_with('=') {
            return Ok(Some(false));
        }
        if binding != "of" && identifier_prefix(self.tail()) == Some("in") {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        Ok(None)
    }

    fn iteration(&mut self, out: &mut Vec<Statement>, keyword: &str) -> Result<(), Error> {
        self.pos += keyword.len();
        let mut pending = Vec::new();
        let mut scope = false;
        let mut per_iteration = false;
        let mut step = None;
        let test = match keyword {
            "for" => {
                self.skip()?;
                let asynchronous =
                    self.async_body && identifier_prefix(self.tail()) == Some("await");
                if asynchronous {
                    self.pos += 5;
                }
                self.expect_token("(")?;
                self.skip()?;
                if let Some(each) = self.resource_head()? {
                    scope = true;
                    add(out, Statement::Enter, self)?;
                    if each {
                        let awaited = identifier_prefix(self.tail()) == Some("await");
                        if awaited {
                            self.pos += 5;
                            self.skip()?;
                        }
                        self.pos += 5;
                        self.skip()?;
                        let name = self.binding_name(Some(Kind::Const))?;
                        self.skip()?;
                        add(
                            out,
                            Statement::Declare {
                                kind: Kind::Const,
                                name,
                                init: None,
                            },
                            self,
                        )?;
                        return self.enumerate_resources(
                            out,
                            asynchronous,
                            EnumerationTarget::Binding(Kind::Const, name),
                            Some(awaited),
                        );
                    }
                    self.resources(out, &mut pending, true, true)?;
                } else if let Some(kind) =
                    self.declaration(true, identifier_prefix(&self.s[self.pos..]))?
                {
                    scope = kind != Kind::Var;
                    per_iteration = kind == Kind::Let;
                    if scope {
                        add(out, Statement::Enter, self)?
                    }
                    let start = out.len();
                    self.bindings(kind, out, false)?;
                    self.skip()?;
                    if matches!(identifier_prefix(self.tail()), Some("in" | "of")) {
                        if matches!(out.last(), Some(Statement::Pattern(Pattern::End))) {
                            return self.enumeration(
                                out,
                                asynchronous,
                                EnumerationTarget::Pattern(kind, start),
                            );
                        }
                        let [Statement::Declare { name, init, .. }] = out[start..] else {
                            return Err(self.error(ErrorKind::InvalidBinding));
                        };
                        if init.is_some()
                            && (kind != Kind::Var
                                || self.strict
                                || identifier_prefix(self.tail()) != Some("in"))
                        {
                            return Err(self.error(ErrorKind::InvalidBinding));
                        }
                        return self.enumeration(
                            out,
                            asynchronous,
                            EnumerationTarget::Binding(kind, name),
                        );
                    }
                } else if !self.tail().starts_with(';') {
                    let first = self.pos;
                    if self.tail().starts_with(['[', '{']) && self.pattern_ahead(true)? {
                        let start = self.assignment_pattern(0)?;
                        let end = self.nodes.len();
                        self.skip()?;
                        return self.enumeration(
                            out,
                            asynchronous,
                            EnumerationTarget::Assignment { start, end },
                        );
                    }
                    let init = self.sequence(0, false)?;
                    self.skip()?;
                    if matches!(identifier_prefix(self.tail()), Some("in" | "of")) {
                        let place = self.nodes[init];
                        if identifier_prefix(self.tail()) == Some("of") {
                            // The lookahead concerns the leading tokens. A
                            // parenthesized name has the same node but is legal.
                            if identifier_prefix(&self.s[first..]) == Some("let") {
                                return Err(self.error(ErrorKind::InvalidBinding));
                            }
                            if !asynchronous
                                && first == place.span.start as usize
                                && place.span.in_text(self.s) == Some("async")
                            {
                                // An async arrow can start a classic initializer.
                                if self.newline_at != Some(self.pos)
                                    && self.arrow_head(identifier_prefix(&self.s[self.pos..]))?
                                {
                                    return Err(self.error(ErrorKind::Expected));
                                }
                                return Err(self.error(ErrorKind::InvalidBinding));
                            }
                        }
                        self.check_place(init, false)?;
                        return self.enumeration(out, asynchronous, EnumerationTarget::Place(init));
                    }
                    add(out, Statement::Expression(init), self)?;
                }
                if asynchronous {
                    return Err(self.error(ErrorKind::InvalidToken));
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
                return Err(self.error(ErrorKind::InvalidToken));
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
        self.release_resources(out, pending)?;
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
                _ => return Err(self.error(ErrorKind::InvalidToken)),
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
            add(out, Statement::Catch, self)?;
            if !self.take("(") {
                self.block(out, Some(None))?;
            } else {
                self.skip()?;
                if self.tail().starts_with(['[', '{']) {
                    // Initializers see the parameter environment but cannot
                    // see lexical declarations in the catch body.
                    add(out, Statement::Enter, self)?;
                    let start = out.len();
                    self.binding_pattern(pattern::Mode::Parameter, out, 0)?;
                    self.expect_token(")")?;
                    add(
                        out,
                        Statement::CatchPattern {
                            start,
                            nodes_end: self.nodes.len(),
                        },
                        self,
                    )?;
                    self.block(out, None)?;
                    add(out, Statement::Exit, self)?;
                } else {
                    if identifier_prefix(self.tail()).is_none() {
                        return Err(self.error(ErrorKind::InvalidBinding));
                    }
                    let name = self.binding_name(None)?;
                    self.expect_token(")")?;
                    self.block(out, Some(Some(name)))?;
                }
            }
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
    fn label_target(&self, raw: &str) -> Result<Option<usize>, Error> {
        let name = identifier_value(raw)?;
        for (i, (span, _)) in self.labels.iter().enumerate().rev() {
            if identifier_value(span.in_text(self.s).unwrap())? == name {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    fn statement(
        &mut self,
        out: &mut Vec<Statement>,
        list_item: bool,
    ) -> Result<Option<usize>, Error> {
        self.statement_at(out, list_item, list_item.then_some(true))
    }

    // Labels in statement lists inherit the enclosing declaration scope.
    // A label in a single-statement position cannot introduce a function.
    fn statement_at(
        &mut self,
        out: &mut Vec<Statement>,
        list_item: bool,
        label_block: Option<bool>,
    ) -> Result<Option<usize>, Error> {
        self.skip()?;
        if self.take(";") {
            return Ok(None);
        }
        let keyword = identifier_prefix(&self.s[self.pos..]);
        if keyword == Some("else")
            || self.tail().starts_with('*')
            || (!list_item && self.tail().is_empty())
        {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        if let Some(raw) = keyword {
            let start = self.pos;
            let rest = &self.s[start + raw.len()..];
            if rest
                .starts_with(|c: char| c == ':' || c == '/' || c.is_whitespace() || c == '\u{feff}')
            {
                let before = (self.pos, self.newline_at, self.trailing);
                self.pos += raw.len();
                self.skip()?;
                let label = self.take(":");
                let after = self.pos;
                (self.pos, self.newline_at, self.trailing) = before;
                if label {
                    self.identifier_context(true, self.await_reserved)
                        .map_err(|e| {
                            if e.kind == ErrorKind::Expected {
                                self.error(ErrorKind::InvalidBinding)
                            } else {
                                e
                            }
                        })?;
                    if matches!(raw, "true" | "false" | "null") || self.label_target(raw)?.is_some()
                    {
                        return Err(self.error(ErrorKind::InvalidBinding));
                    }
                    if self.nesting >= MAX_DEPTH {
                        return Err(self.error(ErrorKind::Limit));
                    }
                    self.pos = after;
                    self.skip()?;
                    if self.module && identifier_prefix(self.tail()) == Some("import") {
                        let saved = (self.pos, self.newline_at, self.trailing);
                        self.pos += 6;
                        self.skip()?;
                        if !self.tail().starts_with(['(', '.']) {
                            return Err(self.error(ErrorKind::InvalidToken));
                        }
                        (self.pos, self.newline_at, self.trailing) = saved;
                    }
                    add(out, Statement::Label, self)?;
                    self.labels
                        .try_reserve(1)
                        .map_err(|_| self.error(ErrorKind::Allocation))?;
                    self.nesting += 1;
                    self.labels.push((
                        Span {
                            start: start as u32,
                            end: (start + raw.len()) as u32,
                        },
                        false,
                    ));
                    self.statement_at(out, false, label_block)?;
                    self.nesting -= 1;
                    self.labels.pop();
                    add(out, Statement::EndLabel, self)?;
                    return Ok(None);
                }
            }
        }
        if keyword == Some("debugger") {
            // Without an attached debugger the statement completes empty.
            // It has no expression that could continue across a newline.
            self.pos += "debugger".len();
            self.skip()?;
            if self.take(";")
                || self.tail().is_empty()
                || self.tail().starts_with('}')
                || self.newline_at == Some(self.pos)
            {
                return Ok(None);
            }
            return Err(self.error(ErrorKind::InvalidToken));
        }
        if matches!(keyword, Some("using" | "await")) {
            self.resources(out, &mut Vec::new(), false, false)?;
        }
        // Annex B HTML comments cannot start module statements. Inside
        // expressions these characters may instead be ordinary operators.
        if self.module
            && (self.tail().starts_with("<!--")
                || self.tail().starts_with("-->")
                || self.tail().starts_with('?'))
        {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        // The module item parser consumes export declarations before
        // entering statement grammar. A nested list cannot contain one.
        if keyword == Some("export") || (self.level == 0 && keyword == Some("return")) {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        if self.strict && keyword == Some("with") {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        if self.tail().starts_with('{')
            || matches!(
                keyword,
                Some("with" | "if" | "try" | "switch" | "for" | "do" | "while")
            )
        {
            if self.nesting >= MAX_DEPTH {
                return Err(self.error(ErrorKind::Limit));
            }
            self.nesting += 1;
            match keyword {
                Some("with") => {
                    self.pos += 4;
                    self.expect_token("(")?;
                    let object = self.sequence(0, true)?;
                    self.expect_token(")")?;
                    self.enumerates = true;
                    add(out, Statement::With(object), self)?;
                    add(out, Statement::Enter, self)?;
                    self.statement(out, false)?;
                    add(out, Statement::Exit, self)?;
                    add(out, Statement::EndWith, self)?;
                }
                Some("if") => self.conditional_statement(out)?,
                Some("try") => self.protected_statement(out)?,
                Some("switch") => self.selection(out)?,
                Some(kind @ ("for" | "do" | "while")) => {
                    for label in self.labels.iter_mut().rev().take(
                        out.iter()
                            .rev()
                            .take_while(|s| matches!(s, Statement::Label))
                            .count(),
                    ) {
                        label.1 = true;
                    }
                    self.iteration(out, kind)?;
                }
                _ => self.block(out, None)?,
            }
            self.nesting -= 1;
            return Ok(None);
        }
        if keyword == Some("class") {
            if !list_item {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let init = self.class(self.pos as u32, 0, true)?;
            let Form::Class {
                name: Some(name), ..
            } = self.nodes[init].form
            else {
                unreachable!()
            };
            add(
                out,
                Statement::Declare {
                    kind: Kind::Let,
                    name,
                    init: Some(init),
                },
                self,
            )?;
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
            if let Some(raw) =
                identifier_prefix(self.tail()).filter(|_| self.newline_at != Some(self.pos))
            {
                let target = self
                    .label_target(raw)?
                    .ok_or_else(|| self.error(ErrorKind::InvalidBinding))?;
                if kind == "continue" && !self.labels[target].1 {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                self.pos += raw.len();
                self.skip()?;
                add(
                    out,
                    Statement::LabelJump {
                        target: target as u16,
                        advance: kind == "continue",
                    },
                    self,
                )?;
            } else {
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
            }
            if self.newline_at != Some(self.pos) && self.tail().starts_with('=') {
                return Err(self.error(ErrorKind::InvalidToken));
            }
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
        } else if let Some(kind) = self.declaration(list_item, keyword)? {
            if !list_item && kind != Kind::Var {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.bindings(kind, out, true)?;
        } else {
            if keyword == Some("function") || self.async_function_ahead()? {
                let conditional =
                    !list_item && matches!(out.last(), Some(Statement::If(_) | Statement::Else));
                if !list_item {
                    if self.strict
                        || keyword == Some("async")
                        || (!conditional && label_block.is_none())
                    {
                        return Err(self.error(ErrorKind::InvalidBinding));
                    }
                    let mark = (self.pos, self.newline_at, self.trailing);
                    self.pos += "function".len();
                    self.skip()?;
                    if self.tail().starts_with('*') {
                        return Err(self.error(ErrorKind::InvalidBinding));
                    }
                    (self.pos, self.newline_at, self.trailing) = mark;
                    if conditional {
                        add(out, Statement::Enter, self)?;
                    }
                }
                let n = self.function(self.pos as u32, 0, FunctionKind::Declaration)?;
                let Form::Function(index) = self.nodes[n].form else {
                    unreachable!()
                };
                let name = self.functions[index].name.expect("declaration");
                add(
                    out,
                    Statement::Function {
                        name,
                        index,
                        block: list_item || conditional || label_block == Some(true),
                    },
                    self,
                )?;
                if conditional {
                    add(out, Statement::Exit, self)?;
                }
                return Ok(None);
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
        if matches!(identifier_prefix(self.tail()), Some("else" | "function"))
            || self.tail().starts_with(['\'', '"'])
            || self.tail().starts_with(|c: char| c.is_ascii_digit())
        {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        // ASI was ruled out above. Adjacent identifiers cannot form a
        // single expression and a block-bodied arrow cannot be assigned to.
        if let Some(index) = expression {
            match self.nodes[index].form {
                Form::Name | Form::This if identifier_prefix(self.tail()).is_some() => {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                Form::Function(_) if self.tail().starts_with('=') => {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                _ => {}
            }
        }
        Err(self.error(ErrorKind::Trailing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn async_prefix_and_single_statement_declarations() {
        for src in [
            "'use strict'; if(x) function f(){}",
            "'use strict'; if(x); else function f(){}",
            "'use strict'; a:b:function f(){}",
            "while(x) label:function f(){}",
            "with(x) label:function f(){}",
            "if(x) async function f(){}",
            "if(x);else function /* gap */ *f(){}",
            "label: async function* f(){}",
            "label: function* f(){}",
            "if (x) a: b: function f() {}",
            "if (x); else a: function f() {}",
            "f(1,,2)",
            "new C(,x)",
            "async\n(x)=>x",
            "async /*\n*/ (x)=>x",
            r"\u0061sync () => {}",
            r"void \u0061sync function f(){}",
            "let f = ...x => x",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidToken | ErrorKind::InvalidBinding,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            "async\n(x)",
            "async\nfunction f(){}",
            r"let \u0061sync = x=>x; \u0061sync(1)",
            r"\u0061sync => 1",
            "if(x){ async function* f(){} }",
            "let f = async (...x) => x",
            "f(1,)",
            "new C(...args,)",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }

    #[test]
    fn debugger_terminates_without_an_expression() {
        for src in [
            "debugger",
            "if (true) debugger; else debugger;",
            "debugger\n(1)",
            "function f(){debugger}",
            "obj.debugger",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
        for src in [
            "(debugger)",
            "debugger()",
            "debugger 1",
            "function f.a(){}",
            "function f,g(){}",
            "function f(){&1}",
            "let s='' ''",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidToken | ErrorKind::InvalidBinding,
                        ..
                    })
                ),
                "{src}"
            );
        }
    }
    #[test]
    fn invalid_primary_and_statement_boundaries() {
        for src in [
            "switch(x){case:break;}",
            "this value",
            ";-->",
            "({x=1})",
            "//\n.source",
            "/a//.source",
            "a.'key'",
            "a?.'key'",
            "???",
            "try",
            "try{} catch('x'){}",
            "try{} finally(x){}",
            "switch(x);",
            "switch(x){x;}",
            "case = 1",
            "finally = 1",
            "break = 1",
            "continue = 1",
            "in = 1",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidToken | ErrorKind::InvalidBinding,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            ".25",
            "x ? .25 : .5",
            "/a/ / .5",
            "a.default",
            "let x; ({x=1}={})",
            "(({x=1})=>x)({})",
            "this instanceof Object",
            "x?.1:.2",
            "a?.catch",
            "try{} catch({x}){}",
            "try{} catch{}",
            "switch(x){case .1:break;default:;}",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }

    #[test]
    fn loop_headers_require_explicit_separators_and_bodies() {
        for src in [
            "for(a;b){}",
            "for(a\nb;c){}",
            "for(a;b;c;){}",
            "do {};while(false)",
            "if(a)else x",
            "if(a)x else y",
            "{1 2}",
            "for(x of a) function f(){}",
            "for(x in a) l:function f(){}",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidToken | ErrorKind::InvalidBinding,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            "for(;;);",
            "if(a)x\nelse y",
            "for(x of a){function f(){}}",
            "{1\n2}",
            "do{}while(false) x",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }
    #[test]
    fn expression_boundaries_and_automatic_semicolons() {
        for src in [
            "function(){}",
            "async function*(){}",
            "()=>{} = x",
            "{}=x",
            "yield x=1",
            "(yield x)=1",
            "x\n++;",
            "x\r--;",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidBinding | ErrorKind::InvalidToken,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            "(function(){})",
            "let g=async function*(){}",
            "yield\nx=1",
            "(yield in x)",
            "x\n++y",
            "function* f(){yield x=1}",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }
    #[test]
    fn assignment_target_types() {
        assert!(parse_script("var x\n++y;for(var k in obj){}").is_ok());
        for src in [
            "(x+y)=1",
            "(x,y)++",
            "++(x?y:z)",
            "(x=y)=2",
            "new F()=1",
            "f()``=1",
            "f() ||= 1",
            "import('x')=0",
            "'use strict';(f())++",
            "'use strict';for(f() of a);",
            "for(x+y in a);",
            "for([{get x(){}}] of a);",
            "var x += 1;",
            "var --x;",
            "var x++;",
            "var x in obj;",
            "var x && 1;",
            "let x ??= 1;",
            "({default}=o);",
            "({extends}=o);",
            "for({[x](){}} of a);",
            "for({'x'} in a);",
            "for({1} of a);",
            "for({...x, y} in a);",
            "for({x:{m(){}}} in a);",
            "for([...{set x(v){}}] of a);",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidBinding,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            "(x)=1",
            "(obj.x)++",
            "[x]=a",
            "({x}=a)",
            "f()+=1",
            "(f())++",
            "for(f() of a);",
            "'use strict';f().x=1",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }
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
