//! Scope layout for a closed Script. Every declaration is visited before
//! lowering any executable word. Scopes and lookup use source slices only.
use super::*;
use ruvex_syntax::Kind;
mod parameters;
mod projections;
pub(super) use projections::Projection;

#[derive(Clone, Copy)]
struct Binding<'s> {
    spelling: &'s str,
    kind: Kind,
    statement: usize,
    span: Span,
    referenced: bool,
    slot: Option<u8>,
    input: Option<u8>,
    cell: Option<u8>,
}
#[derive(Default)]
struct Scope<'s> {
    parent: usize,
    // Case selection can enter after a declaration, so its TDZ is dynamic.
    case_block: bool,
    end: u16,
    names: Vec<Binding<'s>>,
}

#[derive(Clone, Copy)]
pub(super) struct Cell {
    pub depth: u8,
    pub index: u8,
    pub constant: bool,
    pub identity: bool,
}
pub(super) type Outer<'s> = Vec<(&'s str, Cell)>;

#[derive(Clone, Copy)]
pub(super) enum Access {
    Cell(Cell),
    Identity,
    Local(u8),
    Constant(u8),
    BeforeInit,
    Immutable,
    Global,
    ScriptName,
    Implicit { value: u8, absent: u8 },
    Missing,
}

#[derive(Default)]
pub(super) struct Plan<'s> {
    scopes: Vec<Scope<'s>>,
    implicit: Vec<&'s str>,
    max_local: u16,
    scope: usize,
    next: usize,
    statement: usize,
    pub strict: bool,
    pub arguments: bool,
    parameter_arguments: Option<u8>,
    parameter_arguments_cell: Option<u8>,
    copy_arguments: bool,
    parameter_children: usize,
    parameter_cells: Vec<Option<u8>>,
    self_cell: Option<u8>,
    pub receiver: Option<Cell>,
    pub mapped: bool,
    pub cells: u16,
    is_function: bool,
    shared: bool,
    self_name: Option<&'s str>,
    parent: Outer<'s>,
    sites: Vec<usize>,
    parameters: Vec<&'s str>,
    projections: Vec<projections::Candidate<'s>>,
    pub initializing: Option<usize>,
}

fn conflict(span: Span) -> Error {
    Error::Syntax(ruvex_syntax::Error {
        at: span.start,
        kind: ruvex_syntax::ErrorKind::InvalidBinding,
    })
}

fn immutable(name: &str) -> bool {
    matches!(name, "NaN" | "Infinity" | "undefined")
}

// Unsupported intrinsics cannot be treated as unresolvable references.
// This list becomes a realm lookup when global objects are available.
fn requires_realm(name: &str) -> bool {
    matches!(
        name,
        "globalThis"
            | "eval"
            | "isFinite"
            | "isNaN"
            | "parseFloat"
            | "parseInt"
            | "decodeURI"
            | "decodeURIComponent"
            | "encodeURI"
            | "encodeURIComponent"
            | "escape"
            | "unescape"
            | "Array"
            | "ArrayBuffer"
            | "BigInt"
            | "BigInt64Array"
            | "BigUint64Array"
            | "Boolean"
            | "DataView"
            | "Date"
            | "Error"
            | "AggregateError"
            | "EvalError"
            | "FinalizationRegistry"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "Function"
            | "Int8Array"
            | "Int16Array"
            | "Int32Array"
            | "Map"
            | "Number"
            | "Object"
            | "Promise"
            | "Proxy"
            | "RangeError"
            | "ReferenceError"
            | "RegExp"
            | "Set"
            | "SharedArrayBuffer"
            | "String"
            | "Symbol"
            | "SyntaxError"
            | "TypeError"
            | "URIError"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Uint16Array"
            | "Uint32Array"
            | "WeakMap"
            | "WeakRef"
            | "WeakSet"
            | "Atomics"
            | "JSON"
            | "Math"
            | "Reflect"
            | "Intl"
            | "Iterator"
            | "AsyncDisposableStack"
            | "DisposableStack"
            | "SuppressedError"
            | "Temporal"
            | "constructor"
            | "toString"
            | "valueOf"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "toLocaleString"
            | "__proto__"
            | "__defineGetter__"
            | "__defineSetter__"
            | "__lookupGetter__"
            | "__lookupSetter__"
    )
}

// A lexical receiver crosses only arrow boundaries. The reserved spelling
// cannot be a user binding in a Script or function.
fn needs_receiver(f: &Function) -> bool {
    f.kind == FunctionKind::Arrow
        && (f.body.nodes.iter().any(|n| matches!(n.form, Form::This))
            || f.body.functions.iter().any(needs_receiver))
}

fn descendants<'s>(
    source: &'s str,
    functions: &[Function],
    out: &mut Vec<&'s str>,
) -> Result<(), Error> {
    for f in functions {
        for n in &f.body.nodes {
            if matches!(n.form, Form::Name) {
                out.try_reserve(1).map_err(|_| Error::Allocation)?;
                out.push(n.span.in_text(source).expect("name"));
            }
        }
        descendants(source, &f.body.functions, out)?;
    }
    Ok(())
}
impl<'s> Plan<'s> {
    pub fn build(
        source: &'s str,
        nodes: &[Node],
        statements: &[Statement],
        strict: bool,
        functions: &[Function],
        function: Option<&Function>,
        context: (Outer<'s>, bool, u16),
    ) -> Result<Self, Error> {
        let (parent, shared, base) = context;
        let mut plan = Self {
            shared,
            cells: base,
            strict,
            parent,
            is_function: function.is_some(),
            self_name: function
                .filter(|f| f.kind == FunctionKind::Expression)
                .and_then(|f| f.name)
                .and_then(|s| s.in_text(source)),
            ..Self::default()
        };
        let count = 1 + statements
            .iter()
            .filter(|s| matches!(s, Statement::Enter))
            .count();
        plan.scopes
            .try_reserve_exact(count)
            .map_err(|_| Error::Allocation)?;
        plan.scopes.push(Scope::default());
        plan.sites
            .try_reserve_exact(functions.len())
            .map_err(|_| Error::Allocation)?;
        plan.sites.resize(functions.len(), 0);
        if function.is_some_and(|f| f.kind == FunctionKind::Arrow) {
            plan.receiver = plan.outer("this");
        } else if functions.iter().any(needs_receiver) {
            plan.receiver = Some(Cell {
                depth: 0,
                index: u8::try_from(base).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?,
                constant: true,
                identity: false,
            });
            plan.cells += 1;
        }
        let mut captured = Vec::new();
        descendants(source, functions, &mut captured)?;
        captured.sort_unstable();
        captured.dedup();
        if let Some(f) = function {
            if let Some(&end) = f.defaults.iter().flatten().next_back() {
                for node in &nodes[..=end] {
                    match node.form {
                        Form::Function(_) => plan.parameter_children += 1,
                        Form::Object {
                            duplicate: Some(span),
                            ..
                        } => return Err(conflict(span)),
                        _ => {}
                    }
                }
                plan.parameters
                    .try_reserve_exact(f.parameters.len())
                    .map_err(|_| Error::Allocation)?;
                plan.parameters.extend(
                    f.parameters
                        .iter()
                        .map(|p| p.in_text(source).expect("formal")),
                );
            }
            if plan
                .self_name
                .is_some_and(|n| captured.binary_search(&n).is_ok())
            {
                plan.self_cell = Some(plan.new_cell(f.name.expect("named expression"))?);
            }
            let names = &mut plan.scopes[0].names;
            names
                .try_reserve(f.parameters.len())
                .map_err(|_| Error::Allocation)?;
            for &span in &f.parameters {
                names.push(Binding {
                    spelling: span.in_text(source).expect("param"),
                    kind: Kind::Var,
                    statement: 0,
                    span,
                    input: None,
                    referenced: false,
                    slot: None,
                    cell: None,
                });
            }
        }
        for (statement, &stmt) in statements.iter().enumerate() {
            match stmt {
                Statement::Enter => {
                    plan.scopes.push(Scope {
                        parent: plan.scope,
                        case_block: matches!(
                            statements.get(statement.wrapping_sub(1)),
                            Some(Statement::Switch(_))
                        ),
                        ..Scope::default()
                    });
                    plan.scope = plan.scopes.len() - 1;
                }
                Statement::Exit => plan.scope = plan.scopes[plan.scope].parent,
                Statement::Declare { name, .. }
                | Statement::BindCatch(Some(name))
                | Statement::Function { name, .. } => {
                    let kind = match stmt {
                        Statement::Declare { kind, .. } => kind,
                        Statement::BindCatch(_) => Kind::Let,
                        _ => Kind::Var,
                    };
                    let owner = if kind == Kind::Var { 0 } else { plan.scope };
                    let spelling = name.in_text(source).expect("identifier");
                    let names = &mut plan.scopes[owner].names;
                    names.try_reserve(1).map_err(|_| Error::Allocation)?;
                    names.push(Binding {
                        kind,
                        spelling,
                        statement,
                        span: name,
                        input: None,
                        referenced: false,
                        slot: None,
                        cell: None,
                    });
                }
                _ => {}
            }
        }
        if let Some(f) = function.filter(|f| f.kind != FunctionKind::Arrow) {
            let names = &mut plan.scopes[0].names;
            let mentioned = nodes.iter().any(|n| {
                matches!(n.form, Form::Name) && n.span.in_text(source) == Some("arguments")
            }) || captured.binary_search(&"arguments").is_ok();
            let shadowed = f.parameters.iter().any(|s| s.in_text(source)==Some("arguments"))
                || names.iter().any(|b| b.spelling == "arguments" && b.kind != Kind::Var)
                || statements.iter().any(|stmt| matches!(stmt,Statement::Function{name,..} if name.in_text(source)==Some("arguments")));
            let separate_var = !shadowed && names.iter().any(|b| b.spelling == "arguments");
            if (shadowed || separate_var)
                && !plan.parameters.contains(&"arguments")
                && f.defaults.iter().flatten().next_back().is_some_and(|&end| {
                    nodes[..=end].iter().any(|n| {
                        matches!(n.form, Form::Name) && n.span.in_text(source) == Some("arguments")
                    }) || plan.parameter_children > 0
                        && captured.binary_search(&"arguments").is_ok()
                })
            {
                plan.parameter_arguments = Some(
                    u8::try_from(2 + f.parameters.len())
                        .map_err(|_| Error::Limit(f.parameters[0]))?,
                );
                plan.copy_arguments = separate_var;
            }
            if mentioned && !shadowed && !plan.copy_arguments {
                plan.arguments = true;
                plan.mapped = !strict && !f.rest && f.defaults.iter().all(Option::is_none);
                names.try_reserve(1).map_err(|_| Error::Allocation)?;
                names.push(Binding {
                    spelling: "arguments",
                    kind: Kind::Var,
                    statement: 0,
                    span: Span { start: 0, end: 0 },
                    input: None,
                    referenced: true,
                    slot: None,
                    cell: None,
                });
                if plan.mapped {
                    captured
                        .try_reserve(f.parameters.len())
                        .map_err(|_| Error::Allocation)?;
                    captured.extend(
                        f.parameters
                            .iter()
                            .map(|p| p.in_text(source).expect("formal")),
                    );
                    captured.sort_unstable();
                    captured.dedup();
                }
            }
        }
        // Validate all declared names, including unused ones. Sorting bounds
        // duplicate detection and avoids quadratic lookup on long lists.
        for scope in &mut plan.scopes {
            scope
                .names
                .sort_unstable_by_key(|b| (b.spelling, b.statement));
            for pair in scope.names.windows(2) {
                let [a, b] = pair else { unreachable!() };
                if a.spelling == b.spelling && (a.kind != Kind::Var || b.kind != Kind::Var) {
                    return Err(conflict(b.span));
                }
            }
            scope.names.dedup_by_key(|b| b.spelling);
        }
        // After coalescing var declarations, the last duplicate formal wins.
        // The verifier and call protocol initialize missing inputs to undefined.
        if let Some(f) = function {
            for (index, span) in f.parameters.iter().enumerate() {
                let (_, i) = plan
                    .lookup(span.in_text(source).expect("formal"))
                    .expect("declared");
                plan.scopes[0].names[i].input =
                    Some(u8::try_from(2 + index).map_err(|_| Error::Limit(*span))?);
            }
        }
        if plan.arguments {
            let (_, i) = plan.lookup("arguments").expect("created binding");
            plan.scopes[0].names[i].referenced = true;
        }
        let mut first = function
            .and_then(|f| f.defaults.iter().flatten().next_back())
            .map_or(0, |i| i + 1);
        for (index, &stmt) in statements.iter().enumerate() {
            plan.advance(index, stmt);
            if let Statement::Declare {
                kind: Kind::Var,
                name,
                ..
            } = stmt
            {
                let (scope, i) = plan
                    .lookup(name.in_text(source).expect("name"))
                    .expect("declared");
                let found = plan.scopes[scope].names[i];
                if found.kind != Kind::Var
                    && !matches!(statements[found.statement], Statement::BindCatch(_))
                {
                    return Err(conflict(name));
                }
                // A simple catch parameter may share the spelling of a var.
                // The declaration is hoisted, its initializer targets the catch binding.
                if found.kind != Kind::Var {
                    plan.scopes[scope].names[i].referenced = true;
                    let spelling = found.spelling;
                    let mut parent = plan.scopes[scope].parent;
                    while let Some((other, j)) = plan.lookup_in(parent, spelling) {
                        let b = plan.scopes[other].names[j];
                        if b.kind == Kind::Var {
                            break;
                        }
                        if other == 0 || !matches!(statements[b.statement], Statement::BindCatch(_))
                        {
                            return Err(conflict(name));
                        }
                        parent = plan.scopes[other].parent;
                    }
                }
            }
            // Each expression is appended in postorder, including both arms.
            // Preallocate an absent bit only for possible sloppy global writes.
            let last = match stmt {
                Statement::Enumerate { source: i, .. }
                | Statement::Loop { step: Some(i), .. }
                | Statement::Loop { test: Some(i), .. }
                | Statement::EndLoop(Some(i))
                | Statement::Declare { init: Some(i), .. }
                | Statement::Expression(i)
                | Statement::Throw(i)
                | Statement::Switch(i)
                | Statement::Case(Some(i))
                | Statement::If(i)
                | Statement::Return(Some(i)) => i,
                _ => continue,
            };
            for node in &nodes[first..=last] {
                if let Form::Function(i) = node.form {
                    if functions[i].kind != FunctionKind::Declaration {
                        plan.sites[i] = plan.scope;
                    }
                }
                if let Form::Object {
                    duplicate: Some(span),
                    ..
                } = node.form
                {
                    return Err(conflict(span));
                }
                if matches!(node.form, Form::Name) {
                    if let Some((scope, i)) =
                        plan.lookup(node.span.in_text(source).expect("identifier"))
                    {
                        plan.scopes[scope].names[i].referenced = true;
                    }
                }
                if strict || shared {
                    continue;
                }
                if let Form::Assign { target, .. } = node.form {
                    let name = target.in_text(source).expect("name");
                    if !immutable(name)
                        && plan.lookup(name).is_none()
                        && plan.outer(name).is_none()
                        && plan.self_name != Some(name)
                        && !requires_realm(name)
                        && !plan.implicit.contains(&name)
                    {
                        if function.is_some() || !functions.is_empty() {
                            return Err(Error::Unsupported(target));
                        }
                        if plan.width() + 2 >= 256 {
                            return Err(Error::Limit(target));
                        }
                        plan.implicit
                            .try_reserve(1)
                            .map_err(|_| Error::Allocation)?;
                        plan.implicit.push(name);
                    }
                }
            }
            first = last + 1;
        }
        plan.projections(source, nodes, statements, functions, &captured)?;
        // An unshadowed direct eval and dynamic realm lookups are not
        // expressible in this static layout.
        for i in 0..plan.scopes.len() {
            let mut slot = if i == 0 {
                function.map_or(0, |f| 2 + f.parameters.len() as u16)
                    + u16::from(plan.parameter_arguments.is_some())
            } else {
                plan.scopes[plan.scopes[i].parent].end
            };
            let dynamic = plan.scopes[i].case_block;
            for b in &mut plan.scopes[i].names {
                if shared && i == 0 && function.is_none() {
                    if requires_realm(b.spelling) {
                        return Err(Error::Unsupported(b.span));
                    }
                    continue;
                }
                if dynamic
                    || captured.binary_search(&b.spelling).is_ok()
                        && (function.is_some() || !immutable(b.spelling))
                {
                    b.cell = Some(u8::try_from(plan.cells).map_err(|_| Error::Limit(b.span))?);
                    plan.cells += 1;
                } else if b.referenced {
                    if let Some(input) = b.input {
                        b.slot = Some(input);
                        continue;
                    }
                    // Reserve space for the completion value and implicit names.
                    if slot + 2 * plan.implicit.len() as u16 >= 255 {
                        return Err(Error::Limit(b.span));
                    }
                    b.slot = Some(slot as u8);
                    slot += 1;
                }
            }
            plan.scopes[i].end = slot;
            plan.max_local = plan.max_local.max(slot);
        }
        if plan.parameter_children > 0 {
            plan.prepare_parameters(source, function.expect("parameter list"), statements)?;
        }
        plan.next = 0;
        Ok(plan)
    }

    pub fn advance(&mut self, index: usize, stmt: Statement) {
        self.statement = index;
        match stmt {
            Statement::Enter => {
                self.next += 1;
                self.scope = self.next;
            }
            Statement::Exit => self.scope = self.scopes[self.scope].parent,
            _ => {}
        }
    }
    // Cells are assigned consecutively per scope. Register-only blocks
    // never require an environment instruction, even inside a loop.
    pub fn cell_range(&self) -> Option<(u8, u8)> {
        let mut keys = self.scopes[self.scope].names.iter().filter_map(|b| b.cell);
        let first = keys.next()?;
        Some((first, keys.next_back().unwrap_or(first)))
    }
    pub fn has_script_declarations(&self) -> bool {
        self.shared && !self.is_function && !self.scopes[0].names.is_empty()
    }
    pub fn declarations(
        &self,
        source: &str,
        statements: &[Statement],
    ) -> Result<Vec<(Kind, Span)>, Error> {
        let mut order = Vec::new();
        debug_assert!(self.has_script_declarations());
        // Keep the binding table sorted for lookup. Global property order
        // follows the last declarations of functions, then the first vars.
        let names = &self.scopes[0].names;
        order
            .try_reserve_exact(names.len())
            .map_err(|_| Error::Allocation)?;
        let mut positions = Vec::new();
        positions
            .try_reserve_exact(names.len())
            .map_err(|_| Error::Allocation)?;
        positions.extend(
            names
                .iter()
                .map(|b| (if b.kind == Kind::Var { 2 } else { 0 }, b.statement)),
        );
        for (pc, stmt) in statements.iter().enumerate() {
            if let Statement::Function { name, .. } = stmt {
                let text = name.in_text(source).expect("function declaration");
                let i = names
                    .binary_search_by_key(&text, |b| b.spelling)
                    .map_err(|_| Error::Unsupported(*name))?;
                positions[i] = (1, pc);
            }
        }
        positions.sort_unstable();
        for (_, pc) in positions {
            order.push(match statements[pc] {
                Statement::Declare { kind, name, .. } => (kind, name),
                Statement::Function { name, .. } => (Kind::Var, name),
                _ => unreachable!("top-level declaration"),
            });
        }
        Ok(order)
    }
    pub fn shared_binding(&self, name: &str) -> bool {
        self.shared && !self.is_function && self.lookup(name).is_some_and(|(scope, _)| scope == 0)
    }
    pub fn width(&self) -> u16 {
        self.max_local + self.implicit.len() as u16 * 2
    }
    fn outer(&self, name: &str) -> Option<Cell> {
        self.parent
            .binary_search_by_key(&name, |(s, _)| *s)
            .ok()
            .map(|i| self.parent[i].1)
    }
    // Keep each queued child proportional to the names its subtree mentions.
    // Do not clone a wide enclosing environment into every sibling.
    pub fn child(
        &self,
        index: usize,
        source: &'s str,
        child: &Function,
    ) -> Result<Outer<'s>, Error> {
        // The current plan has already validated every declaration. With
        // neither cells nor inherited names there is nothing for a child
        // to capture. Avoid scanning and sorting its subtree a second time.
        if self.cells == 0 && self.parent.is_empty() && self.receiver.is_none() {
            return Ok(Vec::new());
        }
        let mut used = Vec::new();
        descendants(source, core::slice::from_ref(child), &mut used)?;
        if needs_receiver(child) {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push("this");
        }
        used.sort_unstable();
        used.dedup();
        let mut visible = Vec::new();
        for name in used {
            if name == "this" {
                let c = self.receiver.expect("lexical receiver");
                visible.try_reserve(1).map_err(|_| Error::Allocation)?;
                visible.push((
                    name,
                    Cell {
                        depth: c.depth + 1,
                        ..c
                    },
                ));
                continue;
            }
            let cell = if let Some(binding) = self.child_binding(index, name) {
                let Some(c) = binding else { continue };
                c
            } else if self.self_name == Some(name) {
                Cell {
                    depth: 1,
                    index: self.self_cell.expect("captured name"),
                    constant: true,
                    identity: true,
                }
            } else if let Some(c) = self.outer(name) {
                Cell {
                    depth: c
                        .depth
                        .checked_add(1)
                        .ok_or(Error::Limit(Span { start: 0, end: 0 }))?,
                    ..c
                }
            } else {
                continue;
            };
            visible.try_reserve(1).map_err(|_| Error::Allocation)?;
            visible.push((name, cell));
        }
        Ok(visible)
    }
    pub fn initialize(&self, words: &mut Vec<u32>, tmp: u8) -> Result<(), Error> {
        if let Some(Cell {
            depth: 0, index, ..
        }) = self.receiver
        {
            words.push(Op::Receiver.abc(tmp, 0, 0));
            words.push(Op::InitCell.abc(tmp, 0, index));
        }
        if let Some(c) = self.self_cell {
            words.push(Op::InitCell.abc(0, 0, c));
        }
        let root = &self.scopes[0];
        if !self.is_function
            && root
                .names
                .iter()
                .any(|b| b.kind != Kind::Var && immutable(b.spelling))
        {
            words.push(Exception::SyntaxError.raise());
        }
        for b in &root.names {
            if b.kind == Kind::Var && b.input.is_none() && self.projection(b.spelling).is_none() {
                if !self.is_function && requires_realm(b.spelling) {
                    return Err(Error::Unsupported(b.span));
                }
                if let Some(c) = b.cell {
                    words.push(Op::Empty.abc(tmp, 0, 0));
                    words.push(Op::InitCell.abc(tmp, 0, c));
                } else if self.is_function || !immutable(b.spelling) {
                    if let Some(slot) = b.slot {
                        words.push(Op::Empty.abc(slot, 0, 0))
                    }
                }
            }
        }
        for value in (self.max_local..self.width()).step_by(2) {
            words.push(Op::Empty.abc(value as u8, 0, 0));
            words.push(Op::True.abc(value as u8 + 1, 0, 0));
        }
        Ok(())
    }
    /// Defaults and rest construction have already updated the input registers.
    /// Captures and mapped arguments need a cell. All other formals stay in place.
    pub fn bind_inputs(&self, words: &mut Vec<u32>, arguments: u8) {
        for b in &self.scopes[0].names {
            if let (Some(input), Some(cell)) = (b.input, b.cell) {
                if let Some(src) = self.parameter_cell(usize::from(input - 2)) {
                    if src == cell {
                        continue;
                    }
                    words.push(Op::LoadCell.abc(input, 0, src));
                }
                words.push(Op::InitCell.abc(input, 0, cell));
                if self.mapped {
                    // A mapped list is simple, so no defaults can overwrite arguments.
                    words.push(Op::MapArgument.abc(arguments, input - 2, cell));
                }
            }
        }
    }
    fn lookup(&self, name: &str) -> Option<(usize, usize)> {
        self.lookup_in(self.scope, name)
    }
    fn lookup_in(&self, mut i: usize, name: &str) -> Option<(usize, usize)> {
        loop {
            let scope = &self.scopes[i];
            if let Ok(n) = scope.names.binary_search_by(|b| b.spelling.cmp(name)) {
                return Some((i, n));
            }
            if i == 0 {
                return None;
            }
            i = scope.parent;
        }
    }
    pub fn slot(&self, name: &str) -> Option<u8> {
        let (scope, i) = self.lookup(name).expect("declaration");
        self.scopes[scope].names[i].slot
    }
    pub fn binding(&self, name: &str) -> Option<u8> {
        let (scope, i) = self.lookup(name).expect("declaration");
        self.scopes[scope].names[i].cell
    }
    pub fn restricted(&self, name: &str) -> bool {
        !self.is_function && immutable(name)
    }
    pub fn resolve(&self, name: &str, span: Span) -> Result<Access, Error> {
        if let Some(index) = self.initializing {
            if let (Some(r), "arguments") = (self.parameter_arguments, name) {
                return Ok(self.parameter_access(r, self.parameter_arguments_cell));
            }
            if let Some(i) = self.parameters.iter().position(|n| *n == name) {
                return Ok(if i >= index {
                    Access::BeforeInit
                } else {
                    self.parameter_access((i + 2) as u8, self.parameter_cell(i))
                });
            }
        }
        if let Some((scope, i)) = self
            .lookup(name)
            .filter(|_| self.initializing.is_none() || (self.arguments && name == "arguments"))
        {
            let b = self.scopes[scope].names[i];
            if let Some(index) = b.cell {
                return Ok(Access::Cell(Cell {
                    index,
                    depth: 0,
                    constant: b.kind == Kind::Const,
                    identity: false,
                }));
            }
            if !self.is_function && b.kind == Kind::Var && immutable(name) {
                return Ok(Access::Immutable);
            }
            if self.shared && !self.is_function && scope == 0 {
                return Ok(Access::ScriptName);
            }
            let r = b.slot.expect("referenced binding");
            // Declarations are block items. A branch cannot skip the
            // initialization of a binding visible after its own block.
            return Ok(if b.kind != Kind::Var && b.statement >= self.statement {
                Access::BeforeInit
            } else if b.kind == Kind::Const {
                Access::Constant(r)
            } else {
                Access::Local(r)
            });
        }
        if self.self_name == Some(name) {
            return Ok(Access::Identity);
        }
        if let Some(cell) = self.outer(name) {
            return Ok(Access::Cell(cell));
        }
        if immutable(name) {
            return Ok(Access::Immutable);
        }
        if matches!(
            name,
            "Object"
                | "Function"
                | "String"
                | "JSON"
                | "ArrayBuffer"
                | "DataView"
                | "Uint8Array"
                | "Math"
                | "isFinite"
                | "isNaN"
                | "Number"
                | "Boolean"
                | "BigInt"
                | "Symbol"
                | "Iterator"
                | "Array"
                | "Error"
                | "TypeError"
                | "RangeError"
                | "SyntaxError"
                | "ReferenceError"
                | "URIError"
                | "EvalError"
        ) {
            return Ok(Access::Global);
        }
        if requires_realm(name) {
            return Err(Error::Unsupported(span));
        }
        if self.shared {
            return Ok(Access::ScriptName);
        }
        if let Some(i) = self.implicit.iter().position(|n| *n == name) {
            let value = self.max_local as u8 + 2 * i as u8;
            return Ok(Access::Implicit {
                value,
                absent: value + 1,
            });
        }
        Ok(Access::Missing)
    }
}
