//! Each body uses an independent postorder index space. Source spans are
//! still absolute offsets in the compilation unit.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionKind {
    Declaration,
    Expression,
    Method,
    ClassConstructor,
    DerivedConstructor,
    DefaultDerived,
    Arrow,
}
impl FunctionKind {
    pub fn derived(self) -> bool {
        matches!(self, Self::DerivedConstructor | Self::DefaultDerived)
    }
    pub fn constructor(self) -> bool {
        self == Self::ClassConstructor || self.derived()
    }
}

#[derive(Debug)]
pub struct ParameterPattern {
    /// ContainsExpression includes computed keys and nested initializers.
    pub expressions: bool,
    pub position: usize,
    pub bindings_end: usize,
    pub span: Span,
    pub steps: Vec<Statement>,
}

#[derive(Debug)]
pub struct Function {
    /// Full grammar production, independent of inferred names and lowered nodes.
    pub source: Option<Span>,
    pub name: Option<Span>,
    pub kind: FunctionKind,
    pub generator: bool,
    pub asynchronous: bool,
    /// Binding order is independent of the number of arguments.
    pub bindings: Vec<Span>,
    pub patterns: Vec<ParameterPattern>,
    pub parameter_nodes: usize,
    pub rest: bool,
    /// A super property here or in a lexically nested arrow.
    pub uses_home: bool,
    /// One entry per formal, including a final rest parameter.
    pub defaults: Vec<Option<usize>>,
    pub body: Script,
}

impl Function {
    pub fn has_parameter_expressions(&self) -> bool {
        self.defaults.iter().any(Option::is_some) || self.patterns.iter().any(|p| p.expressions)
    }

    pub fn arity(&self) -> usize {
        self.defaults.len()
    }
}

impl Parser<'_> {
    /// Look through the whole list before interpreting object and array
    /// literals as bindings. A grouped expression creates no parameter nodes.
    pub(super) fn arrow_head(&mut self, identifier: Option<&str>) -> Result<bool, Error> {
        if self.tail().starts_with('(') {
            return self.after_group(|p| p.newline_at != Some(p.pos) && p.tail().starts_with("=>"));
        }
        let Some(id) = identifier else {
            return Ok(false);
        };
        let old = (self.pos, self.newline_at);
        self.pos += id.len();
        self.skip()?;
        let arrow = self.newline_at != Some(self.pos) && self.tail().starts_with("=>");
        (self.pos, self.newline_at) = old;
        Ok(arrow)
    }

    fn parameter(&mut self, await_reserved: bool) -> Result<Span, Error> {
        let start = self.pos as u32;
        self.identifier_context(false, await_reserved)?;
        Ok(Span {
            start,
            end: self.pos as u32,
        })
    }
    // Contextual async is only a prefix without an intervening line
    // terminator. Leave calls, property names and ordinary arrows intact.
    pub(super) fn async_function_ahead(&mut self) -> Result<bool, Error> {
        if script::identifier_prefix(self.tail()) != Some("async") {
            return Ok(false);
        }
        let old = (self.pos, self.newline_at);
        self.pos += 5;
        self.skip()?;
        let found = self.newline_at != Some(self.pos)
            && script::identifier_prefix(self.tail()) == Some("function");
        (self.pos, self.newline_at) = old;
        Ok(found)
    }

    pub(super) fn function(
        &mut self,
        start: u32,
        depth: u16,
        kind: FunctionKind,
    ) -> Result<usize, Error> {
        let asynchronous = self.async_function_ahead()?;
        if asynchronous {
            self.pos += 5;
            self.skip()?;
        }
        self.function_context(start, depth, kind, true, false, asynchronous)
    }
    pub(super) fn function_context(
        &mut self,
        start: u32,
        depth: u16,
        kind: FunctionKind,
        allow_in: bool,
        mut generator: bool,
        asynchronous: bool,
    ) -> Result<usize, Error> {
        // The function parser and the child expression or statement list
        // remain on the host stack together, even for a zero-argument body.
        let nesting = self.nesting + (depth + 1).max(2);
        if nesting >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        let mut name = None;
        if matches!(kind, FunctionKind::Declaration | FunctionKind::Expression) {
            self.pos += "function".len();
            self.skip()?;
            generator = self.take("*");
            if generator {
                self.skip()?;
            }
            if kind == FunctionKind::Declaration && self.tail().starts_with('(') {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            if kind == FunctionKind::Declaration || !self.tail().starts_with('(') {
                let outer = self.yield_reserved;
                if kind == FunctionKind::Expression {
                    self.yield_reserved = generator;
                }
                name = Some(self.parameter(if kind == FunctionKind::Declaration {
                    self.await_reserved
                } else {
                    asynchronous
                })?);
                self.yield_reserved = outer;
                self.skip()?;
            }
        }
        let arrow = kind == FunctionKind::Arrow;
        let list = self.take("(");
        if !list && !arrow {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        let mut child = Parser::bounded(self.s, self.s.len())?;
        child.module = self.module;
        child.level = self.level + 1;
        child.nesting = nesting;
        child.pos = self.pos;
        child.strict = self.strict;
        child.new_target = !arrow || self.new_target;
        child.super_property =
            kind.constructor() || kind == FunctionKind::Method || (arrow && self.super_property);
        child.super_call = kind.derived() || (arrow && self.super_call);
        // A static block reserves await in an arrow head, including nested
        // binding patterns and defaults. The arrow body has its own grammar.
        child.await_reserved = asynchronous || (arrow && self.await_reserved);
        child.yield_reserved = generator || (arrow && self.yield_reserved);
        let mut defaults = Vec::new();
        let mut bindings = Vec::new();
        let mut patterns = Vec::new();
        let mut rest = false;
        loop {
            self.skip()?;
            if list && self.take(")") {
                break;
            }
            if defaults.len() >= 254 {
                return Err(self.error(ErrorKind::Limit));
            }
            rest = list && self.take("...");
            if rest {
                self.skip()?;
            }
            if list && self.tail().starts_with(['[', '{']) {
                let start = self.pos as u32;
                child.pos = self.pos;
                child.newline_at = self.newline_at;
                let (steps, expressions) = child.parameter_pattern()?;
                self.pos = child.pos;
                self.newline_at = child.newline_at;
                for step in &steps {
                    if let Statement::Declare { name, .. } = step {
                        bindings
                            .try_reserve(1)
                            .map_err(|_| self.error(ErrorKind::Allocation))?;
                        bindings.push(*name);
                    }
                }
                patterns
                    .try_reserve(1)
                    .map_err(|_| self.error(ErrorKind::Allocation))?;
                patterns.push(ParameterPattern {
                    expressions,
                    position: defaults.len(),
                    bindings_end: bindings.len(),
                    span: Span {
                        start,
                        end: self.pos as u32,
                    },
                    steps,
                });
            } else {
                bindings
                    .try_reserve(1)
                    .map_err(|_| self.error(ErrorKind::Allocation))?;
                child.pos = self.pos;
                bindings.push(child.parameter(child.await_reserved)?);
                self.pos = child.pos;
            }
            if bindings.len() > 254 {
                return Err(self.error(ErrorKind::Limit));
            }
            self.skip()?;
            defaults
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            if rest {
                if self.tail().starts_with([',', '=']) {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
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
        child.await_reserved = asynchronous;
        child.async_body = asynchronous;
        child.generator_body = generator;
        child.yield_reserved = generator;
        let parameter_nodes = child.nodes.len();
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
        let complex = rest || !patterns.is_empty() || defaults.iter().any(Option::is_some);
        if complex && child.own_strict {
            return Err(Error {
                at: start,
                kind: ErrorKind::InvalidBinding,
            });
        }
        for (i, p) in bindings.iter().enumerate() {
            if (complex
                || child.strict
                || matches!(kind, FunctionKind::Method | FunctionKind::Arrow))
                && bindings[..i].iter().any(|q| {
                    identifier::matches(
                        q.in_text(self.s).expect("parameter"),
                        p.in_text(self.s).expect("parameter"),
                    )
                })
            {
                return Err(Error {
                    at: p.start,
                    kind: ErrorKind::InvalidBinding,
                });
            }
        }
        if child.strict {
            for id in bindings.iter().chain(name.iter()) {
                if matches!(
                    Some(identifier_value(id.in_text(self.s).expect("binding"))?.as_ref()),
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
        self.uses_home |= arrow && child.uses_home;
        let end = if !block && child.trailing.1 == self.pos as u32 {
            self.trailing = child.trailing;
            child.trailing.0
        } else {
            self.pos as u32
        };
        self.functions.push(Function {
            source: Some(Span { start, end }),
            uses_home: child.uses_home,
            generator,
            asynchronous,
            bindings,
            patterns,
            parameter_nodes,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn async_is_contextual_and_await_binds_as_unary() {
        for src in [
            "async function f(x){return await x+1}",
            "let f=async function(x){return await x}",
            "let f=async x=>await x",
            "let f=async (x)=>await await x",
            "let f={async g(x){return await x}}",
            "class C{static async g(x){return await x}}",
            "async function f(){function inner(await){return await}return await inner(1)}",
            "async function f(){return (await 1)**2}",
        ] {
            let tree = parse_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            let f = tree
                .functions
                .iter()
                .find(|f| f.asynchronous)
                .expect("async function");
            assert!(
                f.body
                    .nodes
                    .iter()
                    .any(|n| matches!(n.form, Form::Unary("await", _))),
                "{src}"
            );
            assert!(
                f.source.unwrap().in_text(src).unwrap().starts_with("async"),
                "{src}"
            );
        }
        for src in [
            "async(1)",
            "let async=0;async+1",
            "let f=async=>async",
            "async\nfunction f(){}",
            "let o={async(){},async:1}",
        ] {
            let tree = parse_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            assert!(!tree.functions.iter().any(|f| f.asynchronous), "{src}");
        }
        for src in [
            "async function f(await){}",
            "async function f(a=await 1){}",
            "async function f(){let await=0}",
            "async function f(){await 1**2}",
            "let f=async await=>1",
            "class C{async constructor(){}}",
            "let f=async function await(){}",
        ] {
            assert!(parse_script(src).is_err(), "{src}");
        }
    }
}
