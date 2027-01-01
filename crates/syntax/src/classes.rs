//! Class bodies are strict. Constructor selection depends on literal names,
//! never the runtime value of a computed property.
use super::*;
mod private;
use private::PrivateDeclarations;

#[derive(Clone, Copy, Debug)]
pub enum FieldKey {
    Literal(u16),
    Computed(u16),
    Private(u16),
    Auto(u16),
}

// Field expressions have their own strict receiver and lexical context.
// A single hidden body per side preserves source order across fields.
struct Initializer<'a> {
    parser: Parser<'a>,
    statements: Vec<Statement>,
}

impl<'a> Initializer<'a> {
    fn new(outer: &Parser<'a>, depth: u16) -> Result<Self, Error> {
        if outer.nesting + depth + 1 >= MAX_DEPTH {
            return Err(outer.error(ErrorKind::Limit));
        }
        let mut parser = Parser::bounded(outer.s, outer.s.len())?;
        parser.level = outer.level + 1;
        parser.nesting = outer.nesting + depth + 1;
        // Initializers start a new function context but keep the source
        // goal for import.meta and reserved identifier checks.
        parser.module = outer.module;
        parser.strict = true;
        parser.super_property = true;
        parser.new_target = true;
        Ok(Self {
            parser,
            statements: Vec::new(),
        })
    }

    fn add(&mut self, at: u32, form: Form) -> Result<(), Error> {
        let step = self.parser.push(at, form)?;
        self.statements
            .try_reserve(1)
            .map_err(|_| self.parser.error(ErrorKind::Allocation))?;
        self.statements.push(Statement::Expression(step));
        Ok(())
    }

    fn finish(self, outer: &mut Parser<'a>, start: u32) -> Result<usize, Error> {
        let p = &self.parser;
        if let Some(at) = invalid_field_arguments(p.s, &p.nodes, &p.functions) {
            return Err(Error {
                at,
                kind: ErrorKind::InvalidBinding,
            });
        }
        if self
            .statements
            .iter()
            .any(|s| matches!(s, Statement::Return(_)))
        {
            return Err(Error {
                at: start,
                kind: ErrorKind::InvalidBinding,
            });
        }
        self.into_method(outer, start, None)
    }

    fn into_method(
        self,
        outer: &mut Parser<'a>,
        start: u32,
        parameter: Option<Span>,
    ) -> Result<usize, Error> {
        let p = self.parser;
        let mut bindings = Vec::new();
        let mut defaults = Vec::new();
        if let Some(param) = parameter {
            bindings
                .try_reserve(1)
                .map_err(|_| outer.error(ErrorKind::Allocation))?;
            defaults
                .try_reserve(1)
                .map_err(|_| outer.error(ErrorKind::Allocation))?;
            bindings.push(param);
            defaults.push(None);
        }
        let id = outer.functions.len();
        outer
            .functions
            .try_reserve(1)
            .map_err(|_| outer.error(ErrorKind::Allocation))?;
        outer.enumerates |= p.enumerates;
        outer.functions.push(Function {
            source: None,
            generator: false,
            asynchronous: false,
            name: None,
            kind: FunctionKind::Method,
            bindings,
            patterns: Vec::new(),
            parameter_nodes: 0,
            rest: false,
            uses_home: p.uses_home,
            defaults,
            body: Script {
                enumerates: p.enumerates,
                strict: true,
                nodes: p.nodes,
                functions: p.functions,
                statements: self.statements,
            },
        });
        outer.push(start, Form::Function(id))
    }
}

impl<'a> Parser<'a> {
    fn finish_fields(
        &mut self,
        init: Option<Initializer<'a>>,
        start: u32,
    ) -> Result<Option<u16>, Error> {
        let Some(fields) = init else { return Ok(None) };
        let index = self.functions.len();
        fields.finish(self, start)?;
        Ok(Some(
            u16::try_from(index).map_err(|_| self.error(ErrorKind::Limit))?,
        ))
    }

    fn field_side<'s>(
        &self,
        side: &'s mut Option<Initializer<'a>>,
        depth: u16,
    ) -> Result<&'s mut Initializer<'a>, Error> {
        if side.is_none() {
            *side = Some(Initializer::new(self, depth)?);
        }
        Ok(side.as_mut().expect("initialized field body"))
    }

    // The generated methods share the class key table, but have their own
    // receiver and argument scope. No user-written private name can alias it.
    fn auto_method(
        &mut self,
        owner: u32,
        at: u32,
        depth: u16,
        slot: u16,
        setter: bool,
    ) -> Result<usize, Error> {
        let mut method = Initializer::new(self, depth)?;
        let param = Span {
            start: at,
            end: at + "accessor".len() as u32,
        };
        method.parser.pos = param.end as usize;
        let value = if setter {
            Some(method.parser.push(at, Form::Name)?)
        } else {
            None
        };
        let expr = method
            .parser
            .push(at, Form::AutoAccess { owner, slot, value })?;
        method
            .statements
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        method.statements.push(if setter {
            Statement::Expression(expr)
        } else {
            Statement::Return(Some(expr))
        });
        method.into_method(self, at, setter.then_some(param))
    }

    pub(super) fn class(
        &mut self,
        start: u32,
        depth: u16,
        declaration: bool,
    ) -> Result<usize, Error> {
        // A class keeps the outer member parser live while parsing
        // computed names, methods and separate initializer bodies.
        let depth = depth + 1;
        if self.nesting + depth >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        self.pos += "class".len();
        let strict = self.strict;
        self.strict = true;
        self.skip()?;
        let name = if self.tail().starts_with('{')
            || script::identifier_prefix(self.tail()) == Some("extends")
        {
            if declaration {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            None
        } else {
            let at = self.pos as u32;
            self.identifier(false)?;
            let name = Span {
                start: at,
                end: self.pos as u32,
            };
            self.skip()?;
            Some(name)
        };
        let first = self.functions.len();
        let heritage = if script::identifier_prefix(self.tail()) == Some("extends") {
            self.pos += 7;
            self.skip()?;
            // ClassHeritage admits a parenthesized arrow expression but
            // never an unparenthesized arrow head.
            if self.arrow_head(script::identifier_prefix(&self.s[self.pos..]))? {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            Some(
                u16::try_from(self.expr(14, depth + 1)?)
                    .map_err(|_| self.error(ErrorKind::Limit))?,
            )
        } else {
            None
        };
        if !self.take("{") {
            return Err(self.error(if self.tail().starts_with("=>") {
                ErrorKind::InvalidToken
            } else {
                ErrorKind::Expected
            }));
        }
        let mut declarations = PrivateDeclarations::new(self)?;
        let mut constructor = None;
        let mut instance = None;
        let mut statics = None;
        let mut keys = 0u16;
        let mut last = None;
        loop {
            self.skip()?;
            if self.take("}") {
                break;
            }
            if self.take(";") {
                continue;
            }
            let member = self.pos as u32;
            let mut is_static = false;
            if script::identifier_prefix(self.tail()) == Some("static") {
                let old = (self.pos, self.newline_at);
                self.pos += 6;
                self.skip()?;
                if self.tail().starts_with(['(', '=', ';', '}']) {
                    (self.pos, self.newline_at) = old;
                } else {
                    is_static = true;
                }
            }
            if is_static && self.take("{") {
                // A block's var and lexical declarations cannot escape to the
                // next static element, even when two blocks are adjacent.
                let side = self.field_side(&mut statics, depth)?;
                let mut block = Initializer::new(&side.parser, 0)?;
                block.parser.await_reserved = true;
                block.parser.pos = self.pos;
                block.statements = script::body(&mut block.parser)?;
                self.pos = block.parser.pos;
                self.newline_at = block.parser.newline_at;
                side.parser.pos = self.pos;
                let body = block.finish(&mut side.parser, member)?;
                side.add(member, Form::StaticBlock { body })?;
                continue;
            }
            let method_start = self.pos as u32;
            let mut auto = false;
            if script::identifier_prefix(self.tail()) == Some("accessor") {
                let old = (self.pos, self.newline_at);
                self.pos += "accessor".len();
                self.skip()?;
                if self.newline_at == Some(self.pos)
                    || self.tail().starts_with(['(', '=', ';', '}'])
                {
                    (self.pos, self.newline_at) = old;
                } else {
                    auto = true;
                }
            }
            let object::MemberKey {
                at,
                key,
                kind,
                accessor,
                generator,
                asynchronous,
                ..
            } = self.member_key(depth, true, auto)?;
            let private = matches!(self.nodes[key].form, Form::Private);
            let is_method = self.tail().starts_with('(') || accessor.is_some();
            if auto && is_method {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            if private {
                declarations.declare(self, key, &mut keys, is_static, accessor)?;
            }
            let literal = self.nodes[key].span.in_text(self.s).expect("key");
            let special = |word: &str| -> Result<bool, Error> {
                Ok(kind != FieldKind::Computed
                    && match self.nodes[key].form {
                        Form::Key => identifier::matches(literal, word),
                        Form::String => quoted_key_matches(literal, word)?,
                        _ => false,
                    })
            };
            let ctor = !is_static && special("constructor")?;
            if (ctor && (constructor.is_some() || accessor.is_some() || generator || asynchronous))
                || (is_static && special("prototype")?)
            {
                return Err(Error {
                    at,
                    kind: ErrorKind::InvalidBinding,
                });
            }
            if accessor.is_none() && !self.tail().starts_with('(') {
                if special("constructor")? {
                    return Err(Error {
                        at,
                        kind: ErrorKind::InvalidBinding,
                    });
                }
                let side = self.field_side(
                    if is_static {
                        &mut statics
                    } else {
                        &mut instance
                    },
                    depth,
                )?;
                let name = if auto {
                    // Reserve the private brand and the evaluated property name,
                    // followed by the two method slots for a private accessor.
                    let slot = keys;
                    keys = keys
                        .checked_add(if private { 4 } else { 2 })
                        .ok_or_else(|| self.error(ErrorKind::Limit))?;
                    if private {
                        let local = side.private_key(self.nodes[key].span)?;
                        for (offset, kind) in [(2, FieldKind::Getter), (3, FieldKind::Setter)] {
                            side.add(
                                at,
                                Form::InstallPrivate {
                                    key: local,
                                    slot: slot + offset,
                                    kind,
                                },
                            )?;
                        }
                        self.nodes[key].form = Form::PrivateMethod { slot: slot + 2 };
                    }
                    let value = self.auto_method(start, method_start, depth, slot, false)?;
                    self.auto_method(start, method_start, depth, slot, true)?;
                    last = Some(self.push(
                        member,
                        Form::ClassElement {
                            backing: Some(slot),
                            previous: last,
                            key,
                            value,
                            kind: FieldKind::Getter,
                            is_static,
                        },
                    )?);
                    FieldKey::Auto(slot)
                } else if private {
                    FieldKey::Private(side.private_key(self.nodes[key].span)?)
                } else if kind == FieldKind::Computed {
                    let index = keys;
                    keys = keys
                        .checked_add(1)
                        .ok_or_else(|| self.error(ErrorKind::Limit))?;
                    last = Some(self.push(
                        member,
                        Form::FieldName {
                            previous: last,
                            key,
                            index,
                        },
                    )?);
                    FieldKey::Computed(index)
                } else {
                    let node = self.nodes[key];
                    side.parser.pos = node.span.end as usize;
                    let n = side.parser.push(node.span.start, node.form)?;
                    FieldKey::Literal(u16::try_from(n).map_err(|_| self.error(ErrorKind::Limit))?)
                };
                let value = if self.assignment() {
                    let child = &mut side.parser;
                    child.pos = self.pos;
                    child.newline_at = self.newline_at;
                    let expr = child.expr(0, 0)?;
                    self.pos = child.pos;
                    self.newline_at = child.newline_at;
                    Some(expr)
                } else {
                    None
                };
                side.parser.pos = self.pos;
                side.add(member, Form::InitializeField { name, value })?;
                if !self.take(";")
                    && !self.tail().starts_with('}')
                    && self.newline_at != Some(self.pos)
                {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                continue;
            }
            if private && is_method {
                let slot = keys;
                keys = keys
                    .checked_add(1)
                    .ok_or_else(|| self.error(ErrorKind::Limit))?;
                let side = self.field_side(
                    if is_static {
                        &mut statics
                    } else {
                        &mut instance
                    },
                    depth,
                )?;
                let local = side.private_key(self.nodes[key].span)?;
                side.add(
                    at,
                    Form::InstallPrivate {
                        key: local,
                        slot,
                        kind: accessor.unwrap_or(kind),
                    },
                )?;
                self.nodes[key].form = Form::PrivateMethod { slot };
            }
            let value = if let Some(tag) = accessor {
                self.accessor(method_start, depth, tag)?
            } else {
                self.function_context(
                    method_start,
                    depth + 1,
                    if ctor && heritage.is_some() {
                        FunctionKind::DerivedConstructor
                    } else if ctor {
                        FunctionKind::ClassConstructor
                    } else {
                        FunctionKind::Method
                    },
                    true,
                    generator,
                    asynchronous,
                )?
            };
            if ctor {
                let Form::Function(id) = self.nodes[value].form else {
                    unreachable!()
                };
                constructor = Some(id);
            } else {
                last = Some(self.push(
                    member,
                    Form::ClassElement {
                        backing: None,
                        previous: last,
                        key,
                        value,
                        kind: accessor.unwrap_or(kind),
                        is_static,
                    },
                )?);
            }
        }
        let constructor = if let Some(id) = constructor {
            id
        } else {
            let id = self.functions.len();
            self.functions
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            self.functions.push(Function {
                source: None,
                generator: false,
                asynchronous: false,
                name: None,
                kind: if heritage.is_some() {
                    FunctionKind::DefaultDerived
                } else {
                    FunctionKind::ClassConstructor
                },
                bindings: Vec::new(),
                patterns: Vec::new(),
                parameter_nodes: 0,
                rest: false,
                uses_home: false,
                defaults: Vec::new(),
                body: Script {
                    enumerates: false,
                    strict: true,
                    nodes: Vec::new(),
                    statements: Vec::new(),
                    functions: Vec::new(),
                },
            });
            self.push(start, Form::Function(id))?;
            id
        };
        // Both explicit and implicit constructors represent the whole class.
        self.functions[constructor].source = Some(Span {
            start,
            end: self.pos as u32,
        });
        let instance = self.finish_fields(instance, start)?;
        let statics = self.finish_fields(statics, start)?;
        self.strict = strict;
        self.push(
            start,
            Form::Class {
                name,
                heritage,
                constructor: u16::try_from(constructor)
                    .map_err(|_| self.error(ErrorKind::Limit))?,
                children: (
                    u16::try_from(first).map_err(|_| self.error(ErrorKind::Limit))?,
                    u16::try_from(self.functions.len())
                        .map_err(|_| self.error(ErrorKind::Limit))?,
                ),
                last: last
                    .map(u16::try_from)
                    .transpose()
                    .map_err(|_| self.error(ErrorKind::Limit))?,
                instance,
                statics,
                keys,
                private: declarations.last,
            },
        )
    }
}

pub(super) fn invalid_field_arguments(
    s: &str,
    nodes: &[Node],
    children: &[Function],
) -> Option<u32> {
    nodes.iter().find_map(|n| match n.form {
        Form::Name if identifier::matches(n.span.in_text(s).expect("field name"), "arguments") => {
            Some(n.span.start)
        }
        Form::Function(i) if children[i].kind == FunctionKind::Arrow => {
            let body = &children[i].body;
            invalid_field_arguments(s, &body.nodes, &body.functions)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_bodies_exhaust_the_parser_budget_before_the_host_stack() {
        for (head, tail) in [
            ("class{x=", "}"),
            ("class{static{let x=", "}}"),
            ("class{[", "]=0}"),
            ("class{m(){return ", "}}"),
            ("function(){return ", "}"),
            ("()=>", ""),
        ] {
            for (n, valid) in [(12, true), (256, false)] {
                let src = alloc::format!("let C={}1{};42", head.repeat(n), tail.repeat(n));
                if valid {
                    parse_script(&src).unwrap();
                } else {
                    assert_eq!(
                        parse_script(&src).unwrap_err().kind,
                        ErrorKind::Limit,
                        "{head}"
                    );
                }
            }
        }
    }

    #[test]
    fn class_field_boundaries_and_private_tokens() {
        for src in [
            r"class C{#x;m(){let {#x:x}=this}}",
            r"class C{*m(){yield ? 1:2}}",
            r"class C{# x}",
            r"class C{f(){this.# x}}",
            r"class C{a b}",
            r"class C{g\u0065t x(){}}",
            r"class C extends () => {} {}",
            r"class C{\u0023x}",
        ] {
            assert_eq!(
                parse_script(src).unwrap_err().kind,
                ErrorKind::InvalidToken,
                "{src}"
            );
        }
        for src in [
            "class C{get\n *m(){}}",
            "class C{static set\n *m(v){}}",
            "class C extends (()=>{}) {}",
            "class C{#x; f(){return this.#x}}",
            "class C{accessor x;}",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }
    #[test]
    fn class_early_errors_and_contextual_names() {
        for source in [
            "class {}",
            "class arguments{}",
            "class C{constructor(){} 'constructor'(){}}",
            "class C{get constructor(){}}",
            "class C{set constructor(v){}}",
            r"class C{static 'pr\u006ftotype'(){}}",
            "class C{m(x,x){}}",
            "class C{set x(...v){}}",
            "class C{get x(a){}}",
            "if(true)class C{}",
        ] {
            assert_eq!(
                parse_script(source).unwrap_err().kind,
                ErrorKind::InvalidBinding,
                "{source}"
            );
        }
        for source in [
            "class C{static constructor(){} static(){};get(){};set(){};['constructor'](){}}",
            "let T=class {};let f=()=>class X{static get x(){return X}}",
            "class C{static ['prototype'](){}}",
            "function f({ name = class {} }) {}",
            "class C{m(){}}var static=2",
            "class C extends B{}",
            "class C{m(){super.m()}}",
            "class C{f(o){return #v in o} set #v(t){} get #v(){}}",
            "class C{m(){return class D{f(o){return o.#v}}} #v;}",
            "class C{x=42; y; static z=3;static{} get;set;static;}",
            "class C{static{this.a=1}x=()=>this;static b=super.b}",
            "class C{x=function(){return arguments[0]}}",
            "class C{static {this.await=1;function f(await){return await} let g=()=>await}}",
            "class C{static {(function await(){});class X{x=await}}}",
            "class C{static m(a=super.x){return ()=>super[a]}}",
            "class C extends factory().B{constructor(){(()=>super())()}}",
            "function f({ name = class extends B {} }) {}",
        ] {
            parse_script(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        }
    }
    #[test]
    fn class_syntax_never_discards_unimplemented_elements() {
        for source in [
            "new.target",
            "()=>new.target",
            "function f(){new.other}",
            "function f(){new.target=1}",
            "class C extends B + 1{}",
            "class C extends !B{}",
            "class C extends B{constructor(){new super()}}",
            "class C extends B{constructor(){function f(){super()}}}",
            "class C extends B{m(){super()}}",
            "class C{constructor(){super()}}",
            "class C{#x;#x;}",
            "class C{accessor #x; #x;}",
            "class C{accessor x(){}}",
            "class C{accessor constructor;}",
            "class C{static accessor prototype;}",
            "class C{accessor *x;}",
            r"class C{acc\u0065ssor x;}",
            "class C{#constructor;}",
            "class C{#x;static #x;}",
            "class C{get #x(){} static set #x(v){}}",
            "class C{m(){return; this.#x}}",
            "class C{#x;m(){delete this.#x}}",
            "class C{#x;m(){return super.#x}}",
            "class C extends (a.#x) {#x;}",
            "class C{#x;}class D{m(){return this.#x}}",
            "#x in x",
            "class C{x=arguments}",
            "class C{x=()=>arguments}",
            "class C{static{ return 1 }}",
            "class C{static{ super() }}",
            "class C{static{if(true)return 1}}",
            "class C{static{let await}}",
            "class C{static{try{}catch(await){}}}",
            "class C{static{function await(){}}}",
            "class C{static{({await})}}",
            "class C{static{({await})=>42}}",
            "class C{static{(x=await)=>42}}",
            "class C{static{await=>42}}",
            "class C{static{({x:arguments})}}",
            "class C{static{()=>arguments}}",
            "class C{a b}",
            "class C{constructor=1}",
            "class C{static constructor;}",
            "class C{m(){return super}}",
            "class C{m(){function f(){super.x}}}",
            "class C{m(){(super).x}}",
            "({m: function(){return super.x}})",
        ] {
            assert!(parse_script(source).is_err(), "{source}");
        }
    }
}
