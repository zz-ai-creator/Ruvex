//! Stateless test transport. The engine never receives an expected outcome,
//! inventory metadata, feature list, or assertion substitute. Module identities
//! are required to resolve cycles.
#[cfg(test)]
use ruvex_compiler::compile_modules;
use ruvex_compiler::{Error, ModuleError, ModuleLimits, ModuleSource};
use ruvex_engine::{MemoryNamespace, MemoryOperation, Progress, Task};
use ruvex_heap::StorageError;
use ruvex_syntax::ErrorKind;
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(test)]
use ruvex_engine::compile_scripts;
const LIMIT: usize = 16 << 20;
const MAX_HARNESS: usize = 128;
const MODULE: u8 = 1;
const ASYNC: u8 = 2;
const HOST: u8 = 4;
const RAW: u8 = 8;
const GRAPH: u8 = 16;
const AGENT: u8 = 32;
const NO_BLOCK: u8 = 64;
mod agents;
mod clock;

// This test host grants only operations implemented by the engine.
// Unsupported hooks must never satisfy a test by throwing a guest error.
const MEMORY: MemoryNamespace<'static> = MemoryNamespace {
    name: "$262",
    exports: &[
        ("gc", MemoryOperation::Collect),
        ("detachArrayBuffer", MemoryOperation::DetachArrayBuffer),
        ("AbstractModuleSource", MemoryOperation::Unavailable),
        ("global", MemoryOperation::GlobalObject),
        ("createRealm", MemoryOperation::CreateRealm),
        ("evalScript", MemoryOperation::RunScript),
        ("IsHTMLDDA", MemoryOperation::HtmlDda),
        ("agent", MemoryOperation::Unavailable),
    ],
};

fn number(input: &mut impl Read) -> io::Result<usize> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

fn text(input: &mut impl Read, bytes: &mut usize) -> io::Result<String> {
    String::from_utf8(payload(input, bytes)?).map_err(|_| io::ErrorKind::InvalidData.into())
}
fn payload(input: &mut impl Read, bytes: &mut usize) -> io::Result<Vec<u8>> {
    let n = number(input)?;
    *bytes = bytes.checked_sub(n).ok_or(io::ErrorKind::InvalidData)?;
    let mut src = vec![0u8; n];
    input.read_exact(&mut src)?;
    Ok(src)
}

// Diagnostic reason codes stay on the test transport. Integrity failures
// must never look like fuel exhaustion or an expected guest exception.
fn storage(error: StorageError) -> &'static str {
    match error {
        StorageError::Limit => "limit-storage",
        StorageError::Allocation => "limit-allocation",
        StorageError::IdentitySpace => "limit-identity",
        StorageError::InvalidHandle | StorageError::Kind => "storage-error",
        StorageError::UninitializedBinding => "storage-error",
        StorageError::Work => "limit-work",
    }
}

// Test262 scripts and module sources share a per-unit ceiling. Leave room
// for the harness when a guest occupies the entire unit budget.
const UNIT_BYTES: usize = 4 << 20;
const TOTAL_BYTES: usize = UNIT_BYTES + (1 << 20);
const SLICE: u64 = 1_000_000;

#[derive(Clone, Copy, Default, PartialEq)]
enum Profile {
    #[default]
    Resume,
    FuelOnly,
    LongFuel,
    StandardSource,
    StandardSourceResume,
    HelperSource,
    HelperSourceResume,
    SourceOnly,
    SourceFunctions,
    WorkOnly,
    LookupOnly,
    FuelWork,
    FuelLookup,
    Growth,
    GrowthWork,
    GrowthLookup,
    Entries,
}
impl Profile {
    fn max_resumes(self) -> u8 {
        match self {
            Self::LongFuel => u8::MAX,
            Self::StandardSource
            | Self::HelperSource
            | Self::SourceOnly
            | Self::SourceFunctions
            | Self::WorkOnly
            | Self::LookupOnly => 0,
            Self::Resume | Self::StandardSourceResume | Self::HelperSourceResume => 7,
            Self::FuelOnly
            | Self::FuelWork
            | Self::FuelLookup
            | Self::Growth
            | Self::GrowthWork
            | Self::GrowthLookup
            | Self::Entries => 63,
        }
    }
}

#[derive(Default)]
struct Measurement {
    profile: Profile,
    peak: usize,
    collections: u64,
    first_pc: usize,
    pauses: u8,
    max_sampled_depth: usize,
    used: u64,
}
impl Measurement {
    fn write(&self, output: &mut impl Write, status: &str, offset: usize) -> io::Result<()> {
        writeln!(
            output,
            "{status} {offset} {} {} {} {} {} {}",
            self.first_pc,
            self.pauses,
            self.max_sampled_depth,
            self.used,
            self.peak,
            self.collections
        )
    }
}
#[cfg(test)]
fn execute(flags: u8, source: &str, harness: &[String]) -> (&'static str, usize) {
    execute_with(flags, source, harness, &[], None)
}
#[cfg(test)]
fn execute_with(
    flags: u8,
    source: &str,
    harness: &[String],
    files: &[(String, String)],
    replay: Option<&mut Measurement>,
) -> (&'static str, usize) {
    execute_graph(flags, source, harness, files, replay)
}
type Configure = fn(&mut Task<'_>) -> Result<(), StorageError>;

#[cfg(test)]
fn execute_graph<T: AsRef<[u8]>>(
    flags: u8,
    source: &str,
    harness: &[String],
    files: &[(String, T)],
    replay: Option<&mut Measurement>,
) -> (&'static str, usize) {
    execute_configured(
        flags,
        source,
        harness,
        files,
        replay,
        |_| Ok(()),
        &mut Preflight::default(),
    )
}
// Only successful standalone helper checks are reusable. The complete
// compilation and guest execution still run for every packet.
#[derive(Default)]
struct Preflight {
    first_clock: Option<fn() -> i64>,
    limits: Option<ModuleLimits>,
    previous: Vec<String>,
    accepted: usize,
}

impl Preflight {
    fn begin(&mut self, limits: ModuleLimits) {
        if self.limits != Some(limits) {
            self.previous.clear();
            self.limits = Some(limits);
        }
        self.accepted = 0;
    }

    fn finish(&mut self, mut harness: Vec<String>) {
        // Transfer the packet's existing buffers, never the task or program.
        let mut remaining: usize = 256 << 10;
        harness.truncate(self.accepted);
        harness.retain(|source| {
            if let Some(rest) = remaining.checked_sub(source.capacity()) {
                remaining = rest;
                true
            } else {
                false
            }
        });
        self.previous = harness;
        self.accepted = 0;
    }
}

fn execute_configured<T: AsRef<[u8]>>(
    flags: u8,
    source: &str,
    harness: &[String],
    files: &[(String, T)],
    mut replay: Option<&mut Measurement>,
    configure: Configure,
    preflight: &mut Preflight,
) -> (&'static str, usize) {
    let extended = replay.as_ref().is_some_and(|m| {
        matches!(
            m.profile,
            Profile::Growth | Profile::GrowthWork | Profile::GrowthLookup | Profile::Entries
        )
    });
    let large_functions = extended
        || replay
            .as_ref()
            .is_some_and(|m| m.profile == Profile::SourceFunctions);
    let larger_source = replay
        .as_ref()
        .is_some_and(|m| m.profile == Profile::SourceOnly);
    let module = flags & MODULE != 0;
    let entry = files.first().map_or("", |(k, _)| k.as_str());
    let mut graph = Vec::new();
    if module || !entry.is_empty() {
        graph.push(ModuleSource {
            specifier: entry,
            source,
        });
    }
    if !files.is_empty() {
        graph.extend(files.iter().skip(1).filter_map(|(key, body)| {
            if key.ends_with(".bin") || key.ends_with(".png") || key.ends_with(".txt") {
                return None;
            }
            Some(ModuleSource {
                specifier: key,
                source: core::str::from_utf8(body.as_ref()).ok()?,
            })
        }));
    }
    // Pin the reference profile independently of the embedding defaults.
    let limits = if replay.as_ref().is_some_and(|m| {
        matches!(
            m.profile,
            Profile::StandardSource | Profile::StandardSourceResume
        )
    }) {
        ModuleLimits::standard()
    } else if large_functions && !extended {
        ModuleLimits::custom(256 << 10, 256 << 10, 1 << 20)
    } else if larger_source {
        ModuleLimits::custom(256 << 10, 64 << 10, 1 << 20)
    } else if extended
        || replay.as_ref().is_some_and(|m| {
            matches!(
                m.profile,
                Profile::HelperSource | Profile::HelperSourceResume
            )
        })
    {
        // Historical controls isolate helper size and collection changes.
        ModuleLimits::embedded()
    } else {
        ModuleLimits::custom(
            UNIT_BYTES,
            ModuleLimits::embedded().function_bytes(),
            TOTAL_BYTES,
        )
    };
    let script_limits = if extended && graph.is_empty() && !module {
        ModuleLimits::custom(256 << 10, 256 << 10, 1 << 20)
    } else {
        limits
    };
    let compiled = if module {
        match limits.compile(&[], &graph, entry) {
            Ok(p) => Ok(p),
            Err(ModuleError::Compile(e)) => Err(e),
            Err(ModuleError::DependencySyntax(e)) => {
                let reason = match e.kind {
                    ErrorKind::InvalidToken | ErrorKind::InvalidBinding => "resolution-SyntaxError",
                    ErrorKind::Expected | ErrorKind::Trailing => "unsupported-syntax",
                    ErrorKind::Limit => "limit-syntax",
                    ErrorKind::Allocation => "limit-allocation",
                };
                return (reason, e.at as usize);
            }
            Err(ModuleError::Limit) => return ("limit-link", 0),
            Err(ModuleError::AmbiguousExport | ModuleError::MissingExport) => {
                return ("resolution-SyntaxError", 0);
            }
            Err(_) => return ("unsupported-module", 0),
        }
    } else {
        script_limits.script(source)
    };
    match compiled {
        Ok(_) => {}
        Err(Error::Syntax(err)) => {
            let kind = match err.kind {
                ErrorKind::InvalidToken | ErrorKind::InvalidBinding => "parse-SyntaxError",
                ErrorKind::Expected | ErrorKind::Trailing => "unsupported-syntax",
                ErrorKind::Limit => "limit-syntax",
                ErrorKind::Allocation => "limit-allocation",
            };
            return (kind, err.at as usize);
        }
        Err(Error::Unsupported(span)) => return ("unsupported-compile", span.start as usize),
        Err(Error::Allocation) => return ("limit-allocation", 0),
        Err(Error::Limit(span)) => return ("limit-compile", span.start as usize),
        Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
    };
    let asynchronous = flags & ASYNC != 0;
    let agents = (flags & AGENT != 0).then(|| agents::Agents::new(flags & NO_BLOCK == 0));
    if flags & HOST != 0 {
        return ("unsupported-host", 0);
    }
    // The source parse above has no helper context. Accepted helpers run
    // in order in one new task. A helper failure cannot satisfy a test.
    // Raw mode omits all helpers but still has host-defined names.
    // The guest has already passed the embedded source check above. Only
    // standalone Script helpers may use the additional per-unit capacity.
    // Module graphs keep the original limits for every dependency.
    let helper_limits = if graph.is_empty()
        && !module
        && replay.as_ref().is_some_and(|m| {
            matches!(
                m.profile,
                Profile::HelperSource | Profile::HelperSourceResume
            )
        }) {
        ModuleLimits::custom(
            128 << 10,
            script_limits.function_bytes(),
            script_limits.total_bytes(),
        )
    } else {
        script_limits
    };
    let program = {
        let mut parts = Vec::with_capacity(harness.len() + 1);
        if agents.is_some() {
            parts.push(agents::MAIN);
        }
        preflight.begin(helper_limits);
        for (index, script) in harness.iter().enumerate() {
            if preflight.previous.get(index) != Some(script) {
                match helper_limits.script(script) {
                    Ok(_) => {}
                    Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
                    Err(Error::Allocation) => return ("limit-allocation", index),
                    Err(Error::Limit(_)) => return ("limit-helper", index),
                    Err(Error::Syntax(err))
                        if matches!(err.kind, ErrorKind::Allocation | ErrorKind::Limit) =>
                    {
                        return ("limit-helper", index);
                    }
                    Err(_) => return ("unsupported-harness", index),
                }
            }
            preflight.accepted += 1;
            parts.push(script.as_str());
        }
        if asynchronous {
            parts.push("var print = $262.emitText;");
        }
        let compiled = if module {
            let compiled = limits.bundle(&parts, &graph, entry);
            match compiled {
                Ok(p) => Ok(p),
                Err(ModuleError::Compile(e)) => Err(e),
                Err(ModuleError::Limit) => return ("limit-link", 0),
                Err(ModuleError::AmbiguousExport | ModuleError::MissingExport) => {
                    return ("resolution-SyntaxError", 0);
                }
                Err(_) => return ("unsupported-module", 0),
            }
        } else {
            parts.push(source);
            if graph.is_empty() {
                helper_limits.scripts(&parts)
            } else {
                match limits.script_bundle(&parts, &graph) {
                    Ok(p) => Ok(p),
                    Err(ModuleError::Compile(e)) => Err(e),
                    Err(ModuleError::Limit) => return ("limit-link", 0),
                    Err(_) => return ("unsupported-module", 0),
                }
            }
        };
        match compiled {
            Ok(program) => program,
            Err(Error::Allocation) => return ("limit-allocation", 0),
            Err(Error::Limit(span)) => return ("limit-link", span.start as usize),
            Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
            Err(_) => return ("unsupported-realm", 0),
        }
    };
    let completions = AtomicUsize::new(0);
    let observer = |line: &[u16]| {
        if line
            .iter()
            .copied()
            .eq("Test262:AsyncTestComplete".encode_utf16())
        {
            completions.fetch_add(1, Ordering::Relaxed);
        } else if line.starts_with(&b"Test262:AsyncTestFailure:".map(u16::from)) {
            completions.fetch_or(1usize << (usize::BITS - 1), Ordering::Relaxed);
        }
    };
    let mut exports = MEMORY.exports.to_vec();
    if agents.is_some() {
        exports.retain(|(name, _)| *name != "agent");
        exports.extend([
            ("startAgent", MemoryOperation::StartAgent),
            ("broadcast", MemoryOperation::Broadcast),
            ("readReport", MemoryOperation::ReadReport),
            ("now", MemoryOperation::MonotonicNow),
            ("sleep", MemoryOperation::Sleep),
        ]);
    }
    exports.push(("emitText", MemoryOperation::EmitText));
    let namespace = MemoryNamespace {
        name: MEMORY.name,
        exports: &exports,
    };
    let resources: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (key, body))| ruvex_engine::ResourceModule {
            specifier: key,
            bytes: if i == 0 {
                source.as_bytes()
            } else {
                body.as_ref()
            },
        })
        .collect();
    let mut task = match Task::with_memory(
        &program,
        1 << 20,
        if extended { 64 << 20 } else { 8 << 20 },
        &namespace,
    ) {
        Ok(task) => task,
        Err(e) => return (storage(e), 0),
    };
    if let Some(host) = &agents {
        task.set_agent_host(host);
        task.set_wait_for_timers(true);
    }
    task.set_catchable_call_depth(true);
    let diagnostic = replay.as_ref().map(|m| m.profile);
    if matches!(
        diagnostic,
        Some(Profile::WorkOnly | Profile::FuelWork | Profile::GrowthWork)
    ) {
        task.set_integer_work(512_000_000);
    }
    if matches!(
        diagnostic,
        Some(Profile::LookupOnly | Profile::FuelLookup | Profile::GrowthLookup)
    ) {
        task.set_metered_literal_hits(true);
    }
    match diagnostic {
        Some(Profile::Growth | Profile::GrowthWork | Profile::GrowthLookup) => {
            task.set_collection_growth(core::num::NonZeroUsize::new(8 << 20));
        }
        Some(Profile::Entries) => {
            task.set_collection_growth(None);
            task.set_collection_interval(core::num::NonZeroU32::new(256));
        }
        _ => {}
    }
    task.set_wall_clock(Some(preflight.first_clock.unwrap_or(clock::now)));
    // A supplied graph is a closed set. A missing specifier rejects the
    // import promise. Without a graph no resolver has been granted.
    if let Err(e) = task.configure_resources(&resources) {
        return (storage(e), 0);
    }
    if let Err(e) = task.configure_imports(if files.is_empty() { None } else { Some(&[]) }) {
        return (storage(e), 0);
    }
    if asynchronous {
        task.set_text_sink(&observer);
    } else if let Err(e) = task.bind_text_global("print", &|_| {}) {
        return (storage(e), 0);
    }
    if let Err(e) = configure(&mut task) {
        return (storage(e), 0);
    }
    #[cfg(feature = "dispatch-profile")]
    let single = {
        let helpers = harness.len() + usize::from(asynchronous) + usize::from(agents.is_some());
        task.profile_from_script(helpers.try_into().expect("bounded harness count"));
        std::env::var_os("RUVEX_SINGLE_WORD").is_some()
    };
    let result = loop {
        let mut fuel = SLICE;
        #[cfg(not(feature = "dispatch-profile"))]
        let mut outcome = task.resume(&mut fuel);
        #[cfg(feature = "dispatch-profile")]
        let mut outcome = if single {
            loop {
                let mut word = 1;
                let progress = task.resume(&mut word);
                fuel -= 1 - word;
                if !matches!(progress, Progress::Paused) || fuel == 0 || word != 0 {
                    break progress;
                }
            }
        } else {
            task.resume(&mut fuel)
        };
        if let Some(host) = &agents {
            while matches!(outcome, Progress::Paused) && fuel > 0 {
                if let Err(e) = host.poll(&mut task) {
                    return (storage(e), task.position());
                }
                outcome = task.resume(&mut fuel);
            }
        }
        if let Some(stats) = replay.as_deref_mut() {
            stats.used += SLICE - fuel;
            if matches!(outcome, Progress::Paused) && stats.pauses < stats.profile.max_resumes() {
                if stats.pauses == 0 {
                    stats.first_pc = task.position();
                    if preflight.first_clock.is_some() {
                        task.set_wall_clock(Some(clock::now));
                    }
                }
                stats.max_sampled_depth = stats.max_sampled_depth.max(task.call_depth());
                stats.pauses += 1;
                continue;
            }
        }
        break match outcome {
            Progress::Failed(e) => (storage(e), task.position()),
            Progress::Thrown(ruvex_engine::Exception::TypeError) => {
                ("runtime-TypeError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::ReferenceError) => {
                ("runtime-ReferenceError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::SyntaxError) => {
                ("runtime-SyntaxError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::RangeError) => {
                ("runtime-RangeError", task.position())
            }
            Progress::RaisedObject => {
                let status = if task.uncaught_has_prototype(&b"Test262Error".map(u16::from)) {
                    "runtime-Test262Error"
                } else if task.uncaught_is_builtin_error(&b"EvalError".map(u16::from)) {
                    "runtime-EvalError"
                } else if task.uncaught_is_builtin_error(&b"URIError".map(u16::from)) {
                    "runtime-URIError"
                } else if task.uncaught_is_builtin_error(&b"AggregateError".map(u16::from)) {
                    "runtime-AggregateError"
                } else if task.uncaught_is_builtin_error(&b"SuppressedError".map(u16::from)) {
                    "runtime-SuppressedError"
                } else if task.uncaught_is_builtin_error(&b"Error".map(u16::from)) {
                    "runtime-Error"
                } else {
                    "runtime-Thrown"
                };
                (status, task.position())
            }
            Progress::Raised(_) => ("runtime-Thrown", task.position()),
            Progress::Unsupported(ruvex_engine::Feature::HostBinding) => {
                ("unsupported-host", task.position())
            }
            Progress::Unsupported(_) => ("unsupported-runtime", task.position()),
            Progress::Paused => ("limit-fuel", task.position()),
            Progress::Object | Progress::Done(_) => ("normal", task.position()),
        };
    };
    #[cfg(feature = "dispatch-profile")]
    {
        let mut stream = io::stderr().lock();
        for (op, count) in task.dispatch_counts() {
            write!(stream, "{op:?}={count} ").unwrap();
        }
    }
    if let Some(stats) = replay {
        let heap = task.heap_stats();
        stats.peak = heap.peak_bytes;
        stats.collections = heap.collections;
    }
    if let Some(host) = &agents
        && !host.finish()
    {
        return ("unsupported-host", task.position());
    }
    if usize::from(task.script_index())
        < harness.len() + usize::from(asynchronous) + usize::from(agents.is_some())
    {
        return match result.0 {
            "unsupported-runtime" => (
                "unsupported-helper-runtime",
                usize::from(task.script_index()),
            ),
            "storage-error" | "unsupported-host" => result,
            reason if reason.starts_with("limit-") => result,
            _ => ("harness-error", usize::from(task.script_index())),
        };
    }
    if asynchronous && result.0 == "normal" && completions.load(Ordering::Relaxed) != 1 {
        return ("runtime-AsyncIncomplete", result.1);
    }
    result
}

#[cfg(test)]
fn serve(input: impl Read, output: impl Write) -> io::Result<()> {
    drive(input, output, None)
}
fn read_graph(input: &mut impl Read, bytes: &mut usize) -> io::Result<Vec<(String, Vec<u8>)>> {
    let count = number(input)?;
    if count > 255 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut table = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let key = text(input, bytes)?;
        let Some(name) = key.strip_prefix("./") else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if name.is_empty() || name.contains(['/', '\\']) || table.iter().any(|(k, _)| k == &key) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let value = if i == 0 {
            Vec::new()
        } else {
            payload(input, bytes)?
        };
        table.push((key, value));
    }
    Ok(table)
}
#[cfg(test)]
fn drive(input: impl Read, output: impl Write, replay: Option<Profile>) -> io::Result<()> {
    drive_configured(input, output, replay, |_| Ok(()), false)
}
fn drive_configured(
    mut input: impl Read,
    mut output: impl Write,
    replay: Option<Profile>,
    configure: Configure,
    paired: bool,
) -> io::Result<()> {
    let mut preflight = Preflight::default();
    let mut head = [0u8; 1];
    while input.read(&mut head)? != 0 {
        let flags = head[0];
        let count = number(&mut input)?;
        if flags & !(MODULE | ASYNC | HOST | RAW | GRAPH | AGENT | NO_BLOCK) != 0
            || flags & NO_BLOCK != 0 && flags & AGENT == 0
            || count > MAX_HARNESS
            || flags & RAW != 0 && count != 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = LIMIT;
        let source = text(&mut input, &mut bytes)?;
        let mut harness = Vec::with_capacity(count);
        for _ in 0..count {
            harness.push(text(&mut input, &mut bytes)?);
        }
        let files = if flags & GRAPH != 0 {
            read_graph(&mut input, &mut bytes)?
        } else {
            Vec::new()
        };
        if paired {
            // Keep the measured continuation on one uninterrupted timeline.
            // Recompiling a fresh task between a recorded slice and live clock
            // reads would count the replay itself as guest elapsed time.
            clock::reset();
            preflight.first_clock = Some(clock::record);
            let mut stats = Measurement {
                profile: Profile::FuelOnly,
                ..Measurement::default()
            };
            let (result, end) = execute_configured(
                flags,
                &source,
                &harness,
                &files,
                Some(&mut stats),
                configure,
                &mut preflight,
            );
            clock::rewind()?;
            let mut fresh = Preflight {
                first_clock: Some(clock::replay),
                ..Preflight::default()
            };
            let primary = execute_configured(
                flags, &source, &harness, &files, None, configure, &mut fresh,
            );
            let expected = if stats.pauses == 0 {
                (result, end)
            } else {
                ("limit-fuel", stats.first_pc)
            };
            if !clock::complete() || primary != expected {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let (reads, range) = clock::summary();
            writeln!(output, "{} {} {reads} {range}", primary.0, primary.1)?;
            if stats.pauses != 0 {
                stats.write(&mut output, result, end)?;
                if result == "limit-fuel" {
                    clock::rewind()?;
                    let mut long = Measurement {
                        profile: Profile::LongFuel,
                        ..Measurement::default()
                    };
                    let (status, offset) = execute_configured(
                        flags,
                        &source,
                        &harness,
                        &files,
                        Some(&mut long),
                        configure,
                        &mut Preflight {
                            first_clock: Some(clock::replay),
                            ..Preflight::default()
                        },
                    );
                    if !clock::complete() || long.pauses == 0 || long.first_pc != stats.first_pc {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    long.write(&mut output, status, offset)?;
                }
            }
            clock::reset();
            preflight.finish(harness);
            continue;
        }
        let mut stats = Measurement {
            profile: replay.unwrap_or_default(),
            ..Measurement::default()
        };
        let (status, offset) = execute_configured(
            flags,
            &source,
            &harness,
            &files,
            replay.map(|_| &mut stats),
            configure,
            &mut preflight,
        );
        #[cfg(feature = "dispatch-profile")]
        eprintln!("end");
        preflight.finish(harness);
        if stats.profile != Profile::Resume {
            stats.write(&mut output, status, offset)?;
        } else if replay.is_some() {
            writeln!(
                output,
                "{status} {offset} {} {} {} {}",
                stats.first_pc, stats.pauses, stats.max_sampled_depth, stats.used
            )?;
        } else {
            writeln!(output, "{status} {offset}")?;
        }
    }
    Ok(())
}
pub fn main() -> io::Result<()> {
    run_with(|_| Ok(()))
}

/// Install optional services after the test host has configured each fresh task.
pub fn run_with(configure: Configure) -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let paired = first.as_deref().is_some_and(|a| a == "--paired-fuel");
    let replay = match (first, args.next()) {
        (Some(_), None) if paired => None,
        (None, None) => None,
        (Some(a), None) if a == "--resume" => Some(Profile::Resume),
        (Some(a), None) if a == "--fuel-work" => Some(Profile::FuelWork),
        (Some(a), None) if a == "--fuel-lookup" => Some(Profile::FuelLookup),
        (Some(a), None) if a == "--work-only" => Some(Profile::WorkOnly),
        (Some(a), None) if a == "--lookup-only" => Some(Profile::LookupOnly),
        (Some(a), None) if a == "--source-functions" => Some(Profile::SourceFunctions),
        (Some(a), None) if a == "--standard-source-resume" => Some(Profile::StandardSourceResume),
        (Some(a), None) if a == "--standard-source" => Some(Profile::StandardSource),
        (Some(a), None) if a == "--helper-source" => Some(Profile::HelperSource),
        (Some(a), None) if a == "--helper-source-resume" => Some(Profile::HelperSourceResume),
        (Some(a), None) if a == "--source-only" => Some(Profile::SourceOnly),
        (Some(a), None) if a == "--long-fuel" => Some(Profile::LongFuel),
        (Some(a), None) if a == "--fuel-only" => Some(Profile::FuelOnly),
        (Some(a), None) if a == "--extended" => Some(Profile::Growth),
        (Some(a), None) if a == "--extended-lookup" => Some(Profile::GrowthLookup),
        (Some(a), None) if a == "--extended-work" => Some(Profile::GrowthWork),
        (Some(a), None) if a == "--extended-entries" => Some(Profile::Entries),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    drive_configured(
        BufReader::new(io::stdin().lock()),
        io::stdout().lock(),
        replay,
        configure,
        paired,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_bind_after_source_free_image_loading() {
        let image = {
            let input = [ModuleSource {
                specifier: "entry",
                source: "import a from 'data' with {type:'bytes'};import t from 'data' with {type:'text'};if(a[0]!==65||t!=='A'||(await import('data',{with:{type:'bytes'}})).default!==a)throw 1;",
            }];
            let program = ModuleLimits::embedded()
                .compile(&[], &input, "entry")
                .unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let loaded = ruvex_image::decode(&image).unwrap();
        assert_eq!(ruvex_image::encode(&loaded).unwrap(), image);
        let grants = [ruvex_engine::ResourceModule {
            specifier: "data",
            bytes: b"A",
        }];
        let mut task = Task::start(&loaded, 1 << 18).unwrap();
        task.configure_resources(&grants).unwrap();
        assert!(matches!(task.resume(&mut 50000), Progress::Done(_)));
        let mut denied = Task::start(&loaded, 1 << 18).unwrap();
        assert!(matches!(
            denied.resume(&mut 50000),
            Progress::Unsupported(_)
        ));
    }

    #[test]
    fn binary_resources_survive_transport_without_script_decoding() {
        let mut packet = 1u32.to_le_bytes().to_vec();
        for field in [b"./entry.js".as_slice(), b"./data.bin", &[0, 0xff, 0x80]] {
            packet.extend((field.len() as u32).to_le_bytes());
            packet.extend(field);
        }
        let mut limit = LIMIT;
        let files = read_graph(&mut &packet[..], &mut limit).unwrap();
        assert_eq!(files[1].1, [0, 0xff, 0x80]);
        let src = "let ns=await import('./data.bin',{with:{type:'bytes'}});if(ns.default[1]!==255||!ns.default.buffer.immutable)throw 1";
        assert_eq!(
            execute_graph(MODULE | GRAPH, src, &[], &files, None).0,
            "normal"
        );
        let mut budget = 2;
        assert!(read_graph(&mut &packet[..], &mut budget).is_err());
    }

    #[test]
    fn module_failures_preserve_phase() {
        let files = [
            ("./main".to_owned(), String::new()),
            ("./dep".to_owned(), "break;".to_owned()),
        ];
        for (src, reason) in [
            ("export default const x=1", "parse-SyntaxError"),
            ("import './dep'", "resolution-SyntaxError"),
            ("import './missing'", "unsupported-module"),
            ("import './main'", "normal"),
        ] {
            assert_eq!(execute_with(MODULE, src, &[], &files, None).0, reason);
        }
    }

    #[test]
    fn async_completion_requires_exactly_one_success_after_draining_jobs() {
        let scripts=[r#"function done(){print("Test262:AsyncTestComplete")} function fail(){print("Test262:AsyncTestFailure:error")}"#.to_owned()];
        for src in [
            "async function f(){return 42}f().then(v=>v===42?done():fail(),fail)",
            "let n=0;async function f(){n=40;let v=await 2;return n+v}f().then(v=>v===42?done():fail(),fail);if(n!==40)fail()",
            "async function f(){try{await Promise.reject(42)}catch(e){return e}}f().then(v=>v===42?done():fail(),fail)",
            "async function f(){throw 42}f().then(fail,e=>e===42?done():fail())",
            "let f=async x=>await x;f(42).then(v=>v===42?done():fail(),fail)",
            "let o={x:40,async f(a){return this.x+await a}};o.f(2).then(v=>v===42?done():fail(),fail)",
            "let r=Promise.withResolvers();Promise.all([r.promise,2]).then(v=>v[0]===40&&v[1]===2?done():fail(),fail);r.resolve(40)",
            "Promise.any([]).then(fail,e=>e instanceof AggregateError&&e.errors.length===0?done():fail())",
            "Promise.race([Promise.resolve(42),0]).then(v=>v===42?done():fail(),fail)",
            "Promise.allSettled([42,Promise.reject(1)]).then(v=>v[0].value===42&&v[1].reason===1?done():fail(),fail)",
            "Promise.resolve(42).finally(()=>Promise.resolve(0)).then(v=>v===42?done():fail(),fail)",
            "Promise.reject(42).finally(()=>{}).catch(v=>v===42?done():fail())",
            "Promise.resolve(0).finally(()=>{throw 42}).catch(v=>v===42?done():fail())",
            "Promise.try((a,b)=>a+b,40,2).then(v=>v===42?done():fail(),fail)",
            "let n=0;Promise.resolve(40).then(x=>x+n).then(x=>x===42?done():fail());n=2;",
            "let s='';Promise.resolve().then(()=>s+='a').then(()=>s==='ab'?done():fail());Promise.resolve().then(()=>s+='b')",
            "Promise.resolve().then(()=>{throw 42}).catch(x=>x===42?done():fail())",
            "Promise.resolve({then(y,n){y(42);n(1);throw 2}}).then(x=>x===42?done():fail(),fail)",
            "Promise.reject(42).then().catch(x=>x===42?done():fail())",
            "Promise.resolve(41).then(x=>Promise.resolve(x+1)).then(x=>x===42?done():fail())",
            "let p=Promise.resolve().then(()=>p);p.catch(e=>e instanceof TypeError?done():fail())",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
        for src in [
            "done();done()",
            "fail()",
            "done();Promise.resolve().then(fail)",
            "Promise.resolve().then(()=>{})",
        ] {
            assert_ne!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }
    #[test]
    fn sync_text_output_does_not_override_guest_completion() {
        assert_eq!(
            execute(RAW, "if(print!==globalThis.print)throw 1;print('ok')", &[]).0,
            "normal"
        );
        assert_eq!(
            execute(RAW, "print('Test262:AsyncTestComplete');throw 1", &[]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(RAW, "let print=42;if(print!==42)throw 1", &[]).0,
            "normal"
        );
    }

    #[test]
    fn outcome_is_not_based_on_expectation() {
        assert_eq!(execute(RAW, "; {} /* ok */", &[]).0, "normal");
        assert_eq!(execute(RAW, "1 + 2", &[]).0, "normal");
        assert_eq!(execute(RAW, "0; let x = 1", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "0; let [x] = y", &[]).0,
            "runtime-ReferenceError"
        );
        assert_eq!(execute(RAW, "0; let [x] = [42]", &[]).0, "normal");
        assert_eq!(execute(RAW, "function* f(){} f().next()", &[]).0, "normal");
        assert_eq!(execute(RAW, "async function* f(){}", &[]).0, "normal");
        assert_eq!(execute(0, "$262", &["let aux=1".into()]).0, "normal");
        assert_eq!(
            execute(0, "let print=0;print", &["let aux=1".into()]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "x; let x", &[]).0, "runtime-ReferenceError");
        assert_eq!(execute(RAW, "x; let x; var x", &[]).0, "parse-SyntaxError");
        assert_eq!(execute(RAW, "let NaN", &[]).0, "runtime-SyntaxError");
        assert_eq!(execute(RAW, "/*", &[]).0, "parse-SyntaxError");
        assert_eq!(execute(RAW, "null.length", &[]).0, "runtime-TypeError");
        assert_eq!(execute(RAW, "'x'.toString()", &[]).0, "normal");
        assert_eq!(execute(RAW, "'x'.trim()", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "if ('é'.normalize() !== 'é') throw 1", &[]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "Intl", &[]).0, "runtime-ReferenceError");
        assert_eq!(
            execute(RAW, "if(typeof Intl !== 'undefined') throw 1", &[]).0,
            "normal"
        );
        assert_eq!(
            execute(HOST | RAW, "typeof Intl", &[]).0,
            "unsupported-host"
        );
        assert_eq!(execute(RAW, "f(1)", &[]).0, "runtime-ReferenceError");
        assert_eq!(
            execute(RAW, "function f(a){return a} f(1)", &[]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "Object.keys({})", &[]).0, "normal");
        assert_eq!(execute(MODULE | RAW, "#!\n", &[]).0, "normal");
        assert_eq!(
            execute(MODULE | RAW, "import 'unavailable'", &[]).0,
            "unsupported-module"
        );
        assert_eq!(
            execute(
                MODULE,
                "export const n = shared+2; if(n!==42)throw 0",
                &["var shared=40;".to_owned()]
            )
            .0,
            "normal"
        );
        assert_eq!(execute(0, "1", &["true".to_owned()]).0, "normal");
        assert_eq!(
            execute(0, "fn()", &["function fn() {}".to_owned()]).0,
            "normal"
        );
        assert_eq!(
            execute(0, "1", &["function fn() { throw 1; }".to_owned()]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "throw 'x'", &[]).0, "runtime-Thrown");
        assert_eq!(execute(RAW, "try{throw 1}catch(e){e}", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "throw new RangeError()", &[]).0,
            "runtime-RangeError"
        );
        assert_eq!(
            execute(0, "if(first!==1)throw 1", &["let [first]=[1]".to_owned()]).0,
            "normal"
        );
        assert_eq!(
            execute(
                0,
                "if(answer!==42)throw 1",
                &["var answer;with({n:42})answer=n".to_owned()]
            )
            .0,
            "normal"
        );
        assert_eq!(
            execute(0, "1", &["let = ;".to_owned()]).0,
            "unsupported-harness"
        );
        assert_eq!(execute(ASYNC, "2", &[]).0, "runtime-AsyncIncomplete");
    }

    #[test]
    fn nested_iteration_closes_in_order_across_suspension() {
        for (header, key) in [("of", "iterator"), ("await", "asyncIterator")] {
            let prefix = if header == "await" { "await" } else { "" };
            for (step, init, log, expected) in [
                ("throw 42", "1", "no", 42),
                ("return {get value(){throw 42}}", "1", "no", 42),
                ("return {}", "await Promise.reject(42)", "nio", 42),
                ("return {}", "1", "nio", 43),
            ] {
                let src = format!(
                    r#"
                    async function run(){{
                        let log='',x;
                        let inner={{[Symbol.iterator](){{return this}},next(){{log+='n';{step}}},return(){{log+='i';throw 43}}}};
                        let outer={{[Symbol.{key}](){{return this}},next(){{return {{value:inner}}}},return(){{log+='o';throw 44}}}};
                        try{{for {prefix} ([x={init}] of outer){{break}}}}
                        catch(e){{return e==={expected} && log==='{log}'}}
                    }}
                    run().then(ok=>print(ok?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:close'));
                "#
                );
                assert_eq!(execute(ASYNC, &src, &[]).0, "normal", "{src}");
            }
        }
    }

    #[test]
    fn destructuring_preserves_references_and_closes_on_abrupt_resume() {
        for body in [
            r#"let n=0;let it={[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 3}};let x;try{[x=await Promise.reject(42)]=it}catch(e){return n===1&&x===undefined?e:0}"#,
            r#"let n=0;let o={};let it={[Symbol.iterator](){return this},next(){return {}},return(){n++;return {}}};let a=o;[a.x=await(a={},42)]=it;return n===1&&o.x===42&&!('x' in a)?42:0"#,
            r#"let n=0;function* g(){let x;[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;return {}}}}let i=g();i.next();i.return();return n===1?42:0"#,
            r#"let n=0;async function* g(){let x;[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;return {}}}}let i=g();await i.next();await i.return();return n===1?42:0"#,
            r#"let n=0;async function* g(){let x;[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 42}}}let i=g();await i.next();try{await i.return()}catch(e){return n===1?e:0}"#,
            r#"let l='',o={};let k={toString(){l+='k';return 'x'}};[o[k]]={[Symbol.iterator](){return this},next(){l+='n';return {value:42}},return(){l+='r';return {}}};return l==='nkr'?o.x:0"#,
            r#"let l='',o={};let k={toString(){l+='k';return 'x'}};({a:o[k]}={get a(){l+='a';return 42}});return l==='ak'?o.x:0"#,
            r#"let l='',o={};let k={toString(){l+='k';return 'x'}};[o[k]=await(l+='a',42)]=[];return l==='ak'?o.x:0"#,
            r#"let l='',o={};let k={toString(){l+='k';return 'x'}};({...o[k]}={get a(){l+='a';return 42}});return l==='ak'?o.x.a:0"#,
            r#"let l='',o={};let k={toString(){l+='k';return 'x'}};[...o[k]]={[Symbol.iterator](){return this},next(){l+='n';return {done:true}}};return l==='nk'?42:0"#,
            r#"let l='',o={};let k={toString(){l+='k';throw 42}};let it={[Symbol.iterator](){return this},next(){l+='n';return {value:1}},return(){l+='r';return {}}};try{[o[k]]=it}catch(e){return l==='nkr'?e:0}"#,
        ] {
            let src = format!(
                r#"
                async function test(){{{body}}}
                test().then(v=>print(v===42?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:destructure'),
                    ()=>print('Test262:AsyncTestFailure:rejection'));
            "#
            );
            assert_eq!(execute(ASYNC, &src, &[]).0, "normal", "{body}");
        }
    }

    #[test]
    fn suspended_eval_references_keep_their_original_environment() {
        for body in [
            r#"function outer(x){async function f(){eval('var x=1');x&&=await (delete x,42);return x===42}let answer=f();return answer.then(v=>v&&x===5?42:0)}return await outer(5)"#,
            r#"function outer(x){async function f(){eval('var x=0');x||=await (delete x,42);return x===42}let answer=f();return answer.then(v=>v&&x===5?42:0)}return await outer(5)"#,
            r#"function outer(x){async function f(){eval('var x=null');x??=await (delete x,42);return x===42}let answer=f();return answer.then(v=>v&&x===5?42:0)}return await outer(5)"#,
            r#"function outer(x){async function f(){eval('var x=2');x+=await (delete x,40);return x}return f()}return await outer(5)"#,
            r#"function outer(x){async function f(){let g=eval('async()=>{await 0;return x}');let p=g();eval('var x=42');return p}return f()}return await outer(5)"#,
            r#"function outer(x){async function f(){let g=eval('async()=>{try{await Promise.reject(1)}catch(e){return x+e}}');let p=g();eval('var x=41');return p}return f()}return await outer(5)"#,
            r#"function outer(x){async function f(){let g=eval('async()=>{x+=await 40}');let p=g();eval('var x=5');await p}return f().then(()=>x)}return await outer(2)"#,
            r#"function outer(x){function f(){let g=eval('(function*(){yield 1;return x})');let i=g();i.next();eval('var x=42');return i.next().value}return f()}return outer(1)"#,
            r#"function outer(x){async function f(){eval('var x=2');let g=eval('async()=>{x+=await drop()}');function drop(){delete x;return 40}await g();return x}return f()}return await outer(5)"#,
            r#"function outer(x){async function f(){eval('var x=2');let g=eval('async()=>{\"use strict\";x+=await drop()}');function drop(){delete x;return 40}try{await g()}catch(e){return e instanceof ReferenceError?42:0}}return f()}return await outer(5)"#,
            r#"function outer(x){async function f(){eval('var x=2');try{x+=await (delete x,Promise.reject(1))}catch(e){return e+x}}return f()}return await outer(41)"#,
        ] {
            let src = format!(
                r#"
                async function test(){{{body}}}
                test().then(v=>print(v===42?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:reference'),
                    ()=>print('Test262:AsyncTestFailure:rejection'));
            "#
            );
            assert_eq!(execute(ASYNC, &src, &[]).0, "normal", "{body}");
        }
    }

    #[test]
    fn sync_adapter_rejections_resume_after_the_caller() {
        let scripts = [r#"function check(ok){print(ok?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:order')}"#.to_owned()];
        for method in [
            "next(){throw reason}",
            "next(){return 1}",
            "next(){return {get done(){throw reason}}}",
            "next(){return {get value(){throw reason}}}",
        ] {
            for body in [
                "async function f(){try{for await(let x of t){}}catch(e){caught(e)}}let z=f()",
                "async function* f(){try{yield* t}catch(e){caught(e)}}let z=f().next()",
            ] {
                let src = format!(
                    r#"
                    let log='', reason={{get then(){{check(false)}}}};
                    function caught(e){{if(e!==reason && !(e instanceof TypeError)) check(false);log+='c'}}
                    let t={{[Symbol.iterator](){{return this}},{method}}};
                    {body};log+='s';z.then(()=>check(log==='sc'),()=>check(false));
                "#
                );
                assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
            }
        }
        for method in ["return", "throw"] {
            let delay = if method == "return" { "await 0;" } else { "" };
            let src = format!(
                r#"
                let log='',t={{[Symbol.iterator](){{return this}},next(){{return {{}}}},
                    get {method}(){{log+='g';throw 42}}}};
                async function* f(){{try{{yield* t}}catch(e){{if(e===42)log+='c'}}}}
                async function run(){{let g=f();await g.next();let z=g.{method}(0);{delay}log+='s';await z;check(log==='gsc')}}
                run();
            "#
            );
            assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
        }
    }

    #[test]
    fn async_close_without_sync_return_observes_result_resolution() {
        let scripts = [r#"function check(ok){print(ok?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:close')}"#.to_owned()];
        for source in [
            "[1]",
            "({[Symbol.iterator](){return this},next(){return {value:1}},get return(){return null}})",
        ] {
            for exit in ["break", "throw 1", "return 42"] {
                let src = format!(
                    r#"
                    let log='';
                    async function run(){{
                        try {{
                            for await(let v of {source}) {{
                                Promise.resolve().then(()=>log+='j');
                                {exit}
                            }}
                        }} catch(e) {{if(e!==1)check(false)}}
                        finally {{log+='f'}}
                    }}
                    run().then(v=>check(log==='jf' && v==={expected}),()=>check(false));
                "#,
                    expected = if exit == "return 42" {
                        "42"
                    } else {
                        "undefined"
                    }
                );
                assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
            }
        }
        for (exit, expected) in [("break", 2), ("throw 1", 1)] {
            let src = format!(
                r#"
                async function run(){{
                    let keys='';
                    try {{
                        for await(let v of [1]) {{
                            Object.defineProperty(Object.prototype,'then',{{configurable:true,get(){{
                                keys=Object.keys(this).join();
                                delete Object.prototype.then;
                                throw 2;
                            }}}});
                            {exit}
                        }}
                    }} catch(e) {{check(keys==='value,done' && e==={expected})}}
                    finally {{delete Object.prototype.then}}
                }}
                run();
            "#
            );
            assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
        }
    }

    #[test]
    fn moved_empty_resources_preserve_wait_and_callback_order() {
        for (register, expected) in [
            ("", "ej"),
            ("s.use(null);s.use(undefined);s.use(null)", "je"),
            (
                "s.use(null);s.use(null);s.defer(()=>{log+='a'});s.use(undefined);s.use(null);s.defer(()=>{log+='b'});s.use(null);s.use(undefined)",
                "baje",
            ),
        ] {
            let src = format!(
                r#"
                let s=new AsyncDisposableStack(), log='';
                {register}
                let t=s.move();
                t.disposeAsync().then(()=>{{
                    log+='e';
                    Promise.resolve().then(()=>print(s.disposed && t.disposed && log==='{expected}' ?
                        'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:order'));
                }});
                Promise.resolve().then(()=>log+='j');
            "#
            );
            assert_eq!(execute(ASYNC, &src, &[]).0, "normal", "{src}");
        }
    }

    #[test]
    fn lexical_disposal_preserves_microtasks_and_error_order() {
        let scripts = [r#"function check(v){print(v===42?'Test262:AsyncTestComplete':'Test262:AsyncTestFailure:dispose')}"#.to_owned()];
        for (value, expected) in [
            ("null", "bsej"),
            ("undefined", "bsej"),
            ("{[Symbol.asyncDispose](){}}", "bsej"),
            (
                "{[Symbol.asyncDispose](){return Promise.resolve()}}",
                "bsej",
            ),
            ("{[Symbol.dispose](){}}", "bsej"),
            ("{[Symbol.asyncDispose](){throw 1}}", "besj"),
            ("{[Symbol.dispose](){throw 1}}", "bsej"),
        ] {
            let src = format!(
                r#"
                let log='';
                async function run(){{try{{{{await using a={value};log+='b'}}}}catch(e){{}}log+='e'}}
                let p=run();log+='s';
                Promise.resolve().then(()=>log+='j');
                p.then(()=>check(log==='{expected}'?42:0));
            "#
            );
            assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
        }
        for (body, expected) in [
            ("await using a=null,b=undefined", "sej"),
            ("await using a=null,b={[Symbol.asyncDispose](){}}", "sej"),
            ("await using a={[Symbol.asyncDispose](){}},b=null", "sej"),
            (
                "await using a=null; using b=null; await using c=null",
                "sej",
            ),
            ("await using a=null; {await using b=null}", "sje"),
            ("await using a=null,b=null,c=1", "sej"),
            (
                "await using a={[Symbol.asyncDispose](){throw 1}},b=null",
                "sej",
            ),
            ("for(;;){await using a=null,b=null;break}", "sej"),
            (
                "using a={[Symbol.dispose](){log+='d'}};await using b=null,c=null",
                "sdej",
            ),
        ] {
            let src = format!(
                r#"
                let log='';
                async function run(){{try{{{{{body}}}}}catch(e){{}}log+='e'}}
                let p=run();log+='s';
                Promise.resolve().then(()=>log+='j');
                p.then(()=>check(log==='{expected}'?42:0));
            "#
            );
            assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
        }
        let declarations = [
            "using @={[Symbol.dispose](){log+='@';throw '@'}}",
            "await using @={[Symbol.dispose](){log+='@';throw '@'}}",
            "await using @={[Symbol.asyncDispose](){log+='@';throw '@'}}",
            "await using @={[Symbol.asyncDispose](){log+='@';return Promise.reject('@')}}",
        ];
        for first in declarations {
            for second in declarations {
                let src = format!(
                    r#"
                    async function run(){{
                        let log='';
                        try{{{};{};throw 'z'}}catch(e){{
                            return log==='ba' && e instanceof SuppressedError && e.error==='a'
                                && e.suppressed instanceof SuppressedError && e.suppressed.error==='b'
                                && e.suppressed.suppressed==='z' ?42:0;
                        }}
                    }}
                    run().then(check);
                "#,
                    first.replace('@', "a"),
                    second.replace('@', "b")
                );
                assert_eq!(execute(ASYNC, &src, &scripts).0, "normal", "{src}");
            }
        }
    }

    #[test]
    fn async_generator_queue() {
        let scripts = [r#"function done(){print("Test262:AsyncTestComplete")}
            function fail(){print("Test262:AsyncTestFailure:incorrect")}
            function check(v){v===42?done():fail()}"#
            .to_owned()];
        for src in [
            "let l='',reason={get then(){fail()}};async function* g(){try{yield*{[Symbol.iterator](){return this},next(){return {}},return(){l+='r';throw reason}}}catch(e){if(e!==reason)fail();l+='c'}}let a=g();a.next().then(()=>{let b=a.throw(0);l+='s';b.then(()=>l==='rsc'?done():fail(),fail)})",
            "let n=0;async function* g(){yield*{[Symbol.iterator](){return this},next(){return {}},return(){n++;return {get done(){throw 1},get value(){throw 2}}}}}let a=g();a.next();a.throw(0).then(fail,e=>e instanceof TypeError&&n===1?done():fail())",
            "async function* g(){yield*{[Symbol.iterator](){return this},next(){return {}},return(){throw 42}}}let a=g();a.next();a.throw(0).then(fail,check)",
            "async function* g(){yield*{[Symbol.asyncIterator](){return this},next(){return {}},return(){return Promise.reject(42)}}}let a=g();a.next();a.throw(0).then(fail,check)",
            "async function* g(){yield*{[Symbol.iterator](){return this},next(){return {}},return(){return {get done(){throw 42}}}}}let a=g();a.next();a.return(0).then(fail,check)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({get return(){throw 42}}).then(fail,check)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({return(){return Promise.reject(42)}}).then(fail,check)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({return(){return Promise.resolve(42)}}).then(x=>x===undefined?done():fail(),fail)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({}).then(x=>x===undefined?done():fail(),fail)",
            "let n=0;async function* g(){try{yield 1}finally{n=await 42}}let a=g();a.next();a[Symbol.asyncDispose]().then(()=>check(n),fail)",
            "let p=Promise.resolve(42);async function* g(){yield*{[Symbol.asyncIterator](){return this},next(){return {value:p}}}}g().next().then(r=>r.value===p?done():fail(),fail)",
            "let a,b;async function* g(){b=a.next();yield 1;yield 42}a=g();a.next().then(()=>b.then(r=>check(r.value),fail),fail)",
            "async function* g(){try{yield 1}finally{yield 2}}let a=g();a.next();let b=a.return(42);a.next().then(r=>check(r.done?r.value:0),fail)",
            "async function* g(){throw 0}let a=g();a.return(Promise.resolve(42)).then(r=>check(r.done?r.value:0),fail)",
            "async function* g(){yield 1}let a=g();let err=Promise.reject(42);a.next();a.return(err).then(fail,check)",
            "class C{async *f(){yield this.x}}let c=new C;c.x=42;c.f().next().then(r=>check(r.value),fail)",
            "let order='';async function* g(){yield*{[Symbol.asyncIterator](){return this},next(){return {}},get return(){order+='r'}}}let a=g();a.next();a.return({get then(){order+='t'}}).then(()=>order==='trt'?done():fail(),fail)",
            "async function* g(){yield* [Promise.resolve(40),2]}async function f(){let n=0;for await(const x of g())n+=x;return n}f().then(check,fail)",
            "async function* g(){yield 41;return 1}async function* h(){return yield* g()}let a=h();Promise.all([a.next(),a.next()]).then(r=>check(r[0].value+r[1].value),fail)",
            "async function* g(){yield 42}g().next().then(x=>check(x.value),fail)",
            "async function* g(){yield Promise.resolve(20);return await 22}let it=g();Promise.all([it.next(),it.next(),it.next()]).then(a=>check(!a[0].done&&a[1].done&&a[2].done?a[0].value+a[1].value:0),fail)",
            "async function* g(){try{yield await 1}catch(e){yield e}finally{await 0}}let it=g();it.next();it.throw(42).then(x=>check(x.value),fail)",
            "async function* g(){yield await 1;yield 0}let it=g();it.next();it.return(Promise.resolve(42)).then(x=>check(x.done?x.value:0),fail)",
            "async function* g(){try{yield Promise.reject(42)}catch(e){yield e}}g().next().then(x=>check(x.value),fail)",
            "let o={async *g(){yield 40;yield 2}};async function f(){let n=0;for await(const v of o.g())n+=v;return n}f().then(check,fail)",
            "async function* g(){yield 0}g().next.call({}).then(fail,e=>e instanceof TypeError?done():fail())",
            "async function* g(){throw 42}let a=g();a.next().catch(check);a.next().then(x=>{if(!x.done)fail()})",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }
    #[test]
    fn async_function_call_and_suspension_semantics() {
        let scripts = [r#"function done(){print("Test262:AsyncTestComplete")}
            function fail(){print("Test262:AsyncTestFailure:incorrect")}
            function check(v){v===42?done():fail()}"#
            .to_owned()];
        for src in [
            "let log='';async function f(){for await(const x of [Promise.resolve(1)])log+='L';log+='E'}Promise.resolve().then(()=>log+='1').then(()=>log+='2').then(()=>log+='3').then(()=>log+='4').then(()=>log==='12L34E'?done():fail());f()",
            "async function f(){let async;for await(async of [42])return async}f().then(check,fail)",
            "async function f(){let p=Promise.resolve(1);Object.defineProperty(p,'constructor',{get(){throw 42}});for await(const x of [p])fail()}f().then(fail,check)",
            "async function f(){let n=0;for await(const v of [Promise.resolve(40),2])n+=v;return n}f().then(check,fail)",
            "let p=Promise.resolve(5);async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return Promise.resolve({value:p})}}}})return x===p?42:0}f().then(check,fail)",
            "let n=1;async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return {value:1}},return(){return Promise.resolve().then(()=>{n=42;return {}})}}}})break;return n}f().then(check,fail)",
            "async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return {}},return(){return Promise.reject(0)}}}})throw 42}f().then(fail,check)",
            "async function f(){for await(let x of {[Symbol.iterator](){return {next(){return {}},return(){return {value:Promise.reject(42)}}}}})break}f().then(fail,check)",
            "async function f(x){return await x}let s='';let p=f(1);p.then(x=>s+=x);Promise.resolve().then(()=>s+='a').then(()=>s==='a1'?done():fail())",
            "async function f(){let p=Promise.resolve(42);p.then=()=>fail();return await p}f().then(check,fail)",
            "let f=async x=>x+1;f.bind(null,41)().then(check,fail)",
            "async function f(){return 42}try{new f();fail()}catch(e){e instanceof TypeError?done():fail()}",
            "function C(){return globalThis}Array.fromAsync.call(C,[42]).then(a=>a===globalThis&&a.length===1?check(a[0]):fail(),fail)",
            "function C(){return globalThis}Array.fromAsync.call(C,{length:1,0:Promise.resolve(42)}).then(a=>a===globalThis?check(a[0]):fail(),fail)",
            "function C(){return globalThis}Object.defineProperty(globalThis,'length',{set(){throw 42}});Array.fromAsync.call(C,[1]).then(fail,check)",
            "function C(){return globalThis}Object.defineProperty(globalThis,0,{value:1});let n=0;let it={[Symbol.asyncIterator](){return this},next(){return {value:2}},return(){n++;return {}}};Array.fromAsync.call(C,it).then(fail,e=>e instanceof TypeError&&n===1?done():fail())",
            "class A {set length(x){throw 42}}Array.fromAsync.call(A,[1]).then(fail,check)",
            "let it={[Symbol.iterator](){return this},next(){return {value:1}},return(){return {done:true,value:{then(r){n++;r()}}}}};let n=0;Array.fromAsync(it,()=>{throw 42}).then(fail,e=>n===1?check(e):fail())",
            "Array.fromAsync([Promise.resolve(39),40],async(x,i)=>x+i+1).then(a=>check(a[1]),fail)",
            "Array.fromAsync({length:1,0:{then(r){r(42)}}}).then(a=>check(a[0]),fail)",
            "let n=0;let it={[Symbol.asyncIterator](){return this},next(){return {value:1}},return(){n++;throw 1}};Array.fromAsync(it,()=>{throw 42}).then(fail,e=>n===1?check(e):fail())",
            "async function f(){try{return 0}finally{return await 42}}f().then(check,fail)",
            "async function f(){return {then(r){r(42)}}}f().then(check,fail)",
            "async function f(){let n=0;for(let i=0;i<42;i++)n+=await 1;return n}f().then(check,fail)",
            "let x=2;async function f(){let x=40;return (async y=>x+await y)(2)}f().then(check,fail)",
            "class A{m(){return 40}}class B extends A{async m(){return super.m()+await 2}}new B().m().then(check,fail)",
            "let f=async function rec(x){if(x===0)return 40;return 1+await rec(x-1)};f(2).then(check,fail)",
            "let x=Promise.resolve(42);async function f(){return x}let y=f();if(x===y)fail();y.then(check,fail)",
            "async function f(a=1){return (await a)+arguments.length}f(41).then(check,fail)",
            "let x=0;async function f(){try{throw 42}finally{x=await 1}}f().then(fail,e=>e===42&&x===1?done():fail())",
            "let f=async x=>{try{return await x}catch(e){return e}};f({get then(){throw 42}}).then(check,fail)",
            "async function f(){await 0;await 1;return 42}Promise.all([f(),f(),f()]).then(a=>check(a[1]),fail)",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }

    #[test]
    fn ring_in_image_runs_once_per_task() {
        let image = {
            let graph = [
                ModuleSource {
                    specifier: "a",
                    source: "import 'b';globalThis.order+='a'",
                },
                ModuleSource {
                    specifier: "b",
                    source: "import 'a';await 0;globalThis.order+='b'",
                },
            ];
            let script =
                r#"globalThis.order='';import('a').then(()=>out.emit(globalThis.order));42"#;
            let program = ruvex_compiler::compile_script_bundle(&[script], &graph).unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let program = ruvex_image::decode(&image).unwrap();
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for _ in 0..2 {
            let trace = std::sync::Mutex::new(Vec::<u16>::new());
            let sink = |u: &[u16]| trace.lock().unwrap().extend_from_slice(u);
            let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
            task.set_text_sink(&sink);
            assert_eq!(
                task.resume(&mut 100000),
                Progress::Done(ruvex_engine::Value::Number(42.))
            );
            assert_eq!(String::from_utf16(&trace.lock().unwrap()).unwrap(), "ba");
        }
    }

    #[test]
    fn side_effect_ring_uses_first_request_as_root() {
        let mut files = [
            ("./main.js".to_owned(), String::new()),
            (
                "a".into(),
                "import 'b';await 0;globalThis.order+='a'".into(),
            ),
            (
                "b".into(),
                "import 'a';await 0;globalThis.order+='b'".into(),
            ),
        ];
        for (first, second, expected) in [("a", "b", "ba"), ("b", "a", "ab")] {
            let script = format!(
                r#"globalThis.order='';Promise.all([import('{first}'),import('{second}'),import('{first}')]).then(([a,b,c])=>{{
                if(a===c && a!==b && globalThis.order==='{expected}') print("Test262:AsyncTestComplete")
            }})"#
            );
            assert_eq!(
                execute_with(ASYNC | GRAPH, &script, &[], &files, None).0,
                "normal"
            );
        }
        files[1].1.push_str(";throw globalThis.problem");
        let script = r#"globalThis.order='';globalThis.problem=new Error('failed');
            import('a').catch(e=>import('b').catch(f=>{
                if(e===f && f===globalThis.problem && globalThis.order==='ba') print("Test262:AsyncTestComplete")
            }))"#;
        assert_eq!(
            execute_with(ASYNC | GRAPH, script, &[], &files, None).0,
            "normal"
        );
    }

    #[test]
    fn script_url_has_one_separate_module_instance() {
        let files = [("./main.js".to_owned(), String::new())];
        let source = r#"
            globalThis.runs = (globalThis.runs || 0) + 1;
            if (globalThis.runs === 1) {
                const url = './' + 'main.js';
                Promise.all([import(url), import(url)]).then(([a,b]) => {
                    if (a === b && globalThis.runs === 2) print("Test262:AsyncTestComplete");
                });
            }
        "#;
        assert_eq!(
            execute_with(ASYNC | GRAPH, source, &[], &files, None).0,
            "normal"
        );
    }

    #[test]
    fn script_bundle_preserves_self_aliases_across_image_loads() {
        let scripts = [
            "Promise.all([import('counter'),import('counter')]).then(([a,b])=>{a.inc();if(a===b&&b.alias===42)out.emit('ok')});42",
        ];
        let sources = [ModuleSource {
            specifier: "counter",
            source: "export let n=41;export function inc(){n++}export {n as alias} from 'counter'",
        }];
        let program = ruvex_compiler::compile_script_bundle(&scripts, &sources).unwrap();
        let bytes = ruvex_image::encode(&program).unwrap();
        let image = ruvex_image::decode(&bytes).unwrap();
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for _ in 0..2 {
            let trace = std::sync::Mutex::new(Vec::<u16>::new());
            let sink = |u: &[u16]| trace.lock().unwrap().extend_from_slice(u);
            let mut task = Task::with_memory(&image, 1 << 18, 1 << 20, &ns).unwrap();
            task.set_text_sink(&sink);
            task.configure_imports(Some(&[])).unwrap();
            assert_eq!(
                task.resume(&mut 100000),
                Progress::Done(ruvex_engine::Value::Number(42.))
            );
            assert_eq!(String::from_utf16(&trace.lock().unwrap()).unwrap(), "ok");
        }
    }

    #[test]
    fn deferred_bundle_runs_from_image_without_sources() {
        let image = {
            let graph = [
                ModuleSource {
                    specifier: "entry",
                    source: "let ns=await import('extra'); if(ns.answer()!==42||ns.value!==7)throw 1;",
                },
                ModuleSource {
                    specifier: "extra",
                    source: "import {n} from 'source';export * from 'shared';export function answer(){return n}",
                },
                ModuleSource {
                    specifier: "source",
                    source: "export const n=await 42",
                },
                ModuleSource {
                    specifier: "shared",
                    source: "export const value=7",
                },
                ModuleSource {
                    specifier: "other",
                    source: "throw 1",
                },
            ];
            let program = ruvex_compiler::compile_module_bundle(&[], &graph, "entry").unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let program = ruvex_image::decode(&image).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), image);
        for _ in 0..2 {
            let mut task = Task::start(&program, 1 << 20).unwrap();
            task.configure_imports(None).unwrap();
            assert_eq!(
                task.resume(&mut 100000),
                Progress::Done(ruvex_engine::Value::Undefined)
            );
        }
    }

    #[test]
    fn lexical_resource_image() {
        let bytes = {
            let input = [ModuleSource {
                specifier: "main",
                source: "let n=0;{using a={[Symbol.dispose](){n+=2}};await using b={async [Symbol.asyncDispose](){await 0;n=40}}}if(n!==42)throw 1",
            }];
            ruvex_image::encode(&compile_modules(&input, "main").unwrap()).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        for _ in 0..2 {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            assert_eq!(
                task.resume(&mut 10000),
                Progress::Done(ruvex_engine::Value::Undefined)
            );
        }
    }

    #[test]
    fn sibling_initializers_survive_image_roundtrip() {
        let bytes = {
            let graph = [
                ModuleSource {
                    specifier: "entry",
                    source: "import {n} from 'wait';import 'wake';if(n!==42)throw 1;",
                },
                ModuleSource {
                    specifier: "wait",
                    source: "export const n=await new Promise(r=>globalThis.resume=r);",
                },
                ModuleSource {
                    specifier: "wake",
                    source: "globalThis.resume(42);",
                },
            ];
            ruvex_image::encode(&compile_modules(&graph, "entry").unwrap()).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(ruvex_engine::Value::Undefined)
        );
    }

    #[test]
    fn large_deferred_module_retains_function_text_after_image_round_trip() {
        let bytes = {
            let body = format!("export function f(){{/*{}*/return 42}}", "x".repeat(66000));
            let graph = [
                ModuleSource {
                    specifier: "main",
                    source: "let {f}=await import('lib');if(f()!==42||String(f).length!==66027)throw 1",
                },
                ModuleSource {
                    specifier: "lib",
                    source: &body,
                },
            ];
            let p = ModuleLimits::new(128 << 10, 128 << 10)
                .bundle(&[], &graph, "main")
                .unwrap();
            ruvex_image::encode(&p).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 20000),
            Progress::Done(ruvex_engine::Value::Undefined)
        );
    }

    #[test]
    fn linked_module_image_needs_no_source_or_loader() {
        let bytes = {
            let graph = [
                ModuleSource {
                    specifier: "entry",
                    source: "import * as lib from 'lib';lib.inc();if(await import('lib')!==lib||lib.n!==42||lib.meta===import.meta)throw 1;",
                },
                ModuleSource {
                    specifier: "lib",
                    source: "export let n=await 41;export function inc(){n++}export const meta=import.meta;",
                },
            ];
            ruvex_image::encode(&compile_modules(&graph, "entry").unwrap()).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(ruvex_engine::Value::Undefined)
        );
    }

    #[test]
    fn async_image_resumes_without_source_and_keeps_job_order() {
        use ruvex_engine::Value;
        let bytes=ruvex_image::encode(&compile_scripts(&[
            "async function* letters(){yield* [Promise.resolve('e')]}async function f(){out.emit('a');try{await Promise.reject('b')}catch(e){out.emit(e)}finally{await 0;out.emit('d')}for await(const x of letters())return x}",
            "f().then(out.emit);Promise.resolve().then(()=>out.emit('c'));42",
        ]).unwrap()).unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for slice in [1, 7, 1024] {
            let trace = std::sync::Mutex::new(Vec::new());
            let sink = |text: &[u16]| trace.lock().unwrap().extend_from_slice(text);
            let mut t = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
            t.set_text_sink(&sink);
            for _ in 0..2000 {
                let mut fuel = slice;
                if t.resume(&mut fuel) != Progress::Paused {
                    break;
                }
                t.collect().unwrap();
            }
            assert_eq!(t.resume(&mut 0), Progress::Done(Value::Number(42.)));
            assert_eq!(*trace.lock().unwrap(), b"abcde".map(u16::from));
        }
    }
    #[test]
    fn portable_import_uses_only_the_current_task_map() {
        use ruvex_engine::{DataModule, ExportValue, Value};
        let source = "import('config').then(m=>out.emit(m.name),e=>out.emit(e instanceof TypeError?'missing':'bad'));42";
        let bytes = ruvex_image::encode(&compile_scripts(&[source]).unwrap()).unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut listing = String::new();
        ruvex_image::disassemble(&program, &mut listing).unwrap();
        assert!(listing.contains("ImportFunction"));
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for expected in ["first", "missing", "second"] {
            let entries = [("name", ExportValue::Text(expected))];
            let modules = [DataModule {
                specifier: "config",
                exports: &entries,
            }];
            let trace = std::sync::Mutex::new(Vec::new());
            let sink = |u: &[u16]| trace.lock().unwrap().extend_from_slice(u);
            let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
            task.set_text_sink(&sink);
            if expected != "missing" {
                task.configure_imports(Some(&modules)).unwrap();
            }
            assert_eq!(task.resume(&mut 5000), Progress::Done(Value::Number(42.)));
            assert_eq!(
                String::from_utf16(&trace.lock().unwrap()).unwrap(),
                expected
            );
            assert!(task.configure_imports(Some(&modules)).is_err());
        }
    }

    #[test]
    fn linked_eval_keeps_distinct_catch_and_variable_cells_after_image_load() {
        use ruvex_engine::Value;
        let bytes = {
            let program = compile_scripts(&[
                "function f(x){let read;try{throw 1}catch(x){eval('function x(){return 41}');read=()=>x}return x()+read()}",
                "f(0)",
            ]).unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    }

    #[test]
    fn portable_image_contains_no_grant() {
        use ruvex_engine::{Feature, Value};
        let bytes = ruvex_image::encode(
            &compile_scripts(&[
                "let b = new ArrayBuffer(1);",
                "$262.detachArrayBuffer(b);$262.gc();b.detached&&42",
            ])
            .unwrap(),
        )
        .unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        let detach_only = MemoryNamespace {
            name: "$262",
            exports: &[
                ("detachArrayBuffer", MemoryOperation::DetachArrayBuffer),
                ("gc", MemoryOperation::Unavailable),
            ],
        };
        let mut denied = Task::start(&program, 1 << 18).unwrap();
        let mut partial = Task::with_memory(&program, 1 << 18, 1 << 20, &detach_only).unwrap();
        let mut granted = Task::with_memory(&program, 1 << 18, 1 << 20, &MEMORY).unwrap();
        assert_eq!(
            granted.resume(&mut 1000),
            Progress::Done(Value::Number(42.))
        );
        assert_eq!(
            denied.resume(&mut 1000),
            Progress::Thrown(ruvex_engine::Exception::ReferenceError)
        );
        assert_eq!(
            partial.resume(&mut 1000),
            Progress::Unsupported(Feature::HostBinding)
        );
        assert_eq!(partial.heap_stats().collections, 0);
        assert_eq!(granted.heap_stats().collections, 1);
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
    }

    #[test]
    fn blocking_policy_is_per_agent_and_checks_conversion_first() {
        let script = r#"
            let a=new Int32Array(new SharedArrayBuffer(4)), order="";
            let value={valueOf(){order+="v";return 1}};
            let timeout={valueOf(){order+="t";return 0}};
            let r=Atomics.wait(a,0,value,timeout);
            if(order!=="vt" || r!=="not-equal")throw 1;
        "#;
        assert_eq!(execute(AGENT, script, &[]).0, "normal");
        assert_eq!(
            execute(AGENT | NO_BLOCK, script, &[]).0,
            "runtime-TypeError"
        );
        assert_eq!(execute(AGENT|NO_BLOCK,r#"
            let a=new Int32Array(new SharedArrayBuffer(4)), order="";
            try { Atomics.wait(a,0,{valueOf(){order+="v";return 1}},{valueOf(){order+="t";return 0}}); }
            catch(e){if(e instanceof TypeError)order+="e"}
            if(order!=="vte")throw 1;
        "#,&[]).0,"normal");
        assert_eq!(execute(AGENT,"let a=new Int32Array(new SharedArrayBuffer(4));if(Atomics.wait(a,0,0,1)!=='timed-out')throw 1",&[]).0,"normal");
    }
    #[test]
    fn reports_and_shared_memory_cross_worker_boundaries_only_with_a_grant() {
        let script = r#"
            $262.agent.start("$262.agent.receiveBroadcast(function(b,id){let a=new Int32Array(b);Atomics.add(a,0,2);$262.agent.report(id);$262.agent.leaving()})");
            let a=new Int32Array(new SharedArrayBuffer(4));a[0]=40;
            $262.agent.broadcast(a.buffer,7);
            let message;
            while((message=$262.agent.getReport())===null)$262.agent.sleep(1);
            if(message!=="7" || Atomics.load(a,0)!==42)throw 1;
        "#;
        assert_eq!(execute(AGENT, script, &[]).0, "normal");
        assert_eq!(execute(0, script, &[]).0, "unsupported-host");
        assert_eq!(
            execute(AGENT, "if($262.agent.getReport()!==null)throw 1", &[]).0,
            "normal"
        );
        assert_eq!(
            execute(
                AGENT,
                "$262.agent.start('$262.agent.receiveBroadcast(()=>{})')",
                &[]
            )
            .0,
            "normal"
        );
    }

    #[test]
    fn html_dda_requires_an_explicit_grant_for_the_same_image() {
        use ruvex_engine::Value;
        let bytes = ruvex_image::encode(&compile_scripts(&[
            "let d = typeof host === 'undefined' ? undefined : host.exotic; (d ?? 17) === 17 ? 17 : d?.() === null && !d && d == null && 42"
        ]).unwrap()).unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        let empty = MemoryNamespace {
            name: "host",
            exports: &[],
        };
        let granted = MemoryNamespace {
            name: "host",
            exports: &[("exotic", MemoryOperation::HtmlDda)],
        };
        for (spec, expected) in [(None, 17.), (Some(&empty), 17.), (Some(&granted), 42.)] {
            let mut task = match spec {
                None => Task::start(&program, 1 << 18),
                Some(spec) => Task::with_memory(&program, 1 << 18, 1 << 20, spec),
            }
            .unwrap();
            assert_eq!(
                task.resume(&mut 1000),
                Progress::Done(Value::Number(expected))
            );
        }
    }

    #[test]
    fn intrinsic_error_reports_require_brand_and_immediate_prototype() {
        for (source, status) in [
            ("throw new EvalError()", "runtime-EvalError"),
            ("throw new URIError()", "runtime-URIError"),
            ("throw new Error()", "runtime-Error"),
            ("throw new AggregateError([])", "runtime-AggregateError"),
            ("throw new SuppressedError()", "runtime-SuppressedError"),
            (
                "throw new ($262.createRealm().global.EvalError)()",
                "runtime-EvalError",
            ),
            ("throw Object.create(EvalError.prototype)", "runtime-Thrown"),
            (
                "throw Object.setPrototypeOf(new Error(),EvalError.prototype)",
                "runtime-Thrown",
            ),
            (
                "throw {name:'EvalError',constructor:EvalError}",
                "runtime-Thrown",
            ),
            (
                "throw new (class E extends EvalError{})()",
                "runtime-Thrown",
            ),
            (
                "let e=new EvalError();Object.defineProperty(e,'name',{get(){throw 1}});throw e",
                "runtime-EvalError",
            ),
        ] {
            assert_eq!(execute(RAW, source, &[]).0, status, "{source}");
        }
    }

    #[test]
    fn html_dda_brand_is_local_and_does_not_make_the_object_nullish() {
        for check in [
            "if(typeof d!=='undefined'||d||!(!d)||Boolean(d)||d===undefined||d===null||d!=null||undefined!=d||!(d==null))throw 1",
            "if(d()!==null||d('')!==null||d(1)!==undefined||d(null)!==undefined)throw 1",
            "if((d??42)!==d||d?.()!==null||d?.name!==d.name)throw 1",
            "let {name}=d;if(name!==d.name)throw 1",
            "let p=new Proxy(d,{});if(!p||typeof p!=='function'||p==null||p()!==null)throw 1",
            "let b=Function.prototype.bind.call(d,null);if(!b||typeof b!=='function'||b==null||b()!==null)throw 1",
            "let e=$262.createRealm().IsHTMLDDA;if(e===d||e||e!=null||e()!==null)throw 1",
            "if([1,2].filter(()=>d).length!==0||[1].some(()=>d)||[1].every(()=>d))throw 1",
            "let o={ [Symbol.hasInstance](){return d} };if({} instanceof o)throw 1",
            "let o={};Object.defineProperty(o,'x',{enumerable:d});if(Object.keys(o).length)throw 1",
        ] {
            let src = format!("let d=$262.IsHTMLDDA;{check}");
            assert_eq!(execute(RAW, &src, &[]).0, "normal", "{check}");
        }
    }

    #[test]
    fn memory_hooks_are_real_and_bounded() {
        let detach = "let b=new ArrayBuffer(4);let a=new Uint8Array(b);$262.detachArrayBuffer(b);$262.gc();if(a.length!==0||!b.detached)throw 0";
        assert_eq!(execute(RAW, detach, &[]).0, "normal");
        assert_eq!(
            execute(
                0,
                "f(new ArrayBuffer(8))",
                &[
                    "function f(b){$262.detachArrayBuffer(b);$262.gc();if(!b.detached)throw 0}"
                        .into()
                ]
            )
            .0,
            "normal"
        );
        assert_eq!(
            execute(0, "$262.detachArrayBuffer({})", &[]).0,
            "runtime-TypeError"
        );
        assert_eq!(
            execute(0, "try{$262.agent}catch(e){}", &[]).0,
            "unsupported-host"
        );
        assert_eq!(execute(HOST, "$262.gc()", &[]).0, "unsupported-host");
    }

    #[test]
    fn nested_script_declarations_are_task_local() {
        assert_eq!(
            execute(
                0,
                "$262.evalScript('let nested=42');if(nested!==42)throw 0",
                &[]
            )
            .0,
            "normal"
        );
        assert_eq!(execute(0, "nested", &[]).0, "runtime-ReferenceError");
    }

    #[test]
    fn compound_and_pattern_references_survive_image_loading() {
        for source in [
            "var x=40;function f(){x+=eval('var x=7;2');return x}f()===7&&x",
            "var x=1;function f(){[x=eval('var x=7;42')]=[];return x}f()===7&&x",
            "var x=40;function f(){with({}){x+=eval('var x=7;2')}return x}f()===7&&x",
            "let f;with({}){f=function(){'use strict';try{[x=(globalThis.x=7,1)]=[]}catch(e){if(e instanceof ReferenceError)return 42}}}f()",
            "let n=0;let s={x:0,get [Symbol.unscopables](){throw 41}};try{with(s){[x]={[Symbol.iterator](){return this},next(){n+=100;return {}},return(){n++;throw 0}}}}catch(e){n+=e}n",
        ] {
            let bytes =
                ruvex_image::encode(&ruvex_engine::compile_scripts(&[source]).unwrap()).unwrap();
            let program = ruvex_image::decode(&bytes).unwrap();
            let mut task = Task::start(&program, 1 << 18).unwrap();
            assert_eq!(
                task.resume(&mut 20000),
                Progress::Done(ruvex_engine::Value::Number(42.))
            );
        }
    }

    #[test]
    fn saved_reference_survives_image_loading() {
        let program = ruvex_engine::compile_scripts(&[
            "var x=1;function f(){x=eval('var x=2;42');return x}f()===2&&x",
        ])
        .unwrap();
        let image = ruvex_image::encode(&program).unwrap();
        let decoded = ruvex_image::decode(&image).unwrap();
        assert_eq!(decoded.words(), program.words());
        let mut task = Task::start(&decoded, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 20000),
            Progress::Done(ruvex_engine::Value::Number(42.))
        );
    }

    #[test]
    fn linked_script_modes_survive_image_loading() {
        let image = {
            let program = ruvex_engine::compile_scripts(&[
                "let n=0;Object.setPrototypeOf(this,new Proxy({x:1},{has(){return ++n%2===1}}))",
                "'use strict';try{x;throw 1}catch(e){if(!(e instanceof ReferenceError))throw e}",
                "if(x!==undefined)throw 2;42",
            ])
            .unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let program = ruvex_image::decode(&image).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), image);
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 20000),
            Progress::Done(ruvex_engine::Value::Number(42.))
        );
        assert_eq!(task.script_index(), 2);
    }

    #[test]
    fn foreign_regexp_methods_preserve_match_state_in_both_directions() {
        let script = r#"
            let g = $262.createRealm().global;
            let foreign = new g.RegExp('(x)');
            foreign.exec = RegExp.prototype.exec;
            if (!foreign.test('x') || RegExp.$1 !== 'x' || g.RegExp.$1 !== '') throw 1;
            let local = /(a)/g;
            local.exec = g.RegExp.prototype.exec;
            if ('aa'.replace(local, 'b') !== 'bb') throw 2;
            if (RegExp.$1 !== 'x' || g.RegExp.$1 !== 'a') throw 3;
            if (g.RegExp.prototype[Symbol.replace].call(foreign, 'x', 'y') !== 'y') throw 4;
            if (RegExp.$1 !== 'x' || g.RegExp.$1 !== 'a') throw 5;
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn restricted_accessors_throw_in_their_creation_realm() {
        let script = r#"
            let g = $262.createRealm().global;
            let f = g.Function("'use strict';return arguments");
            let args = f();
            let getter = Object.getOwnPropertyDescriptor(g.Function.prototype,'caller').get;
            if (getter !== Object.getOwnPropertyDescriptor(args,'callee').get) throw 1;
            let desc = Object.getOwnPropertyDescriptor(args,'callee');
            if (desc.set !== getter || !Reflect.defineProperty(args,'callee',desc)) throw 3;
            let other = Object.getOwnPropertyDescriptor(Function.prototype,'caller').get;
            if (Reflect.defineProperty(args,'callee',{get:other,set:other})) throw 4;
            for (let [target, key] of [[f,'caller'], [f,'arguments'], [args,'callee']]) {
                for (let access of [
                    () => {target[key]=1},
                    () => Reflect.set(target,key,1),
                    () => target[key],
                    () => Reflect.get(target,key),
                    () => getter.call(target)
                ]) {
                    try { access(); throw 2 }
                    catch (e) { if (!(e instanceof g.TypeError) || e instanceof TypeError) throw e }
                }
            }
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn regexp_test_respects_the_executor_realm() {
        let script = r#"
            let g = $262.createRealm().global;
            let r = /(a)/g;
            /(b)/.test('b');
            r.exec = g.RegExp.prototype.exec;
            if (!r.test('a') || r.lastIndex !== 1) throw 1;
            if (RegExp.$1 !== 'b' || g.RegExp.$1 !== 'a') throw 2;
            Object.freeze(r);
            try { r.test('a'); throw 3 }
            catch (e) { if (!(e instanceof g.TypeError)) throw e }
            let local = /(x)/;
            local.exec = null;
            if (!local.test('x') || RegExp.$1 !== 'x' || g.RegExp.$1 !== 'a') throw 4;
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn nested_proxy_invariants_use_the_reflect_callers_realm() {
        let script = r#"
            let g = $262.createRealm().global;
            let t = Object.defineProperty({}, 'x', {value: 42});
            for (let C of [Proxy, g.Proxy]) {
                let p = new C(t, {});
                let q = new Proxy(p, {get(){return 2}, defineProperty(){return true}});
                for (let realm of [globalThis, g]) {
                    let r = realm.Reflect;
                    if (!(r.ownKeys(q) instanceof realm.Array)) throw 1;
                    if (!(r.getOwnPropertyDescriptor(q, 'x') instanceof realm.Object)) throw 2;
                    for (let op of [()=>r.get(q,'x'), ()=>r.defineProperty(q,'x',{value:1})]) {
                        try { op(); throw 3 }
                        catch (e) { if (!(e instanceof realm.TypeError)) throw e }
                    }
                }
            }
            let home = { f(){ super.Array = 42 } };
            home.f.call(g);
            if (g.Array !== 42 || typeof Array !== 'function') throw 4;
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn inherited_bindings_follow_parked_globals() {
        let script = r#"
            var exposed = 42;
            let g = $262.createRealm().global;
            let other = $262.createRealm().global;
            let child = Object.create(g);
            if (child.Array !== g.Array || child.Array === Array) throw 1;
            if (other.Reflect.get(child, 'Object') !== g.Object) throw 2;
            if ('exposed' in child || g.Object.create(this).exposed !== 42) throw 3;
            child.Array = 7;
            if (child.Array !== 7 || !delete child.Array || child.Array !== g.Array) throw 4;
            if (!other.Reflect.deleteProperty(g, 'Array') || 'Array' in child) throw 5;
            if (typeof Array !== 'function' || typeof other.Array !== 'function') throw 6;
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn global_reflection_uses_the_target_realm() {
        let script = r#"
            var exposed = 42;
            let hidden = 9;
            let g = $262.createRealm().global;
            let other = $262.createRealm().global;
            let d = Object.getOwnPropertyDescriptor(g, 'Date');
            if (d.value !== g.Date || !(d instanceof Object) || d.value === Date) throw 1;
            if (!Object.hasOwn(g, 'Math') || Reflect.get(g, 'Math') !== g.Math) throw 2;
            if (!Reflect.has(g, 'Date') || !Reflect.ownKeys(g).includes('Math')) throw 3;
            if (Object.getOwnPropertyNames(g).includes('exposed')) throw 4;
            if (g.Reflect.get(this, 'exposed') !== 42 || g.Object.hasOwn(this, 'hidden')) throw 5;
            if (!other.Reflect.deleteProperty(g, 'Date') || Reflect.has(g, 'Date')) throw 6;
            if (typeof Date !== 'function' || typeof other.Date !== 'function') throw 7;
            Object.freeze(g);
            if (Reflect.set(g, 'Math', 0) || !Object.isFrozen(g) || Object.isFrozen(this)) throw 8;
            if (g.Object.getOwnPropertyDescriptor(g, 'Math').writable) throw 9;
            g.Object.freeze(this);
            if (!Object.isFrozen(this) || Object.isFrozen(other)) throw 10;
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn borrowed_binary_getters_throw_in_the_getter_realm() {
        let script = r#"
            let foreign = $262.createRealm().global;
            for (let C of [foreign.Uint8Array, foreign.DataView, foreign.ArrayBuffer]) {
                let receiver = Object.create(C.prototype);
                let caught = false;
                try { receiver.byteLength; }
                catch (error) {
                    caught = error instanceof foreign.TypeError && !(error instanceof TypeError);
                }
                if (!caught) throw 1;
            }
        "#;
        assert_eq!(execute(0, script, &[]).0, "normal");
    }

    #[test]
    fn helper_execution_is_required_and_isolated() {
        assert_eq!(
            execute(
                0,
                "if($262.global!==this||$262.createRealm().global===this)throw 1",
                &[]
            )
            .0,
            "normal"
        );
        assert_eq!(execute(0, "let $262=42;$262", &[]).0, "normal");
        let functions = ["let start=40; function test(){return start+2}".to_owned()];
        assert_eq!(execute(0, "if(test()!==42)throw 0", &functions).0, "normal");
        assert_eq!(execute(0, "test()", &[]).0, "runtime-ReferenceError");
        assert_eq!(
            execute(0, "throw new TypeError()", &["null.x".to_owned()]),
            ("harness-error", 0)
        );
        assert_eq!(
            execute(0, "throw 1", &["Object.entries({})".to_owned()]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 1", &["Function('return 1')".to_owned()]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 1", &["eval('1')".to_owned()]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(
                0,
                "throw 1",
                &["function local(){return eval('var n=1;n')}local()".to_owned()]
            )
            .0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "f()", &["function f(){throw 1}".to_owned()]).0,
            "runtime-Thrown"
        );
    }

    #[test]
    fn thrown_guest_objects_need_the_actual_helper_prototype() {
        let helper = ["function Test262Error(){}".to_owned()];
        assert_eq!(
            execute(0, "throw new Test262Error()", &helper).0,
            "runtime-Test262Error"
        );
        assert_eq!(
            execute(
                0,
                "throw {name:'Test262Error',constructor:Test262Error}",
                &helper
            )
            .0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw {get constructor(){throw 0}}", &helper).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 'Test262Error'", &helper).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(
                0,
                "1",
                &["function Test262Error(){}throw new Test262Error()".into()]
            )
            .0,
            "harness-error"
        );
    }
    #[test]
    fn extra_work_requires_an_explicit_diagnostic_profile() {
        let src = format!(
            "let r=/[{}]/;for(let i=0;i<16000;i++)r.test('a');",
            r"\u0061".repeat(683)
        );
        assert_eq!(execute(RAW, &src, &[]).0, "limit-work");
        for profile in [
            Profile::Growth,
            Profile::WorkOnly,
            Profile::LookupOnly,
            Profile::FuelWork,
            Profile::FuelLookup,
            Profile::GrowthWork,
            Profile::GrowthLookup,
            Profile::Growth,
        ] {
            let mut stats = Measurement {
                profile,
                ..Measurement::default()
            };
            let result = execute_with(RAW, &src, &[], &[], Some(&mut stats));
            assert_eq!(
                result.0,
                if profile != Profile::Growth {
                    "normal"
                } else {
                    "limit-work"
                }
            );
        }
    }
    #[test]
    fn work_diagnostics_isolate_scheduling_and_source_limits() {
        let long = format!("{}42", " ".repeat(UNIT_BYTES));
        for profile in [
            Profile::WorkOnly,
            Profile::LookupOnly,
            Profile::FuelWork,
            Profile::FuelLookup,
        ] {
            let mut stats = Measurement {
                profile,
                ..Measurement::default()
            };
            assert_eq!(
                execute_with(RAW, &long, &[], &[], Some(&mut stats)).0,
                "limit-syntax"
            );
            let mut run = Measurement {
                profile,
                ..Measurement::default()
            };
            let result = execute_with(
                RAW,
                "for(let i=0;i<1200000;i++){};42",
                &[],
                &[],
                Some(&mut run),
            );
            if matches!(profile, Profile::WorkOnly | Profile::LookupOnly) {
                assert_eq!(result.0, "limit-fuel");
                assert_eq!(run.used, SLICE);
                assert_eq!(run.pauses, 0);
            } else {
                assert_eq!(result.0, "normal");
                assert!(run.pauses > 0);
            }
        }
    }

    #[test]
    fn module_replay_keeps_source_and_function_budgets_independent() {
        let padding = "x".repeat(66000);
        let script = "import { f } from 'dep'; if(f()!==42) throw 1";
        for (body, expected) in [
            (
                format!("/*{padding}*/export function f(){{return 42}}"),
                "normal",
            ),
            (
                format!("export function f(){{/*{padding}*/return 42}}"),
                "limit-compile",
            ),
        ] {
            let files = [
                ("entry".to_owned(), script.to_owned()),
                ("dep".to_owned(), body),
            ];
            let run = |profile| {
                let mut stats = Measurement {
                    profile,
                    ..Measurement::default()
                };
                execute_with(MODULE, script, &[], &files, Some(&mut stats)).0
            };
            assert_eq!(execute_with(MODULE, script, &[], &files, None).0, expected);
            assert_eq!(run(Profile::Growth), "limit-syntax");
            assert_eq!(run(Profile::SourceOnly), expected);
            assert_eq!(run(Profile::SourceFunctions), "normal");
        }
    }

    #[test]
    fn helper_preflight_revalidates_text_and_limits_and_runs_every_packet() {
        let mut cache = Preflight::default();
        let mut run = |helper: &str, profile| {
            let parts = vec![helper.to_owned()];
            let mut stats = Measurement {
                profile,
                ..Measurement::default()
            };
            let result = execute_configured::<String>(
                0,
                "if (x !== 42) throw 1",
                &parts,
                &[],
                Some(&mut stats),
                |_| Ok(()),
                &mut cache,
            );
            cache.finish(parts);
            (result.0, cache.previous.len())
        };
        for _ in 0..2 {
            assert_eq!(run("var x=42", Profile::Resume), ("normal", 1));
        }
        for _ in 0..2 {
            assert_eq!(run("var x=; ", Profile::Resume), ("unsupported-harness", 0));
        }
        let large = format!("{}var x=42", " ".repeat(64 << 10));
        assert_eq!(run(&large, Profile::StandardSource), ("normal", 1));
        assert_eq!(run(&large, Profile::Resume), ("normal", 1));
    }

    #[test]
    fn helper_preflight_keeps_only_accepted_bounded_buffers() {
        let mut cache = Preflight::default();
        cache.begin(ModuleLimits::embedded());
        cache.accepted = 2;
        let parts = vec![
            "var x".to_owned(),
            String::with_capacity(256 << 10),
            "bad".to_owned(),
        ];
        let ptr = parts[0].as_ptr();
        cache.finish(parts);
        assert_eq!(cache.previous, ["var x"]);
        assert_eq!(ptr, cache.previous[0].as_ptr());
        cache.finish(vec!["early return".to_owned()]);
        assert!(cache.previous.is_empty());
    }

    #[test]
    fn helper_preflight_observes_the_selected_source_profile() {
        let run = |script: String, profile| {
            let mut stats = Measurement {
                profile,
                ..Measurement::default()
            };
            execute_with(0, "f()", &[script], &[], Some(&mut stats)).0
        };
        let padding = " ".repeat(64 << 10);
        let script = format!("{padding}function f(){{}}");
        assert_eq!(execute(0, "f()", std::slice::from_ref(&script)).0, "normal");
        assert_eq!(run(script, Profile::SourceOnly), "normal");
        let large = format!("function f(){{/*{}*/return 42}}", "x".repeat(300000));
        assert_eq!(run(large.clone(), Profile::SourceFunctions), "limit-helper");
        assert_eq!(run(large.clone(), Profile::StandardSourceResume), "normal");
        assert_eq!(run(large, Profile::StandardSource), "normal");
        assert_eq!(Profile::StandardSource.max_resumes(), 0);
        let long = format!("function f(){{{padding}}}");
        assert_eq!(run(long.clone(), Profile::SourceOnly), "limit-helper");
        assert_eq!(run(long, Profile::SourceFunctions), "normal");
        assert_eq!(
            run(" ".repeat((256 << 10) + 1), Profile::SourceFunctions),
            "limit-helper"
        );
    }

    #[test]
    fn helper_source_is_bounded_independently_of_guest_input() {
        let padding = " ".repeat(64 << 10);
        let helper = format!("{padding}function f(){{return 42}}");
        for profile in [Profile::HelperSource, Profile::HelperSourceResume] {
            let run = |source: &str, scripts: &[String]| {
                let mut stats = Measurement {
                    profile,
                    ..Measurement::default()
                };
                execute_with(0, source, scripts, &[], Some(&mut stats)).0
            };
            let helpers = std::slice::from_ref(&helper);
            assert_eq!(run("if(f()!==42)throw 1", helpers), "normal");
            assert_eq!(run(&helper, helpers), "limit-syntax");
            assert_eq!(run("42", &[" ".repeat((128 << 10) + 1)]), "limit-helper");
            assert_eq!(
                run("42", &[format!("function f(){{{padding}}}")]),
                "limit-helper"
            );
            assert_eq!(run("42", &vec![" ".repeat(128 << 10); 8]), "limit-link");
        }
        assert_eq!(Profile::HelperSource.max_resumes(), 0);
        assert_eq!(Profile::HelperSourceResume.max_resumes(), 7);
    }

    #[test]
    fn source_only_preserves_the_function_text_limit() {
        for (head, tail) in [("function f(){", "}"), ("class C {", "}")] {
            let mut src = format!(
                "{head}{}{tail}",
                " ".repeat((64 << 10) - head.len() - tail.len())
            );
            src.push_str(";42");
            let run = |src: &str, profile| {
                let mut stats = Measurement {
                    profile,
                    ..Measurement::default()
                };
                execute_with(RAW, src, &[], &[], Some(&mut stats)).0
            };
            assert_eq!(execute(RAW, &src, &[]).0, "normal");
            assert_eq!(run(&src, Profile::SourceOnly), "normal");
            src.insert(head.len(), ' ');
            assert_eq!(run(&src, Profile::SourceOnly), "limit-compile");
            assert_eq!(run(&src, Profile::SourceFunctions), "normal");
            assert_eq!(run(&src, Profile::Growth), "normal");
            assert_eq!(Profile::SourceFunctions.max_resumes(), 0);
        }
    }

    #[test]
    fn extended_diagnostics_keep_default_limits_and_coordinates() {
        let src = format!("{}throw 1", " ".repeat(70_000));
        let primary = execute(RAW, &src, &[]);
        let mut fixed = Measurement {
            profile: Profile::FuelOnly,
            ..Measurement::default()
        };
        assert_eq!(execute_with(RAW, &src, &[], &[], Some(&mut fixed)), primary);
        let mut source = Measurement {
            profile: Profile::SourceOnly,
            ..Measurement::default()
        };
        let result = execute_with(RAW, &src, &[], &[], Some(&mut source));
        assert!(result.0.starts_with("runtime-"), "{result:?}");
        assert_eq!(result, primary);
        assert_eq!(source.pauses, 0);
        let mut single = Measurement {
            profile: Profile::SourceOnly,
            ..Measurement::default()
        };
        let loop_src = "for(;;){}";
        assert_eq!(
            execute_with(RAW, loop_src, &[], &[], Some(&mut single)),
            execute(RAW, loop_src, &[])
        );
        assert_eq!(single.pauses, 0);
        assert_eq!(single.used, SLICE);
        let mut stats = Measurement {
            profile: Profile::Growth,
            ..Measurement::default()
        };
        let result = execute_with(RAW, &src, &[], &[], Some(&mut stats));
        assert!(result.0.starts_with("runtime-"), "{result:?}");
        assert!(stats.used > 0);
        let too_large = " ".repeat((256 << 10) + 1);
        assert_eq!(
            execute_with(RAW, &too_large, &[], &[], Some(&mut stats)).0,
            "limit-syntax"
        );
    }
    #[test]
    fn charge_new_slices_only_for_a_replay() {
        // Keep this synthetic slicing test beyond one budget even with
        // direct input registers. The suite and its budget are unchanged.
        let source = "'use strict';function f(n){if(!n)return 42;return f(n-1)}f(300000)";
        let primary = execute(RAW, source, &[]);
        assert_eq!(primary.0, "limit-fuel");
        let mut stats = Measurement::default();
        let again = execute_with(RAW, source, &[], &[], Some(&mut stats));
        assert_eq!(again.0, "normal");
        assert_eq!(stats.first_pc, primary.1);
        assert_eq!(stats.max_sampled_depth, 1);
        assert!(stats.used > SLICE && stats.used <= SLICE * 8);
    }
    #[test]
    fn fuel_only_continues_beyond_short_replay_without_restarting() {
        let source = "let n=0;while(n<2000000)n++;if(n!==2000000)throw 1";
        let mut short = Measurement::default();
        let mut long = Measurement {
            profile: Profile::FuelOnly,
            ..Measurement::default()
        };
        assert_eq!(
            execute_with(RAW, source, &[], &[], Some(&mut short)).0,
            "limit-fuel"
        );
        assert_eq!(short.pauses, 7);
        assert_eq!(
            execute_with(RAW, source, &[], &[], Some(&mut long)).0,
            "normal"
        );
        assert_eq!(short.first_pc, long.first_pc);
        assert!((8..=63).contains(&long.pauses));
        assert!(long.peak <= 8 << 20);
    }

    #[test]
    fn depth_overflow_is_catchable_and_unwinds() {
        for body in [
            "function f(){f()}",
            "function f(){f.call(null)}",
            "function* g(){yield* g()} function f(){g().next()}",
        ] {
            let source = format!(
                "{body};try{{f();throw 1}}catch(e){{if(!(e instanceof RangeError))throw e}}; (function(){{return 42}})()"
            );
            assert_eq!(execute(RAW, &source, &[]).0, "normal", "{body}");
        }
    }

    #[test]
    fn storage_faults_are_never_budget_outcomes() {
        assert_eq!(storage(StorageError::InvalidHandle), "storage-error");
        assert_eq!(storage(StorageError::Kind), "storage-error");
        assert_eq!(storage(StorageError::Work), "limit-work");
    }

    #[test]
    fn primary_source_limits_include_room_for_helpers() {
        let mut guest = format!("{}42", " ".repeat(UNIT_BYTES - 2));
        let helper = " ".repeat(1 << 20);
        assert_eq!(
            execute(0, &guest, std::slice::from_ref(&helper)).0,
            "normal"
        );
        assert_eq!(execute(0, &guest, &[helper, " ".into()]).0, "limit-link");
        assert_eq!(execute(0, "42", &[guest.clone()]).0, "normal");
        guest.push(' ');
        assert_eq!(execute(RAW, &guest, &[]).0, "limit-syntax");
        assert_eq!(execute(0, "42", &[guest]).0, "limit-helper");
    }
    #[test]
    fn static_graph_is_bounded_and_packet_local() {
        fn field(buf: &mut Vec<u8>, s: &str) {
            buf.extend((s.len() as u32).to_le_bytes());
            buf.extend(s.as_bytes());
        }
        let mut frame = vec![MODULE | GRAPH, 0, 0, 0, 0];
        field(&mut frame, "import {x} from './lib';if(x!==42)throw 1;");
        let prefix = frame.clone();
        frame.extend(1u32.to_le_bytes());
        field(&mut frame, "./main");
        let table = frame.clone();
        field(&mut frame, "./lib");
        field(&mut frame, "export const x=42");
        frame.extend(prefix);
        frame.extend(0u32.to_le_bytes());
        field(&mut frame, "./main");
        let mut output = Vec::new();
        serve(frame.as_slice(), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("normal ") && text.ends_with("unsupported-module 0\n"));
        for key in ["./main", "../lib", "./dir/lib", "./"] {
            let mut invalid = table.clone();
            field(&mut invalid, key);
            field(&mut invalid, "");
            assert_eq!(
                serve(invalid.as_slice(), io::sink()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn paired_fuel_verifies_even_an_unpaused_clock_read() {
        // A retry can finish inside one slice. It must still consume the
        // recorded clock inputs when the independent task checks that result.
        let mut packet = vec![RAW];
        let script = b"Date.now()";
        packet.extend(0u32.to_le_bytes());
        packet.extend((script.len() as u32).to_le_bytes());
        packet.extend(script);
        let error = drive_configured(
            packet.as_slice(),
            io::sink(),
            None,
            |task| {
                if !clock::complete() {
                    task.set_wall_clock(Some(|| 0));
                }
                Ok(())
            },
            true,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        clock::reset();
    }

    #[test]
    fn paired_fuel_replays_the_first_slice_and_resets_between_packets() {
        let mut input = vec![];
        for script in [
            "var start = Date.now(); for (var i = 0; i < 150000; ++i) {} Date.now();",
            "Date.now();",
        ] {
            input.push(RAW);
            input.extend(0u32.to_le_bytes());
            input.extend((script.len() as u32).to_le_bytes());
            input.extend(script.as_bytes());
        }
        let mut output = vec![];
        drive_configured(input.as_slice(), &mut output, None, |_| Ok(()), true).unwrap();
        let reply = core::str::from_utf8(&output).unwrap();
        let rows: Vec<Vec<_>> = reply
            .lines()
            .map(|line| line.split_ascii_whitespace().collect())
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][0], "limit-fuel");
        assert_eq!(rows[1][0], "normal");
        assert_eq!(rows[0][1], rows[1][2]);
        assert_ne!(rows[1][3], "0");
        assert_eq!(rows[2][0], "normal");
        assert_eq!(&rows[0][2..], &["1", "0"]);
        assert_eq!(&rows[2][2..], &["1", "0"]);
        assert!(clock::complete());
    }

    #[test]
    fn diagnostics_are_distinct_from_primary_and_resume_packets() {
        let mut packet = vec![RAW];
        packet.extend(0u32.to_le_bytes());
        packet.extend(2u32.to_le_bytes());
        packet.extend(b"42");
        for (profile, count) in [
            (None, 2),
            (Some(Profile::Resume), 6),
            (Some(Profile::FuelOnly), 8),
            (Some(Profile::LongFuel), 8),
            (Some(Profile::SourceOnly), 8),
            (Some(Profile::SourceFunctions), 8),
            (Some(Profile::WorkOnly), 8),
            (Some(Profile::LookupOnly), 8),
            (Some(Profile::FuelWork), 8),
            (Some(Profile::FuelLookup), 8),
            (Some(Profile::Growth), 8),
            (Some(Profile::Entries), 8),
        ] {
            let mut output = vec![];
            drive(packet.as_slice(), &mut output, profile).unwrap();
            let reply = core::str::from_utf8(&output).unwrap();
            assert!(reply.starts_with("normal "));
            assert_eq!(reply.split_ascii_whitespace().count(), count);
        }
    }
    #[test]
    fn frames_preserve_lines_and_fail_closed() {
        let mut stream = vec![];
        for source in ["#!\r1", "//foo\n#!", "2"] {
            stream.push(RAW);
            stream.extend(0u32.to_le_bytes());
            stream.extend((source.len() as u32).to_le_bytes());
            stream.extend(source.as_bytes());
        }
        let mut output = vec![];
        serve(stream.as_slice(), &mut output).unwrap();
        // Both raw Scripts now enter the shared-name table before user code.
        assert_eq!(output, b"normal 3\nparse-SyntaxError 6\nnormal 3\n");
        stream.pop();
        assert_eq!(
            serve(stream.as_slice(), io::sink()).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let mut oversized = vec![RAW, 0, 0, 0, 0];
        oversized.extend(u32::MAX.to_le_bytes());
        assert_eq!(
            serve(oversized.as_slice(), io::sink()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
