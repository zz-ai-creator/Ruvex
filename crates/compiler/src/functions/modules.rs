//! Static module graph. Link names to shared activation cells before emitting
//! any evaluation code. Dependency order is independent of table order.
use super::*;
mod json;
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

/// UTF-8 source, retained function and aggregate budgets for up to 256 units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleLimits {
    source: usize,
    function: usize,
    total: usize,
}

impl Default for ModuleLimits {
    fn default() -> Self {
        Self::standard()
    }
}
impl ModuleLimits {
    pub const fn standard() -> Self {
        Self {
            source: ruvex_syntax::MAX_EXTENDED_BYTES,
            function: ruvex_bytecode::MAX_LARGE_FUNCTION_BYTES,
            total: ruvex_bytecode::MAX_SOURCE_BYTES,
        }
    }
    pub const fn embedded() -> Self {
        Self {
            source: ruvex_syntax::MAX_BYTES,
            function: ruvex_bytecode::MAX_FUNCTION_BYTES,
            total: 1 << 20,
        }
    }
    /// Set per-unit and function limits with the standard aggregate budget.
    pub fn new(source: usize, function: usize) -> Self {
        Self::custom(source, function, Self::standard().total)
    }
    /// Budgets are byte ceilings, never allocation sizes.
    pub fn custom(source: usize, function: usize, total: usize) -> Self {
        let total = total.min(Self::standard().total);
        let source = source.min(Self::standard().source).min(total);
        Self {
            source,
            function: function.min(source).min(Self::standard().function),
            total,
        }
    }
    pub const fn source_bytes(self) -> usize {
        self.source
    }
    pub const fn function_bytes(self) -> usize {
        self.function
    }
    pub const fn total_bytes(self) -> usize {
        self.total
    }
    pub fn script(self, source: &str) -> Result<Program, Error> {
        crate::compile_script_bounded(source, self.source, self.function)
    }
    pub fn scripts(self, sources: &[&str]) -> Result<Program, Error> {
        script_units(sources, &[], self.source, self.function, self.total, &[])
    }
    pub fn script_utf16(self, source: &[u16]) -> Result<Program, crate::DynamicError> {
        crate::dynamic::compile_utf16_bounded(source, self.source, self.function)
    }

    /// Resolve the static graph, parsing only reachable JavaScript modules.
    pub fn compile(
        self,
        prelude: &[&str],
        input: &[ModuleSource<'_>],
        entry: &str,
    ) -> Result<Program> {
        json::prepare(self, prelude, input, |input| {
            compile_graph(prelude, input, entry, false, None, self)
        })
    }

    /// Include candidates for dynamic import from the supplied table.
    pub fn bundle(
        self,
        prelude: &[&str],
        input: &[ModuleSource<'_>],
        entry: &str,
    ) -> Result<Program> {
        json::prepare(self, prelude, input, |input| {
            compile_graph(prelude, input, entry, true, None, self)
        })
    }

    /// Compile script roots with an explicit dynamic import table.
    pub fn script_bundle(self, scripts: &[&str], input: &[ModuleSource<'_>]) -> Result<Program> {
        json::prepare(self, scripts, input, |input| {
            script_bundle(scripts, input, self)
        })
    }
}

struct Graph<'a> {
    limits: ModuleLimits,
    input: &'a [ModuleSource<'a>],
    units: Vec<Option<(ruvex_syntax::Script, ModuleLinks)>>,
    edges: Vec<Vec<usize>>,
    // Virtual leaves start after the source table. Resource names carry no
    // authority: every task must supply the payload independently.
    resources: Vec<(alloc::string::String, bool)>,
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
        if self.input[id].specifier.ends_with(".json") && self.input[id].source.is_empty() {
            return Err(ModuleError::DependencySyntax(ruvex_syntax::Error {
                at: 0,
                kind: ruvex_syntax::ErrorKind::InvalidToken,
            }));
        }
        let (body, links) =
            ruvex_syntax::parse_module_with_limit(self.input[id].source, self.limits.source)
                .map_err(|error| {
                    if depth == 0 {
                        ModuleError::Compile(Error::Syntax(error))
                    } else {
                        ModuleError::DependencySyntax(error)
                    }
                })?;
        self.edges[id]
            .try_reserve(links.requests.len())
            .map_err(allocation)?;

        for (request, name) in links.requests.iter().enumerate() {
            if let Ok(Some(kind @ ("bytes" | "text"))) = json::request_type(&links, request) {
                let binary = kind == "bytes";
                if name.len() > 1024 {
                    return Err(ModuleError::Limit);
                }
                self.work = self
                    .work
                    .checked_sub((1 + name.len()) * (1 + self.resources.len()))
                    .ok_or(ModuleError::Limit)?;
                let slot =
                    if let Some(i) = self.resources.iter().position(|(s, b)| {
                        *b == binary && name.iter().copied().eq(s.encode_utf16())
                    }) {
                        i
                    } else {
                        let i = self.resources.len();
                        if self.input.len() + i >= 256 {
                            return Err(ModuleError::Limit);
                        }
                        let mut key = alloc::string::String::new();
                        key.try_reserve(name.len() * 3).map_err(allocation)?;
                        for ch in core::char::decode_utf16(name.iter().copied()) {
                            key.push(ch.map_err(|_| ModuleError::MissingModule)?);
                        }
                        if key.len() > 1024 {
                            return Err(ModuleError::Limit);
                        }
                        self.resources.try_reserve(1).map_err(allocation)?;
                        self.resources.push((key, binary));
                        i
                    };
                self.edges[id].push(self.input.len() + slot);
                continue;
            }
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
            if self.edges[id][i] < self.input.len() {
                self.visit(self.edges[id][i], depth + 1)?
            }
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
    pub function_limit: usize,
    pub successor: Option<&'s str>,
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
                    parameter: false,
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
    // Launch each independent dependency before draining promise jobs.
    // The join retains namespace identity and BindImport aliases the live cells.
    pub(super) fn launch_siblings(
        &mut self,
        count: usize,
        imports: &[ImportSlot<'_>],
    ) -> Result<(), Error> {
        let span = Span { start: 0, end: 0 };
        let width = self.plan.width();
        let first = self
            .region
            .name(width, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.region
            .name(width + 3, span)
            .ok_or(Error::Limit(span))?;
        let group = first + 3;
        self.words
            .try_reserve(count * 4 + 6 + imports.len() * 3)
            .map_err(|_| Error::Allocation)?;
        self.words.push(Op::NewArray.abc(group, 0, 0));
        for i in 1..=count {
            self.words.extend([
                Op::Closure.indexed(first, i as u16),
                Op::Empty.abc(first + 1, 0, 0),
                Op::Call.abc(first, first, 0),
                Op::Append.abc(group, first, 0),
            ]);
        }
        self.words.extend([
            Op::ModuleJoin.abc(first, 0, 0),
            Op::Empty.abc(first + 1, 0, 0),
            Op::Copy.abc(first + 2, group, 0),
            Op::Call.abc(group, first, 1),
            Op::ModuleAwait.abc(group, 0, 0),
        ]);
        for item in imports {
            self.words
                .push(Op::GetIndex.abc(first, group, item.request as u8));
            if let Some(key) = item.name {
                let text = self.text_word(span, Op::Text, first + 1, key)?;
                self.words
                    .extend([text, Op::BindImport.abc(first, first + 1, item.slot)]);
            } else {
                self.words.push(Op::InitCell.abc(first, 0, item.slot));
            }
        }
        Ok(())
    }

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
                .name(
                    width + if links.attributes.is_empty() { 3 } else { 7 },
                    span,
                )
                .ok_or(Error::Limit(span))?
                .register;
            self.words.push(Op::NewArray.abc(reg, 0, 0));
            Some(reg)
        } else {
            None
        };
        for (request, name) in links.requests.iter().enumerate() {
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
            ]);
            // Preserve the validated type when a deferred initializer imports data.
            let kind = json::request_type(links, request).map_err(|_| Error::Limit(span))?;
            if let Some(kind) = kind {
                self.region
                    .name(width + 6, span)
                    .ok_or(Error::Limit(span))?;
                let option = arg + 1;
                let attrs = arg + 2;
                let key = arg + 3;
                let value = arg + 4;
                let ty = self.text_word(span, Op::Text, key, "type")?;
                let format = self.text_word(span, Op::Text, value, kind)?;
                let with = self.text_word(span, Op::Text, key, "with")?;
                self.words.extend([
                    Op::NewObject.abc(option, 0, 0),
                    Op::NewObject.abc(attrs, 0, 0),
                    ty,
                    format,
                    Op::Define.abc(attrs, key, value),
                    with,
                    Op::Define.abc(option, key, attrs),
                ]);
            }
            self.words
                .push(Op::Call.abc(dst, dst, if kind.is_some() { 2 } else { 1 }));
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

// Resolve re-exports through the module's own export names. The target
// can be renamed or indirect, so reusing the requested spelling as a local
// binding would be incorrect. Link validation has already rejected cycles
// without a concrete binding.
fn collapse_self_exports(
    input: &ModuleSource<'_>,
    links: &mut ModuleLinks,
    stars: &mut [Star],
) -> Result<()> {
    let mut work = 1usize << 20;
    for req in (0..links.requests.len()).rev() {
        if !links.requests[req]
            .iter()
            .copied()
            .eq(input.specifier.encode_utf16())
        {
            continue;
        }
        for i in 0..links.exports.len() {
            if links.exports[i].request != Some(req) {
                continue;
            }
            let mut local = links.exports[i].local;
            for _ in 0..links.exports.len() {
                work = work
                    .checked_sub(links.exports.len())
                    .ok_or(ModuleError::Limit)?;
                let name = links
                    .name(input.source, local)
                    .ok_or(ModuleError::MissingExport)?;
                let Some(target) = links
                    .exports
                    .iter()
                    .find(|e| links.name(input.source, e.exported) == Some(name))
                else {
                    break;
                };
                local = target.local;
                if target.request != Some(req) {
                    links.exports[i].request = target.request;
                    links.exports[i].local = local;
                    break;
                }
            }
        }
        if links.imports.iter().any(|i| i.request == req)
            || links.exports.iter().any(|e| e.request == Some(req))
            || stars.iter().any(|(r, _)| *r == req)
        {
            continue;
        }
        links.requests.remove(req);
        links.stars.retain(|r| *r != req);
        for r in links
            .imports
            .iter_mut()
            .map(|i| &mut i.request)
            .chain(links.exports.iter_mut().filter_map(|e| e.request.as_mut()))
            .chain(links.stars.iter_mut())
            .chain(stars.iter_mut().map(|(r, _)| r))
        {
            if *r > req {
                *r -= 1
            }
        }
    }
    Ok(())
}

fn candidate<'a>(
    input: &ModuleSource<'a>,
    table: &[ModuleSource<'a>],
    limits: ModuleLimits,
) -> Result<Candidate<'a>> {
    let invalid = || Candidate {
        stars: Vec::new(),
        raw: input.source,
        name: input.specifier,
        body: None,
        unsupported: false,
        links: ModuleLinks::default(),
    };
    if input.specifier.ends_with(".json") && input.source.is_empty() {
        return Ok(invalid());
    }
    let (body, links) = match ruvex_syntax::parse_module_with_limit(input.source, limits.source) {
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
    if !json::supported(&links) {
        return Ok(Candidate {
            unsupported: true,
            ..invalid()
        });
    }
    // Check the reachable static graph, including early errors in
    // nested bodies. A sibling with an unsupported operation must not
    // disable the whole bundle. Resource and verifier failures propagate.
    let mut stars = Vec::new();
    match compile_graph(&[], table, input.specifier, false, Some(&mut stars), limits) {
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
    let mut links = links;
    collapse_self_exports(input, &mut links, &mut stars)?;
    Ok(initializer(input, body, links, stars))
}

fn initializer<'a>(
    input: &ModuleSource<'a>,
    body: ruvex_syntax::Script,
    links: ModuleLinks,
    stars: Vec<Star>,
) -> Candidate<'a> {
    Candidate {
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
    }
}

pub(super) struct Namespace<'s> {
    pub resource: Option<(&'s str, bool, u8)>,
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
                if dst < self.units.len() && !seen[dst] {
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
            resource: None,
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
        if id >= self.units.len() {
            // The default value occupies the slot following its namespace.
            return Ok(if name == "default" {
                self.namespace_cells[id].and_then(|x| x.checked_add(1))
            } else {
                None
            });
        }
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
    ModuleLimits::default().compile(prelude, input, entry)
}

/// Include independent, non-static sources for on-demand evaluation.
/// Source code is compiled ahead of time. Evaluation is task-local.
pub fn compile_module_bundle(
    prelude: &[&str],
    input: &[ModuleSource<'_>],
    entry: &str,
) -> Result<Program> {
    ModuleLimits::default().bundle(prelude, input, entry)
}

fn compile_graph(
    prelude: &[&str],
    input: &[ModuleSource<'_>],
    entry: &str,
    bundle: bool,
    collect_stars: Option<&mut Vec<Star>>,
    limits: ModuleLimits,
) -> Result<Program> {
    let n = input.len();
    if n > 256 || prelude.len() > 256 - n {
        return Err(ModuleError::Limit);
    }
    let mut left = limits.total;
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
        limits,
        input,
        units: Vec::new(),
        edges: Vec::new(),
        resources: Vec::new(),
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
        scripts
            .push(ruvex_syntax::parse_script_with_limit(src, limits.source).map_err(Error::Syntax)?)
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
        parts.push(Part {
            function_limit: limits.function,
            ..Part::script(text, body)
        });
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
    for i in 0..graph.resources.len() {
        let id = records.len() + i;
        positions[n + i] = id;
        namespace_cells[id] = Some(u8::try_from(base).map_err(|_| ModuleError::Limit)?);
        base += 2;
        if base > 256 {
            return Err(ModuleError::Limit);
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
        // Resolve dependencies in postorder before validating their importer.
        // No unsupported request can reach evaluation.
        if !json::supported(m.links) {
            return Err(ModuleError::UnsupportedAttributes);
        }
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
                    parameter: false,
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
    namespaces
        .try_reserve(graph.resources.len())
        .map_err(allocation)?;
    for (i, (name, binary)) in graph.resources.iter().enumerate() {
        let cell = namespace_cells[records.len() + i].ok_or(ModuleError::Limit)?;
        namespaces.push(Namespace {
            cell,
            resource: Some((name, *binary, cell + 1)),
            publish: None,
            exports: Vec::new(),
        });
    }
    for (id, &slot) in namespace_cells[..records.len()].iter().enumerate() {
        if let Some(cell) = slot {
            namespaces.try_reserve(1).map_err(allocation)?;
            let mut ns = r.namespace(id, cell)?;
            if dynamic {
                ns.publish = Some((prelude.len() + id, input[graph.order[id]].specifier));
            }
            namespaces.push(ns);
        }
    }
    // A flat graph has no dependency between siblings. DFS order also
    // deduplicates repeated requests. Keep cyclic graphs on the cell linker.
    let leaves = &graph.order[..graph.order.len() - 1];
    if !dynamic
        && graph.resources.is_empty()
        && leaves.len() > 1
        && !graph.edges[root].contains(&root)
        && leaves.iter().all(|&id| graph.edges[id].is_empty())
        && leaves[..leaves.len() - 1].iter().any(|&id| {
            let body = &graph.units[id].as_ref().expect("visited").0;
            body.nodes
                .iter()
                .any(|n| matches!(n.form, Form::Unary("await", _)))
                || body.statements.iter().any(|s| {
                    matches!(
                        s,
                        Statement::Enumerate {
                            asynchronous: true,
                            ..
                        }
                    )
                })
        })
        && records[..leaves.len()]
            .iter()
            .all(|m| m.links.exports.iter().all(|e| m.text(e.exported) != "then"))
    {
        let mut units = Vec::new();
        units.try_reserve(leaves.len()).map_err(allocation)?;
        for &id in leaves {
            // These leaves have already passed static resolution. Reparse
            // into owned bodies without recursively compiling the graph.
            let (body, links) =
                ruvex_syntax::parse_module_with_limit(input[id].source, limits.source)
                    .map_err(ModuleError::DependencySyntax)?;
            units.push(initializer(&input[id], body, links, Vec::new()));
        }
        {
            let deferred = defer_candidates(&mut units, limits)?;
            let mut main = plans.pop_back().expect("entry plan");
            let outer = aliases.pop().expect("entry imports");
            let mut slots = Vec::new();
            slots.try_reserve(outer.len()).map_err(allocation)?;
            let mut seen = [false; 256];
            let m = records.last().expect("entry");
            for (item, (_, cell)) in m.links.imports.iter().zip(&outer) {
                if !core::mem::replace(&mut seen[cell.index as usize], true) {
                    slots.push(ImportSlot {
                        request: positions[m.edges[item.request]],
                        name: (item.imported.in_text(m.raw) != Some("*"))
                            .then(|| m.text(item.imported)),
                        slot: cell.index,
                    });
                }
            }
            main.import_cells(outer);
            setup.push_back(main);
            parts.drain(prelude.len()..count - 1);
            let mut current = 0;
            return link_units(
                &parts,
                true,
                setup,
                &mut current,
                &[],
                &deferred,
                Some(&slots),
            )
            .map_err(ModuleError::Compile);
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
                candidates.push(candidate(item, input, limits)?);
            }
        }
    }
    let deferred = defer_candidates(&mut candidates, limits)?;
    let mut current = 0;
    link_units(
        &parts,
        true,
        setup,
        &mut current,
        &namespaces,
        &deferred,
        None,
    )
    .map_err(|e| unit_error(e, current >= prelude.len() && current + 1 < count))
}

fn defer_candidates<'a>(
    candidates: &'a mut [Candidate<'a>],
    limits: ModuleLimits,
) -> Result<Vec<Deferred<'a>>> {
    let mut deferred = Vec::new();
    deferred.try_reserve(candidates.len()).map_err(allocation)?;
    // A closed ring of side-effect-only imports needs no binding exchange.
    // Retain its edges as metadata so the first request selects the DFS root.
    let mut next = Vec::new();
    next.try_reserve(candidates.len()).map_err(allocation)?;
    for u in candidates.iter() {
        let l = &u.links;
        let target = if u.body.is_some()
            && l.requests.len() == 1
            && l.exports.is_empty()
            && l.imports.is_empty()
            && l.stars.is_empty()
        {
            candidates
                .iter()
                .position(|v| l.requests[0].iter().copied().eq(v.name.encode_utf16()))
        } else {
            None
        };
        next.push(target);
    }
    let mut names = Vec::new();
    names.try_reserve(candidates.len()).map_err(allocation)?;
    names.extend(candidates.iter().map(|u| u.name));
    for (index, unit) in candidates.iter_mut().enumerate() {
        let mut edge = next[index];
        let mut successor = None;
        for _ in 0..next.len() {
            let Some(i) = edge else { break };
            if i == index {
                unit.links.requests.clear();
                successor = next[index].map(|j| names[j]);
                break;
            }
            edge = next[i];
        }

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
            function_limit: limits.function,
            successor,
            name: unit.name,
            source,
            function: unit.body.as_ref(),
            unsupported: unit.unsupported,
            links: &unit.links,
            stars: &unit.stars,
        });
    }
    Ok(deferred)
}

/// Link ordinary scripts with an explicit set of on-demand source modules.
/// The scripts retain their own strictness and global declaration semantics.
/// Import requests resolve only against registered names and host grants.
pub fn compile_script_bundle(scripts: &[&str], input: &[ModuleSource<'_>]) -> Result<Program> {
    ModuleLimits::default().script_bundle(scripts, input)
}
fn script_bundle(
    scripts: &[&str],
    input: &[ModuleSource<'_>],
    limits: ModuleLimits,
) -> Result<Program> {
    if scripts.is_empty() || scripts.len() > 256 || input.len() > 256 - scripts.len() {
        return Err(ModuleError::Limit);
    }
    let mut left = limits.total;
    for src in scripts {
        left = left.checked_sub(src.len()).ok_or(ModuleError::Limit)?;
    }
    for (i, m) in input.iter().enumerate() {
        if m.specifier.len() > 1024 || input[..i].iter().any(|x| x.specifier == m.specifier) {
            return Err(ModuleError::Limit);
        }
        left = left.checked_sub(m.source.len()).ok_or(ModuleError::Limit)?;
    }
    let mut candidates = Vec::new();
    candidates
        .try_reserve_exact(input.len())
        .map_err(allocation)?;
    for unit in input {
        candidates.push(candidate(unit, input, limits)?);
    }
    let deferred = defer_candidates(&mut candidates, limits)?;
    Ok(script_units(
        scripts,
        &deferred,
        limits.source,
        limits.function,
        limits.total,
        &[],
    )?)
}
