//! Each body uses an independent postorder index space. Source spans are
//! still absolute offsets in the compilation unit.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionKind {
    Declaration,
    Expression,
    Method,
    Arrow,
}
#[derive(Debug)]
pub struct Function {
    pub name: Option<Span>,
    pub kind: FunctionKind,
    pub parameters: Vec<Span>,
    pub rest: bool,
    pub defaults: Vec<Option<usize>>,
    pub body: Script,
}

impl Parser<'_> {
    /// Probe only the simple binding list. No syntax nodes are emitted.
    pub(super) fn arrow_head(&mut self) -> Result<bool, Error> {
        let old = (self.pos, self.newline_at);
        let found = self.probe_arrow()?;
        (self.pos, self.newline_at) = old;
        Ok(found)
    }
    fn probe_arrow(&mut self) -> Result<bool, Error> {
        let list = self.take("(");
        loop {
            self.skip()?;
            if list && self.take(")") {
                break;
            }
            if list && self.take("...") {
                self.skip()?;
            }
            let Some(id) = script::identifier_prefix(self.tail()) else {
                return Ok(false);
            };
            self.pos += id.len();
            if !list {
                break;
            }
            self.skip()?;
            if self.take(")") {
                break;
            }
            if !self.take(",") {
                return Ok(false);
            }
        }
        self.skip()?;
        Ok(self.newline_at != Some(self.pos) && self.tail().starts_with("=>"))
    }
    fn parameter(&mut self) -> Result<Span, Error> {
        let start = self.pos as u32;
        self.identifier(false)?;
        Ok(Span {
            start,
            end: self.pos as u32,
        })
    }
    pub(super) fn function(
        &mut self,
        start: u32,
        depth: u16,
        kind: FunctionKind,
    ) -> Result<usize, Error> {
        self.function_context(start, depth, kind, true)
    }
    pub(super) fn function_context(
        &mut self,
        start: u32,
        depth: u16,
        kind: FunctionKind,
        allow_in: bool,
    ) -> Result<usize, Error> {
        if self.nesting + depth + 1 >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        let mut name = None;
        if matches!(kind, FunctionKind::Declaration | FunctionKind::Expression) {
            self.pos += "function".len();
            self.skip()?;
            if kind == FunctionKind::Declaration || !self.tail().starts_with('(') {
                name = Some(self.parameter()?);
                self.skip()?;
            }
        }
        let arrow = kind == FunctionKind::Arrow;
        let list = self.take("(");
        if !list && !arrow {
            return Err(self.error(ErrorKind::Expected));
        }
        let mut child = Parser::new(self.s)?;
        child.level = self.level + 1;
        child.nesting = self.nesting + depth + 1;
        child.pos = self.pos;
        child.strict = self.strict;
        let mut defaults = Vec::new();
        let mut parameters = Vec::new();
        let mut rest = false;
        loop {
            self.skip()?;
            if list && self.take(")") {
                break;
            }
            if parameters.len() >= 254 {
                return Err(self.error(ErrorKind::Limit));
            }
            parameters
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            rest = list && self.take("...");
            if rest {
                self.skip()?;
            }
            parameters.push(self.parameter()?);
            self.skip()?;
            defaults
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            if rest {
                if !self.take(")") {
                    return Err(self.error(ErrorKind::Expected));
                }
                defaults.push(None);
                break;
            }
            if list && self.assignment() {
                child.pos = self.pos;
                let expr = child.expr(0, 0)?;
                self.pos = child.pos;
                self.newline_at = child.newline_at;
                defaults.push(Some(expr));
            } else {
                defaults.push(None);
            }
            if !list || self.take(")") {
                break;
            }
            if !self.take(",") {
                return Err(self.error(ErrorKind::Expected));
            }
        }
        self.skip()?;
        if arrow {
            if self.newline_at == Some(self.pos) || !self.take("=>") {
                return Err(self.error(ErrorKind::Expected));
            }
            self.skip()?;
        }
        let block = self.take("{");
        if !block && !arrow {
            return Err(self.error(ErrorKind::Expected));
        }
        child.pos = self.pos;
        let statements = if block {
            script::body(&mut child)?
        } else {
            let mut out = Vec::new();
            out.try_reserve_exact(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            out.push(Statement::Return(Some(
                child.relation_expr(0, 0, allow_in)?,
            )));
            out
        };
        let complex = rest || defaults.iter().any(Option::is_some);
        if complex && child.own_strict {
            return Err(Error {
                at: start,
                kind: ErrorKind::InvalidBinding,
            });
        }
        for (i, p) in parameters.iter().enumerate() {
            if (complex
                || child.strict
                || matches!(kind, FunctionKind::Method | FunctionKind::Arrow))
                && parameters[..i]
                    .iter()
                    .any(|q| q.in_text(self.s) == p.in_text(self.s))
            {
                return Err(Error {
                    at: p.start,
                    kind: ErrorKind::InvalidBinding,
                });
            }
        }
        if child.strict {
            for id in parameters.iter().chain(name.iter()) {
                if matches!(
                    id.in_text(self.s),
                    Some(
                        "eval"
                            | "arguments"
                            | "implements"
                            | "interface"
                            | "let"
                            | "package"
                            | "private"
                            | "protected"
                            | "public"
                            | "static"
                            | "yield"
                    )
                ) {
                    return Err(Error {
                        at: id.start,
                        kind: ErrorKind::InvalidBinding,
                    });
                }
            }
        }
        self.pos = child.pos;
        self.newline_at = child.newline_at;
        let index = self.functions.len();
        self.functions
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        self.enumerates |= child.enumerates;
        self.functions.push(Function {
            parameters,
            rest,
            defaults,
            name,
            kind,
            body: Script {
                enumerates: child.enumerates,
                statements,
                nodes: child.nodes,
                functions: child.functions,
                strict: child.strict,
            },
        });
        self.push(start, Form::Function(index))
    }
}
