//! Ordinary register execution. Only verified programs enter the interpreter.
#![no_std]
extern crate alloc;
mod calls;
mod code;
use code::Code;
mod enumeration;
mod initialization;
mod integer;
#[cfg(feature = "jit")]
pub mod jit;
#[cfg(feature = "host-memory")]
pub mod memory;
mod names;
mod objects;
mod operations;
mod property;
mod runs;
mod scalar;
#[doc(hidden)]
pub use scalar::try_execute_scalar;
pub mod services;
pub use integer::format_integer;
mod template;
mod text;
mod window;
use ruvex_bytecode::{Op, Program};
use ruvex_heap::{Handle, Heap, HeapStats, StorageError};
use ruvex_value::{Value, View};
use text::{joined, numeric, view};
use window::{Key, Slot, Window};

#[inline]
fn html_dda(heap: &Heap, h: Handle) -> bool {
    #[cfg(feature = "host-memory")]
    {
        matches!(heap.native(h), Ok(Some(code)) if code.get() == memory::MemoryOperation::HtmlDda as u16)
    }
    #[cfg(not(feature = "host-memory"))]
    {
        let _ = (heap, h);
        false
    }
}

#[inline]
fn truthy(v: Slot, program: &Code<'_>, heap: &Heap) -> bool {
    match v {
        Value::Object(h) => !html_dda(heap, h),
        Value::Boolean(b) => b,
        _ => view(&v, program, heap).truthy(),
    }
}

pub use ruvex_bytecode::Exception;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    PrimitivePrototype,
    ObjectPrototype,
    ObjectCoercion,
    ObjectTransfer,
    HostBinding,
    PendingModule,
    Temporal,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unsupported(Feature),
    Storage(StorageError),
    Thrown(Exception),
    Uncaught,
}
impl From<StorageError> for Failure {
    fn from(e: StorageError) -> Self {
        if e == StorageError::UninitializedBinding {
            return Self::Thrown(Exception::ReferenceError);
        }
        Self::Storage(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress<'a> {
    Paused,
    Unsupported(Feature),
    Done(View<'a>),
    /// A managed result remains rooted by this task. No raw identity escapes.
    Object,
    Failed(StorageError),
    Thrown(Exception),
    Raised(View<'a>),
    RaisedObject,
}

#[cfg(all(feature = "intl", feature = "host-memory"))]
type InstallIntl = fn(&mut ruvex_heap::Heap, ruvex_heap::Handle) -> Result<(), StorageError>;

pub struct Task<'p> {
    program: Code<'p>,
    frame: Window,
    calls: calls::Calls,
    library: Option<&'static services::Library>,
    strings: Heap,
    #[cfg(feature = "jit")]
    jit: Option<alloc::boxed::Box<jit::State>>,
    // Only offsets, never guest objects. Entries survive GC and suspension
    // because every hit checks the spelling and current descriptor.
    hints: objects::FieldHints,
    recycle: bool,
    previous: Option<ruvex_heap::Handle>,
    reused: u64,
    pc: usize,
    script: u16,
    script_strict: Option<bool>,
    wall_clock: Option<fn() -> i64>,
    imports: Option<&'p [DataModule<'p>]>,
    #[cfg(feature = "temporal-provider")]
    temporal_provider: Option<&'p dyn TemporalProvider>,
    #[cfg(feature = "intl")]
    locale_provider: Option<&'p dyn LocaleProvider>,
    #[cfg(all(feature = "intl", feature = "host-memory"))]
    install_intl: Option<InstallIntl>,
    resources: &'p [ResourceModule<'p>],
    unavailable_globals: &'p [&'p str],
    #[cfg(feature = "host-memory")]
    memory: Option<&'p memory::MemoryNamespace<'p>>,
    #[cfg(feature = "host-memory")]
    sink: Option<&'p memory::TextSink<'p>>,
    #[cfg(all(
        feature = "host-memory",
        target_has_atomic = "64",
        target_has_atomic = "ptr"
    ))]
    agent: Option<&'p dyn memory::AgentHost>,
    #[cfg(all(
        feature = "host-memory",
        target_has_atomic = "64",
        target_has_atomic = "ptr"
    ))]
    shared_proto: Option<memory::SharedPrototype>,

    wait_for_timers: bool,
    waiting_ms: Option<f64>,
    terminal_collected: bool,
    reentered: bool,
    result: Option<Result<Slot, Failure>>,
    unwinding: Option<Failure>,
    literal_state: services::LiteralState,
    integer_work: u64,
    native_steps: u16,
    next_service: Option<core::num::NonZeroU16>,
}
impl<'p> Task<'p> {
    /// Supply UTC milliseconds since the Unix epoch. No ambient clock is read.
    pub fn set_wall_clock(&mut self, source: Option<fn() -> i64>) {
        self.wall_clock = source
    }

    pub const DEFAULT_HEAP_LIMIT: usize = 8 << 20;

    pub fn start(program: &'p Program, frame_limit: usize) -> Result<Self, StorageError> {
        Self::with_limits(program, frame_limit, Self::DEFAULT_HEAP_LIMIT)
    }
    pub fn with_limits(
        program: &'p Program,
        frame_limit: usize,
        text_limit: usize,
    ) -> Result<Self, StorageError> {
        Self::configured(program, frame_limit, text_limit, None)
    }

    /// Choose the service table before allocating the first register window.
    /// The task and its heap are initialized once even for library-backed runs.
    #[inline]
    pub fn configured(
        program: &'p Program,
        frame_limit: usize,
        text_limit: usize,
        library: Option<&'static services::Library>,
    ) -> Result<Self, StorageError> {
        let entry = program.entry();
        let frame = Window::allocate(entry.slots.into(), frame_limit)?;
        let mut strings = Heap::new(text_limit);
        // Give large tasks headroom before entering allocation-heavy callbacks.
        if text_limit >= 1 << 20 {
            strings.set_collection_growth(core::num::NonZeroUsize::new(text_limit / 4));
        }
        let calls = calls::Calls::new(entry.cells, &mut strings, frame_limit)?;
        Ok(Self {
            program: Code::new(program),
            frame,
            strings,
            #[cfg(feature = "jit")]
            jit: None,
            hints: objects::FieldHints::EMPTY,
            calls,
            library,
            recycle: true,
            previous: None,
            reused: 0,
            pc: 0,
            script: 0,
            script_strict: None,
            wall_clock: None,
            imports: Some(&[]),
            #[cfg(feature = "temporal-provider")]
            temporal_provider: None,
            #[cfg(feature = "intl")]
            locale_provider: None,
            #[cfg(all(feature = "intl", feature = "host-memory"))]
            install_intl: None,
            resources: &[],
            unavailable_globals: &[],
            #[cfg(feature = "host-memory")]
            memory: None,
            #[cfg(feature = "host-memory")]
            sink: None,
            #[cfg(all(
                feature = "host-memory",
                target_has_atomic = "64",
                target_has_atomic = "ptr"
            ))]
            agent: None,
            #[cfg(all(
                feature = "host-memory",
                target_has_atomic = "64",
                target_has_atomic = "ptr"
            ))]
            shared_proto: None,

            wait_for_timers: false,
            waiting_ms: None,
            terminal_collected: false,
            reentered: false,
            result: None,
            unwinding: None,
            literal_state: Default::default(),
            integer_work: ruvex_integer::DEFAULT_WORK,
            native_steps: 0,
            next_service: None,
        })
    }
    pub fn set_integer_work(&mut self, work: u64) {
        self.integer_work = work;
    }
    pub fn restrict_dynamic_code(&mut self, bytes: usize) {
        self.program.remaining = self.program.remaining.min(bytes);
    }
    pub fn remaining_dynamic_code(&self) -> usize {
        self.program.remaining
    }
    pub fn remaining_integer_work(&self) -> u64 {
        self.integer_work
    }
    /// Configure an immutable task-local import map before starting execution.
    /// None disables host resolution. Linked source modules remain available.
    pub fn configure_imports(
        &mut self,
        imports: Option<&'p [DataModule<'p>]>,
    ) -> Result<(), StorageError> {
        if self.reentered || self.pc != 0 || self.strings.realm().is_some() {
            return Err(StorageError::Kind);
        }
        if let Some(entries) = imports {
            if entries.len() > 256 {
                return Err(StorageError::Limit);
            }
            for (i, m) in entries.iter().enumerate() {
                if m.specifier.len() > 256 || m.exports.len() > 64 {
                    return Err(StorageError::Limit);
                }
                if entries[..i].iter().any(|n| n.specifier == m.specifier) {
                    return Err(StorageError::Kind);
                }
                for (j, (name, value)) in m.exports.iter().enumerate() {
                    if name.len() > 256 || matches!(value,ExportValue::Text(s) if s.len()>4096) {
                        return Err(StorageError::Limit);
                    }
                    if m.exports[..j].iter().any(|(n, _)| n == name) {
                        return Err(StorageError::Kind);
                    }
                }
            }
        }
        self.imports = imports;
        Ok(())
    }
    #[cfg(feature = "temporal-provider")]
    pub fn configure_temporal(
        &mut self,
        provider: &'p dyn TemporalProvider,
    ) -> Result<(), StorageError> {
        if self.reentered
            || self.pc != 0
            || self.temporal_provider.is_some()
            || self.calls.names.is_some()
        {
            return Err(StorageError::Kind);
        }
        self.temporal_provider = Some(provider);
        Ok(())
    }
    #[cfg(feature = "intl")]
    pub fn configure_locales(
        &mut self,
        provider: &'p dyn LocaleProvider,
        install: fn(&mut ruvex_heap::Heap, ruvex_heap::Handle) -> Result<(), StorageError>,
    ) -> Result<(), StorageError> {
        if self.reentered
            || self.pc != 0
            || self.locale_provider.is_some()
            || self.calls.names.is_some()
        {
            return Err(StorageError::Kind);
        }
        let global = match self.calls.global {
            Some(h) => h,
            None => self.strings.global_object()?,
        };
        install(&mut self.strings, global)?;
        self.calls.global = Some(global);
        self.locale_provider = Some(provider);
        #[cfg(feature = "host-memory")]
        {
            self.install_intl = Some(install);
        }
        Ok(())
    }

    /// Grant access to named text and binary resources without granting file I/O.
    pub fn configure_resources(
        &mut self,
        entries: &'p [ResourceModule<'p>],
    ) -> Result<(), StorageError> {
        if self.reentered || self.pc != 0 || self.strings.realm().is_some() {
            return Err(StorageError::Kind);
        }
        if entries.len() > 256 {
            return Err(StorageError::Limit);
        }
        let mut remaining = 1usize << 20;
        for (i, entry) in entries.iter().enumerate() {
            if entry.specifier.len() > 1024 || entry.bytes.len() > 256 << 10 {
                return Err(StorageError::Limit);
            }
            remaining = remaining
                .checked_sub(entry.bytes.len())
                .ok_or(StorageError::Limit)?;
            if entries[..i].iter().any(|m| m.specifier == entry.specifier) {
                return Err(StorageError::Kind);
            }
        }
        self.resources = entries;
        Ok(())
    }
    /// Reserve unavailable host globals for linked Scripts. Referencing one
    /// reports a missing capability instead of a catchable ReferenceError.
    /// This grants no access to host functions or data.
    pub fn reserve_script_globals(&mut self, names: &'p [&'p str]) {
        self.unavailable_globals = names;
    }
    /// Index of the last entered Script, including while inside its callees.
    pub fn script_index(&self) -> u16 {
        self.script
    }
    pub fn position(&self) -> usize {
        self.pc
    }
    pub fn frame_bytes(&self) -> usize {
        self.frame.payload_bytes() + self.calls.bytes()
    }
    pub fn call_depth(&self) -> usize {
        self.calls.depth()
    }
    pub fn dynamic_text_bytes(&self) -> usize {
        self.strings.used()
    }
    /// Additional allocation interval between proactive collections. None
    /// disables the entry trigger. Hard-limit retracing remains enabled.
    pub fn set_collection_interval(&mut self, interval: Option<core::num::NonZeroU32>) {
        self.strings.set_collection_interval(interval);
    }
    /// Schedule a collection at a safe point after net heap growth in bytes.
    /// Tasks with at least 1 MiB of heap budget default to one quarter
    /// of that budget. Smaller tasks start with this trigger disabled.
    /// Passing None disables it independently of the entry-count trigger.
    pub fn set_collection_growth(&mut self, bytes: Option<core::num::NonZeroUsize>) {
        self.strings.set_collection_growth(bytes);
    }
    /// Recycle overwritten flat buffers and share immutable text prefixes.
    /// Already shared strings remain readable after switching this off.
    /// Disable to run against tracing alone with identical register code.
    pub fn set_text_reuse(&mut self, enabled: bool) {
        self.recycle = enabled;
        self.previous = None;
    }
    pub fn reused_text_buffers(&self) -> u64 {
        self.reused
    }
    /// When enabled, a finite asynchronous wait keeps the task alive at
    /// the outer return checkpoint until the host advances its clock.
    pub fn set_wait_for_timers(&mut self, enabled: bool) {
        self.wait_for_timers = enabled;
        if !enabled {
            self.waiting_ms = None;
        }
    }
    /// A paused task with a deadline needs clock input rather than more fuel.
    /// Infinity indicates that only a peer notification can wake the task.
    pub fn waiting_ms(&self) -> Option<f64> {
        self.waiting_ms
    }
    /// Advance the host-controlled wait clock between interpreter slices.
    /// Resolved reactions run on subsequent execution of this task.
    pub fn advance_waits(&mut self, elapsed: core::time::Duration) -> Result<usize, StorageError> {
        if self.result.is_some() {
            return Ok(0);
        }
        let count = self.strings.advance_waits(elapsed)?;
        if self.waiting_ms.is_some() {
            self.waiting_ms = if count == 0 {
                self.strings.next_wait_ms()
            } else {
                None
            };
        }
        Ok(count)
    }
    pub fn pending_waits(&self) -> usize {
        self.strings.pending_waits()
    }
    /// Cache up to one cleared object per 32 KiB of heap limit, at most 256.
    /// Disabled by default. Passing zero releases all retained buffers.
    pub fn set_object_reuse(&mut self, slots: usize) -> Result<(), StorageError> {
        self.strings.set_object_reuse(slots)
    }

    /// Retained object buffers, separate from live heap charges.
    pub fn recycled_object_bytes(&self) -> usize {
        self.strings.recycled_object_bytes()
    }

    pub fn heap_stats(&self) -> HeapStats {
        self.strings.stats()
    }

    /// At a pause the stored PC is the next unpaid word. A terminal
    /// result is a separate root, even after the register file is dead.
    pub fn collect(&mut self) -> Result<HeapStats, StorageError> {
        // Terminal collection roots the result only, not the entry globals.
        self.terminal_collected |= self.result.is_some();
        match &self.result {
            Some(Ok(v)) => self.strings.collect(managed_root(v).as_slice()),
            Some(Err(Failure::Uncaught)) => self
                .strings
                .collect(self.calls.thrown.as_ref().and_then(managed_root).as_slice()),
            Some(Err(_)) => self.strings.collect(&[]),
            None => self.calls.collect(
                &self.program,
                self.pc,
                self.frame.slots(),
                &mut self.strings,
            ),
        }
    }

    /// Schedule the same verified entry again after normal completion.
    /// The realm, globals, host capabilities, accumulated statistics and
    /// remaining resource quotas persist. Use a new task for isolation.
    /// The caller supplies execution fuel through resume as usual.
    ///
    /// Call before terminal collection. A rejected restart leaves the
    /// previous result available. An entry with cells needs fresh storage
    /// so closures retained by the realm keep their original bindings.
    pub fn restart(&mut self) -> Result<(), StorageError> {
        if !matches!(self.result, Some(Ok(_))) || self.terminal_collected {
            return Err(StorageError::Kind);
        }
        let cells = self.program.functions().first().map_or(0, |f| f.cells);
        self.calls.restart(cells, &mut self.strings)?;
        self.frame.slots().fill(Value::Undefined);
        self.previous = None;
        self.pc = 0;
        self.script = 0;
        self.script_strict = None;
        self.native_steps = 0;
        self.next_service = None;
        self.result = None;
        self.reentered = true;
        Ok(())
    }

    /// Poll a host interruption request before each nonempty fuel slice.
    ///
    /// A true return from `interrupt` yields `Break(())` without throwing
    /// into guest code. Resume the same task to continue, or drop it to
    /// discard its state. Completed tasks, host waits and zero fuel return
    /// the usual progress without polling. Only consumed fuel is deducted.
    ///
    /// The interval bounds VM fuel between polls, not wall time. In-flight
    /// native operations, host callbacks and collection finish normally.
    /// The callback runs synchronously and is never retained by the task.
    pub fn resume_interruptible(
        &mut self,
        budget: &mut u64,
        interval: core::num::NonZeroU64,
        mut interrupt: impl FnMut() -> bool,
    ) -> core::ops::ControlFlow<(), Progress<'_>> {
        use core::ops::ControlFlow::{Break, Continue};
        while *budget != 0 && self.result.is_none() && self.waiting_ms.is_none() {
            if interrupt() {
                return Break(());
            }
            if *budget <= interval.get() {
                return Continue(self.resume(budget));
            }
            let mut slice = interval.get();
            let completed = self.run_slice(&mut slice);
            *budget -= interval.get() - slice;
            if completed {
                return Continue(self.terminal_progress());
            }
            if slice != 0 {
                return Continue(Progress::Paused);
            }
        }
        Continue(self.resume(budget))
    }

    #[inline]
    pub fn resume(&mut self, budget: &mut u64) -> Progress<'_> {
        if self.run_slice(budget) {
            self.terminal_progress()
        } else {
            Progress::Paused
        }
    }

    #[inline]
    fn run_slice(&mut self, budget: &mut u64) -> bool {
        if self.waiting_ms.is_some() {
            return false;
        }
        while self.result.is_none() {
            if let Some(failure) = self.unwinding {
                if !self.unwind_step(failure, budget) {
                    return false;
                }
                continue;
            }
            self.result = match self.dispatch(budget) {
                Ok(None) => return false,
                Ok(Some(v)) => Some(Ok(v)),
                Err(e @ (Failure::Thrown(_) | Failure::Uncaught)) => {
                    self.pc -= 1;
                    if !self.deliver_throw(e) {
                        self.abandon_operation();
                        self.unwinding = Some(e);
                    }
                    None
                }
                Err(e) => Some(Err(e)),
            };
        }
        if self.strings.pending_waits() != 0 {
            self.strings.cancel_waits();
        }
        true
    }

    #[inline]
    fn terminal_progress(&self) -> Progress<'_> {
        match self.result.as_ref().expect("terminal result") {
            Ok(Value::Object(_)) => Progress::Object,
            Ok(Value::Number(n)) => Progress::Done(Value::Number(*n)),
            Ok(Value::Boolean(b)) => Progress::Done(Value::Boolean(*b)),
            Ok(Value::Null) => Progress::Done(Value::Null),
            Ok(Value::Undefined) => Progress::Done(Value::Undefined),
            Ok(slot) => Progress::Done(view(slot, &self.program, &self.strings)),
            Err(Failure::Storage(e)) => Progress::Failed(*e),
            Err(Failure::Thrown(e)) => Progress::Thrown(*e),
            Err(Failure::Uncaught) => match self.calls.thrown.as_ref() {
                Some(Value::Object(h)) => self
                    .library
                    .and_then(|library| (library.classify)(&self.strings, *h))
                    .map_or(Progress::RaisedObject, Progress::Thrown),
                Some(v) => Progress::Raised(view(v, &self.program, &self.strings)),
                None => Progress::Failed(StorageError::Kind),
            },
            Err(Failure::Unsupported(f)) => Progress::Unsupported(*f),
        }
    }

    /// An unhandled throw completes without a debit. Each handler entry
    /// or caller unwind consumes exactly one unit and can pause beforehand.
    #[cold]
    fn unwind_step(&mut self, failure: Failure, budget: &mut u64) -> bool {
        let handler = self.program.handler(self.pc);
        if handler.is_none() && self.calls.depth() == 0 {
            self.unwinding = None;
            self.result = Some(Err(failure));
            return true;
        }
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        if let Some((landing, register)) = handler {
            // Storage failures, host limits and unsupported capabilities
            // must never turn into catchable JavaScript values.
            let value = match failure {
                Failure::Uncaught => self
                    .calls
                    .thrown
                    .take()
                    .ok_or(Failure::Storage(StorageError::Kind)),
                Failure::Thrown(kind) => self.materialize(kind),
                _ => unreachable!("guest completion"),
            };
            self.unwinding = None;
            match value {
                Ok(v) => {
                    self.frame.slots()[usize::from(register)] = v;
                    self.pc = landing;
                }
                Err(e) => self.result = Some(Err(e)),
            }
        } else {
            let failure = if let Failure::Thrown(kind) = failure
                && self.crosses_realm()
            {
                match self.materialize(kind) {
                    Ok(error) => {
                        self.calls.thrown = Some(error);
                        self.unwinding = Some(Failure::Uncaught);
                        Failure::Uncaught
                    }
                    Err(e) => {
                        self.result = Some(Err(e));
                        return true;
                    }
                }
            } else {
                failure
            };
            if let Err(e) = self.unwind_caller() {
                self.result = Some(Err(e));
                return true;
            }
            if self.deliver_throw(failure) {
                self.unwinding = None;
            } else {
                self.abandon_operation();
            }
        }
        true
    }

    fn materialize(&mut self, kind: Exception) -> Result<Slot, Failure> {
        let library = self
            .library
            .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
        let first = (library.error)(&mut self.strings, kind);
        let object = if matches!(first, Err(StorageError::Limit)) && self.strings.used() != 0 {
            self.calls.collect(
                &self.program,
                self.pc,
                self.frame.slots(),
                &mut self.strings,
            )?;
            (library.error)(&mut self.strings, kind)?
        } else {
            first?
        };
        Ok(Value::Object(object))
    }

    // A prefix guard is a bounded, read-only instruction. The immediate
    // was validated at load time and never indexes the register file.
    #[inline(never)]
    fn array_prefix(
        library: Option<&services::Library>,
        heap: &Heap,
        input: Slot,
        count: u8,
    ) -> Result<bool, StorageError> {
        let (Some(lib), Value::Object(h)) = (library, input) else {
            return Ok(false);
        };
        if heap
            .length(h)?
            .is_none_or(|len| len.value < u32::from(count))
            || !(lib.array_iteration)(heap, h)?
        {
            return Ok(false);
        }
        for i in 0..u32::from(count) {
            if heap.direct_index(h, i)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn dispatch(&mut self, budget: &mut u64) -> Result<Option<Slot>, Failure> {
        let mut rejected = usize::MAX;
        while *budget > 0 {
            let ins = self.program.at(self.pc).expect("verified instruction");
            let dst = usize::from(ins.a);
            let x = usize::from(ins.b);
            let y = usize::from(ins.c);
            *budget -= 1;
            self.pc += 1;
            use Op::*;
            match ins.op {
                Get if *budget >= 3
                    && matches!(self.frame.slots()[y], Value::String(Key::Literal(_)))
                    && self.numeric_update(ins).is_some() =>
                {
                    self.pc += 3;
                    *budget -= 3;
                    continue;
                }
                Call if self.scalar_call(ins, budget).is_some() => continue,
                Call | CallList => {
                    // Lend only already available steps to a native continuation.
                    // No unused allowance can survive a pause or exception.
                    let available = (*budget).min(u64::from(u16::MAX)) as u16;
                    self.native_steps = available;
                    let result = self.control(ins);
                    *budget -= u64::from(available - core::mem::take(&mut self.native_steps));
                    result?;
                    continue;
                }
                ModuleAwait | GeneratorStart | Yield | YieldResult | ResumeKind | CheckHeritage
                | Inherit | NewTarget | SuperBase | SuperCall | SuperList | BindThis | EvalCall
                | StrictEvalCall | EvalList | StrictEvalList | Construct | ConstructList
                | LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal | MissingGlobal
                | DeclareName | InitName | LoadName | DeleteName | ScopedLoad | ScopedStore
                | ScopedDelete | ScopedResolve | ScopedPut | ShadowsScope | CaptureLoose
                | ResolveLoose | MissingName | ProbeName | StoreName | PutLoose | StoreLoose
                | Rest | Closure | NamedClosure | GetterClosure | SetterClosure | Receiver
                | Arguments | TextModule | BytesModule | RegisterModule | BeginModule
                | PublishModule | NewNamespace | BindImport | BindExport | SealNamespace
                | MapArgument | FreshCells | NextCells | Enumerate | NextKey => {
                    self.control(ins)?;
                    continue;
                }
                LoadCell | StoreCell | InitCell => {
                    self.dispatch_cell(ins)?;
                    continue;
                }
                OpenVars => {
                    self.open_variables(ins.a == 1)?;
                    continue;
                }
                BeginScript => {
                    self.script = ins.bc();
                    self.script_strict = Some(ins.a != 0);
                    continue;
                }
                EvalScope | Guard => continue,
                Throw => {
                    self.calls.thrown = Some(self.frame.slots()[dst]);
                    return Err(Failure::Uncaught);
                }
                Return => {
                    let result = self.frame.slots()[dst];
                    if self.calls.depth() == 0 {
                        if self.strings.front_job().is_some() {
                            self.control(ins)?;
                            continue;
                        }
                        self.strings.clear_kept_objects();
                        if self.wait_for_timers
                            && let Some(delay) = self.strings.next_wait_ms()
                        {
                            self.waiting_ms = Some(delay);
                            self.pc -= 1;
                            return Ok(None);
                        }
                        return Ok(Some(result));
                    }
                    if self.calls.running_generator().is_some() {
                        self.control(ins)?;
                    } else {
                        self.leave(result)?;
                    }
                    continue;
                }
                Jump | IfFalse | IfTrue => {
                    if ins.op == Jump
                        || (ins.op == IfTrue)
                            == truthy(self.frame.slots()[dst], &self.program, &self.strings)
                    {
                        self.pc = (self.pc as i64 + i64::from(ins.displacement())) as usize;
                    }
                    continue;
                }
                Raise => {
                    return Err(Failure::Thrown(
                        ins.exception().expect("verified exception"),
                    ));
                }
                _ => {}
            }
            let slots = self.frame.slots();
            if let Some(mut output) = scalar::evaluate(ins, slots, &self.program, &self.strings) {
                let mut target = ins.a;
                loop {
                    let index = usize::from(target);
                    if let Value::String(Key::Dynamic(old)) = slots[index]
                        && self.recycle
                        && self.calls.depth() == 0
                    {
                        self.previous = Some(old);
                    }
                    slots[index] = output;
                    // Commit each pure result exactly once. Stop before a
                    // non-scalar word and keep comparisons for branch fusion.
                    if *budget == 0 || !matches!(output, Value::Number(_)) {
                        break;
                    }
                    let next = self.program.at(self.pc).expect("verified instruction");
                    let Some(value) = scalar::evaluate(next, slots, &self.program, &self.strings)
                    else {
                        break;
                    };
                    target = next.a;
                    output = value;
                    *budget -= 1;
                    self.pc += 1;
                }
                // Consume an adjacent test without another dispatch. The
                // comparison result remains observable at a fuel boundary.
                if let Value::Boolean(flag) = output
                    && *budget > 0
                    && let Some(branch) = self.program.at(self.pc)
                    && branch.a == target
                    && matches!(branch.op, IfTrue | IfFalse)
                {
                    *budget -= 1;
                    self.pc += 1;
                    if (branch.op == IfTrue) == flag {
                        let end = self.pc;
                        self.pc = (self.pc as i64 + i64::from(branch.displacement())) as usize;
                        let start = self.pc;
                        #[cfg(feature = "jit")]
                        if start < end && self.jit.is_some() && self.native_loop(end, budget) {
                            continue;
                        }
                        if end != rejected
                            && self.pc < end
                            && *budget >= 128
                            && end - start <= runs::REGION_LIMIT
                            && !self.run_block(end, branch, budget)
                            && !(end - self.pc <= 32 && self.run_indexed(end, branch, budget)?)
                            && (self.pc != start || !self.run_numeric_region(end, branch, budget))
                        {
                            rejected = end;
                        }
                    }
                }
                continue;
            }
            // Only a slow operation can be waiting for an accessor or
            // conversion. Its original input registers are still intact.
            if self.calls.in_callback() {
                self.control(ins)?;
                continue;
            }
            let direct = match ins.op {
                ArrayPrefix => Some(Value::Boolean(Self::array_prefix(
                    self.library,
                    &self.strings,
                    slots[x],
                    ins.c,
                )?)),
                RegExpLiteral | NewObject | NewArray | Define => self.initialize(ins)?,
                Set | StrictSet
                    if !self.strings.collection_due()
                        && objects::store_direct(
                            &mut self.strings,
                            &mut self.hints,
                            &self.program,
                            self.calls.global,
                            slots[dst],
                            slots[x],
                            slots[y],
                        )? =>
                {
                    // Set keeps its receiver register and has no result
                    // overwrite. No pending conversion can have this key.
                    // An adjacent in-place numeric step needs no callback
                    // or allocation. Leave it pending at a fuel or GC cut.
                    if *budget != 0
                        && let Some(step) = self.program.at(self.pc)
                        && matches!(step.op, Increment | Decrement)
                        && step.a == step.b
                        && let Value::Number(n) = slots[usize::from(step.a)]
                        && !self.strings.collection_due()
                    {
                        slots[usize::from(step.a)] =
                            Value::Number(if step.op == Increment { n + 1. } else { n - 1. });
                        *budget -= 1;
                        self.pc += 1;
                    }
                    continue;
                }
                GetIndex if !self.strings.collection_due() => match slots[x] {
                    Value::Object(h) if self.calls.global != Some(h) => {
                        self.strings.load_index(h, u32::from(ins.c))?
                    }
                    _ => None,
                },
                Get | GetLiteral if !self.strings.collection_due() => objects::read_direct(
                    &self.strings,
                    &mut self.hints,
                    &self.program,
                    self.calls.global,
                    slots[x],
                    if ins.op == GetLiteral {
                        Value::String(Key::Literal(self.program.literal(self.pc - 1, ins.c)))
                    } else {
                        slots[y]
                    },
                )?,
                _ => None,
            };
            if let Some(output) = direct {
                let slots = self.frame.slots();
                if self.recycle
                    && self.calls.depth() == 0
                    && let Value::String(Key::Dynamic(old)) = slots[dst]
                {
                    self.previous = Some(old);
                }
                slots[dst] = output;
                if ins.op == NewObject
                    && let Value::Object(h) = output
                    && *budget != 0
                    && self.program.at(self.pc).is_some_and(|d| d.op == Text)
                {
                    self.literal_fields(ins, h, budget)?;
                }
                continue;
            }
            self.operate(ins, budget)?;
        }
        Ok(None)
    }
}

fn managed_root(slot: &Slot) -> Option<Handle> {
    match slot {
        Value::Symbol(id) => Some(Handle::from(*id)),
        Value::Object(h)
        | Value::String(Key::Unit(h, _))
        | Value::String(Key::Dynamic(h))
        | Value::BigInt {
            words: Key::Dynamic(h),
            ..
        } => Some(*h),
        _ => None,
    }
}

fn collect_frame(
    program: &crate::Code<'_>,
    pc: usize,
    slots: &mut [Slot],
    heap: &mut Heap,
) -> Result<HeapStats, StorageError> {
    let mask = program.live_in(pc).expect("verified instruction boundary");
    for (i, slot) in slots.iter_mut().enumerate() {
        if !mask.contains(i) {
            *slot = Value::Undefined;
        }
    }
    // One root at most per verified 8-bit register. Keep the collector
    // independent of both the Value representation and the instruction set.
    let mut live = slots.iter().filter_map(managed_root);
    let Some(first) = live.next() else {
        return heap.collect(&[]);
    };
    let mut roots = [first; u8::MAX as usize + 1];
    let mut n = 1;
    for root in live {
        roots[n] = root;
        n += 1;
    }
    heap.collect(&roots[..n])
}

#[cfg(test)]
mod tests {
    use super::*;
    use Op::*;
    extern crate alloc;
    use alloc::vec;

    #[test]
    fn dynamic_closure_name_is_checked_before_publishing_an_object() {
        use ruvex_bytecode::Function;
        let f = Function {
            slots: 2,
            ..Function::default()
        };
        for op in [NamedClosure, GetterClosure, SetterClosure] {
            let p = Program::verify_unit(
                2,
                vec![
                    True.abc(0, 0, 0),
                    op.indexed(0, 1),
                    Return.abc(0, 0, 0),
                    Return.abc(0, 0, 0),
                ],
                vec![],
                vec![],
                vec![],
                vec![f, Function { start: 3, ..f }],
            )
            .unwrap();
            let mut t = Task::start(&p, 4096).unwrap();
            assert_eq!(t.resume(&mut 1), Progress::Paused);
            assert_eq!(t.resume(&mut 1), Progress::Thrown(Exception::TypeError));
            assert_eq!(t.heap_stats().allocations, 0);
        }
    }

    #[test]
    fn literal_field_preflight_keeps_both_objects_and_retries_once() {
        for create in [NewObject, NewArray] {
            let p = Program::verify_literals(
                3,
                vec![
                    NewObject.abc(0, 0, 0),
                    create.abc(0, 0, 0),
                    Text.indexed(1, 0),
                    NewObject.abc(2, 0, 0),
                    Define.abc(0, 1, 2),
                    Get.abc(0, 0, 1),
                    Return.abc(0, 0, 0),
                ],
                vec![],
                vec![vec![u16::from(b'x')]],
            )
            .unwrap();
            let mut baseline = Task::start(&p, 4096).unwrap();
            assert_eq!(baseline.resume(&mut 5), Progress::Paused);
            let bytes = baseline.heap_stats().peak_bytes;
            let mut t = Task::with_limits(&p, 4096, bytes - 1).unwrap();
            assert_eq!(t.resume(&mut 4), Progress::Paused);
            assert_eq!(t.heap_stats().collections, 0);
            assert_eq!(t.resume(&mut 1), Progress::Paused);
            assert_eq!(t.position(), 5);
            let stats = t.heap_stats();
            assert_eq!((stats.collections, stats.reclaimed), (1, 1));
            assert_eq!(t.resume(&mut 2), Progress::Object);
            assert_eq!(t.collect().unwrap().live_entries, 1);
        }
    }

    #[test]
    fn numeric_updates_charge_once_and_honor_collection_points() {
        let p = Program::verify(
            2,
            vec![
                Constant.indexed(0, 0),
                NewObject.abc(1, 0, 0),
                Increment.abc(0, 0, 0),
                NewObject.abc(1, 0, 0),
                Decrement.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![-0.0],
        )
        .unwrap();
        for scheduled in [false, true] {
            let mut t = Task::start(&p, 4096).unwrap();
            if scheduled {
                t.set_collection_interval(core::num::NonZeroU32::new(1));
            }
            for pc in 0..5 {
                assert_eq!(t.resume(&mut 0), Progress::Paused);
                assert_eq!(t.position(), pc);
                assert_eq!(t.resume(&mut 1), Progress::Paused);
                let count = if scheduled { pc / 2 } else { 0 };
                assert_eq!(t.heap_stats().collections, count as u64);
            }
            let Progress::Done(Value::Number(n)) = t.resume(&mut 1) else {
                panic!("expected a numeric result");
            };
            assert_eq!(n.to_bits(), 0.0f64.to_bits());
        }
    }

    #[test]
    fn conditional_back_edge_resumes_on_the_exact_instruction() {
        let program = Program::verify(
            3,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                Increment.abc(0, 0, 0),
                Less.abc(2, 0, 1),
                IfTrue.branch(2, -3).unwrap(),
                Return.abc(0, 0, 0),
            ],
            vec![0.0, 3.0],
        )
        .unwrap();
        let pcs = [0, 1, 2, 3, 4, 2, 3, 4, 2, 3, 4, 5];
        for (cut, pc) in pcs.into_iter().enumerate() {
            let mut task = Task::start(&program, 1024).unwrap();
            assert_eq!(task.resume(&mut (cut as u64)), Progress::Paused);
            assert_eq!(task.position(), pc);
            let mut rest = (pcs.len() - cut) as u64;
            assert_eq!(task.resume(&mut rest), Progress::Done(Value::Number(3.)));
            assert_eq!(rest, 0);
        }
    }
    #[test]
    fn cycle_at_every_cut() {
        let program = Program::verify(
            4,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                Constant.indexed(2, 2),
                Less.abc(3, 0, 1),
                IfFalse.branch(3, 2).unwrap(),
                Plus.abc(0, 0, 2),
                Jump.branch(0, -4).unwrap(),
                Return.abc(0, 0, 0),
            ],
            vec![-4.0, 9.0, 1.0],
        )
        .unwrap();
        let total = 3 + 13 * 4 + 3;
        for cut in 0..=total {
            let mut task = Task::start(&program, 1024).unwrap();
            let mut first = cut;
            let paused = task.resume(&mut first) == Progress::Paused;
            assert_eq!(first, 0);
            assert_eq!(paused, cut < total);
            let pc = task.position();
            assert_eq!(task.resume(&mut first) == Progress::Paused, paused);
            assert_eq!(pc, task.position());
            let mut left = total - cut + 1;
            let expected = Progress::Done(Value::Number(9.0));
            assert_eq!(task.resume(&mut left), expected);
            assert_eq!(task.resume(&mut left), expected);
            assert_eq!(left, 1);
        }
    }
    #[test]
    fn self_loop_stops() {
        let p = Program::verify(1, vec![Jump.branch(0, -1).unwrap()], vec![]).unwrap();
        assert!(matches!(Task::start(&p, 0), Err(StorageError::Limit)));
        let mut task = Task::start(&p, 100).unwrap();
        let mut fuel = 991;
        assert_eq!(task.resume(&mut fuel), Progress::Paused);
        assert_eq!(task.position(), 0);
        assert_eq!(fuel, 0);
    }
}

/// Primitive exports never contain guest handles or native addresses.
#[derive(Clone, Copy)]
pub enum ExportValue<'a> {
    Null,
    Boolean(bool),
    Number(f64),
    Text(&'a str),
}
/// A task-local payload available only through explicit text or bytes imports.
pub struct ResourceModule<'a> {
    pub specifier: &'a str,
    pub bytes: &'a [u8],
}

pub struct DataModule<'a> {
    pub specifier: &'a str,
    pub exports: &'a [(&'a str, ExportValue<'a>)],
}

/// Region preferences, with ISO weekdays numbered Monday (1) through Sunday (7).
#[cfg(feature = "intl")]
pub struct RegionPreferences<'a> {
    pub calendars: &'a [&'a str],
    pub hour_cycle: &'a str,
    pub first_day: u8,
    pub weekend: (u8, u8),
}

/// Resolved options passed to the host without transferring JS handles.
#[cfg(feature = "intl")]
pub struct Collation<'a> {
    pub locale: &'a str,
    pub usage: &'a str,
    pub sensitivity: &'a str,
    pub ignore_punctuation: bool,
    pub collation: &'a str,
    pub numeric: bool,
    pub case_first: &'a str,
}

/// Decimal formatting parameters after locale and option resolution.
#[cfg(feature = "intl")]
#[derive(Clone, Copy)]
pub struct DecimalFormat<'a> {
    pub locale: &'a str,
    pub numbering_system: &'a str,
    pub percent: bool,
    pub notation: &'a str,
    pub unit: Option<(&'a str, &'a str)>,
    pub currency: Option<(&'a str, &'a str, bool)>,
    pub compact_long: bool,
    pub increment: u16,
    pub integer: u8,
    pub minimum: u8,
    pub maximum: u8,
    pub significant: Option<(u8, u8)>,
    pub priority: &'a str,
    pub grouping: &'a str,
    pub sign: &'a str,
    pub rounding: &'a str,
    pub strip: bool,
}

/// Trusted parsers receive borrowed UTF-16 and return checked ISO components.
/// Clock fields are hour, minute, second, millisecond, microsecond, nanosecond.
#[cfg(feature = "temporal-provider")]
pub trait TemporalProvider {
    fn instant_ns(&self, input: &[u16]) -> Option<i128>;
    fn date(&self, input: &[u16]) -> Option<(i32, u8, u8)>;
    fn time(&self, input: &[u16]) -> Option<[i64; 6]>;
    fn date_time(&self, input: &[u16]) -> Option<((i32, u8, u8), [i64; 6])>;
}

/// Task-local language services. No guest handles cross the boundary.
#[cfg(feature = "intl")]
pub trait LocaleProvider: Sync {
    /// Locale identifiers exclude extensions. Results are provider-owned.
    /// Match a canonical base name against the available locale data.
    fn lookup<'a>(&self, base: &'a str) -> Option<&'a str>;
    /// Default case ordering and punctuation handling for this locale.
    fn collation_defaults(&self, _base: &str) -> (&str, bool) {
        ("false", false)
    }
    /// Locale patterns containing {0} and, for an interval, {1}.
    fn number_range_patterns(&self, _locale: &str, _system: &str) -> (&str, &str) {
        ("{0}\u{2013}{1}", "~{0}")
    }
    fn currency_digits(&self, _code: &str) -> u8 {
        2
    }
    /// Select a CLDR category using the rounded decimal operands, including visible zeros.
    fn plural(
        &self,
        _options: DecimalFormat<'_>,
        _ordinal: bool,
        _start: &str,
        _end: Option<&str>,
    ) -> Option<&'static str> {
        None
    }
    /// Categories in ECMA-402 order, without guest heap references.
    fn plural_categories(
        &self,
        _locale: &str,
        _ordinal: bool,
    ) -> Option<alloc::vec::Vec<&'static str>> {
        None
    }
    /// When requested, record part names and exclusive UTF-8 byte ends in output order.
    fn decimal(
        &self,
        options: DecimalFormat<'_>,
        input: &str,
        parts: Option<&mut alloc::vec::Vec<(&'static str, usize)>>,
    ) -> Option<alloc::string::String>;
    fn compare(
        &self,
        options: Collation<'_>,
        left: &[u16],
        right: &[u16],
    ) -> Option<core::cmp::Ordering>;
    fn collations(&self, base: &str) -> &[&str];
    /// Whether this numbering system can format digits independently of locale defaults.
    fn supports_digits(&self, system: &str) -> bool {
        system == "latn"
    }
    fn numbering_systems(&self, base: &str) -> &[&str];
    /// Format local civil fields (one-based month) using a validated skeleton.
    fn date_time(
        &self,
        _locale: &str,
        _zone: &str,
        _start: (i64, [i32; 7]),
        _end: Option<(i64, [i32; 7])>,
        _skeleton: &str,
        _parts: Option<&mut alloc::vec::Vec<(&'static str, usize, &'static str)>>,
    ) -> Option<alloc::string::String> {
        None
    }
    /// Resolve an IANA identifier or a signed minute-precision offset.
    fn canonical_time_zone(&self, _name: &str) -> Option<alloc::string::String> {
        None
    }
    /// Offset east of UTC at a Unix timestamp in seconds, including historical DST.
    fn time_zone_offset(&self, _name: &str, _unix_seconds: i64) -> Option<i32> {
        None
    }
    fn time_zones(&self, region: &str) -> &[&str];
    fn preferences(&self, language: &str, region: &str) -> RegionPreferences<'_>;
    /// Some(true) denotes right-to-left, Some(false) left-to-right.
    fn right_to_left(&self, tag: &str) -> Option<bool>;
    fn canonicalize(&self, tag: &str) -> Option<alloc::string::String>;
    /// Return a canonical locale or None if no likely subtags are available.
    fn likely_subtags(&self, tag: &str, minimize: bool) -> Option<alloc::string::String>;
}
