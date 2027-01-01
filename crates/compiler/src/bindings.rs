//! Scope layout for a closed Script. Every declaration is visited before
//! lowering any executable word. Unescaped names borrow their source slices.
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
    simple_catch: Option<Span>,
    object: Option<u8>,
    entry: usize,
    functions: Vec<(Span, usize)>,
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
    pub parameter: bool,
    pub element: Option<u16>,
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

// Class expressions can appear in loops or escape through a computed
// key. All methods from one evaluation see the same immutable name.
struct ClassName<'s> {
    spelling: &'s str,
    span: Span,
    end: u32,
    children: (usize, usize),
    index: Option<u8>,
    element: Option<u16>,
}
#[derive(Clone, Copy)]
pub(super) struct FieldLayout {
    owner: u32,
    constructor: u16,
    instance: Option<u16>,
    statics: Option<u16>,
    pub first: u8,
    pub last: u8,
    pub packed: bool,
}
impl FieldLayout {
    pub fn key(&self, offset: u16) -> u8 {
        self.first + u8::from(self.instance.is_some()) + if self.packed { 0 } else { offset as u8 }
    }
}

pub(super) struct ObjectScope<'s> {
    pub depth: u8,
    pub index: u8,
    pub blocked: Vec<&'s str>,
}
#[derive(Default)]
pub(super) struct Plan<'s> {
    pub objects: Vec<ObjectScope<'s>>,
    has_object_scopes: bool,
    scopes: Vec<Scope<'s>>,
    implicit: Vec<&'s str>,
    max_local: u16,
    scope: usize,
    next: usize,
    statement: usize,
    pub strict: bool,
    pub arguments: bool,
    pub input_shift: u8,
    parameter_arguments: Option<u8>,
    parameter_arguments_cell: Option<u8>,
    copy_arguments: bool,
    parameter_children: usize,
    parameter_cells: Vec<Option<u8>>,
    self_cell: Option<u8>,
    classes: Vec<ClassName<'s>>,
    fields: Vec<FieldLayout>,
    pub home_slot: Option<u8>,
    pub receiver: Option<Cell>,
    pub target: Option<Cell>,
    pub mapped: bool,
    pub cells: u16,
    is_function: bool,
    pub module: bool,
    shared: bool,
    pub evaluation: bool,
    pub nested_script: bool,
    field_eval: bool,
    derived_eval: bool,
    pub open_variables: bool,
    pub separate_body_variables: bool,
    parameter_variables: bool,
    separate_formals: bool,
    pub dynamic_chain: bool,
    eval_access: Vec<EvalAccess>,
    self_name: Option<&'s str>,
    parent: Outer<'s>,
    sites: Vec<usize>,
    legacy_updates: Vec<usize>,
    parameters: Vec<&'s str>,
    projections: Vec<projections::Candidate<'s>>,
    pub initializing: Option<usize>,
}

pub(super) fn conflict(span: Span) -> Error {
    Error::Syntax(ruvex_syntax::Error {
        at: span.start,
        kind: ruvex_syntax::ErrorKind::InvalidBinding,
    })
}

fn immutable(name: &str) -> bool {
    matches!(name, "NaN" | "Infinity" | "undefined")
}

// Unsupported intrinsics cannot be treated as unresolvable references.
/// Names supplied by the standard realm, excluding optional host services.
pub fn realm_global(name: &str) -> bool {
    immutable(name) || requires_realm(name)
}

// Keep reflection and the compiler's fast spelling test in sync.
const fn ascii_units<const N: usize>(name: &str) -> [u16; N] {
    assert!(name.is_ascii() && name.len() == N);
    let mut result = [0; N];
    let mut i = 0;
    while i < N {
        result[i] = name.as_bytes()[i] as u16;
        i += 1;
    }
    result
}

macro_rules! is_name {
    ($key:expr, $name:literal) => {
        $key == const { ascii_units::<{ $name.len() }>($name) }
    };
}

macro_rules! realm_names {
    ($($name:literal),+ $(,)?) => {
        pub const REALM_NAMES: &[&str] = &["NaN", "Infinity", "undefined", $($name),+];
        /// Compare VM text directly with the same vocabulary as the parser.
        pub fn realm_global_utf16(key: &[u16]) -> bool {
            is_name!(key, "NaN") || is_name!(key, "Infinity") || is_name!(key, "undefined")
                $(|| is_name!(key, $name))+
        }
        fn requires_realm(name: &str) -> bool {
            matches!(name, $($name)|+)
        }
    };
}
realm_names! {
    "globalThis",
    "eval",
    "isFinite",
    "isNaN",
    "parseFloat",
    "parseInt",
    "decodeURI",
    "decodeURIComponent",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "unescape",
    "Array",
    "ArrayBuffer",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "Error",
    "AggregateError",
    "EvalError",
    "FinalizationRegistry",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Function",
    "Int8Array",
    "Int16Array",
    "Int32Array",
    "Map",
    "Number",
    "Object",
    "Promise",
    "Proxy",
    "RangeError",
    "ReferenceError",
    "RegExp",
    "Set",
    "SharedArrayBuffer",
    "String",
    "Symbol",
    "SyntaxError",
    "TypeError",
    "URIError",
    "Uint8Array",
    "Uint8ClampedArray",
    "Uint16Array",
    "Uint32Array",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "Atomics",
    "JSON",
    "Math",
    "Reflect",
    "Iterator",
    "AsyncDisposableStack",
    "DisposableStack",
    "SuppressedError",
    "Temporal",
}

// Inherited properties do not reserve names in a script's declarative
// environment. Nested functions must look up these bindings at run time.
pub(super) fn inherited_name(name: &str) -> bool {
    matches!(
        name,
        "constructor"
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
fn has_direct_eval(source: &Source, nodes: &[Node]) -> bool {
    nodes.iter().any(|node| {
        let Form::Call { callee, last } = node.form else {
            return false;
        };
        matches!(nodes[callee].form, Form::Name)
            && nodes[callee].span.spelling(source) == Some("eval")
            && functions::may_evaluate(nodes, last)
    })
}
fn nested_eval(source: &Source, f: &Function) -> bool {
    has_direct_eval(source, &f.body.nodes)
        || f.body
            .functions
            .iter()
            .any(|child| nested_eval(source, child))
}
fn needs_receiver(source: &Source, f: &Function) -> bool {
    f.kind == FunctionKind::Arrow
        && (f
            .body
            .nodes
            .iter()
            .any(|n| matches!(n.form, Form::This | Form::Super))
            || has_direct_eval(source, &f.body.nodes)
            || f.body.functions.iter().any(|f| needs_receiver(source, f)))
}

fn needs_target(f: &Function) -> bool {
    f.kind == FunctionKind::Arrow
        && (f
            .body
            .nodes
            .iter()
            .any(|n| matches!(n.form, Form::NewTarget))
            || f.body.functions.iter().any(needs_target))
}

// Formal names are bound throughout the entry expressions and body, even
// before initialization. References in further nested closures can reach
// these bindings, never a same-named variable outside this function. Keep
// names accumulated from siblings intact. Body declarations are different:
// they cannot shadow an outer reference in an entry expression.
#[inline(never)]
fn remove_formals<'s>(
    source: &'s Source<'s>,
    bindings: &[Span],
    start: usize,
    out: &mut Vec<&'s str>,
) -> Result<(), Error> {
    let mut wide = Vec::new();
    if bindings.len() > 4 {
        wide.try_reserve_exact(bindings.len())
            .map_err(|_| Error::Allocation)?;
        wide.extend(
            bindings
                .iter()
                .map(|span| span.spelling(source).expect("formal")),
        );
        wide.sort_unstable();
    }
    for i in (start..out.len()).rev() {
        let name = out[i];
        let bound = if wide.is_empty() {
            bindings
                .iter()
                .any(|span| span.spelling(source) == Some(name))
        } else {
            wide.binary_search(&name).is_ok()
        };
        if bound {
            out.swap_remove(i);
        }
    }
    Ok(())
}

fn descendants<'s>(
    source: &'s Source<'s>,
    functions: &[Function],
    out: &mut Vec<&'s str>,
) -> Result<(), Error> {
    for f in functions {
        let leaf = f.body.functions.is_empty() && f.bindings.len() <= 4;
        let start = out.len();
        for n in &f.body.nodes {
            if matches!(n.form, Form::Name | Form::Private) {
                let name = n.span.spelling(source).expect("name");
                if leaf && f.bindings.iter().any(|s| s.spelling(source) == Some(name)) {
                    continue;
                }
                out.try_reserve(1).map_err(|_| Error::Allocation)?;
                out.push(name);
            }
        }
        if !f.body.functions.is_empty() {
            descendants(source, &f.body.functions, out)?;
        }
        if !leaf && start < out.len() && !f.bindings.is_empty() {
            remove_formals(source, &f.bindings, start, out)?;
        }
    }
    Ok(())
}
impl<'s> Plan<'s> {
    pub fn build(
        source: &'s Source<'s>,
        nodes: &[Node],
        statements: &[Statement],
        strict: bool,
        functions: &[Function],
        function: Option<&Function>,
        context: (Outer<'s>, bool, u16, bool, bool),
    ) -> Result<Self, Error> {
        let (parent, shared, base, module, evaluation) = context;
        let mut plan = Self {
            module,
            shared,
            evaluation,
            cells: base,
            strict,
            parent,
            is_function: function.is_some(),
            self_name: function
                .filter(|f| f.kind == FunctionKind::Expression)
                .and_then(|f| f.name)
                .and_then(|s| s.spelling(source)),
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
        } else if function.is_some_and(|f| f.kind.derived()) {
            // The derived activation owns this, new.target and the active
            // constructor, even when an arrow outlives the activation.
            plan.receiver = Some(Cell {
                depth: 0,
                index: 0,
                constant: true,
                identity: false,
                parameter: false,
                element: None,
            });
            plan.cells = 3;
        } else if functions.iter().any(|f| needs_receiver(source, f)) {
            plan.receiver = Some(Cell {
                depth: 0,
                index: u8::try_from(base).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?,
                constant: true,
                identity: false,
                parameter: false,
                element: None,
            });
            plan.cells += 1;
        }
        plan.derived_eval = function.is_some_and(|f| f.kind.derived())
            || plan.outer("[[DerivedConstructor]]").is_some();
        plan.field_eval = function
            .is_some_and(|f| f.kind == FunctionKind::Method && f.source.is_none())
            || plan.outer("[[FieldTarget]]").is_some();
        if function.is_some_and(|f| f.kind == FunctionKind::Arrow)
            || evaluation && (plan.outer("new.target").is_some() || plan.field_eval)
        {
            plan.target = plan
                .outer("new.target")
                .or_else(|| plan.outer("[[FieldTarget]]"));
        } else if function.is_some_and(|f| f.kind.derived()) {
            plan.target = Some(Cell {
                depth: 0,
                index: 1,
                constant: true,
                identity: false,
                parameter: false,
                element: None,
            });
        } else if functions.iter().any(needs_target)
            || function.is_some()
                && (has_direct_eval(source, nodes)
                    || functions
                        .iter()
                        .any(|f| f.kind == FunctionKind::Arrow && nested_eval(source, f)))
        {
            let index =
                u8::try_from(plan.cells).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?;
            plan.target = Some(Cell {
                depth: 0,
                index,
                constant: true,
                identity: false,
                parameter: false,
                element: None,
            });
            plan.cells += 1;
        }
        // A renewed slot snapshots one home object per method definition.
        // Other captures in this environment continue to share their cells.
        if functions
            .iter()
            .any(|f| f.uses_home && f.kind != FunctionKind::Arrow)
        {
            plan.home_slot = Some(
                u8::try_from(plan.cells).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?,
            );
            plan.cells += 1;
        }
        let mut captured = Vec::new();
        if !functions.is_empty() {
            descendants(source, functions, &mut captured)?;
            captured.sort_unstable();
            captured.dedup();
        }
        let potential_eval =
            has_direct_eval(source, nodes) || functions.iter().any(|f| nested_eval(source, f));
        if evaluation && plan.outer("this").is_some() {
            plan.receiver = plan.outer("this");
        } else if potential_eval
            && plan.receiver.is_none()
            && function.is_some_and(|f| f.kind != FunctionKind::Arrow)
        {
            let index =
                u8::try_from(plan.cells).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?;
            plan.receiver = Some(Cell {
                depth: 0,
                index,
                constant: true,
                identity: false,
                parameter: false,
                element: None,
            });
            plan.cells += 1;
        }
        if let Some(f) = function {
            // Each consumed argument frees one register. Only the maximum
            // excess of initialized names over consumed inputs needs space.
            plan.input_shift = f
                .patterns
                .iter()
                .map(|p| p.bindings_end.saturating_sub(p.position + 1))
                .max()
                .unwrap_or(0) as u8;
            let limit = 2 + f.arity() + usize::from(plan.input_shift);
            if limit >= 256 {
                return Err(Error::Limit(
                    f.bindings
                        .first()
                        .copied()
                        .unwrap_or_else(|| f.patterns[0].span),
                ));
            }
            if f.parameter_nodes != 0 {
                for node in &nodes[..f.parameter_nodes] {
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
                    .try_reserve_exact(f.bindings.len())
                    .map_err(|_| Error::Allocation)?;
                plan.parameters.extend(
                    f.bindings
                        .iter()
                        .map(|p| p.spelling(source).expect("formal")),
                );
            }
            if plan
                .self_name
                .is_some_and(|n| potential_eval || captured.binary_search(&n).is_ok())
            {
                plan.self_cell = Some(plan.new_cell(f.name.expect("named expression"))?);
            }
            let names = &mut plan.scopes[0].names;
            names
                .try_reserve(f.bindings.len())
                .map_err(|_| Error::Allocation)?;
            for &span in &f.bindings {
                names.push(Binding {
                    spelling: span.spelling(source).expect("param"),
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
                        entry: statement,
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
                        Statement::Function {
                            block: true, index, ..
                        } => {
                            plan.sites[index] = plan.scope;
                            let items = &mut plan.scopes[plan.scope].functions;
                            items.try_reserve(1).map_err(|_| Error::Allocation)?;
                            items.push((name, index));
                            Kind::Let
                        }
                        Statement::Function { .. } if module => Kind::Let,
                        _ => Kind::Var,
                    };
                    if matches!(stmt, Statement::BindCatch(Some(_))) {
                        plan.scopes[plan.scope].simple_catch = Some(name);
                    }
                    let owner = if kind == Kind::Var { 0 } else { plan.scope };
                    let spelling = name.spelling(source).expect("identifier");
                    // Block functions are initialized before the first statement.
                    let statement = if matches!(stmt, Statement::Function { block: true, .. }) {
                        plan.scopes[owner].entry
                    } else {
                        statement
                    };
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
            let mentioned = potential_eval
                || nodes.iter().any(|n| {
                    matches!(n.form, Form::Name) && n.span.spelling(source) == Some("arguments")
                })
                || captured.binary_search(&"arguments").is_ok();
            let shadowed = f.bindings.iter().any(|s| s.spelling(source)==Some("arguments"))
                || names.iter().any(|b| b.spelling == "arguments" && b.kind != Kind::Var)
                || statements.iter().any(|stmt| matches!(stmt,Statement::Function{name,block:false,..} if name.spelling(source)==Some("arguments")));
            let separate_var = !shadowed && names.iter().any(|b| b.spelling == "arguments");
            if (shadowed || separate_var)
                && !plan.parameters.contains(&"arguments")
                && f.parameter_nodes != 0
                && {
                    potential_eval
                        || nodes[..f.parameter_nodes].iter().any(|n| {
                            matches!(n.form, Form::Name)
                                && n.span.spelling(source) == Some("arguments")
                        })
                        || plan.parameter_children > 0
                            && captured.binary_search(&"arguments").is_ok()
                }
            {
                plan.parameter_arguments = Some(2 + f.arity() as u8 + plan.input_shift);
                plan.copy_arguments = separate_var;
            }
            if mentioned && !shadowed && !plan.copy_arguments {
                plan.arguments = true;
                plan.mapped = !strict
                    && f.patterns.is_empty()
                    && !f.rest
                    && f.defaults.iter().all(Option::is_none);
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
                        .try_reserve(f.bindings.len())
                        .map_err(|_| Error::Allocation)?;
                    captured.extend(
                        f.bindings
                            .iter()
                            .map(|p| p.spelling(source).expect("formal")),
                    );
                    captured.sort_unstable();
                    captured.dedup();
                }
            }
        }
        // Validate all declared names, including unused ones. Sorting bounds
        // duplicate detection and avoids quadratic lookup on long lists.
        for scope in &mut plan.scopes {
            // Sloppy blocks permit repeated ordinary functions. Instantiate
            // the last declaration once even if its binding is captured.
            if !strict && scope.functions.len() > 1 {
                scope.functions.sort_unstable_by_key(|(span, id)| {
                    (span.spelling(source), core::cmp::Reverse(*id))
                });
                for pair in scope.functions.windows(2) {
                    let [(a, i), (b, j)] = pair else {
                        unreachable!()
                    };
                    if a.spelling(source) == b.spelling(source)
                        && (functions[*i].generator
                            || functions[*j].generator
                            || functions[*i].asynchronous
                            || functions[*j].asynchronous)
                    {
                        return Err(conflict(*a));
                    }
                }
                scope
                    .functions
                    .dedup_by_key(|(span, _)| span.spelling(source));
            }
            scope
                .names
                .sort_unstable_by_key(|b| (b.spelling, b.statement));
            for pair in scope.names.windows(2) {
                let [a, b] = pair else { unreachable!() };
                if a.spelling == b.spelling && (a.kind != Kind::Var || b.kind != Kind::Var) {
                    if !strict
                        && !scope.functions.is_empty()
                        && a.statement == scope.entry
                        && b.statement == scope.entry
                    {
                        continue;
                    }
                    return Err(conflict(b.span));
                }
            }
            scope.names.dedup_by_key(|b| b.spelling);
        }
        // After coalescing var declarations, the last duplicate formal wins.
        // The verifier and call protocol initialize missing inputs to undefined.
        if let Some(f) = function {
            for (index, span) in f.bindings.iter().enumerate() {
                let (_, i) = plan
                    .lookup(span.spelling(source).expect("formal"))
                    .expect("declared");
                plan.scopes[0].names[i].input = Some(2 + index as u8);
            }
        }
        if !strict {
            plan.legacy_functions(source, statements, functions)?;
        }
        if plan.arguments {
            let (_, i) = plan.lookup("arguments").expect("created binding");
            plan.scopes[0].names[i].referenced = true;
        }
        let mut first = function.map_or(0, |f| f.parameter_nodes);
        for (index, &stmt) in statements.iter().enumerate() {
            plan.advance(index, stmt);
            if matches!(stmt, Statement::Enter)
                && matches!(
                    statements.get(index.wrapping_sub(1)),
                    Some(Statement::CatchPattern { .. })
                )
            {
                // Parameter initialization and body evaluation use separate
                // scopes, but their directly declared names must be disjoint.
                let scope = &plan.scopes[plan.scope];
                let parameters = &plan.scopes[scope.parent].names;
                for b in &scope.names {
                    if parameters
                        .binary_search_by_key(&b.spelling, |p| p.spelling)
                        .is_ok()
                    {
                        return Err(conflict(b.span));
                    }
                }
            }
            if let Statement::Declare {
                kind: Kind::Var,
                name,
                ..
            } = stmt
            {
                let (scope, i) = plan
                    .lookup(name.spelling(source).expect("name"))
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
                Statement::CatchPattern { nodes_end, .. } if first < nodes_end => nodes_end - 1,
                Statement::Enumerate { source: i, .. }
                | Statement::Unpack { source: i, .. }
                | Statement::Loop { step: Some(i), .. }
                | Statement::Loop { test: Some(i), .. }
                | Statement::EndLoop(Some(i))
                | Statement::Declare { init: Some(i), .. }
                | Statement::Expression(i)
                | Statement::Throw(i)
                | Statement::Switch(i)
                | Statement::Case(Some(i))
                | Statement::With(i)
                | Statement::If(i)
                | Statement::Return(Some(i)) => i,
                _ => continue,
            };
            for node in &nodes[first..=last] {
                if let Form::Function(i) = node.form
                    && functions[i].kind != FunctionKind::Declaration
                {
                    plan.sites[i] = plan.scope;
                }
                if let Form::Object {
                    duplicate: Some(span),
                    ..
                } = node.form
                {
                    return Err(conflict(span));
                }
                if matches!(node.form, Form::Name)
                    && let Some((scope, i)) =
                        plan.lookup(node.span.spelling(source).expect("identifier"))
                {
                    plan.scopes[scope].names[i].referenced = true;
                }
                if strict || shared {
                    continue;
                }
                if let Form::Assign { target, .. }
                | Form::PatternStep(ruvex_syntax::Pattern::WriteName { target, .. }) = node.form
                {
                    let name = target.spelling(source).expect("name");
                    if !immutable(name)
                        && plan.lookup(name).is_none()
                        && plan.outer(name).is_none()
                        && plan.self_name != Some(name)
                        && !requires_realm(name)
                        && !inherited_name(name)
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

        plan.separate_formals = function.is_some_and(Function::has_parameter_expressions);
        plan.open_variables = function.is_some() && !strict && has_direct_eval(source, nodes);
        // A default expression can create a closure or declare variables
        // through eval before the body variable environment exists.
        plan.parameter_variables = plan.open_variables
            && function.is_some_and(|f| has_direct_eval(source, &nodes[..f.parameter_nodes]));
        plan.separate_body_variables =
            plan.open_variables && (plan.parameter_children != 0 || plan.parameter_variables);
        if !module && !potential_eval {
            plan.projections(source, nodes, statements, functions, &captured)?;
        }
        // A dynamic source can name bindings absent from static references.
        for i in 0..plan.scopes.len() {
            let mut slot = if i == 0 {
                function.map_or(0, |f| 2 + f.arity() as u16 + u16::from(plan.input_shift))
                    + u16::from(plan.parameter_arguments.is_some())
            } else {
                plan.scopes[plan.scopes[i].parent].end
            };
            let dynamic = plan.scopes[i].case_block;
            for b in &mut plan.scopes[i].names {
                if shared
                    && i == 0
                    && function.is_none()
                    && (!evaluation || (!strict && b.kind == Kind::Var))
                {
                    if b.kind == Kind::Var
                        && requires_realm(b.spelling)
                        && !realm_global(b.spelling)
                    {
                        return Err(Error::Unsupported(b.span));
                    }
                    continue;
                }
                if dynamic
                    || potential_eval
                    || (module && i == 0)
                    || captured.binary_search(&b.spelling).is_ok()
                        && (function.is_some() || evaluation || !immutable(b.spelling))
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
        if plan.open_variables {
            plan.cells = plan.cells.max(1)
        }
        if plan.parameter_children > 0
            || potential_eval && function.is_some_and(|f| f.parameter_nodes != 0)
        {
            plan.prepare_parameters(source, function.expect("parameter list"), statements)?;
        }
        if functions.iter().any(|f| f.kind.constructor()) {
            // A frame with many class keys can exceed the one-byte cell
            // operand even if no individual class fills the frame.
            let demand = nodes
                .iter()
                .map(|node| match node.form {
                    Form::Class {
                        keys,
                        name,
                        instance,
                        ..
                    } => {
                        usize::from(keys)
                            + usize::from(instance.is_some())
                            + usize::from(name.is_some_and(|n| {
                                captured
                                    .binary_search(&n.spelling(source).expect("class name"))
                                    .is_ok()
                            }))
                    }
                    _ => 0,
                })
                .sum::<usize>();
            let pack = demand + usize::from(plan.cells) > usize::from(ruvex_bytecode::MAX_SLOTS);
            for node in nodes {
                if let Form::Class {
                    constructor,
                    instance,
                    statics,
                    keys,
                    private,
                    children,
                    ..
                } = node.form
                {
                    // A single closure runs all instance initializers. Keys
                    // with effects are captured once during class evaluation.
                    let packed = pack && keys > 1;
                    let count = (if packed { 1 } else { keys }) + u16::from(instance.is_some());
                    if count != 0 {
                        let first =
                            u8::try_from(plan.cells).map_err(|_| Error::Limit(node.span))?;
                        plan.cells += count;
                        let last =
                            u8::try_from(plan.cells - 1).map_err(|_| Error::Limit(node.span))?;
                        plan.fields.try_reserve(1).map_err(|_| Error::Allocation)?;
                        let layout = FieldLayout {
                            owner: node.span.start,
                            constructor,
                            instance,
                            statics,
                            first,
                            last,
                            packed,
                        };
                        plan.fields.push(layout);
                        let mut next = private;
                        while let Some(i) = next {
                            let decl = nodes[i as usize];
                            let Form::PrivateDecl {
                                previous,
                                start,
                                first_child,
                                slot,
                            } = decl.form
                            else {
                                unreachable!()
                            };
                            plan.classes.try_reserve(1).map_err(|_| Error::Allocation)?;
                            plan.classes.push(ClassName {
                                spelling: decl.span.spelling(source).expect("private identifier"),
                                span: Span { start, end: start },
                                end: node.span.end,
                                children: (usize::from(first_child), usize::from(children.1)),
                                index: Some(layout.key(slot)),
                                element: packed.then_some(slot),
                            });
                            next = previous;
                        }
                    }
                }
                if let Form::Class {
                    name: Some(span),
                    children,
                    ..
                } = node.form
                {
                    let spelling = span.spelling(source).expect("class name");
                    // A reference in a key alone is a static TDZ error. Only
                    // closures require storage past this expression.
                    let index = if potential_eval || captured.binary_search(&spelling).is_ok() {
                        let slot = u8::try_from(plan.cells).map_err(|_| Error::Limit(span))?;
                        plan.cells += 1;
                        Some(slot)
                    } else {
                        None
                    };
                    plan.classes.try_reserve(1).map_err(|_| Error::Allocation)?;
                    plan.classes.push(ClassName {
                        spelling,
                        span,
                        end: node.span.end,
                        children: (usize::from(children.0), usize::from(children.1)),
                        index,
                        element: None,
                    });
                }
            }
        }
        // For equal spellings the inner class ends first. This keeps
        // lexical shadowing intact while allowing a lower-bound lookup.
        if plan.classes.len() > 1 {
            plan.classes.sort_unstable_by_key(|c| (c.spelling, c.end));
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
    // Annex B adds a var binding only if replacing the declaration by
    // a var would not cross an intervening lexical declaration. The
    // assignment is at the original declaration, not at block entry.
    fn legacy_functions(
        &mut self,
        source: &'s Source<'s>,
        statements: &[Statement],
        functions: &[Function],
    ) -> Result<(), Error> {
        let mut additions = Vec::new();
        for (pc, stmt) in statements.iter().enumerate() {
            let Statement::Function {
                block: true,
                name,
                index,
            } = *stmt
            else {
                continue;
            };
            if functions[index].generator || functions[index].asynchronous {
                continue;
            }
            let text = name.spelling(source).expect("function name");
            if self.is_function && text == "arguments" && !self.arguments {
                continue;
            }
            let site = self.sites[index];
            let mut parent = self.scopes[site].parent;
            // A simple catch parameter does not block a var declaration.
            let visible = loop {
                let found = self.lookup_in(parent, text);
                if let Some((scope, i)) = found
                    && scope != 0
                    && matches!(
                        statements[self.scopes[scope].names[i].statement],
                        Statement::BindCatch(Some(_))
                    )
                {
                    parent = self.scopes[scope].parent;
                    continue;
                }
                break found;
            };
            if let Some((scope, i)) = visible {
                let binding = self.scopes[scope].names[i];
                if binding.kind != Kind::Var || binding.input.is_some() {
                    continue;
                }
            } else {
                additions.try_reserve(1).map_err(|_| Error::Allocation)?;
                additions.push(Binding {
                    spelling: text,
                    kind: Kind::Var,
                    statement: pc,
                    span: name,
                    referenced: false,
                    slot: None,
                    input: None,
                    cell: None,
                });
            }
            let (_, local) = self.lookup_in(site, text).expect("lexical function");
            self.scopes[site].names[local].referenced = true;
            self.legacy_updates
                .try_reserve(1)
                .map_err(|_| Error::Allocation)?;
            self.legacy_updates.push(pc);
        }
        if !additions.is_empty() {
            let root = &mut self.scopes[0].names;
            root.try_reserve(additions.len())
                .map_err(|_| Error::Allocation)?;
            root.extend(additions);
            root.sort_unstable_by_key(|b| (b.spelling, b.statement));
            root.dedup_by_key(|b| b.spelling);
        }
        Ok(())
    }
    pub fn legacy_update(&self, pc: usize) -> bool {
        self.legacy_updates.binary_search(&pc).is_ok()
    }
    pub fn root_scope(&mut self) -> usize {
        core::mem::replace(&mut self.scope, 0)
    }
    pub fn restore_scope(&mut self, scope: usize) {
        self.scope = scope;
    }
    pub fn block_functions(&self) -> &[(Span, usize)] {
        &self.scopes[self.scope].functions
    }
    // Cells are assigned consecutively per scope. Register-only blocks
    // never require an environment instruction, even inside a loop.
    pub fn cell_range(&self) -> Option<(u8, u8)> {
        let mut keys = self.scopes[self.scope].names.iter().filter_map(|b| b.cell);
        let first = keys.next()?;
        Some((first, keys.next_back().unwrap_or(first)))
    }
    pub fn bind_eval_declarations(
        &mut self,
        bindings: &[(alloc::string::String, EvalAccess)],
    ) -> Result<(), Error> {
        self.eval_access
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::Allocation)?;
        self.eval_access.extend(bindings.iter().map(|v| v.1));
        if self.strict {
            return Ok(());
        }
        for b in &mut self.scopes[0].names {
            if b.kind != Kind::Var {
                continue;
            }
            let binding = self
                .parent
                .binary_search_by_key(&b.spelling, |v| v.0)
                .ok()
                .map(|i| self.parent[i].1.index);
            match binding.map(|i| (i, self.eval_access[usize::from(i)])) {
                Some((_, EvalAccess::Lexical | EvalAccess::LexicalConstant)) => {
                    return Err(conflict(b.span));
                }
                Some((i, EvalAccess::Variable | EvalAccess::CatchParameter)) => b.cell = Some(i),
                _ => {}
            }
        }

        Ok(())
    }
    fn catch_alias(&self, b: &Binding<'_>) -> bool {
        self.evaluation
            && b.kind == Kind::Var
            && b.cell.is_some_and(|i| {
                self.eval_access.get(usize::from(i)) == Some(&EvalAccess::CatchParameter)
            })
    }
    pub fn catch_variable(&self, name: &str) -> Option<u8> {
        if !self.catch_declaration(name) {
            return None;
        }
        self.parent.iter().find_map(|(key, cell)| {
            (key.strip_prefix("[[CatchVar]]") == Some(name)).then_some(cell.index)
        })
    }
    pub fn catch_declaration(&self, name: &str) -> bool {
        self.evaluation
            && self
                .lookup(name)
                .is_some_and(|(s, i)| s == 0 && self.catch_alias(&self.scopes[0].names[i]))
    }
    pub fn has_script_declarations(&self) -> bool {
        self.shared
            && !self.is_function
            && self.scopes[0]
                .names
                .iter()
                .any(|b| self.global_kind(b) || self.catch_alias(b))
    }
    pub fn declarations(
        &self,
        source: &Source,
        statements: &[Statement],
    ) -> Result<Vec<(Kind, Span, bool)>, Error> {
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
            if let Statement::Function {
                name, block: false, ..
            } = stmt
            {
                let text = name.spelling(source).expect("function declaration");
                let i = names
                    .binary_search_by_key(&text, |b| b.spelling)
                    .map_err(|_| Error::Unsupported(*name))?;
                positions[i] = (1, pc);
            }
        }
        positions.sort_unstable();
        for (tag, pc) in positions {
            if self.evaluation && tag == 0 {
                continue;
            }
            order.push(match statements[pc] {
                Statement::Declare { kind, name, .. } => (kind, name, false),
                // A legacy block function contributes only a var binding here.
                // Its value is assigned when the declaration is evaluated.
                Statement::Function { name, block, .. } => (Kind::Var, name, !block),
                _ => unreachable!("top-level declaration"),
            });
        }
        Ok(order)
    }
    // At a Script root the lexical and variable environments
    // already coincide with the realm's global environments.
    pub fn global_eval_site(&self) -> bool {
        if !self.objects.is_empty()
            || !self.shared
            || self.module
            || self.is_function
            || !self.parent.is_empty()
        {
            return false;
        }
        let mut scope = self.scope;
        while scope != 0 {
            let block = &self.scopes[scope];
            if block.object.is_some() || !block.names.is_empty() {
                return false;
            }
            scope = block.parent;
        }
        !self.evaluation || self.scopes[0].names.iter().all(|b| self.global_kind(b))
    }
    fn catch_allows_var(&self, scope: usize, b: &Binding<'_>) -> bool {
        if self.scopes[scope].simple_catch != Some(b.span) {
            return false;
        }
        let mut at = scope;
        while at != 0 {
            let Some((outer, index)) = self.lookup_in(self.scopes[at].parent, b.spelling) else {
                break;
            };
            let binding = &self.scopes[outer].names[index];
            if self.scopes[outer].simple_catch != Some(binding.span) {
                return binding.kind == Kind::Var;
            }
            at = outer;
        }
        true
    }
    pub fn eval_scope(&self) -> Result<alloc::string::String, Error> {
        let mut out = alloc::string::String::new();
        out.try_reserve(1).map_err(|_| Error::Allocation)?;
        out.push(if self.strict { 'S' } else { 'L' });
        let mut append = |name: &str, cell: Cell, mode: Option<char>| -> Result<(), Error> {
            out.try_reserve(name.len() + 6)
                .map_err(|_| Error::Allocation)?;
            out.push(char::from(cell.depth));
            out.push(char::from(cell.index));
            out.push(mode.unwrap_or(if cell.parameter {
                'P'
            } else if cell.identity {
                'I'
            } else if cell.constant {
                'C'
            } else {
                'M'
            }));
            out.push_str(name);
            out.push('\0');
            Ok(())
        };
        // SuperBase and BindThis address the derived activation's first
        // three cells. Preserve this layout across every direct eval link.
        if self.derived_eval {
            let receiver = Cell {
                constant: true,
                ..self
                    .receiver
                    .ok_or(Error::Unsupported(Span { start: 0, end: 0 }))?
            };
            append("this", receiver, Some('M'))?;
            append(
                "new.target",
                Cell {
                    index: 1,
                    ..receiver
                },
                None,
            )?;
            append(
                "[[DerivedConstructor]]",
                Cell {
                    index: 2,
                    ..receiver
                },
                None,
            )?;
            if let Some(fields) = self.outer("[[fields]]") {
                append("[[fields]]", fields, None)?;
            }
        }
        let parameter = |name: &str| {
            if name == "arguments" {
                if let Some(index) = self.parameter_arguments_cell {
                    return Some(index);
                }
                if self.arguments {
                    return self.binding(name);
                }
            }
            self.parameters
                .iter()
                .position(|p| *p == name)
                .and_then(|i| self.parameter_cell(i))
        };
        let visible = |name: &str| {
            if self.initializing.is_some() {
                parameter(name).is_some()
            } else {
                self.lookup(name).is_some_and(|(scope, i)| {
                    scope != 0 || self.blocks_outer_object(&self.scopes[0].names[i])
                })
            }
        };
        let mut i = self.scope;
        loop {
            for b in &self.scopes[i].names {
                if let Some(index) = if self.initializing.is_some() {
                    parameter(b.spelling)
                } else {
                    b.cell
                } && (i != 0 || self.blocks_outer_object(b))
                    && self.lookup(b.spelling).is_some_and(|(at, _)| at == i)
                {
                    append(
                        b.spelling,
                        Cell {
                            depth: 0,
                            index,
                            constant: b.kind == Kind::Const,
                            identity: false,
                            parameter: false,
                            element: None,
                        },
                        Some(if self.initializing.is_some() {
                            'L'
                        } else if self.shadowable_parameter(b) {
                            'P'
                        } else if b.kind == Kind::Const {
                            'K'
                        } else if self.catch_allows_var(i, b) || self.catch_alias(b) {
                            'H'
                        } else if b.kind != Kind::Var {
                            'L'
                        } else {
                            'V'
                        }),
                    )?;
                    // Preserve the hidden variable cell for hoisted eval functions.
                    // It cannot be addressed by a guest identifier.
                    if self.is_function
                        && self.catch_allows_var(i, b)
                        && let Some((_, root)) = self.lookup_in(0, b.spelling)
                        && let Some(index) = self.scopes[0].names[root].cell
                    {
                        let mut key = alloc::string::String::new();
                        key.try_reserve(12 + b.spelling.len())
                            .map_err(|_| Error::Allocation)?;
                        key.push_str("[[CatchVar]]");
                        key.push_str(b.spelling);
                        append(
                            &key,
                            Cell {
                                depth: 0,
                                index,
                                constant: false,
                                identity: false,
                                parameter: false,
                                element: None,
                            },
                            Some('V'),
                        )?;
                    }
                }
            }
            if let Some(index) = self.scopes[i].object {
                append(
                    "[[With]]",
                    Cell {
                        depth: 0,
                        index,
                        constant: true,
                        identity: false,
                        parameter: false,
                        element: None,
                    },
                    Some('W'),
                )?;
            }
            if i == 0 {
                if let (Some(name), Some(index)) = (self.self_name, self.self_cell)
                    && !visible(name)
                {
                    append(
                        name,
                        Cell {
                            depth: 0,
                            index,
                            constant: true,
                            identity: true,
                            parameter: false,
                            element: None,
                        },
                        None,
                    )?;
                }
                break;
            }
            i = self.scopes[i].parent;
        }
        // Serialize inherited bindings before the first object they shadow.
        // The next eval reconstructs visibility from this order.
        let mut pending = Vec::new();

        for &(name, cell) in &self.parent {
            if !visible(name)
                && self.self_name != Some(name)
                && cell.element.is_none()
                && !matches!(
                    name,
                    "this"
                        | "new.target"
                        | "[[FieldTarget]]"
                        | "[[keys]]"
                        | "[[fields]]"
                        | "[[DerivedConstructor]]"
                )
            {
                let mode = match self.eval_access.get(usize::from(cell.index)) {
                    Some(EvalAccess::Lexical) => Some('L'),
                    Some(EvalAccess::CatchParameter) => Some('H'),
                    Some(EvalAccess::LexicalConstant) => Some('K'),
                    Some(EvalAccess::Variable) => Some('V'),
                    _ => None,
                };
                if self.objects.is_empty() {
                    append(name, cell, mode)?;
                    continue;
                }
                pending.try_reserve(1).map_err(|_| Error::Allocation)?;
                let before = self
                    .objects
                    .iter()
                    .position(|obj| obj.blocked.contains(&name))
                    .unwrap_or(self.objects.len());
                pending.push((before, name, cell, mode));
            }
        }
        pending.sort_unstable_by_key(|v| v.0);
        let mut pending = pending.into_iter().peekable();
        for (index, obj) in self.objects.iter().enumerate() {
            while pending.peek().is_some_and(|v| v.0 == index) {
                let (_, name, cell, mode) = pending.next().expect("pending binding");
                append(name, cell, mode)?;
            }
            append(
                "[[With]]",
                Cell {
                    depth: obj.depth,
                    index: obj.index,
                    constant: true,
                    identity: false,
                    parameter: false,
                    element: None,
                },
                Some('W'),
            )?;
        }
        for (_, name, cell, mode) in pending {
            append(name, cell, mode)?;
        }
        if self.derived_eval {
            return Ok(out);
        }
        if let Some(cell) = self.target {
            append(
                if self.field_eval {
                    "[[FieldTarget]]"
                } else {
                    "new.target"
                },
                cell,
                None,
            )?;
        }
        if let Some(cell) = self.receiver {
            append("this", cell, None)?;
        }
        Ok(out)
    }
    fn global_kind(&self, b: &Binding<'_>) -> bool {
        !self.evaluation || (!self.strict && b.kind == Kind::Var && b.cell.is_none())
    }
    pub fn scoped_access(&self, cell: Cell) -> bool {
        self.dynamic_chain
            && (cell.depth != 0
                || ((cell.identity || cell.parameter) && self.open_variables)
                || (self.evaluation && usize::from(cell.index) < self.eval_access.len()))
    }
    pub fn shared_binding(&self, name: &str) -> bool {
        self.shared
            && !self.is_function
            && self
                .lookup(name)
                .is_some_and(|(scope, i)| scope == 0 && self.global_kind(&self.scopes[0].names[i]))
    }
    pub fn width(&self) -> u16 {
        self.max_local + self.implicit.len() as u16 * 2
    }
    pub fn module_cell(&self, name: &str) -> Option<u8> {
        let (_, idx) = self.lookup_in(0, name)?;
        self.scopes[0].names[idx].cell
    }
    pub fn import_cells(&mut self, mut aliases: Outer<'s>) {
        aliases.sort_unstable_by_key(|e| e.0);
        self.parent = aliases;
    }
    pub fn outer(&self, name: &str) -> Option<Cell> {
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
        source: &'s Source<'s>,
        child: &Function,
    ) -> Result<Outer<'s>, Error> {
        // The current plan has already validated every declaration. With
        // neither cells nor inherited names there is nothing for a child
        // to capture. Avoid scanning and sorting its subtree a second time.
        if self.cells == 0
            && self.parent.is_empty()
            && self.receiver.is_none()
            && self.target.is_none()
        {
            return Ok(Vec::new());
        }
        let mut used = Vec::new();
        descendants(source, core::slice::from_ref(child), &mut used)?;
        if child.uses_home {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push("super");
        }
        if needs_target(child)
            || child.kind == FunctionKind::Arrow
                && self.target.is_some()
                && nested_eval(source, child)
        {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push(if self.field_eval {
                "[[FieldTarget]]"
            } else {
                "new.target"
            });
        }
        if self.derived_eval && child.kind == FunctionKind::Arrow && nested_eval(source, child) {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push("[[DerivedConstructor]]");
        }
        if needs_receiver(source, child) {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push("this");
        }
        let id = index as u16;
        let initializer = if child.kind.constructor() {
            self.field_layout(id)
                .filter(|f| f.instance.is_some())
                .map(|f| Cell {
                    index: f.first,
                    depth: 0,
                    constant: true,
                    identity: false,
                    parameter: false,
                    element: None,
                })
        } else if child.kind == FunctionKind::Arrow {
            self.outer("[[fields]]")
        } else {
            None
        };
        let auto_owner = child.body.nodes.last().and_then(|n| match n.form {
            Form::AutoAccess { owner, .. } => Some(owner),
            _ => None,
        });
        let keys = self
            .fields
            .iter()
            .find(|f| {
                f.instance == Some(id) || f.statics == Some(id) || auto_owner == Some(f.owner)
            })
            .filter(|f| f.instance.is_none() || f.first != f.last)
            .map(|f| Cell {
                index: f.key(0),
                depth: 0,
                constant: true,
                identity: false,
                parameter: false,
                element: f.packed.then_some(0),
            });
        if initializer.is_some() || keys.is_some() {
            used.try_reserve(1).map_err(|_| Error::Allocation)?;
            used.push(if initializer.is_some() {
                "[[fields]]"
            } else {
                "[[keys]]"
            });
        }
        if nested_eval(source, child) {
            used.try_reserve(self.classes.len())
                .map_err(|_| Error::Allocation)?;
            used.extend(
                self.classes
                    .iter()
                    .filter(|class| (class.children.0..class.children.1).contains(&index))
                    .map(|class| class.spelling),
            );
            for scope in &self.scopes {
                used.try_reserve(scope.names.len())
                    .map_err(|_| Error::Allocation)?;
                used.extend(scope.names.iter().map(|b| b.spelling));
            }
            used.try_reserve(self.parent.len())
                .map_err(|_| Error::Allocation)?;
            used.extend(self.parent.iter().map(|(n, _)| *n).filter(|n| {
                !matches!(
                    *n,
                    "this"
                        | "super"
                        | "new.target"
                        | "[[FieldTarget]]"
                        | "[[keys]]"
                        | "[[fields]]"
                        | "[[DerivedConstructor]]"
                )
            }));
        }
        used.sort_unstable();
        used.dedup();
        let mut visible = Vec::new();
        for name in used {
            if matches!(
                name,
                "this"
                    | "new.target"
                    | "[[FieldTarget]]"
                    | "super"
                    | "[[fields]]"
                    | "[[keys]]"
                    | "[[DerivedConstructor]]"
            ) {
                let c = match name {
                    "this" => self.receiver,
                    "[[DerivedConstructor]]" => self.receiver.map(|cell| Cell { index: 2, ..cell }),
                    "new.target" | "[[FieldTarget]]" => self.target,
                    "[[fields]]" => initializer,
                    "[[keys]]" => keys,
                    _ if child.kind == FunctionKind::Arrow => self.outer("super"),
                    _ => self.home_slot.map(|index| Cell {
                        depth: 0,
                        index,
                        constant: true,
                        identity: false,
                        parameter: false,
                        element: None,
                    }),
                }
                .ok_or(Error::Limit(Span { start: 0, end: 0 }))?;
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
            let cell = if let Some(class) = self
                .named_classes(name)
                .iter()
                .find(|c| c.spelling == name && (c.children.0..c.children.1).contains(&index))
            {
                Cell {
                    depth: 1,
                    index: class.index.ok_or(Error::Limit(class.span))?,
                    constant: true,
                    identity: false,
                    parameter: false,
                    element: class.element,
                }
            } else if let Some(binding) = self.child_binding(index, name) {
                let Some(c) = binding else { continue };
                c
            } else if self.self_name == Some(name) {
                Cell {
                    depth: 1,
                    index: self.self_cell.expect("captured name"),
                    constant: true,
                    identity: true,
                    parameter: false,
                    element: None,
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
    pub fn initialize(&self, words: &mut Vec<u32>, tmp: u8, derived: bool) -> Result<(), Error> {
        if self.open_variables && (!self.separate_body_variables || self.parameter_variables) {
            words.push(Op::OpenVars.abc(0, 0, 0));
        }
        if let Some(Cell {
            depth: 0, index, ..
        }) = self.receiver
            && !(self.evaluation && self.outer("this").is_some())
            && !derived
        {
            words.push(if self.module { Op::Empty } else { Op::Receiver }.abc(tmp, 0, 0));
            words.push(Op::InitCell.abc(tmp, 0, index));
        }
        if let Some(Cell {
            depth: 0, index, ..
        }) = self.target
            && !(self.evaluation && (self.outer("new.target").is_some() || self.field_eval))
            && !derived
        {
            words.push(Op::NewTarget.abc(tmp, 0, 0));
            words.push(Op::InitCell.abc(tmp, 0, index));
        }
        if let Some(c) = self.self_cell {
            words.push(Op::InitCell.abc(0, 0, c));
        }
        let root = &self.scopes[0];
        if !self.is_function
            && !self.module
            && !self.evaluation
            && root
                .names
                .iter()
                .any(|b| b.kind != Kind::Var && immutable(b.spelling))
        {
            words.push(Exception::SyntaxError.raise());
        }
        for b in &root.names {
            if self.evaluation
                && b.cell
                    .is_some_and(|i| usize::from(i) < self.eval_access.len())
            {
                continue;
            }
            if b.kind == Kind::Var && b.input.is_none() && self.projection(b.spelling).is_none() {
                if !self.is_function
                    && !self.module
                    && !self.shared
                    && (requires_realm(b.spelling) || inherited_name(b.spelling))
                {
                    return Err(Error::Unsupported(b.span));
                }
                if let Some(c) = b.cell {
                    words.push(Op::Empty.abc(tmp, 0, 0));
                    words.push(Op::InitCell.abc(tmp, 0, c));
                } else if (self.is_function || self.evaluation || !immutable(b.spelling))
                    && let Some(slot) = b.slot
                {
                    words.push(Op::Empty.abc(slot, 0, 0))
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
    pub fn reserve_objects(&mut self, statements: &[Statement]) -> Result<(), Error> {
        for s in self.scopes.iter_mut().skip(1) {
            if matches!(
                statements.get(s.entry.wrapping_sub(1)),
                Some(Statement::With(_))
            ) {
                self.has_object_scopes = true;
                s.object = Some(
                    u8::try_from(self.cells)
                        .map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?,
                );
                self.cells += 1;
            }
        }
        Ok(())
    }
    pub fn object_slot(&self) -> Option<u8> {
        self.scopes.get(self.next + 1)?.object
    }
    // Sloppy eval var declarations reuse the caller's variable environment.
    // A shared cell changes storage, not the order of object environments.
    fn blocks_outer_object(&self, binding: &Binding<'_>) -> bool {
        !self.evaluation || self.strict || binding.kind != Kind::Var
    }
    pub fn local_object_barrier(&self, name: &str) -> bool {
        self.lookup(name).is_some_and(|(scope, i)| {
            scope != 0 || self.blocks_outer_object(&self.scopes[0].names[i])
        }) || self.self_name == Some(name)
    }
    pub fn capture_objects(&self, child: usize) -> Result<Vec<ObjectScope<'s>>, Error> {
        let mut result = Vec::new();
        if !self.has_object_scopes && self.objects.is_empty() {
            return Ok(result);
        }
        let mut scope = self.sites[child];
        let mut blocked = Vec::new();
        while scope != 0 {
            let s = &self.scopes[scope];
            if let Some(index) = s.object {
                let mut names = Vec::new();
                names
                    .try_reserve(blocked.len())
                    .map_err(|_| Error::Allocation)?;
                names.extend_from_slice(&blocked);
                result.try_reserve(1).map_err(|_| Error::Allocation)?;
                result.push(ObjectScope {
                    depth: 1,
                    index,
                    blocked: names,
                });
            }
            if self.cells != 0 {
                blocked
                    .try_reserve(s.names.len())
                    .map_err(|_| Error::Allocation)?;
                blocked.extend(s.names.iter().map(|b| b.spelling));
            }
            scope = s.parent;
        }
        for obj in &self.objects {
            let mut names = Vec::new();
            names
                .try_reserve(obj.blocked.len() + blocked.len() + self.scopes[0].names.len() + 1)
                .map_err(|_| Error::Allocation)?;
            names.extend_from_slice(&obj.blocked);
            names.extend_from_slice(&blocked);
            names.extend(
                self.scopes[0]
                    .names
                    .iter()
                    .filter(|b| self.blocks_outer_object(b))
                    .map(|b| b.spelling),
            );
            names.extend(self.self_name);
            result.try_reserve(1).map_err(|_| Error::Allocation)?;
            result.push(ObjectScope {
                depth: obj
                    .depth
                    .checked_add(1)
                    .ok_or(Error::Limit(Span { start: 0, end: 0 }))?,
                index: obj.index,
                blocked: names,
            });
        }
        Ok(result)
    }
    pub fn scope_id(&self) -> usize {
        self.scope
    }
    pub fn shadows_object(&self, name: &str, scope: usize) -> bool {
        self.lookup(name).is_some_and(|(owner, _)| owner > scope)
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
        !self.is_function
            && !self.module
            && (!self.evaluation || (!self.dynamic_chain && self.shared_binding(name)))
            && immutable(name)
    }
    pub fn field_layout(&self, constructor: u16) -> Option<FieldLayout> {
        self.fields
            .iter()
            .copied()
            .find(|f| f.constructor == constructor)
    }
    fn named_classes(&self, name: &str) -> &[ClassName<'s>] {
        if self.classes.len() <= 1 {
            return &self.classes;
        }
        let i = self.classes.partition_point(|c| c.spelling < name);
        let rest = &self.classes[i..];
        &rest[..rest.partition_point(|c| c.spelling == name)]
    }
    pub fn private_cell(&self, name: &str, span: Span) -> Option<Cell> {
        // The nearest containing body wins.
        self.named_classes(name)
            .iter()
            .find(|c| c.spelling == name && span.start >= c.span.end && span.end <= c.end)
            .map(|c| Cell {
                depth: 0,
                index: c.index.expect("private key cell"),
                constant: true,
                identity: false,
                parameter: false,
                element: c.element,
            })
            .or_else(|| self.outer(name))
    }
    pub fn class_cell(&self, span: Span) -> Option<u8> {
        self.classes
            .iter()
            .find(|c| c.span == span)
            .expect("planned class")
            .index
    }

    pub fn resolve(&self, name: &str, span: Span) -> Result<Access, Error> {
        // Class element keys run before the inner name is initialized.
        // Method bodies have their own plans and access the captured cell.
        if self
            .classes
            .iter()
            .any(|c| c.spelling == name && span.start >= c.span.end && span.end <= c.end)
        {
            return Ok(Access::BeforeInit);
        }
        if let Some(index) = self.initializing {
            if let (Some(r), "arguments") = (self.parameter_arguments, name) {
                return Ok(self.parameter_access(r, self.parameter_arguments_cell));
            }
            if let Some(i) = self.parameters.iter().position(|n| *n == name) {
                return Ok(if i >= index {
                    Access::BeforeInit
                } else {
                    self.parameter_access(2 + i as u8, self.parameter_cell(i))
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
                    parameter: self.shadowable_parameter(&b),
                    element: None,
                }));
            }
            if !self.is_function && b.kind == Kind::Var && self.restricted(name) {
                return Ok(Access::Immutable);
            }
            if self.shared && !self.is_function && scope == 0 && self.global_kind(&b) {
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
            if self.open_variables
                && let Some(index) = self.self_cell
            {
                return Ok(Access::Cell(Cell {
                    depth: 0,
                    index,
                    constant: true,
                    identity: true,
                    parameter: false,
                    element: None,
                }));
            }
            return Ok(Access::Identity);
        }
        if let Some(cell) = self.outer(name) {
            return Ok(Access::Cell(cell));
        }
        if !self.dynamic_chain && immutable(name) {
            return Ok(Access::Immutable);
        }
        if realm_global(name) {
            // A sloppy direct eval can introduce a closer variable even
            // after a nested function has captured its environment.
            return Ok(if self.dynamic_chain {
                Access::ScriptName
            } else {
                Access::Global
            });
        }
        if requires_realm(name) || (!self.shared && !self.module && inherited_name(name)) {
            return Err(Error::Unsupported(span));
        }
        if self.shared || self.module || name == "Intl" {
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
