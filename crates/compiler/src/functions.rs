//! Emit the script and function bodies in parent-before-child order. Every
//! function has its own register allocation and shares the unit literal pools.
use super::*;
use alloc::collections::VecDeque;
use bindings::Outer;
use ruvex_bytecode::Function as Entry;
use ruvex_syntax::EnumerationTarget;

#[derive(Clone, Copy)]
struct Part<'s> {
    source: &'s str,
    nodes: &'s [Node],
    statements: &'s [Statement],
    strict: bool,
    functions: &'s [Function],
}
impl<'s> Part<'s> {
    fn script(source: &'s str, body: &'s ruvex_syntax::Script) -> Self {
        Self {
            source,
            nodes: &body.nodes,
            statements: &body.statements,
            strict: body.strict,
            functions: &body.functions,
        }
    }
    fn limit(self) -> Error {
        Error::Limit(Span {
            start: 0,
            end: self.source.len() as u32,
        })
    }
}
struct Pending<'s> {
    source: &'s str,
    function: &'s Function,
    outer: Outer<'s>,
    parent: u16,
}

pub(super) fn lower<'s>(
    source: &'s str,
    nodes: &'s [Node],
    statements: &'s [Statement],
    strict: bool,
    functions: &'s [Function],
    enumerates: bool,
) -> Result<Program, Error> {
    // Enumeration can observe top-level names through an alias of the
    // global receiver, including one passed to a nested function.
    link(
        &[Part {
            source,
            nodes,
            statements,
            strict,
            functions,
        }],
        enumerates,
    )
}

/// Preparse an ordered group of independent Scripts. Each keeps its own
/// source coordinates, directives, declarations and function ancestry.
/// One immutable verified unit owns all literals for the task's lifetime.
pub fn compile_scripts(sources: &[&str]) -> Result<Program, Error> {
    let fail = Error::Limit(Span { start: 0, end: 0 });
    if sources.is_empty() || sources.len() > 256 {
        return Err(fail);
    }
    let mut left = 1usize << 20;
    let mut scripts = Vec::new();
    scripts
        .try_reserve_exact(sources.len())
        .map_err(|_| Error::Allocation)?;
    for &source in sources {
        left = left.checked_sub(source.len()).ok_or(fail)?;
        scripts.push(ruvex_syntax::parse_script(source).map_err(Error::Syntax)?);
    }
    let mut parts = Vec::new();
    parts
        .try_reserve_exact(scripts.len())
        .map_err(|_| Error::Allocation)?;
    for (source, script) in sources.iter().zip(&scripts) {
        parts.push(Part::script(source, script))
    }
    link(&parts, true)
}

fn link<'s>(parts: &[Part<'s>], shared: bool) -> Result<Program, Error> {
    let mut queue = VecDeque::<Pending<'s>>::new();
    let mut bodies = Vec::new();
    let mut width = 0;
    let mut entry = Entry {
        strict: !shared && parts[0].strict,
        ..Entry::default()
    };
    let mut emitter = Emitter {
        plan: Plan::default(),
        source: "",
        nodes: &[],
        children: &[],
        region: Region::default(),
        reverse: Vec::new(),
        words: Vec::new(),
        pool: Vec::new(),
        strings: Vec::new(),
        integers: Vec::new(),
        work: ruvex_integer::DEFAULT_WORK,
        first_child: 1,
    };
    let mut next = 0;
    let mut flow = ruvex_flow::Pass::default();
    loop {
        let (part, function, outer, parent) = if let Some(&part) = parts.get(next) {
            if shared {
                if next > 0 {
                    // A normal completion proceeds to the next declaration phase.
                    // A thrown completion still exits before that marker.
                    emitter.words.pop().expect("final return");
                }
                emitter
                    .words
                    .try_reserve(1)
                    .map_err(|_| Error::Allocation)?;
                emitter.words.push(Op::BeginScript.indexed(0, next as u16));
            }
            next += 1;
            (part, None, Vec::new(), 0)
        } else if let Some(p) = queue.pop_front() {
            (
                Part::script(p.source, &p.function.body),
                Some(p.function),
                p.outer,
                p.parent,
            )
        } else {
            break;
        };
        emitter.source = part.source;
        emitter.nodes = part.nodes;
        emitter.children = part.functions;
        emitter.region = Region::default();
        let base = if function.is_none() { entry.cells } else { 0 };
        emitter.plan = Plan::build(
            part.source,
            part.nodes,
            part.statements,
            part.strict,
            part.functions,
            function,
            (outer, shared, base),
        )?;
        let id = u16::try_from(bodies.len()).map_err(|_| part.limit())?;
        emitter.first_child = bodies.len() + 1 + queue.len();
        if emitter.first_child + part.functions.len() > ruvex_bytecode::MAX_CONSTANTS {
            return Err(part.limit());
        }
        queue
            .try_reserve(part.functions.len())
            .map_err(|_| Error::Allocation)?;
        for (i, child) in part.functions.iter().enumerate() {
            queue.push_back(Pending {
                source: part.source,
                function: child,
                outer: emitter.plan.child(i, part.source, child)?,
                parent: id,
            });
        }
        let start = emitter.words.len();
        emitter.body(part.statements, function)?;
        if emitter.words.len() > ruvex_bytecode::MAX_WORDS {
            return Err(part.limit());
        }
        if ruvex_flow::candidate(&emitter.words[start..]) {
            flow.simplify(&mut emitter.words, start, &emitter.pool)
                .map_err(|reason| match reason {
                    ruvex_flow::Error::Allocation => Error::Allocation,
                    ruvex_flow::Error::Malformed => part.limit(),
                })?;
        }
        let slots = emitter.region.width();
        width = width.max(slots);
        if let Some(f) = function {
            bodies.try_reserve(1).map_err(|_| Error::Allocation)?;
            bodies.push(Entry {
                start: start as u32,
                slots,
                parent,
                cells: emitter.plan.cells,
                parameters: f.parameters.len() as u8,
                length: f
                    .defaults
                    .iter()
                    .take(f.parameters.len() - usize::from(f.rest))
                    .take_while(|v| v.is_none())
                    .count() as u8,
                strict: part.strict,
                constructible: matches!(
                    f.kind,
                    FunctionKind::Declaration | FunctionKind::Expression
                ),
            });
        } else {
            entry.slots = entry.slots.max(slots);
            entry.cells = emitter.plan.cells;
            if next == parts.len() && (!queue.is_empty() || entry.cells != 0) {
                bodies.try_reserve(1).map_err(|_| Error::Allocation)?;
                bodies.push(entry);
            }
        }
    }
    Program::verify_unit(
        width,
        emitter.words,
        emitter.pool,
        emitter.strings,
        emitter.integers,
        bodies,
    )
    .map_err(Error::Invalid)
}

mod enumeration;

impl Emitter<'_> {
    pub(super) fn named_closure(&mut self, id: usize, dst: u8, name: Span) -> Result<u8, Error> {
        let text = self.global(name, Op::Text, dst)?;
        self.words.push(text);
        self.words
            .push(Op::NamedClosure.indexed(dst, (self.first_child + id) as u16));
        Ok(dst)
    }

    // Anonymous definition inference changes only the name property. It
    // never introduces the self binding of a named function expression.
    pub(super) fn initializer(&mut self, expr: usize, depth: u16, name: Span) -> Result<u8, Error> {
        if let Form::Function(id) = self.nodes[expr].form {
            let target = self
                .region
                .name(depth, name)
                .ok_or(Error::Limit(name))?
                .register;
            return self.named_closure(id, target, self.children[id].name.unwrap_or(name));
        }
        self.emit(expr, depth)
    }

    fn assign_declared(&mut self, name: Span, src: u8, kind: Kind) -> Result<(), Error> {
        let text = name.in_text(self.source).expect("declared");
        if kind == Kind::Var && self.plan.restricted(text) {
            self.store(name, src)?;
        } else if self.plan.shared_binding(text) {
            let op = if kind == Kind::Var {
                Op::StoreName
            } else {
                Op::InitName
            };
            let instruction = self.global(name, op, src)?;
            self.words.push(instruction);
        } else if let Some(c) = self.plan.binding(text) {
            let op = if kind == Kind::Var {
                Op::StoreCell
            } else {
                Op::InitCell
            };
            self.words.push(op.abc(src, 0, c));
        } else if let Some(r) = self.plan.slot(text) {
            self.words.push(Op::Copy.abc(r, src, 0));
        }
        Ok(())
    }

    fn body(&mut self, statements: &[Statement], function: Option<&Function>) -> Result<(), Error> {
        let area = Span {
            start: 0,
            end: self.source.len() as u32,
        };
        let mut control = control::Control::new(self.plan.width(), area, statements)?;
        let width = control.width;
        let out = self
            .region
            .name(width, area)
            .ok_or(Error::Limit(area))?
            .register;
        // Include call setup, captured variables, entry copies and fallthrough.
        let start = self.words.len();
        let bound = 5 * self.nodes.len()
            + function.map_or(0, |f| 6 * f.parameters.len())
            + 3 * statements.len()
            + statements
                .iter()
                .map(|s| match s {
                    Statement::Case(_) | Statement::EndSwitch => 2,
                    Statement::Finally => 20,
                    Statement::Enumerate { .. } => 12,
                    Statement::Continue(_) | Statement::EndLoop(_) => 1,
                    _ => 0,
                })
                .sum::<usize>()
            + 12 * statements
                .iter()
                .filter(|s| matches!(s, Statement::Finally))
                .count()
            + 2 * usize::from(width + self.plan.cells)
            + 6;
        self.words
            .try_reserve(bound)
            .map_err(|_| Error::Allocation)?;
        self.plan.initialize(&mut self.words, out)?;
        if self.plan.has_script_declarations() {
            self.declare_script(statements)?;
        }
        if let Some(f) = function {
            self.plan.initial_arguments(&mut self.words);
            if self.plan.arguments {
                self.words.push(Op::Arguments.abc(out, 0, 0));
                if let Some(c) = self.plan.binding("arguments") {
                    self.words.push(Op::StoreCell.abc(out, 0, c));
                } else {
                    let dst = self
                        .plan
                        .slot("arguments")
                        .expect("implicit argument register");
                    self.words.push(Op::Copy.abc(dst, out, 0));
                }
            }
            for (i, default) in f.defaults.iter().enumerate() {
                let Some(expr) = *default else {
                    if !(f.rest && i + 1 == f.parameters.len()) {
                        self.plan.finish_parameter(&mut self.words, i);
                    }
                    continue;
                };
                let input = (i + 2) as u8;
                self.words.push(Op::Empty.abc(out, 0, 0));
                self.words.push(Op::StrictEq.abc(out, input, out));
                let branch = self.words.len();
                self.words.push(0);
                self.plan.initializing = Some(i);
                self.initializer(expr, width, f.parameters[i])?;
                self.plan.initializing = None;
                self.words.push(Op::Copy.abc(input, out, 0));
                self.words[branch] = Op::IfFalse
                    .branch(out, (self.words.len() - branch - 1) as i32)
                    .ok_or(Error::Limit(f.parameters[i]))?;
                self.plan.finish_parameter(&mut self.words, i);
            }
            if f.rest {
                let index = (f.parameters.len() - 1) as u8;
                self.words.push(Op::Rest.abc(2 + index, index, 0));
                self.plan.finish_parameter(&mut self.words, index.into());
            }
            self.plan.copy_body_arguments(&mut self.words);
            self.plan.bind_inputs(&mut self.words, out);
        }
        for &stmt in statements {
            if let Statement::Function { name, index } = stmt {
                if self
                    .plan
                    .projection(name.in_text(self.source).expect("function name"))
                    .is_some()
                {
                    continue;
                }
                self.named_closure(index, out, name)?;
                self.assign_declared(name, out, Kind::Var)?;
            }
        }
        let mut completion = false;
        for (index, &stmt) in statements.iter().enumerate() {
            self.plan.advance(index, stmt);
            match stmt {
                Statement::Enter => {
                    if control.repeating() {
                        if let Some((first, last)) = self.plan.cell_range() {
                            self.words.push(Op::FreshCells.abc(0, first, last));
                        }
                    }
                }
                Statement::Exit | Statement::Function { .. } => {}
                Statement::Expression(expr) => {
                    if function.is_some() {
                        self.discard(expr, width)?;
                    } else {
                        self.emit(expr, width)?;
                    }
                    completion = function.is_none();
                }
                Statement::Return(expr) => {
                    let result = if let Some(expr) = expr {
                        self.operand(expr, width)?
                    } else {
                        self.words.push(Op::Empty.abc(out, 0, 0));
                        out
                    };
                    control.returning(&mut self.words, result)?;
                }
                Statement::If(expr) => {
                    // Only Script observes the normal completion of an if.
                    if function.is_none() {
                        self.words.push(Op::Empty.abc(out, 0, 0));
                    }
                    let test = self.operand(expr, width + u16::from(function.is_none()))?;
                    control.branch(&mut self.words, test);
                    completion = function.is_none();
                }
                Statement::Switch(expr) => {
                    self.emit(expr, width)?;
                    control.selection(&mut self.words, out);
                    completion = function.is_none();
                }
                Statement::Case(expr) => {
                    let previous = control.next_case(&mut self.words)?;
                    let test = expr.map(|expr| self.emit(expr, width + 1)).transpose()?;
                    control.case_body(&mut self.words, previous, test)?;
                }
                Statement::Break(span) => control.transfer(&mut self.words, out, span, false)?,
                Statement::Continue(span) => control.transfer(&mut self.words, out, span, true)?,
                Statement::Enumerate { .. } => {
                    self.enumerate(stmt, index, &mut control, out, area)?;
                    completion = function.is_none();
                }
                Statement::EndEnumeration => {
                    control.advance(&mut self.words)?;
                    control.end_loop(&mut self.words)?;
                    control.cursors -= 1;
                    completion = function.is_none();
                }
                Statement::Loop {
                    test,
                    step,
                    per_iteration,
                } => {
                    let renew = if per_iteration {
                        self.plan.cell_range()
                    } else {
                        None
                    };
                    control.iteration(&mut self.words, out, step, renew);
                    if let Some(expr) = test {
                        let register = self.operand(expr, width + 1)?;
                        control.condition(&mut self.words, register)
                    }
                    completion = function.is_none();
                }
                Statement::EndLoop(tail) => {
                    if let Some(step) = control.advance(&mut self.words)? {
                        self.discard(step, width + 1)?;
                    }
                    if let Some(expr) = tail {
                        let register = self.operand(expr, width + 1)?;
                        control.condition(&mut self.words, register)
                    }
                    control.end_loop(&mut self.words)?;
                    completion = function.is_none();
                }
                Statement::EndSwitch => control.end_selection(&mut self.words)?,
                Statement::Throw(expr) => {
                    let src = self.operand(expr, width)?;
                    self.words.push(Op::Throw.abc(src, 0, 0));
                }
                Statement::BindCatch(name) => {
                    if let Some(name) = name {
                        self.assign_declared(name, out, Kind::Let)?;
                    }
                    self.words.push(Op::Empty.abc(out, 0, 0));
                    completion = function.is_none();
                }
                Statement::Else
                | Statement::EndIf
                | Statement::Try { .. }
                | Statement::Catch
                | Statement::Finally
                | Statement::EndTry => {
                    control.boundary(&mut self.words, stmt, out)?;
                    completion = function.is_none();
                }
                Statement::Declare { kind, name, init } => {
                    if matches!(statements.get(index+1),Some(Statement::Enumerate{target:EnumerationTarget::Binding(_,binding),..}) if *binding==name)
                    {
                        continue;
                    }
                    let depth = width + u16::from(completion);
                    if let Some(expr) = init {
                        let tmp = self.initializer(expr, depth, name)?;
                        self.assign_declared(name, tmp, kind)?;
                    } else if kind == Kind::Let {
                        let spelling = name.in_text(self.source).expect("declaration");
                        if let Some(slot) = self.plan.slot(spelling) {
                            self.words.push(Op::Empty.abc(slot, 0, 0));
                        } else if self.plan.shared_binding(spelling) {
                            let tmp = self
                                .region
                                .name(depth, name)
                                .ok_or(Error::Limit(name))?
                                .register;
                            self.words.push(Op::Empty.abc(tmp, 0, 0));
                            self.assign_declared(name, tmp, kind)?;
                        } else if let Some(c) = self.plan.binding(spelling) {
                            let tmp = self
                                .region
                                .name(depth, name)
                                .ok_or(Error::Limit(name))?
                                .register;
                            self.words.push(Op::Empty.abc(tmp, 0, 0));
                            self.words.push(Op::InitCell.abc(tmp, 0, c));
                        }
                    }
                }
            }
        }
        if !completion {
            self.words.push(Op::Empty.abc(out, 0, 0));
        }
        self.words.push(Op::Return.abc(out, 0, 0));
        debug_assert!(self.words.len() - start <= bound);
        Ok(())
    }

    // Element lists and variable-arity calls have the same ordered
    // construction protocol. Only literals may contain elisions.
    pub(super) fn elements(&mut self, base: usize, depth: u16, dst: u8) -> Result<(), Error> {
        self.words.push(Op::NewArray.abc(dst, 0, 0));
        while self.reverse.len() > base {
            let i = self.reverse.pop().expect("list item");
            let (value, spread) = match self.nodes[i].form {
                Form::Argument { value, spread, .. } => (Some(value), spread),
                Form::Element { value, spread, .. } => (value, spread),
                _ => unreachable!(),
            };
            if let Some(expr) = value {
                let src = self.emit(expr, depth + 1)?;
                let op = if spread { Op::Extend } else { Op::Append };
                self.words.push(op.abc(dst, src, 0));
            } else {
                self.words.push(Op::Elide.abc(dst, 0, 0));
            }
        }
        Ok(())
    }
    pub(super) fn call(
        &mut self,
        callee: usize,
        mut last: Option<usize>,
        depth: u16,
        dst: u8,
        span: Span,
        op: Op,
    ) -> Result<u32, Error> {
        let target = self.nodes[callee];
        let projection = if op == Op::Call && matches!(target.form, Form::Name) {
            self.plan
                .projection(target.span.in_text(self.source).expect("callee"))
        } else {
            None
        };
        if projection.is_none() {
            let receiver = self
                .region
                .name(depth + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            if let Form::Property { base, key } = self.nodes[callee].form {
                self.emit(base, depth + 1)?;
                let key = self.emit(key, depth + 2)?;
                self.words.push(Op::Get.abc(dst, receiver, key));
            } else {
                self.emit(callee, depth)?;
                self.words.push(Op::Empty.abc(receiver, 0, 0));
            }
        }
        let base = self.reverse.len();
        let mut list = false;
        while let Some(i) = last {
            let Form::Argument {
                previous, spread, ..
            } = self.nodes[i].form
            else {
                unreachable!()
            };
            self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.reverse.push(i);
            list |= spread;
            last = previous;
        }
        if list {
            debug_assert!(projection.is_none());
            let args = self
                .region
                .name(depth + 2, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.elements(base, depth + 2, args)?;
            let op = if op == Op::Construct {
                Op::ConstructList
            } else {
                Op::CallList
            };
            return Ok(op.abc(dst, dst, args));
        }
        let argc = u8::try_from(self.reverse.len() - base).map_err(|_| Error::Limit(span))?;
        let mut selected = None;
        for i in 0..argc {
            let arg = self.reverse.pop().expect("arg");
            let Form::Argument { value, .. } = self.nodes[arg].form else {
                unreachable!()
            };
            let reg = self.emit(value, depth + 2 + u16::from(i))?;
            if matches!(projection, Some(bindings::Projection::Argument(j)) if j == usize::from(i))
            {
                selected = Some(reg);
            }
        }
        // Keep all argument effects. A free identifier is read only afterwards.
        match projection {
            Some(bindings::Projection::Read(name)) => self.load(name, dst),
            Some(bindings::Projection::Expression(id)) => self.substitute(id, depth, argc),
            Some(bindings::Projection::Argument(_)) => Ok(match selected {
                Some(reg) => Op::Copy.abc(dst, reg, 0),
                None => Op::Empty.abc(dst, 0, 0),
            }),
            None => Ok(op.abc(dst, dst, argc)),
        }
    }
}
