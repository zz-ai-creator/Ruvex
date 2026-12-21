//! Static module graph. Link names to shared activation cells before emitting
//! any evaluation code. Dependency order is independent of table order.
use super::*;
use bindings::Cell;
use ruvex_syntax::ModuleLinks;

pub struct ModuleSource<'a> {
    pub specifier: &'a str,
    pub source: &'a str,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleError {
    Compile(Error),
    DependencySyntax(ruvex_syntax::Error),
    UnsupportedAttributes,
    MissingModule,
    MissingExport,
    AmbiguousExport,
    Limit,
}
fn unit_error(err: Error, dependency: bool) -> ModuleError {
    match err {
        Error::Syntax(e) if dependency => ModuleError::DependencySyntax(e),
        other => ModuleError::Compile(other),
    }
}

impl From<Error> for ModuleError {
    fn from(e: Error) -> Self {
        Self::Compile(e)
    }
}
type Result<T, E = ModuleError> = core::result::Result<T, E>;
fn allocation(_: alloc::collections::TryReserveError) -> ModuleError {
    ModuleError::Compile(Error::Allocation)
}

struct Graph<'a> {
    input: &'a [ModuleSource<'a>],
    units: Vec<Option<(ruvex_syntax::Script, ModuleLinks)>>,
    edges: Vec<Vec<usize>>,
    order: Vec<usize>,
    work: usize,
}
impl Graph<'_> {
    fn visit(&mut self, id: usize, depth: usize) -> Result<()> {
        if self.units[id].is_some() {
            return Ok(());
        }
        if depth >= 64 {
            return Err(ModuleError::Limit);
        }
        let (body, links) = ruvex_syntax::parse_module(self.input[id].source).map_err(|error| {
            if depth == 0 {
                ModuleError::Compile(Error::Syntax(error))
            } else {
                ModuleError::DependencySyntax(error)
            }
        })?;
        if !links.attributes.is_empty() {
            return Err(ModuleError::UnsupportedAttributes);
        }
        self.edges[id]
            .try_reserve(links.requests.len())
            .map_err(allocation)?;
        for name in &links.requests {
            self.work = self
                .work
                .checked_sub(self.input.len())
                .ok_or(ModuleError::Limit)?;
            let dest = self
                .input
                .iter()
                .position(|m| name.iter().copied().eq(m.specifier.encode_utf16()))
                .ok_or(ModuleError::MissingModule)?;
            self.edges[id].push(dest);
        }
        self.units[id] = Some((body, links));
        for i in 0..self.edges[id].len() {
            self.visit(self.edges[id][i], depth + 1)?
        }
        self.order.push(id);
        Ok(())
    }
}

struct Record<'s> {
    raw: &'s str,
    links: &'s ModuleLinks,
    edges: &'s [usize],
}
impl<'s> Record<'s> {
    fn text(&self, s: Span) -> &'s str {
        if s.start == s.end {
            "default"
        } else {
            self.links.name(self.raw, s).expect("module span")
        }
    }
}

fn imports_dynamically(body: &ruvex_syntax::Script) -> bool {
    body.nodes
        .iter()
        .any(|n| matches!(n.form, ruvex_syntax::Form::Import))
        || body.functions.iter().any(|f| imports_dynamically(&f.body))
}

pub(super) struct Deferred<'s> {
    pub name: &'s str,
    pub source: Source<'s>,
    pub function: Option<&'s Function>,
    pub unsupported: bool,
    pub links: &'s ModuleLinks,
    pub stars: &'s [Star],
}

pub(super) struct ImportSlot<'s> {
    request: usize,
    name: Option<&'s str>,
    pub slot: u8,
}

impl<'s> Deferred<'s> {
    pub(super) fn dependencies(
        &'s self,
        plan: &mut Plan<'s>,
    ) -> Result<Vec<ImportSlot<'s>>, Error> {
        let mut aliases = Vec::new();
        let mut slots = Vec::new();
        aliases
            .try_reserve(self.links.imports.len())
            .map_err(|_| Error::Allocation)?;
        slots
            .try_reserve(self.links.imports.len() + self.links.exports.len() + self.stars.len())
            .map_err(|_| Error::Allocation)?;
        let mut add = |req, span: Span| -> Result<u8, Error> {
            let slot = u8::try_from(plan.cells).map_err(|_| Error::Limit(span))?;
            plan.cells += 1;
            let name = if span.start == span.end {
                Some("default")
            } else if span.in_text(self.source.raw) == Some("*") {
                None
            } else {
                self.links.name(self.source.raw, span)
            };
            slots.push(ImportSlot {
                request: req,
                name,
                slot,
            });
            Ok(slot)
        };
        for item in &self.links.imports {
            let index = add(item.request, item.imported)?;
            aliases.push((
                self.links
                    .name(self.source.raw, item.local)
                    .expect("import binding"),
                Cell {
                    depth: 0,
                    index,
                    constant: true,
                    identity: false,
                    element: None,
                },
            ));
        }
        for item in &self.links.exports {
            if let Some(req) = item.request {
                add(req, item.local)?;
            }
        }
        for (request, name) in self.stars {
            let slot =
                u8::try_from(plan.cells).map_err(|_| Error::Limit(Span { start: 0, end: 0 }))?;
            plan.cells += 1;
            slots.push(ImportSlot {
                request: *request,
                name: Some(name),
                slot,
            });
        }
        plan.import_cells(aliases);
        Ok(slots)
    }
}

impl Emitter<'_> {
    pub(super) fn await_dependencies(
        &mut self,
        links: &ModuleLinks,
        slots: &[ImportSlot<'_>],
        width: u16,
        span: Span,
    ) -> Result<(), Error> {
        if links.requests.is_empty() {
            return Ok(());
        }
        let dst = self
            .region
            .name(width, span)
            .ok_or(Error::Limit(span))?
            .register;
        let arg = self
            .region
            .name(width + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        let group = if links.requests.len() > 1 {
            let reg = self
                .region
                .name(width + 3, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.words.push(Op::NewArray.abc(reg, 0, 0));
            Some(reg)
        } else {
            None
        };
        for name in &links.requests {
            let index = u16::try_from(self.strings.len()).map_err(|_| Error::Limit(span))?;
            self.strings.try_reserve(1).map_err(|_| Error::Allocation)?;
            let mut text = Vec::new();
            text.try_reserve(name.len())
                .map_err(|_| Error::Allocation)?;
            text.extend_from_slice(name);
            self.strings.push(text);
            self.words.extend([
                Op::ImportFunction.abc(dst, 0, 0),
                Op::Empty.abc(dst + 1, 0, 0),
                Op::Text.indexed(arg, index),
                Op::Call.abc(dst, dst, 1),
            ]);
            if let Some(reg) = group {
                self.words.push(Op::Append.abc(reg, dst, 0));
            }
        }
        if let Some(reg) = group {
            self.words.extend([
                Op::ModuleJoin.abc(dst, 0, 0),
                Op::Empty.abc(dst + 1, 0, 0),
                Op::Copy.abc(arg, reg, 0),
                Op::Call.abc(reg, dst, 1),
            ]);
            control::await_value(&mut self.words, reg, dst + 1);
        } else {
            control::await_value(&mut self.words, dst, dst + 1);
        }
        for target in slots {
            if let Some(reg) = group {
                if let Ok(index) = u8::try_from(target.request) {
                    self.words.push(Op::GetIndex.abc(dst, reg, index));
                } else {
                    let word = self.constant(span, arg, target.request as f64)?;
                    self.words.extend([word, Op::Get.abc(dst, reg, arg)]);
                }
            }
            if let Some(key) = target.name {
                let word = self.text_word(span, Op::Text, arg, key)?;
                self.words
                    .extend([word, Op::BindImport.abc(dst, arg, target.slot)]);
            } else {
                self.words.push(Op::InitCell.abc(dst, 0, target.slot));
            }
        }
        Ok(())
    }
}

type Star = (usize, alloc::string::String);

struct Candidate<'a> {
    stars: Vec<Star>,
    raw: &'a str,
    name: &'a str,
    body: Option<Function>,
    unsupported: bool,
    links: ModuleLinks,
}

fn candidate<'a>(input: &ModuleSource<'a>, table: &[ModuleSource<'a>]) -> Result<Candidate<'a>> {
    let invalid = || Candidate {
        stars: Vec::new(),
        raw: input.source,
        name: input.specifier,
        body: None,
        unsupported: false,
        links: ModuleLinks::default(),
    };
    let (body, links) = match ruvex_syntax::parse_module(input.source) {
        Ok(pair) => pair,
        Err(e)
            if matches!(
                e.kind,
                ruvex_syntax::ErrorKind::InvalidToken | ruvex_syntax::ErrorKind::InvalidBinding
            ) =>
        {
            return Ok(invalid());
        }
        Err(e)
            if matches!(
                e.kind,
                ruvex_syntax::ErrorKind::Expected | ruvex_syntax::ErrorKind::Trailing
            ) =>
        {
            return Ok(Candidate {
                unsupported: true,
                ..invalid()
            });
        }
        Err(e) => return Err(ModuleError::Compile(Error::Syntax(e))),
    };
    if !links.attributes.is_empty() {
        return Ok(Candidate {
            unsupported: true,
            ..invalid()
        });
    }
    // Check the reachable static graph, including early errors in
    // nested bodies. A sibling with an unsupported operation must not
    // disable the whole bundle. Resource and verifier failures propagate.
    let mut stars = Vec::new();
    match compile_graph(&[], table, input.specifier, false, Some(&mut stars)) {
        Ok(_) => {}
        Err(ModuleError::Compile(Error::Syntax(e)))
            if matches!(
                e.kind,
                ruvex_syntax::ErrorKind::InvalidToken | ruvex_syntax::ErrorKind::InvalidBinding
            ) =>
        {
            return Ok(invalid());
        }
        Err(ModuleError::MissingExport | ModuleError::AmbiguousExport) => return Ok(invalid()),
        Err(ModuleError::DependencySyntax(e))
            if matches!(
                e.kind,
                ruvex_syntax::ErrorKind::InvalidToken | ruvex_syntax::ErrorKind::InvalidBinding
            ) =>
        {
            return Ok(invalid());
        }
        Err(
            ModuleError::Compile(Error::Unsupported(_))
            | ModuleError::MissingModule
            | ModuleError::UnsupportedAttributes
            | ModuleError::DependencySyntax(_),
        ) => {
            return Ok(Candidate {
                unsupported: true,
                ..invalid()
            });
        }
        Err(e) => return Err(e),
    }
    Ok(Candidate {
        stars,
        raw: input.source,
        name: input.specifier,
        unsupported: false,
        body: Some(Function {
            source: None,
            name: None,
            kind: FunctionKind::Expression,
            generator: false,
            asynchronous: true,
            bindings: Vec::new(),
            patterns: Vec::new(),
            parameter_nodes: 0,
            rest: false,
            uses_home: false,
            defaults: Vec::new(),
            body,
        }),
        links,
    })
}

pub(super) struct Namespace<'s> {
    pub publish: Option<(usize, &'s str)>,
    pub cell: u8,
    pub exports: Vec<(&'s str, u8)>,
}

struct Resolver<'s, 'a> {
    namespace_cells: &'a [Option<u8>; 256],
    units: &'a [Record<'s>],
    plans: &'a VecDeque<Plan<'s>>,
    positions: &'a [usize],
    active: Vec<(usize, &'s str)>,
    fuel: usize,
}
impl<'s> Resolver<'s, '_> {
    fn binding(&mut self, unit: &Record<'s>, request: usize, span: Span) -> Result<Option<u8>> {
        let id = self.positions[unit.edges[request]];
        if span.in_text(unit.raw) == Some("*") {
            return Ok(self.namespace_cells[id]);
        }
        self.resolve(id, unit.text(span))
    }

    fn namespace(&mut self, id: usize, cell: u8) -> Result<Namespace<'s>> {
        let mut seen = [false; 256];
        let mut pending = Vec::new();
        pending.try_reserve(self.units.len()).map_err(allocation)?;
        pending.push(id);
        seen[id] = true;
        let mut names = Vec::new();
        while let Some(i) = pending.pop() {
            let m = &self.units[i];
            self.fuel = self
                .fuel
                .checked_sub(1 + m.links.exports.len() + m.links.stars.len())
                .ok_or(ModuleError::Limit)?;
            names
                .try_reserve(m.links.exports.len())
                .map_err(allocation)?;
            for e in &m.links.exports {
                let name = m.text(e.exported);
                if i == id || name != "default" {
                    names.push(name);
                }
            }
            for &request in &m.links.stars {
                let dst = self.positions[m.edges[request]];
                if !seen[dst] {
                    pending.push(dst);
                    seen[dst] = true;
                }
            }
        }
        names.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        names.dedup();
        let mut exports = Vec::new();
        exports.try_reserve(names.len()).map_err(allocation)?;
        for name in names {
            match self.resolve(id, name) {
                Ok(Some(index)) => exports.push((name, index)),
                Ok(None) | Err(ModuleError::AmbiguousExport) => self.active.clear(),
                Err(e) => return Err(e),
            }
        }
        Ok(Namespace {
            cell,
            exports,
            publish: None,
        })
    }
    fn local(&mut self, id: usize, name: &'s str) -> Result<Option<u8>> {
        if let Some(cell) = self.plans[id].module_cell(name) {
            return Ok(Some(cell));
        }
        let unit = &self.units[id];
        if let Some(i) = unit
            .links
            .imports
            .iter()
            .find(|i| unit.text(i.local) == name)
        {
            return self.binding(unit, i.request, i.imported);
        }
        Ok(None)
    }
    fn resolve(&mut self, id: usize, name: &'s str) -> Result<Option<u8>> {
        if self.active.contains(&(id, name)) {
            return Ok(None);
        }
        if self.active.len() >= 96 {
            return Err(ModuleError::Limit);
        }
        self.active.push((id, name));
        let unit = &self.units[id];
        self.fuel = self
            .fuel
            .checked_sub(1 + unit.links.exports.len() + unit.links.imports.len())
            .ok_or(ModuleError::Limit)?;
        let mut result = None;
        if let Some(e) = unit
            .links
            .exports
            .iter()
            .find(|e| unit.text(e.exported) == name)
        {
            result = if let Some(dep) = e.request {
                self.binding(unit, dep, e.local)?
            } else {
                self.local(id, unit.text(e.local))?
            };
        } else if name != "default" {
            for &request in &unit.links.stars {
                if let Some(cell) = self.resolve(self.positions[unit.edges[request]], name)? {
                    if result.is_some_and(|prev| prev != cell) {
                        return Err(ModuleError::AmbiguousExport);
                    }
                    result = Some(cell);
                }
            }
        }
        self.active.pop();
        Ok(result)
    }
}

/// Resolve exact specifiers in the supplied source table. Only reachable
/// modules are parsed. No ambient filesystem or network lookup occurs.
pub fn compile_modules(input: &[ModuleSource<'_>], entry: &str) -> Result<Program> {
    compile_module_scripts(&[], input, entry)
}

/// Evaluate Script setup units first. Their global names remain visible to
/// the modules, whose local declarations never enter the global table.
pub fn compile_module_scripts(
    prelude: &[&str],
    input: &[ModuleSource<'_>],
    entry: &str,
) -> Result<Program> {
    compile_graph(prelude, input, entry, false, None)
}

/// Include independent, non-static sources for on-demand evaluation.
/// Source code is compiled ahead of time. Evaluation is task-local.
pub fn compile_module_bundle(
    prelude: &[&str],
    input: &[ModuleSource<'_>],
    entry: &str,
) -> Result<Program> {
    compile_graph(prelude, input, entry, true, None)
}

fn compile_graph(
    prelude: &[&str],
    input: &[ModuleSource<'_>],
    entry: &str,
    bundle: bool,
    collect_stars: Option<&mut Vec<Star>>,
) -> Result<Program> {
    let n = input.len();
    if n > 256 || prelude.len() > 256 - n {
        return Err(ModuleError::Limit);
    }
    let mut left = 1usize << 20;
    for s in prelude
        .iter()
        .copied()
        .chain(input.iter().map(|m| m.source))
    {
        left = left.checked_sub(s.len()).ok_or(ModuleError::Limit)?;
    }
    for (i, m) in input.iter().enumerate() {
        if m.specifier.len() > 1024 || input[..i].iter().any(|x| x.specifier == m.specifier) {
            return Err(ModuleError::Limit);
        }
    }
    let root = input
        .iter()
        .position(|x| x.specifier == entry)
        .ok_or(ModuleError::MissingModule)?;
    let mut graph = Graph {
        input,
        units: Vec::new(),
        edges: Vec::new(),
        order: Vec::new(),
        work: 1 << 22,
    };
    graph.units.try_reserve(n).map_err(allocation)?;
    graph.units.resize_with(n, || None);
    graph.edges.try_reserve(n).map_err(allocation)?;
    graph.edges.resize_with(n, Vec::new);
    graph.order.try_reserve(n).map_err(allocation)?;
    graph.visit(root, 0)?;
    let count = prelude.len() + graph.order.len();
    let mut scripts = Vec::new();
    let mut texts = Vec::new();
    let mut records = Vec::new();
    let mut parts = Vec::new();
    let mut plans = VecDeque::new();
    scripts.try_reserve(prelude.len()).map_err(allocation)?;
    texts.try_reserve(count).map_err(allocation)?;
    records.try_reserve(graph.order.len()).map_err(allocation)?;
    parts.try_reserve(count).map_err(allocation)?;
    plans.try_reserve(count).map_err(allocation)?;
    for &src in prelude {
        scripts.push(ruvex_syntax::parse_script(src).map_err(Error::Syntax)?)
    }
    let ordered = prelude
        .iter()
        .copied()
        .zip(&scripts)
        .chain(graph.order.iter().map(|&i| {
            (
                input[i].source,
                &graph.units[i].as_ref().expect("visited").0,
            )
        }));
    let dynamic = ordered.clone().any(|(_, body)| imports_dynamically(body));
    for (src, body) in ordered.clone() {
        texts.push(Source::new(
            src,
            &body.nodes,
            &body.statements,
            &body.functions,
        )?)
    }
    let mut positions = [0usize; 256];
    for (index, &id) in graph.order.iter().enumerate() {
        positions[id] = index;
        records.push(Record {
            raw: input[id].source,
            links: &graph.units[id].as_ref().expect("visited").1,
            edges: &graph.edges[id],
        });
    }
    let mut base = 0;
    for (i, ((_, body), text)) in ordered.zip(&texts).enumerate() {
        let module = i >= prelude.len();
        let plan = Plan::build(
            text,
            &body.nodes,
            &body.statements,
            body.strict,
            &body.functions,
            None,
            (Vec::new(), !module, base, module, false),
        )
        .map_err(|e| unit_error(e, module && i + 1 < count))?;
        base = plan.cells;
        parts.push(Part::script(text, body));
        plans.push_back(plan);
    }
    let mut setup = VecDeque::new();
    setup.try_reserve(count).map_err(allocation)?;
    for _ in prelude {
        setup.push_back(plans.pop_front().expect("setup"))
    }
    let mut active = Vec::new();
    active.try_reserve(96).map_err(allocation)?;
    let mut aliases = Vec::new();
    aliases.try_reserve(records.len()).map_err(allocation)?;
    let mut namespace_cells = [None; 256];
    if dynamic {
        for slot in &mut namespace_cells[..records.len()] {
            *slot = Some(u8::try_from(base).map_err(|_| ModuleError::Limit)?);
            base += 1;
        }
    }
    for m in &records {
        let requests = m
            .links
            .imports
            .iter()
            .map(|i| (i.request, i.imported))
            .chain(
                m.links
                    .exports
                    .iter()
                    .filter_map(|e| e.request.map(|r| (r, e.local))),
            );
        for (request, span) in requests {
            if span.in_text(m.raw) == Some("*") {
                let slot = &mut namespace_cells[positions[m.edges[request]]];
                if slot.is_none() {
                    *slot = Some(u8::try_from(base).map_err(|_| ModuleError::Limit)?);
                    base += 1;
                }
            }
        }
    }
    plans.back_mut().ok_or(ModuleError::MissingModule)?.cells = base;
    let mut r = Resolver {
        namespace_cells: &namespace_cells,
        units: &records,
        plans: &plans,
        positions: &positions,
        active,
        fuel: 1 << 22,
    };
    for (id, m) in records.iter().enumerate() {
        let mut outer = Vec::new();
        outer
            .try_reserve(m.links.imports.len())
            .map_err(allocation)?;
        for item in &m.links.imports {
            let name = m.text(item.local);
            if plans[id].module_cell(name).is_some() {
                return Err(unit_error(
                    bindings::conflict(item.local),
                    id + 1 < records.len(),
                ));
            }
            let index = r
                .binding(m, item.request, item.imported)?
                .ok_or(ModuleError::MissingExport)?;
            outer.push((
                name,
                Cell {
                    depth: 0,
                    index,
                    constant: true,
                    identity: false,
                    element: None,
                },
            ));
        }
        for e in &m.links.exports {
            if e.request.is_none()
                && plans[id].module_cell(m.text(e.local)).is_none()
                && !m
                    .links
                    .imports
                    .iter()
                    .any(|i| m.text(i.local) == m.text(e.local))
            {
                return Err(unit_error(
                    bindings::conflict(e.local),
                    id + 1 < records.len(),
                ));
            }
            r.resolve(id, m.text(e.exported))?
                .ok_or(ModuleError::MissingExport)?;
        }
        aliases.push(outer);
    }
    if let Some(stars) = collect_stars {
        let id = positions[root];
        let m = &records[id];
        if !m.links.stars.is_empty() {
            // Resolve by original cell identity, so a diamond retains a name
            // while conflicting paths and implicit defaults stay hidden.
            for (name, cell) in r.namespace(id, 0)?.exports {
                if m.links.exports.iter().any(|e| m.text(e.exported) == name) {
                    continue;
                }
                for &request in &m.links.stars {
                    if r.resolve(positions[m.edges[request]], name)? == Some(cell) {
                        let mut owned = alloc::string::String::new();
                        owned.try_reserve(name.len()).map_err(allocation)?;
                        owned.push_str(name);
                        stars.try_reserve(1).map_err(allocation)?;
                        stars.push((request, owned));
                        break;
                    }
                }
            }
        }
    }
    let mut namespaces = Vec::new();
    for (id, &slot) in namespace_cells.iter().enumerate() {
        if let Some(cell) = slot {
            namespaces.try_reserve(1).map_err(allocation)?;
            let mut ns = r.namespace(id, cell)?;
            if dynamic {
                ns.publish = Some((prelude.len() + id, input[graph.order[id]].specifier));
            }
            namespaces.push(ns);
        }
    }
    for (mut plan, outer) in plans.into_iter().zip(aliases) {
        plan.import_cells(outer);
        setup.push_back(plan);
    }
    // DFS postorder puts the entry last. Child functions retain their
    // declaring unit even when emitted after the entry body.
    let mut candidates = Vec::new();
    if bundle && dynamic {
        for (i, item) in input.iter().enumerate() {
            if graph.units[i].is_none() {
                candidates.try_reserve(1).map_err(allocation)?;
                candidates.push(candidate(item, input)?);
            }
        }
    }
    let mut deferred = Vec::new();
    deferred.try_reserve(candidates.len()).map_err(allocation)?;
    for unit in &candidates {
        let source = if let Some(f) = &unit.body {
            Source::new(
                unit.raw,
                &f.body.nodes,
                &f.body.statements,
                &f.body.functions,
            )?
        } else {
            Source::default()
        };
        deferred.push(Deferred {
            name: unit.name,
            source,
            function: unit.body.as_ref(),
            unsupported: unit.unsupported,
            links: &unit.links,
            stars: &unit.stars,
        });
    }
    let mut current = 0;
    link_units(&parts, true, setup, &mut current, &namespaces, &deferred)
        .map_err(|e| unit_error(e, current >= prelude.len() && current + 1 < count))
}
