//! Emit the script and function bodies in parent-before-child order. Every
//! function has its own register allocation and shares the unit literal pools.
use super::*;
use alloc::collections::VecDeque;
use bindings::Outer;
pub mod modules;
use ruvex_bytecode::Function as Entry;
use ruvex_syntax::EnumerationTarget;

#[derive(Clone, Copy)]
struct Part<'s> {
    function_limit: usize,
    source: &'s Source<'s>,
    nodes: &'s [Node],
    statements: &'s [Statement],
    strict: bool,
    functions: &'s [Function],
}
impl<'s> Part<'s> {
    fn script(source: &'s Source<'s>, body: &'s ruvex_syntax::Script) -> Self {
        Self {
            function_limit: ruvex_bytecode::MAX_FUNCTION_BYTES,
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
            end: self.source.raw.len() as u32,
        })
    }
}
struct Pending<'s> {
    objects: Vec<bindings::ObjectScope<'s>>,
    dynamic_chain: bool,
    script: u16,
    source: &'s Source<'s>,
    function: &'s Function,
    outer: Outer<'s>,
    parent: u16,
}

pub(super) fn lower<'s>(
    source: Source<'s>,
    nodes: &'s [Node],
    statements: &'s [Statement],
    strict: bool,
    functions: &'s [Function],
    enumerates: bool,
    function_limit: usize,
) -> Result<Program, Error> {
    // Enumeration can observe top-level names through an alias of the
    // global receiver, including one passed to a nested function.
    fn observes_global(source: &str, nodes: &[Node], functions: &[Function], root: bool) -> bool {
        nodes.iter().any(|node| match node.form {
            Form::This => root,
            // A deleted implicit global must disappear from subsequent lookups.
            Form::Unary("delete", arg) => matches!(nodes[arg].form, Form::Name),
            Form::Name => node.span.in_text(source).is_some_and(|s| {
                matches!(s, "globalThis" | "Function" | "eval")
                    || (s.contains('\\')
                        && ruvex_syntax::identifier_value(s)
                            .is_ok_and(|v| v == "globalThis" || v == "Function" || v == "eval"))
            }),
            _ => false,
        }) || functions
            .iter()
            .any(|f| observes_global(source, &f.body.nodes, &f.body.functions, false))
    }
    // A bare receiver expression cannot observe any variable bindings.
    let can_read_names = !functions.is_empty()
        || nodes
            .iter()
            .any(|n| matches!(n.form, Form::Name | Form::Property { .. }))
        || statements
            .iter()
            .any(|s| matches!(s, Statement::Declare { .. }));
    let enumerates =
        enumerates || (can_read_names && observes_global(source.raw, nodes, functions, true));
    let parts = [Part {
        function_limit,
        source: &source,
        nodes,
        statements,
        strict,
        functions,
    }];
    let result = link(&parts, enumerates, VecDeque::new());
    // A sloppy assignment can create a global shared by sibling functions.
    // An inherited global name also needs the object environment so
    // declarations can shadow it without changing Object.prototype.
    fn writes(nodes: &[Node], functions: &[Function], span: Span) -> bool {
        nodes.iter().any(|n| {
            matches!(n.form,Form::Assign{target,..}
            | Form::PatternStep(ruvex_syntax::Pattern::WriteName{target,..}) if target==span)
        }) || functions
            .iter()
            .any(|f| writes(&f.body.nodes, &f.body.functions, span))
    }
    if !enumerates
        && let Err(Error::Unsupported(span)) = &result
        && (span
            .spelling(&source)
            .is_some_and(|name| bindings::inherited_name(name) || bindings::realm_global(name))
            || (!functions.is_empty() && writes(nodes, functions, *span)))
    {
        return link(&parts, true, VecDeque::new());
    }
    result
}

/// Preparse an ordered group of independent Scripts. Each keeps its own
/// source coordinates, directives, declarations and function ancestry.
/// One immutable verified unit owns all literals for the task's lifetime.
pub fn compile_scripts(sources: &[&str]) -> Result<Program, Error> {
    modules::ModuleLimits::standard().scripts(sources)
}

/// Override the per-script byte budget, capped at 16 MiB per input.
/// The aggregate 64 MiB and verified program limits still apply.
pub fn compile_scripts_with_limit(sources: &[&str], limit: usize) -> Result<Program, Error> {
    modules::ModuleLimits::custom(
        limit,
        ruvex_bytecode::MAX_FUNCTION_BYTES,
        ruvex_bytecode::MAX_SOURCE_BYTES,
    )
    .scripts(sources)
}

/// Compile shared scripts with explicit permission to retain a whole function
/// up to the per-script byte limit. The aggregate text budget is 64 MiB.
pub fn compile_scripts_with_large_functions(
    sources: &[&str],
    limit: usize,
) -> Result<Program, Error> {
    script_units(
        sources,
        &[],
        limit,
        limit.min(ruvex_bytecode::MAX_LARGE_FUNCTION_BYTES),
        ruvex_bytecode::MAX_SOURCE_BYTES,
        &[],
    )
}

pub(super) fn constructor_script(
    source: &str,
    originals: &[(usize, usize, u16)],
) -> Result<Program, Error> {
    script_units(
        &[source],
        &[],
        ruvex_syntax::MAX_BYTES,
        ruvex_bytecode::MAX_FUNCTION_BYTES,
        1 << 20,
        originals,
    )
}

fn script_units(
    sources: &[&str],
    deferred: &[modules::Deferred<'_>],
    limit: usize,
    function_limit: usize,
    total: usize,
    originals: &[(usize, usize, u16)],
) -> Result<Program, Error> {
    let fail = Error::Limit(Span { start: 0, end: 0 });
    if sources.is_empty() || sources.len() > 256 {
        return Err(fail);
    }
    let mut left = total;
    let mut scripts = Vec::new();
    scripts
        .try_reserve_exact(sources.len())
        .map_err(|_| Error::Allocation)?;
    for &source in sources {
        left = left.checked_sub(source.len()).ok_or(fail)?;
        scripts.push(ruvex_syntax::parse_script_with_limit(source, limit).map_err(Error::Syntax)?);
    }
    let mut texts = Vec::new();
    texts
        .try_reserve_exact(scripts.len())
        .map_err(|_| Error::Allocation)?;
    for (raw, script) in sources.iter().zip(&scripts) {
        texts.push(Source::new(
            raw,
            &script.nodes,
            &script.statements,
            &script.functions,
        )?);
    }
    debug_assert!(originals.is_empty() || texts.len() == 1);
    texts[0].originals = originals;
    let mut parts = Vec::new();
    parts
        .try_reserve_exact(scripts.len())
        .map_err(|_| Error::Allocation)?;
    for (source, script) in texts.iter().zip(&scripts) {
        parts.push(Part {
            function_limit,
            ..Part::script(source, script)
        })
    }
    link_units(&parts, true, VecDeque::new(), &mut 0, &[], deferred, None)
}

// The intrinsic returns a non-string first argument unchanged. Such calls
// never require a caller scope, even if the callee is replaced at runtime.
pub(super) fn may_evaluate(nodes: &[Node], mut last: Option<usize>) -> bool {
    while let Some(i) = last {
        let Form::Argument {
            previous,
            value,
            spread,
        } = nodes[i].form
        else {
            return true;
        };
        if previous.is_none() {
            return spread
                || !matches!(nodes[value].form,
                Form::Binary(t,..) if !matches!(t,"+"|","|"&&"|"||"|"??"));
        }
        last = previous;
    }
    false
}

pub(super) fn nested_script(
    raw: &str,
    originals: &[(usize, usize, u16)],
) -> Result<Program, Error> {
    let script = ruvex_syntax::parse_script(raw).map_err(Error::Syntax)?;
    let mut source = Source::new(raw, &script.nodes, &script.statements, &script.functions)?;
    source.originals = originals;
    let mut plan = Plan::build(
        &source,
        &script.nodes,
        &script.statements,
        script.strict,
        &script.functions,
        None,
        (Vec::new(), true, 0, false, false),
    )?;
    // Use ordinary global declaration semantics, but enter through a call
    // frame without changing the outer script's ordinal.
    plan.nested_script = true;
    let mut plans = VecDeque::new();
    plans.try_reserve(1).map_err(|_| Error::Allocation)?;
    plans.push_back(plan);
    link(&[Part::script(&source, &script)], true, plans)
}

// A single literal has neither bindings nor control flow. Emit the same
// verified two-register unit without creating a scope plan or linker queue.
fn literal_eval(source: &Source, node: Node, cells: u16) -> Result<Option<Program>, Error> {
    let span = node.span;
    let mut strings = Vec::new();
    let mut numbers = Vec::new();
    let op = match node.form {
        Form::Literal => literal_op(source, span)?,
        Form::String | Form::RegExp => {
            let raw = span.in_text(source.raw).ok_or(Error::Unsupported(span))?;
            let (op, units) = if matches!(node.form, Form::String) {
                (
                    Op::Text,
                    ruvex_syntax::string_units_with_limit(raw, raw.len()).map_err(Error::Syntax)?,
                )
            } else {
                (
                    Op::RegExpLiteral,
                    text_units(source, span, Op::RegExpLiteral, raw)?,
                )
            };
            strings.try_reserve(1).map_err(|_| Error::Allocation)?;
            strings.push(units);
            op
        }
        Form::Numeric {
            radix: 10,
            bigint: false,
        } => {
            let raw = span.in_text(source.raw).ok_or(Error::Unsupported(span))?;
            let Ok(value) = raw.parse::<f64>() else {
                return Ok(None);
            };
            numbers.try_reserve(1).map_err(|_| Error::Allocation)?;
            numbers.push(value);
            Op::Constant
        }
        _ => return Ok(None),
    };
    let mut words = Vec::new();
    words.try_reserve_exact(2).map_err(|_| Error::Allocation)?;
    words.extend([op.abc(0, 0, 0), Op::Return.abc(0, 0, 0)]);
    // Direct eval links every visible alias, even if no instruction reads it.
    let mut entries = Vec::new();
    if cells != 0 {
        entries.try_reserve(1).map_err(|_| Error::Allocation)?;
        entries.push(Entry {
            slots: 2,
            cells,
            ..Entry::default()
        });
    }
    Program::verify_unit(2, words, numbers, strings, Vec::new(), entries)
        .map(Some)
        .map_err(Error::Invalid)
}

pub(super) fn global_eval(
    raw: &str,
    strict: bool,
    bindings: Option<&[(alloc::string::String, EvalAccess)]>,
    originals: &[(usize, usize, u16)],
) -> Result<Program, Error> {
    let has = |name: &str| bindings.is_some_and(|items| items.iter().any(|(n, _)| n == name));
    let field = has("[[FieldTarget]]");
    let script = ruvex_syntax::parse_lexical_eval(
        raw,
        ruvex_syntax::EvalContext {
            strict,
            field,
            new_target: field || has("new.target"),
            super_property: has("super"),
            super_call: has("[[DerivedConstructor]]"),
        },
        bindings
            .unwrap_or_default()
            .iter()
            .map(|(name, _)| name.as_str()),
    )
    .map_err(Error::Syntax)?;
    let mut source = Source::new(raw, &script.nodes, &script.statements, &script.functions)?;
    source.originals = originals;
    let mut parent = Vec::new();
    if let Some(bindings) = bindings {
        let span = Span { start: 0, end: 0 };
        parent
            .try_reserve_exact(bindings.len())
            .map_err(|_| Error::Allocation)?;
        for (i, (name, access)) in bindings.iter().enumerate() {
            if *access == EvalAccess::ObjectEnvironment {
                continue;
            }
            parent.push((
                name.as_str(),
                bindings::Cell {
                    depth: 0,
                    index: u8::try_from(i).map_err(|_| Error::Limit(span))?,
                    constant: matches!(
                        access,
                        EvalAccess::Constant
                            | EvalAccess::FunctionName
                            | EvalAccess::LexicalConstant
                    ),
                    identity: *access == EvalAccess::FunctionName,
                    parameter: *access == EvalAccess::Parameter,
                    element: None,
                },
            ));
        }
        parent.sort_unstable_by_key(|v| v.0);
        if parent.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(Error::Unsupported(span));
        }
    }
    let count = u16::try_from(bindings.map_or(0, |b| b.len()))
        .ok()
        .filter(|&v| v <= 256)
        .ok_or(Error::Limit(Span { start: 0, end: 0 }))?;
    if let [Statement::Expression(root)] = script.statements.as_slice()
        && script.functions.is_empty()
        && let Some(program) = literal_eval(&source, script.nodes[*root], count)?
    {
        return Ok(program);
    }
    let mut plan = Plan::build(
        &source,
        &script.nodes,
        &script.statements,
        script.strict,
        &script.functions,
        None,
        (parent, true, count, false, true),
    )?;
    if let Some(bindings) = bindings {
        plan.dynamic_chain = true;
        plan.bind_eval_declarations(bindings)?;
        for (i, (_, kind)) in bindings.iter().enumerate() {
            if *kind == EvalAccess::ObjectEnvironment {
                let mut blocked = Vec::new();
                blocked.try_reserve(i).map_err(|_| Error::Allocation)?;
                blocked.extend(
                    bindings[..i]
                        .iter()
                        .filter(|(_, k)| *k != EvalAccess::ObjectEnvironment)
                        .map(|(n, _)| n.as_str()),
                );
                plan.objects.try_reserve(1).map_err(|_| Error::Allocation)?;
                plan.objects.push(bindings::ObjectScope {
                    depth: 0,
                    index: i as u8,
                    blocked,
                });
            }
        }
    }
    let mut plans = VecDeque::new();
    plans.try_reserve(1).map_err(|_| Error::Allocation)?;
    plans.push_back(plan);
    link(&[Part::script(&source, &script)], true, plans)
}

fn link<'s>(parts: &[Part<'s>], shared: bool, plans: VecDeque<Plan<'s>>) -> Result<Program, Error> {
    link_units(parts, shared, plans, &mut 0, &[], &[], None)
}

fn link_units<'s>(
    parts: &[Part<'s>],
    shared: bool,
    mut plans: VecDeque<Plan<'s>>,
    current: &mut usize,
    namespaces: &[modules::Namespace<'s>],
    deferred: &'s [modules::Deferred<'s>],
    siblings: Option<&[modules::ImportSlot<'_>]>,
) -> Result<Program, Error> {
    let verify = if plans
        .front()
        .is_some_and(|p| p.outer("[[DerivedConstructor]]").is_some())
    {
        Program::verify_derived_eval
    } else {
        Program::verify_unit
    };
    let mut queue = VecDeque::<Pending<'s>>::new();
    let mut bodies = Vec::new();
    let mut spans = Vec::new();
    let mut width = 0;
    let mut entry = Entry {
        strict: !parts.is_empty() && parts.iter().all(|part| part.strict),
        ..Entry::default()
    };
    let empty = Source::default();
    let mut emitter = Emitter {
        objects: Vec::new(),
        async_generator: false,
        module_init: Vec::new(),
        unit_id: 0,
        control: control::Control::new(0, Span { start: 0, end: 0 }, &[])?,
        plan: Plan::default(),
        source: &empty,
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
    for ns in namespaces {
        if let Some((name, binary, value)) = ns.resource {
            let span = Span { start: 0, end: 0 };
            let load = emitter.text_word(
                span,
                if binary {
                    Op::BytesModule
                } else {
                    Op::TextModule
                },
                0,
                name,
            )?;
            let key = emitter.text_word(span, Op::Text, 1, "default")?;
            emitter
                .module_init
                .try_reserve(4)
                .map_err(|_| Error::Allocation)?;
            emitter.module_init.extend([
                load,
                Op::InitCell.abc(0, 0, ns.cell),
                key,
                Op::BindImport.abc(0, 1, value),
            ]);
            entry.slots = 2;
            width = 2;
            continue;
        }
        let size = 3 + 2 * ns.exports.len();
        if emitter.module_init.len() + size > ruvex_bytecode::MAX_WORDS {
            return Err(Error::Limit(Span { start: 0, end: 0 }));
        }
        emitter
            .module_init
            .try_reserve(size)
            .map_err(|_| Error::Allocation)?;
        emitter.module_init.push(Op::NewNamespace.abc(0, 0, 0));
        emitter.module_init.push(Op::InitCell.abc(0, 0, ns.cell));
        for &(name, index) in &ns.exports {
            let word = emitter.text_word(Span { start: 0, end: 0 }, Op::Text, 1, name)?;
            emitter.module_init.push(word);
            emitter.module_init.push(Op::BindExport.abc(0, 1, index));
        }
        emitter.module_init.push(Op::SealNamespace.abc(0, 0, 0));
        if let Some((_, name)) = ns.publish {
            let begin =
                emitter.text_word(Span { start: 0, end: 0 }, Op::BeginModule, ns.cell, name)?;
            emitter
                .module_init
                .try_reserve(1)
                .map_err(|_| Error::Allocation)?;
            emitter.module_init.push(begin);
        }
        entry.slots = 2;
        width = 2;
    }
    queue
        .try_reserve(deferred.len())
        .map_err(|_| Error::Allocation)?;
    emitter
        .module_init
        .try_reserve(deferred.len() * 6)
        .map_err(|_| Error::Allocation)?;
    for (i, unit) in deferred.iter().enumerate() {
        if let Some(function) = unit.function {
            let slot = (queue.len() + 1) as u16;
            queue.push_back(Pending {
                script: (parts.len() + i) as u16,
                source: &unit.source,
                function,
                dynamic_chain: false,
                objects: Vec::new(),
                outer: Vec::new(),
                parent: 0,
            });
            if siblings.is_some() {
                // Static initializers are called directly, never published as imports.
                continue;
            }
            if let Some(next) = unit.successor {
                entry.slots = entry.slots.max(2);
                width = width.max(2);
                let name = emitter.text_word(Span { start: 0, end: 0 }, Op::Text, 1, next)?;
                emitter.module_init.extend([
                    Op::NewArray.abc(0, 0, 0),
                    Op::Closure.indexed(1, slot),
                    Op::Append.abc(0, 1, 0),
                    name,
                    Op::Append.abc(0, 1, 0),
                ]);
            } else {
                emitter.module_init.push(Op::Closure.indexed(0, slot));
            }
        } else {
            let op = if unit.unsupported {
                Op::Empty
            } else {
                Op::Null
            };
            emitter.module_init.push(op.abc(0, 0, 0));
        }
        let word =
            emitter.text_word(Span { start: 0, end: 0 }, Op::RegisterModule, 0, unit.name)?;
        emitter.module_init.push(word);
    }
    let mut next = 0;
    // A script bundle has no static module declaration phase. Publish
    // initializer closures before any script can request a module.
    let mut init_pos = (plans.is_empty() && !deferred.is_empty()).then_some(0);
    let mut flow = ruvex_flow::Pass::default();
    loop {
        let (script, part, function, outer, parent, dynamic_chain, objects) =
            if let Some(&part) = parts.get(next) {
                if shared
                    && !plans
                        .front()
                        .is_some_and(|p| p.evaluation || p.nested_script)
                {
                    if next > 0 {
                        // A normal completion proceeds to the next declaration phase.
                        // A thrown completion still exits before that marker.
                        emitter.words.pop().expect("final return");
                    }
                    emitter
                        .words
                        .try_reserve(1)
                        .map_err(|_| Error::Allocation)?;
                    emitter
                        .words
                        .push(Op::BeginScript.indexed(u8::from(part.strict), next as u16));
                }
                next += 1;
                (
                    (next - 1) as u16,
                    part,
                    None,
                    Vec::new(),
                    0,
                    false,
                    Vec::new(),
                )
            } else if let Some(p) = queue.pop_front() {
                (
                    p.script,
                    Part::script(p.source, &p.function.body),
                    Some(p.function),
                    p.outer,
                    p.parent,
                    p.dynamic_chain,
                    p.objects,
                )
            } else {
                break;
            };
        *current = usize::from(script);
        let lazy = if parent == 0 && *current >= parts.len() {
            Some(&deferred[*current - parts.len()])
        } else {
            None
        };
        emitter.unit_id = script;
        emitter.source = part.source;
        emitter.nodes = part.nodes;
        emitter.children = part.functions;
        emitter.region = Region::default();
        let base = if function.is_none() { entry.cells } else { 0 };
        emitter.plan = if function.is_none() && !plans.is_empty() {
            let plan = plans.pop_front().expect("planned root");
            if plan.module {
                init_pos.get_or_insert(emitter.words.len());
            }
            plan
        } else {
            Plan::build(
                part.source,
                part.nodes,
                part.statements,
                part.strict,
                part.functions,
                function,
                (outer, shared && lazy.is_none(), base, lazy.is_some(), false),
            )?
        };
        if !objects.is_empty() {
            emitter.plan.objects = objects;
        }
        emitter.plan.reserve_objects(part.statements)?;
        emitter.plan.dynamic_chain |= dynamic_chain || emitter.plan.open_variables;
        let dependencies = if let Some(unit) = lazy {
            unit.dependencies(&mut emitter.plan)?
        } else {
            Vec::new()
        };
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
                script,
                source: part.source,
                function: child,
                outer: emitter.plan.child(i, part.source, child)?,
                parent: id,
                dynamic_chain: emitter.plan.dynamic_chain,
                objects: emitter.plan.capture_objects(i)?,
            });
        }
        let start = emitter.words.len();
        emitter.body(
            part.statements,
            function,
            lazy.map(|u| u.links),
            &dependencies,
        )?;
        if function.is_none()
            && emitter.plan.module
            && let Some(slots) = siblings
        {
            let end = emitter.words.len();
            emitter.launch_siblings(deferred.len(), slots)?;
            let extra = emitter.words.len() - end;
            emitter.words[start..].rotate_right(extra);
        }
        if let Some(unit) = lazy {
            let span = Span { start: 0, end: 0 };
            let mut exports = Vec::new();
            exports
                .try_reserve(unit.links.exports.len() + unit.stars.len())
                .map_err(|_| Error::Allocation)?;
            let mut indirect = dependencies.iter().skip(unit.links.imports.len());
            for e in &unit.links.exports {
                let name = unit
                    .links
                    .name(unit.source.raw, e.exported)
                    .expect("export name");
                let binding = unit
                    .links
                    .name(unit.source.raw, e.local)
                    .expect("export binding");
                let cell = if e.request.is_some() {
                    indirect.next().ok_or(Error::Unsupported(e.local))?.slot
                } else {
                    emitter
                        .plan
                        .module_cell(binding)
                        .or_else(|| emitter.plan.outer(binding).map(|c| c.index))
                        .ok_or(Error::Unsupported(e.local))?
                };
                exports.push((name, cell));
            }
            for ((_, name), target) in unit.stars.iter().zip(indirect) {
                exports.push((name.as_str(), target.slot));
            }
            exports.sort_unstable_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            emitter
                .words
                .try_reserve(3 + exports.len() * 2)
                .map_err(|_| Error::Allocation)?;
            emitter.words.pop().expect("implicit completion");
            emitter.words.push(Op::NewNamespace.abc(0, 0, 0));
            for (name, cell) in exports {
                let word = emitter.text_word(span, Op::Text, 1, name)?;
                emitter.words.extend([word, Op::BindExport.abc(0, 1, cell)]);
            }
            emitter
                .words
                .extend([Op::SealNamespace.abc(0, 0, 0), Op::Return.abc(0, 0, 0)]);
        }

        if function.is_none() && emitter.plan.module {
            for ns in namespaces {
                if let Some((unit, name)) = ns.publish
                    && unit == usize::from(script)
                {
                    let publish = emitter.text_word(
                        Span { start: 0, end: 0 },
                        Op::PublishModule,
                        ns.cell,
                        name,
                    )?;
                    emitter
                        .words
                        .try_reserve(1)
                        .map_err(|_| Error::Allocation)?;
                    let end = emitter.words.pop().expect("module completion");
                    emitter.words.extend([publish, end]);
                    break;
                }
            }
        }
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
        let slots =
            emitter
                .region
                .width()
                .max(if emitter.plan.evaluation || emitter.plan.nested_script {
                    2
                } else {
                    0
                });
        let slots = if !cfg!(feature = "disable-record-replacement")
            && let Some(f) = function
            && !f.generator
            && !f.asynchronous
            && !f.kind.constructor()
            && !emitter.plan.evaluation
        {
            records::replace(
                &mut emitter.words[start..],
                &emitter.strings,
                slots,
                f.arity() + 2,
            )
        } else {
            slots
        };
        width = width.max(slots);
        if let Some(f) = function {
            bodies.try_reserve(1).map_err(|_| Error::Allocation)?;
            if let Some(span) = f.source {
                spans.try_reserve(1).map_err(|_| Error::Allocation)?;
                spans.push((script, span.start, core::cmp::Reverse(span.end), id));
            }
            bodies.push(Entry {
                start: start as u32,
                slots,
                parent,
                cells: emitter.plan.cells,
                parameters: f.arity() as u8,
                parameter_patterns: !f.patterns.is_empty(),
                generator: f.generator,
                asynchronous: f.asynchronous,
                class_constructor: f.kind.constructor(),
                derived: f.kind.derived(),
                length: f
                    .defaults
                    .iter()
                    .take(f.arity() - usize::from(f.rest))
                    .take_while(|v| v.is_none())
                    .count() as u8,
                strict: part.strict,
                constructible: !f.generator
                    && !f.asynchronous
                    && matches!(f.kind, FunctionKind::Declaration | FunctionKind::Expression)
                    || f.kind.constructor(),
            });
        } else {
            entry.slots = entry.slots.max(slots);
            entry.cells = emitter.plan.cells;
            if next == parts.len()
                && let Some(pos) = init_pos
            {
                let n = emitter.module_init.len();
                emitter
                    .words
                    .try_reserve(n)
                    .map_err(|_| Error::Allocation)?;
                emitter.words.append(&mut emitter.module_init);
                emitter.words[pos..].rotate_right(n);
                if emitter.words.len() > ruvex_bytecode::MAX_WORDS {
                    return Err(part.limit());
                }
            }
            if next == parts.len() && (!queue.is_empty() || entry.cells != 0) {
                bodies.try_reserve(1).map_err(|_| Error::Allocation)?;
                bodies.push(entry);
            }
        }
    }
    let program = verify(
        width,
        emitter.words,
        emitter.pool,
        emitter.strings,
        emitter.integers,
        bodies,
    )
    .map_err(Error::Invalid)?;
    if spans.is_empty() {
        return Ok(program);
    }
    // A computed key and a class method can overlap even for sibling rows.
    // Copy each source byte once and leave unrelated Script text out.
    spans.sort_unstable();
    let mut synthetic = Vec::new();
    let mut text = alloc::string::String::new();
    let mut ranges = Vec::new();
    ranges
        .try_reserve_exact(program.functions().len())
        .map_err(|_| Error::Allocation)?;
    ranges.resize(program.functions().len(), (0, 0));
    let mut previous = None;
    let mut end = 0;
    for (script, start, core::cmp::Reverse(stop), id) in spans {
        let index = usize::from(script);
        let part = if index < parts.len() {
            parts[index]
        } else {
            let unit = &deferred[index - parts.len()];
            Part {
                function_limit: unit.function_limit,
                ..Part::script(&unit.source, &unit.function.expect("function source").body)
            }
        };
        // The input limit can exceed the portable function-text limit.
        // Reject oversized source before copying it into the verified unit.
        if stop.saturating_sub(start) as usize > part.function_limit {
            return Err(Error::Limit(Span { start, end: stop }));
        }
        if previous != Some(script) || start > end {
            previous = Some(script);
            end = start;
        }
        let offset = text.len() as u32 - (end - start);
        if stop > end {
            let tail = part
                .source
                .raw
                .get(end as usize..stop as usize)
                .ok_or_else(|| part.limit())?;
            if tail.len() > ruvex_bytecode::MAX_SOURCE_BYTES.saturating_sub(text.len()) {
                return Err(Error::Limit(Span { start, end: stop }));
            }
            text.try_reserve(tail.len())
                .map_err(|_| Error::Allocation)?;
            let entries = part.source.originals;
            let first = entries.partition_point(|&(pos, ..)| pos < end as usize);
            for &(pos, ..) in &entries[first..] {
                if pos >= stop as usize {
                    break;
                }
                synthetic.try_reserve(1).map_err(|_| Error::Allocation)?;
                synthetic.push((text.len() + pos - end as usize) as u32);
            }
            text.push_str(tail);
            end = stop;
        }
        ranges[usize::from(id)] = (offset, offset + (stop - start));
    }
    program
        .with_large_function_text(ruvex_bytecode::FunctionText { text, ranges })
        .and_then(|p| p.with_synthetic_offsets(synthetic))
        .map_err(Error::Invalid)
}

mod enumeration;
mod pattern;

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
        if matches!(self.nodes[expr].form, Form::Class { .. }) {
            return self.class(expr, depth, Some(classes::Name::Binding(name)));
        }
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

    fn write_scoped_var(
        &mut self,
        name: Span,
        value: u8,
        (base, key): (u8, u8),
    ) -> Result<(), Error> {
        let fallback = self.words.len();
        self.words.push(0);
        self.checked_set(base, key, value, base + 3);
        let done = self.words.len();
        self.words.push(0);
        control::patch(name, &mut self.words, fallback, Op::IfFalse, base)?;
        self.assign_declared(name, value, Kind::Var)?;
        control::patch(name, &mut self.words, done, Op::Jump, 0)
    }
    fn assign_declared(&mut self, name: Span, src: u8, kind: Kind) -> Result<(), Error> {
        let text = name.spelling(self.source).expect("declared");
        if kind == Kind::Var && self.plan.restricted(text) {
            self.store(name, src)?;
        } else if self.plan.shared_binding(text) {
            let op = if kind == Kind::Var {
                if self.plan.strict {
                    Op::StoreName
                } else {
                    Op::StoreLoose
                }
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

    fn register_resource(
        &mut self,
        width: u16,
        area: Span,
        out: u8,
        tmp: u8,
        asynchronous: bool,
    ) -> Result<(), Error> {
        // Register before initializing the lexical binding. The
        // method getter can observe its temporal dead zone.
        self.region
            .name(width + 4, area)
            .ok_or(Error::Limit(area))?;
        self.words.push(Op::Copy.abc(out + 4, tmp, 0));
        self.words.push(Op::IsNullish.abc(out + 2, out + 4, 0));
        self.words
            .push(Op::IfFalse.branch(out + 2, 2).expect("register"));
        self.words
            .push(Op::Empty.abc(self.control.cursors as u8, 0, 0));
        self.words
            .push(Op::Jump.branch(0, 3).expect("null resource"));
        self.words.push(Op::RegisterResource.abc(out + 2, 0, 0));
        self.words
            .push(if asynchronous { Op::True } else { Op::False }.abc(out + 3, 0, 0));
        self.words
            .push(Op::Call.abc(self.control.cursors as u8, out + 2, 1));
        self.control.cursors += 1;
        Ok(())
    }

    fn body(
        &mut self,
        statements: &[Statement],
        function: Option<&Function>,
        links: Option<&ruvex_syntax::ModuleLinks>,
        dependencies: &[modules::ImportSlot<'_>],
    ) -> Result<(), Error> {
        self.async_generator = function.is_some_and(|f| f.generator && f.asynchronous);
        let area = Span {
            start: 0,
            end: self.source.raw.len() as u32,
        };
        self.control = control::Control::new(self.plan.width(), area, statements)?;
        let base = self.control.width;
        let mut count = 0u16;
        let mut peak = 0;
        for stmt in statements {
            match stmt {
                Statement::With(_) => {
                    count = count.checked_add(1).ok_or(Error::Limit(area))?;
                    peak = peak.max(count)
                }
                Statement::EndWith => {
                    count = count.checked_sub(1).ok_or(Error::Unsupported(area))?
                }
                _ => {}
            }
        }
        self.objects.clear();
        self.objects
            .try_reserve(usize::from(peak))
            .map_err(|_| Error::Allocation)?;
        let width = base.checked_add(peak).ok_or(Error::Limit(area))?;
        // Iteration temporaries must be above all live object-environment registers.
        self.control.width = width;
        let out = self
            .region
            .name(width, area)
            .ok_or(Error::Limit(area))?
            .register;
        // Include call setup, captured variables, entry copies and fallthrough.
        let start = self.words.len();
        let object_layers = usize::from(peak) + self.plan.objects.len();
        let object_bound = if object_layers == 0 {
            0
        } else {
            let references = self
                .nodes
                .iter()
                .filter(|node| {
                    matches!(
                        node.form,
                        Form::Name | Form::Assign { .. } | Form::Update { .. }
                    )
                })
                .count()
                + statements
                    .iter()
                    .filter(|s| matches!(s, Statement::Declare { .. }))
                    .count();
            references
                .saturating_mul(16 * object_layers + 16)
                .min(ruvex_bytecode::MAX_WORDS)
        };
        let bound = object_bound
            + links.map_or(0, |l| 9 + 5 * l.requests.len() + 7 * l.attributes.len())
            + 4 * dependencies.len()
            + self
                .nodes
                .iter()
                .map(|node| match node.form {
                    Form::Class {
                        instance, statics, ..
                    } => {
                        16 + 5 * usize::from(instance.is_some())
                            + 6 * usize::from(statics.is_some())
                    }
                    Form::Yield { delegate: true, .. } if self.async_generator => 128,
                    Form::Yield { .. } if self.async_generator => 18,
                    Form::Yield { delegate: true, .. } => 64,
                    Form::Yield { .. } | Form::Unary("await", _) => 12,
                    Form::PatternStep(ruvex_syntax::Pattern::Array) => 48,
                    Form::PatternStep(_) => 20,
                    _ => 5,
                })
                .sum::<usize>()
            + function.map_or(0, |f| {
                6 * f.arity() + f.patterns.iter().map(|p| 48 * p.steps.len()).sum::<usize>()
            })
            + 3 * statements.len()
            + statements
                .iter()
                .map(|s| match s {
                    Statement::Case(_) | Statement::EndSwitch => 2,
                    Statement::Resource(..) => 10,
                    Statement::Release(..) => 48,
                    Statement::Finally => 20,
                    Statement::Pattern(ruvex_syntax::Pattern::Array) => 40,
                    Statement::Pattern(_) => 16,
                    Statement::Return(Some(_)) if self.async_generator => 6,
                    Statement::Enumerate {
                        asynchronous: true, ..
                    } => 144,
                    Statement::Enumerate { values: true, .. } => 56,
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
        self.plan.initialize(
            &mut self.words,
            out,
            function.is_some_and(|f| f.kind.derived()),
        )?;
        if function.is_some_and(|f| f.kind == FunctionKind::ClassConstructor) {
            // Base initialization precedes default parameters.
            self.initialize_instance(width, None, area)?;
        }
        if function.is_some_and(|f| f.kind == FunctionKind::DefaultDerived) {
            // Forward the actual argument list without invoking an Array iterator.
            let args = self
                .region
                .name(width + 2, area)
                .ok_or(Error::Limit(area))?
                .register;
            self.words.push(Op::SuperBase.abc(out, 0, 0));
            self.words.push(Op::LoadCell.abc(out + 1, 0, 1));
            self.words.push(Op::Rest.abc(args, 0, 0));
            self.words.push(Op::SuperList.abc(out, out, args));
            self.words.push(Op::BindThis.abc(out, 0, 0));
            self.initialize_instance(width + 1, Some(out), area)?;
            self.words.push(Op::Return.abc(out, 0, 0));
            return Ok(());
        }
        if self.plan.has_script_declarations() {
            self.declare_script(statements)?;
        }
        if let Some(f) = function {
            self.plan.initial_arguments(&mut self.words);
            let mut arguments_register = out;
            if self.plan.arguments {
                if let Some(c) = self.plan.binding("arguments") {
                    self.words.push(Op::Arguments.abc(out, 0, 0));
                    self.words.push(Op::StoreCell.abc(out, 0, c));
                } else {
                    let dst = self
                        .plan
                        .slot("arguments")
                        .expect("implicit argument register");
                    arguments_register = dst;
                    self.words.push(Op::Arguments.abc(dst, 0, 0));
                }
            }
            // Ordinary names arrive in their final registers. Only a
            // non-simple list needs the initialization prologue.
            if f.rest || f.parameter_nodes != 0 || !f.patterns.is_empty() {
                self.unpack_parameters(f, width)?;
            }
            if self.plan.separate_body_variables {
                self.words.push(Op::OpenVars.abc(1, 0, 0));
            }
            self.plan.copy_body_arguments(&mut self.words);
            self.plan.bind_inputs(&mut self.words, arguments_register);
            // Keep syntax nodes in source order for binding analysis. Install the
            // private methods and accessors before evaluating any field.
            if f.kind == FunctionKind::Method {
                for &stmt in statements {
                    if let Statement::Expression(expr) = stmt
                        && matches!(self.nodes[expr].form, Form::InstallPrivate { .. })
                    {
                        self.emit(expr, width)?;
                    }
                }
            }
        }
        for &stmt in statements {
            if let Statement::Function {
                name,
                index,
                block: false,
            } = stmt
            {
                if self
                    .plan
                    .projection(name.spelling(self.source).expect("function name"))
                    .is_some()
                {
                    continue;
                }
                self.named_closure(index, out, name)?;
                // Function instantiation targets the variable environment. A var
                // initializer instead writes through the nearer catch parameter.
                if self
                    .plan
                    .catch_declaration(name.spelling(self.source).expect("function name"))
                {
                    if let Some(cell) = self
                        .plan
                        .catch_variable(name.spelling(self.source).expect("function name"))
                    {
                        self.words.push(Op::StoreCell.abc(out, 0, cell));
                    } else {
                        let store = self.global(name, Op::StoreLoose, out)?;
                        self.words.push(store);
                    }
                    continue;
                }
                self.assign_declared(
                    name,
                    out,
                    if self.plan.module {
                        Kind::Let
                    } else {
                        Kind::Var
                    },
                )?;
            }
        }
        if function.is_some_and(|f| f.generator || f.asynchronous) {
            self.words.push(Op::GeneratorStart.abc(0, 0, 0));
            if let Some(links) = links {
                self.await_dependencies(links, dependencies, width, area)?;
            }
        }
        if self.plan.module && function.is_none() {
            self.module_init
                .try_reserve(self.words.len() - start)
                .map_err(|_| Error::Allocation)?;
            self.module_init.extend(self.words.drain(start..));
        }
        let mut completion = false;
        for (index, &stmt) in statements.iter().enumerate() {
            self.plan.advance(index, stmt);
            match stmt {
                Statement::Enter => {
                    if self.control.repeating()
                        && let Some((first, last)) = self.plan.cell_range()
                    {
                        self.words.push(Op::FreshCells.abc(0, first, last));
                    }
                    // Keep the preceding completion value live across block entry.
                    for i in 0..self.plan.block_functions().len() {
                        let (name, id) = self.plan.block_functions()[i];
                        let tmp = self
                            .region
                            .name(width + 1, name)
                            .ok_or(Error::Limit(name))?
                            .register;
                        self.named_closure(id, tmp, name)?;
                        self.assign_declared(name, tmp, Kind::Let)?;
                    }
                }
                Statement::Function {
                    block: true, name, ..
                } if self.plan.legacy_update(index) => {
                    let tmp = self
                        .region
                        .name(width + 1, name)
                        .ok_or(Error::Limit(name))?
                        .register;
                    let load = self.load(name, tmp)?;
                    self.words.push(load);
                    let scope = self.plan.root_scope();
                    self.assign_declared(name, tmp, Kind::Var)?;
                    self.plan.restore_scope(scope);
                }
                Statement::Exit | Statement::Function { .. } => {}
                Statement::Expression(expr) => {
                    if matches!(self.nodes[expr].form, Form::InstallPrivate { .. }) {
                        continue;
                    }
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
                    if self.async_generator && expr.is_some() {
                        let mode = self
                            .region
                            .name(width + 1, area)
                            .ok_or(Error::Limit(area))?
                            .register;
                        if result != out {
                            self.words.push(Op::Copy.abc(out, result, 0));
                        }
                        control::await_value(&mut self.words, out, mode);
                        self.control.returning(&mut self.words, out)?;
                    } else {
                        self.control.returning(&mut self.words, result)?;
                    }
                }
                Statement::With(expr) => {
                    let v = self.emit(expr, width)?;
                    let r = self.scope_reg(base + self.objects.len() as u16, area)?;
                    self.words.push(Op::BoxScope.abc(r, v, 0));
                    if let Some(slot) = self.plan.object_slot() {
                        if self.control.repeating() {
                            self.words.push(Op::FreshCells.abc(0, slot, slot));
                        }
                        self.words.push(Op::InitCell.abc(r, 0, slot));
                    }
                    self.objects.push((r, self.plan.scope_id()));
                    if function.is_none() {
                        self.words.push(Op::Empty.abc(out, 0, 0));
                        completion = true
                    }
                }
                Statement::EndWith => {
                    self.objects.pop().ok_or(Error::Unsupported(area))?;
                }
                Statement::If(expr) => {
                    // Only Script observes the normal completion of an if.
                    if function.is_none() {
                        self.words.push(Op::Empty.abc(out, 0, 0));
                    }
                    let (op, test) =
                        self.false_edge(expr, width + u16::from(function.is_none()))?;
                    self.control.branch(&mut self.words, op, test);
                    completion = function.is_none();
                }
                Statement::Switch(expr) => {
                    self.emit(expr, width)?;
                    self.control.selection(&mut self.words, out);
                    completion = function.is_none();
                }
                Statement::Case(expr) => {
                    let previous = self.control.next_case(&mut self.words)?;
                    let test = expr.map(|expr| self.emit(expr, width + 1)).transpose()?;
                    self.control.case_body(&mut self.words, previous, test)?;
                }
                Statement::Label => self.control.begin_label()?,
                Statement::EndLabel => self.control.end_label(&mut self.words)?,
                Statement::LabelJump { target, advance } => {
                    let constant =
                        u16::try_from(self.pool.len()).map_err(|_| Error::Limit(area))?;
                    self.constant(area, 0, f64::from(constant) + 1.0)?;
                    self.control.labeled(
                        &mut self.words,
                        out,
                        crate::control::Destination {
                            target,
                            advance,
                            constant,
                        },
                    )?;
                }
                Statement::Break(span) => {
                    self.control.transfer(&mut self.words, out, span, false)?
                }
                Statement::Continue(span) => {
                    self.control.transfer(&mut self.words, out, span, true)?
                }
                Statement::Enumerate { .. } => {
                    self.enumerate(statements, index, out, area)?;
                    completion = function.is_none();
                }
                Statement::EndEnumeration {
                    values,
                    asynchronous,
                } => {
                    self.control.advance(&mut self.words)?;
                    if values {
                        let key = self.text_word(area, Op::Text, out, "return")?;
                        let keys = if asynchronous {
                            let method = self.control.cursors as u8 - 8;
                            Some([
                                self.text_word(area, Op::Text, method, "done")?,
                                self.text_word(area, Op::Text, method, "value")?,
                            ])
                        } else {
                            None
                        };
                        self.control
                            .finish_iterator(&mut self.words, out, key, keys)?;
                        self.control.cursors -= if asynchronous { 8 } else { 4 };
                    } else {
                        self.control.end_loop(&mut self.words)?;
                        self.control.cursors -= 1;
                    }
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
                    self.control.iteration(&mut self.words, out, step, renew);
                    if let Some(expr) = test {
                        let register = self.operand(expr, width + 1)?;
                        self.control.condition(&mut self.words, register)
                    }
                    completion = function.is_none();
                }
                Statement::EndLoop(tail) => {
                    if let Some(step) = self.control.advance(&mut self.words)? {
                        self.discard(step, width + 1)?;
                    }
                    if let Some(expr) = tail {
                        let register = self.operand(expr, width + 1)?;
                        self.control.end_post_test(&mut self.words, register)?;
                    } else {
                        self.control
                            .end_pre_test(&mut self.words, &mut self.region)?;
                    }
                    completion = function.is_none();
                }
                Statement::EndSwitch => self.control.end_selection(&mut self.words)?,
                Statement::Throw(expr) => {
                    let src = self.operand(expr, width)?;
                    self.words.push(Op::Throw.abc(src, 0, 0));
                }
                Statement::CatchPattern { start, .. } => {
                    self.unpack(statements, start..index, width, area)?;
                    self.words.push(Op::Empty.abc(out, 0, 0));
                    completion = function.is_none();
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
                    // A resource declaration has an empty completion, unlike
                    // an explicit try statement, which resets it to undefined.
                    let preserve = completion
                        && matches!(stmt, Statement::Try { .. })
                        && index >= 2
                        && matches!(statements[index - 2], Statement::Resource(..))
                        && matches!(statements[index - 1], Statement::Declare { .. });
                    self.control
                        .boundary(&mut self.words, stmt, out, preserve)?;
                    completion = function.is_none();
                }
                Statement::Pattern(_) => {}
                Statement::Unpack { start, source } => {
                    let depth = width + u16::from(completion);
                    self.plan.advance(start, stmt);
                    self.emit(source, depth)?;
                    self.unpack(statements, start..index, depth, area)?;
                }
                Statement::Resource(_, first) => {
                    if first {
                        self.words
                            .push(Op::Empty.abc(self.control.cursors as u8, 0, 0));
                        self.control.cursors += 1;
                    }
                }
                Statement::Release(asynchronous, offset) => {
                    let saved = self.control.cleanup_register()?;
                    self.control.cursors -= 1;
                    self.region
                        .name(width + if asynchronous { 3 } else { 2 }, area)
                        .ok_or(Error::Limit(area))?;
                    let release = self.control.cursors as u8;
                    let state = offset.map(|n| release - 1 - n as u8);
                    let last = offset == Some(0);
                    if last {
                        self.control.cursors -= 1;
                    }
                    self.words.push(Op::IsNullish.abc(out, release, 0));
                    let invoke = control::marker(&mut self.words);
                    if asynchronous {
                        if let Some(state) = state {
                            self.words
                                .push(Op::IfTrue.branch(state, 1).expect("pending"));
                            self.words.push(Op::False.abc(state, 0, 0));
                        } else {
                            self.words.push(Op::Empty.abc(out, 0, 0));
                            control::await_value(&mut self.words, out, out + 1);
                        }
                    }
                    let skip = control::marker(&mut self.words);
                    control::patch(area, &mut self.words, invoke, Op::IfFalse, out)?;
                    if !asynchronous && let Some(state) = state {
                        control::flush_disposal(&mut self.words, state, out);
                    }
                    let guard = asynchronous.then(|| control::marker(&mut self.words));
                    self.words.push(Op::Copy.abc(out, release, 0));
                    self.words.push(Op::Copy.abc(out + 1, saved + 1, 0));
                    self.words.push(Op::Copy.abc(out + 2, saved, 0));
                    self.words.push(Op::Call.abc(out, out, 1));
                    if let Some(guard) = guard {
                        if let Some(state) = state {
                            self.words.push(Op::True.abc(state, 0, 0));
                        }
                        control::await_value(&mut self.words, out, out + 1);
                        let success = control::marker(&mut self.words);
                        control::patch(area, &mut self.words, guard, Op::Guard, out + 3)?;
                        if last {
                            control::flush_disposal(&mut self.words, state.unwrap(), out);
                        }
                        // Combine the pending throw only after the call or
                        // await has failed. Never await the combined error.
                        self.words.push(Op::Copy.abc(out, release, 0));
                        self.words.push(Op::Copy.abc(out + 1, saved + 1, 0));
                        self.words.push(Op::Copy.abc(out + 2, saved, 0));
                        self.words.push(Op::Call.abc(out, out, 2));
                        control::patch(area, &mut self.words, success, Op::Jump, 0)?;
                    }
                    control::patch(area, &mut self.words, skip, Op::Jump, 0)?;
                    if last {
                        control::flush_disposal(&mut self.words, state.unwrap(), out);
                    }
                }
                Statement::Declare { kind, name, init } => {
                    // An initialized sloppy var runs once before evaluating
                    // the enumerable. The loop still assigns each key separately.
                    if init.is_none()
                        && matches!(statements.get(index+1),Some(Statement::Enumerate{target:EnumerationTarget::Binding(_,binding),..}) if *binding==name)
                    {
                        continue;
                    }
                    let depth = width + u16::from(completion);
                    if let Some(expr) = init {
                        if kind == Kind::Var
                            && let Some(place) = self.object_lookup(name, depth)?
                        {
                            let v = self.initializer(expr, depth + 3, name)?;
                            self.write_scoped_var(name, v, place)?;
                            continue;
                        }
                        let tmp = self.initializer(expr, depth, name)?;
                        if let Some(Statement::Resource(asynchronous, _)) =
                            index.checked_sub(1).and_then(|i| statements.get(i))
                        {
                            self.register_resource(width, area, out, tmp, *asynchronous)?;
                            self.assign_declared(name, out + 4, kind)?;
                        } else {
                            self.assign_declared(name, tmp, kind)?;
                        }
                    } else if kind == Kind::Let {
                        if index > 0
                            && matches!(
                                statements[index - 1],
                                Statement::Pattern(ruvex_syntax::Pattern::Target(_))
                            )
                        {
                            continue;
                        }
                        let spelling = name.spelling(self.source).expect("declaration");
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
        if self.plan.module && function.is_none() {
            // The root owns its register window until the task completes. Replace
            // suspension pairs in place to preserve all branch and handler targets.
            for word in &mut self.words[start..] {
                let ins = ruvex_bytecode::Decoded::decode(*word).expect("patched instruction");
                match ins.op {
                    Op::Yield => *word = Op::ModuleAwait.abc(ins.a, 0, 0),
                    Op::ResumeKind => *word = Op::False.abc(ins.a, 0, 0),
                    _ => {}
                }
            }
        }
        if !completion || self.plan.module {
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
        last: Option<usize>,
        depth: u16,
        dst: u8,
        span: Span,
        op: Op,
    ) -> Result<u32, Error> {
        let target = self.nodes[callee];
        let projection = if op == Op::Call && matches!(target.form, Form::Name) {
            self.plan
                .projection(target.span.spelling(self.source).expect("callee"))
        } else {
            None
        };
        if projection.is_none() {
            self.call_target(callee, depth, dst, span, op)?;
        }
        let op = if op == Op::Call
            && matches!(target.form, Form::Name)
            && target.span.spelling(self.source) == Some("eval")
            && may_evaluate(self.nodes, last)
        {
            if !self.plan.global_eval_site() {
                Op::EvalCall
            } else if self.plan.strict {
                Op::StrictEvalCall
            } else {
                op
            }
        } else {
            op
        };
        let word = self.call_arguments(last, depth, dst, span, op, projection)?;
        if op == Op::EvalCall && projection.is_none() {
            let scope = self.plan.eval_scope()?;
            let info = self.text_word(span, Op::EvalScope, 0, &scope)?;
            self.words.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.words.push(info);
        }
        Ok(word)
    }

    pub(super) fn call_arguments(
        &mut self,
        mut last: Option<usize>,
        depth: u16,
        dst: u8,
        span: Span,
        op: Op,
        projection: Option<bindings::Projection>,
    ) -> Result<u32, Error> {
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
            let op = if op == Op::SuperCall {
                Op::SuperList
            } else if op == Op::Construct {
                Op::ConstructList
            } else if op == Op::StrictEvalCall {
                Op::StrictEvalList
            } else if op == Op::EvalCall {
                Op::EvalList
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
