//! Ordinary register execution. Only verified programs enter the interpreter.
#![no_std]
extern crate alloc;
mod calls;
mod code;
use code::Code;
mod enumeration;
mod initialization;
mod integer;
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

// Compile out multi-word execution without changing host reentry or fuel.
mod shortcuts {
    pub const CALL: bool = !cfg!(feature = "disable-call-shortcuts");
    pub const REGION: bool = !cfg!(feature = "disable-loop-regions");
    pub const SCALAR: bool = !cfg!(feature = "disable-scalar-fusion");
    pub const FIELD: bool = !cfg!(feature = "disable-field-fusion");
    pub const LITERAL: bool = !cfg!(feature = "disable-literal-batching");
    pub const DIRECT: bool = !cfg!(feature = "disable-direct-properties");
    pub const HINTED: bool = !cfg!(feature = "disable-hinted-reads");
    pub const MISS: bool = !cfg!(feature = "disable-miss-shortcuts");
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
    #[cfg(feature = "dispatch-profile")]
    call_counts: [u64; 5],
    #[cfg(feature = "dispatch-profile")]
    dispatch_counts: [u64; Op::ALL.len()],
    #[cfg(feature = "dispatch-profile")]
    profile_from: u16,
    program: Code<'p>,
    frame: Window,
    calls: calls::Calls,
    library: Option<&'static services::Library>,
    strings: Heap,
    // No guest objects. Layout identity or spelling and the current
    // descriptor are checked on every hit, including after suspension.
    hints: objects::FieldHints,
    // Failed speculation can recur at each deeper call. Suppress retries
    // in that depth range without retaining guest values or changing fuel.
    nested_skip: Option<(u16, u16, u16)>,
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
    waiting_host: bool,
    terminal_collected: bool,
    reentered: bool,
    result: Option<Result<Slot, Failure>>,
    unwinding: Option<Failure>,
    service_state: services::ServiceState,
    integer_work: u64,
    native_steps: u16,
    next_service: Option<core::num::NonZeroU16>,
}
/// An immutable result rooted in a completed task. Clones share the same
/// task and retain the complete heap until the last snapshot is dropped.
#[derive(Clone)]
pub struct ResultSnapshot<'p> {
    owner: alloc::rc::Rc<Task<'p>>,
    slot: Slot,
}

impl ResultSnapshot<'_> {
    /// Borrow the selected value without exposing a heap identity.
    pub fn value(&self) -> Progress<'_> {
        self.owner.slot_progress(&self.slot)
    }

    /// Select a descendant without copying the keys or traversed payloads.
    pub fn select(&self, path: &[&[u16]]) -> Result<Option<Self>, StorageError> {
        Ok(self.owner.result_path(self.slot, path)?.map(|slot| Self {
            owner: self.owner.clone(),
            slot,
        }))
    }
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
            #[cfg(feature = "dispatch-profile")]
            call_counts: [0; 5],
            #[cfg(feature = "dispatch-profile")]
            dispatch_counts: [0; Op::ALL.len()],
            #[cfg(feature = "dispatch-profile")]
            profile_from: 0,
            program: Code::new(program),
            frame,
            strings,
            hints: objects::FieldHints::EMPTY,
            calls,
            library,
            nested_skip: None,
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
            waiting_host: false,
            terminal_collected: false,
            reentered: false,
            result: None,
            unwinding: None,
            service_state: Default::default(),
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
    /// Whether this task has an external locale provider configured.
    #[must_use]
    pub fn has_locale_provider(&self) -> bool {
        #[cfg(feature = "intl")]
        {
            self.locale_provider.is_some()
        }
        #[cfg(not(feature = "intl"))]
        {
            false
        }
    }

    /// Whether this task has an external temporal provider configured.
    #[must_use]
    pub fn has_temporal_provider(&self) -> bool {
        #[cfg(feature = "temporal-provider")]
        {
            self.temporal_provider.is_some()
        }
        #[cfg(not(feature = "temporal-provider"))]
        {
            false
        }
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
    /// Exclude harness scripts from diagnostic dispatch samples.
    #[cfg(feature = "dispatch-profile")]
    pub fn profile_from_script(&mut self, index: u16) {
        self.profile_from = index;
        self.dispatch_counts.fill(0);
        self.call_counts.fill(0);
    }

    /// Scalar call attempts, body probes, direct commits, body commits and nested evaluations.
    #[cfg(feature = "dispatch-profile")]
    pub fn scalar_call_counts(&self) -> [u64; 5] {
        self.call_counts
    }

    /// Counts dispatcher entries, excluding words consumed inside fast paths.
    #[cfg(feature = "dispatch-profile")]
    pub fn dispatch_counts(&self) -> impl Iterator<Item = (Op, u64)> + '_ {
        Op::ALL
            .iter()
            .copied()
            .zip(self.dispatch_counts.iter().copied())
    }

    pub fn position(&self) -> usize {
        self.pc
    }

    /// Inspect the word at the current task address, including installed
    /// evaluation units. This does not dispatch the word or consume fuel.
    pub fn current_opcode(&self) -> Option<Op> {
        self.program.at(self.pc).map(|ins| ins.op)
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
    /// True when execution is parked and requires a host completion.
    pub fn waiting_for_host(&self) -> bool {
        self.waiting_host
    }

    /// Settle without running guest code. A stale or foreign ticket returns false.
    /// Text allocation failures leave the request pending for a retry.
    pub fn complete_host_call(
        &mut self,
        ticket: HostRequest,
        result: Result<HostValue<'_>, HostValue<'_>>,
    ) -> Result<bool, StorageError> {
        use ruvex_heap::Settlement;
        // Check ownership before reading or allocating a potentially large payload.
        if self.strings.request_promise(ticket).is_none() {
            return Ok(false);
        }
        let (Ok(value) | Err(value)) = result;
        let value = match value {
            HostValue::Undefined => Value::Undefined,
            HostValue::Null => Value::Null,
            HostValue::Boolean(b) => Value::Boolean(b),
            HostValue::Number(n) => Value::Number(n),
            HostValue::Text([]) => Value::String(Key::Empty),
            HostValue::Text(units) => {
                let text = self.strings.copied_text(units)?;
                Value::String(Key::Dynamic(text.publish(&mut self.strings)?))
            }
        };
        let settlement = if result.is_ok() {
            Settlement::Fulfilled(value)
        } else {
            Settlement::Rejected(value)
        };
        if !self.strings.finish_host_request(ticket, settlement)? {
            return Ok(false);
        }
        self.waiting_host = false;
        self.waiting_ms = None;
        Ok(true)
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

    pub fn set_reuse(&mut self, policy: ruvex_heap::ReusePolicy) -> Result<(), StorageError> {
        self.strings.set_reuse(policy)
    }
    pub fn adaptive_growth(&mut self, enabled: bool) {
        self.strings.adaptive_growth(enabled);
    }
    pub fn reuse_stats(&self) -> ruvex_heap::ReuseStats {
        self.strings.reuse_stats()
    }
    /// Optional independent idle budget for register windows, arguments
    /// and temporary root lists. Does not change active frame admission.
    pub fn set_vm_reuse(&mut self, bytes: usize) -> Result<(), StorageError> {
        self.calls.set_spares(bytes)
    }
    pub fn release_idle(&mut self) {
        self.calls.flush_spares();
        self.strings.release_idle();
    }
    pub fn trim_reuse(&mut self) {
        let _ = self.calls.set_spares(0);
        self.strings.trim_reuse()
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
        self.strings.note_restart();
        self.calls.release_temporaries();
        self.frame.slots().fill(Value::Undefined);
        self.nested_skip = None;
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
        while *budget != 0
            && self.result.is_none()
            && self.waiting_ms.is_none()
            && !self.waiting_host
        {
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
        if self.waiting_ms.is_some() || self.waiting_host {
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
        self.strings.cancel_host_requests();
        if self.strings.pending_waits() != 0 {
            self.strings.cancel_waits();
        }
        true
    }

    /// Inspect the completed value through own data properties only.
    /// Missing keys return None. Non-record traversal, accessors and unfinished
    /// tasks return Kind. The callback cannot retain borrowed payloads.
    pub fn inspect_result<R>(
        &self,
        path: &[&[u16]],
        inspect: impl FnOnce(Progress<'_>) -> R,
    ) -> Result<Option<R>, StorageError> {
        let Some(Ok(slot)) = self.result else {
            return Err(StorageError::Kind);
        };
        Ok(self
            .result_path(slot, path)?
            .map(|slot| inspect(self.slot_progress(&slot))))
    }

    fn result_path(&self, mut slot: Slot, path: &[&[u16]]) -> Result<Option<Slot>, StorageError> {
        for key in path {
            let Value::Object(object) = slot else {
                return Err(StorageError::Kind);
            };
            let Some(value) = self.strings.own_record_data(object, key)? else {
                return Ok(None);
            };
            slot = value;
        }
        Ok(Some(slot))
    }

    fn slot_progress<'a>(&'a self, slot: &'a Slot) -> Progress<'a> {
        if matches!(slot, Value::Object(_)) {
            Progress::Object
        } else {
            Progress::Done(view(slot, &self.program, &self.strings))
        }
    }

    /// Consume a successful task and keep its heap immutable for result inspection.
    pub fn into_snapshot(self) -> Result<ResultSnapshot<'p>, StorageError> {
        let Some(Ok(slot)) = self.result else {
            return Err(StorageError::Kind);
        };
        Ok(ResultSnapshot {
            owner: alloc::rc::Rc::new(self),
            slot,
        })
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
            #[cfg(feature = "dispatch-profile")]
            if self.script >= self.profile_from
                || (ins.op == Op::BeginScript && ins.bc() >= self.profile_from)
            {
                let count = &mut self.dispatch_counts[ins.op as usize];
                *count = count.saturating_add(1);
            }
            let dst = usize::from(ins.a);
            let x = usize::from(ins.b);
            let y = usize::from(ins.c);
            *budget -= 1;
            self.pc += 1;
            use Op::*;
            let slots = self.frame.slots();
            if let Some(mut output) = scalar::evaluate(ins, slots, &self.program, &self.strings) {
                let mut target = ins.a;
                loop {
                    let index = usize::from(target);
                    if self.recycle
                        && self.calls.depth() == 0
                        && let Value::String(key) = slots[index]
                        && let Some(old) = key.dynamic()
                    {
                        self.previous = Some(old);
                    }
                    slots[index] = output;
                    // Commit each pure result exactly once. Stop before a
                    // non-scalar word and keep comparisons for branch fusion.
                    if !shortcuts::SCALAR || *budget == 0 || !matches!(output, Value::Number(_)) {
                        break;
                    }
                    let next = self.program.at(self.pc).expect("verified instruction");
                    // Retire an immediate and its numeric consumer together.
                    // Both destination registers remain live across the pair.
                    if next.op == Constant
                        && *budget >= 2
                        && let Some(op) = self.program.at(self.pc + 1)
                        && op.c == next.a
                        && op.b != next.a
                        && matches!(op.op, Plus | Minus | Times | Quotient | Rem)
                        && let Value::Number(lhs) = slots[usize::from(op.b)]
                        && !matches!(slots[usize::from(next.a)], Value::String(key) if key.dynamic().is_some())
                    {
                        let rhs = self.program.constant(next.bc()).expect("verified constant");
                        slots[usize::from(next.a)] = Value::Number(rhs);
                        output = Value::Number(scalar::arithmetic(op.op, lhs, rhs));
                        target = op.a;
                        *budget -= 2;
                        self.pc += 2;
                        continue;
                    }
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
                if shortcuts::SCALAR
                    && let Value::Boolean(flag) = output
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
                        if shortcuts::REGION
                            && end != rejected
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
            match ins.op {
                Get if shortcuts::FIELD
                    && *budget >= 3
                    && matches!(
                        ruvex_heap::payloads(self.frame.slots()[y]),
                        Value::String(ruvex_heap::PayloadKind::Literal(_))
                    )
                    && self.numeric_update(ins).is_some() =>
                {
                    self.pc += 3;
                    *budget -= 3;
                    continue;
                }
                Call if !cfg!(feature = "disable-scalar-calls")
                    && self.scalar_call(ins, budget).is_some() =>
                {
                    continue;
                }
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
                        if self.strings.has_host_requests() {
                            self.waiting_host = true;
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
                        let end = self.pc;
                        self.pc = (end as i64 + i64::from(ins.displacement())) as usize;
                        // Top-tested loops use an unconditional back edge.
                        // Try a bounded region once, retaining the exact
                        // resume PC on a failed guard or an early return.
                        if shortcuts::REGION
                            && ins.op == Jump
                            && self.pc < end
                            && end != rejected
                            && *budget >= 128
                            && end - self.pc <= runs::REGION_LIMIT
                            && !self.run_numeric_region(end, ins, budget)
                        {
                            rejected = end;
                        }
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
            // Only a slow operation can be waiting for an accessor or
            // conversion. Its original input registers are still intact.
            if self.calls.in_callback() {
                self.control(ins)?;
                continue;
            }
            // Borrow one ordinary receiver across data accesses and pure
            // operations. A failed guard leaves its word unpaid, except for
            // the initial read which already belongs to this dispatch.
            if shortcuts::FIELD
                && ins.op == GetLiteral
                && !self.strings.collection_due()
                && let Value::Object(h) = slots[x]
                && Some(h) != self.calls.global
                && let Some(mut fields) = self.strings.number_fields(h)
            {
                let mut op = ins;
                let mut retired = false;
                let mut written = None;
                loop {
                    let output = match op.op {
                        GetLiteral if matches!(slots[usize::from(op.b)],Value::Object(v) if v==h) =>
                        {
                            let k = self
                                .program
                                .literal(if retired { self.pc } else { self.pc - 1 }, op.c);
                            if let Some((id, n)) = written
                                && id == k
                            {
                                Value::Number(n)
                            } else if let Some(plan) = self.hints.plans.first()
                                && let slot = usize::from(*self.hints.offset(k))
                                && let Some(layout) = plan.guard(k, slot)
                                && let Some(value) = fields.read_slot(layout, slot)
                            {
                                value
                            } else {
                                let Some(n) = fields.read(
                                    self.program.text(k).expect("verified key"),
                                    self.hints.at(k),
                                ) else {
                                    break;
                                };
                                Value::Number(n)
                            }
                        }
                        Constant => Value::Number(
                            self.program.constant(op.bc()).expect("verified constant"),
                        ),
                        Text => Value::String(Key::Literal(op.bc())),
                        Copy => slots[usize::from(op.b)],
                        Set | StrictSet if matches!(slots[usize::from(op.a)],Value::Object(v) if v==h) =>
                        {
                            let (
                                Value::String(ruvex_heap::PayloadKind::Literal(k)),
                                Value::Number(n),
                            ) = (
                                ruvex_heap::payloads(slots[usize::from(op.b)]),
                                slots[usize::from(op.c)],
                            )
                            else {
                                break;
                            };
                            if !fields.replace_number(
                                self.program.text(k).expect("verified key"),
                                self.hints.at(k),
                                n,
                            ) {
                                break;
                            }
                            // Keep only the last write: two pool entries may
                            // have the same spelling. Set retains its receiver.
                            written = Some((k, n));
                            Value::Object(h)
                        }
                        Plus | Minus | Times | Quotient | Rem => {
                            let (Value::Number(a), Value::Number(b)) =
                                (slots[usize::from(op.b)], slots[usize::from(op.c)])
                            else {
                                break;
                            };
                            Value::Number(scalar::arithmetic(op.op, a, b))
                        }
                        _ => break,
                    };
                    let target = usize::from(op.a);
                    if self.recycle
                        && self.calls.depth() == 0
                        && let Value::String(key) = slots[target]
                        && let Some(old) = key.dynamic()
                    {
                        self.previous = Some(old);
                    }
                    slots[target] = output;
                    if retired {
                        self.pc += 1;
                        *budget -= 1;
                    }
                    retired = true;
                    if *budget == 0 {
                        break;
                    }
                    let Some(next) = self.program.at(self.pc) else {
                        break;
                    };
                    op = next;
                }
                if retired {
                    continue;
                }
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
                    if shortcuts::FIELD
                        && *budget != 0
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
                GetIndex if shortcuts::DIRECT && !self.strings.collection_due() => match slots[x] {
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
                    && let Value::String(key) = slots[dst]
                    && let Some(old) = key.dynamic()
                {
                    self.previous = Some(old);
                }
                slots[dst] = output;
                if shortcuts::LITERAL
                    && ins.op == NewObject
                    && let Value::Object(h) = output
                    && *budget != 0
                    && self.program.at(self.pc).is_some_and(|d| d.op == Text)
                {
                    self.literal_fields(ins, h, budget)?;
                } else if shortcuts::LITERAL
                    && ins.op == NewArray
                    && *budget >= 4
                    && let Value::Object(h) = output
                {
                    self.literal_elements(ins.a, h, budget);
                }
                continue;
            }
            if shortcuts::CALL
                && ins.op == GetLiteral
                && *budget != 0
                && !self.strings.collection_due()
                && let Value::Object(receiver) = self.frame.slots()[x]
                && self.direct_getter(ins, receiver, budget)?
            {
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
        Value::Object(h) => Some(*h),
        Value::String(k) | Value::BigInt { words: k, .. } => k.dynamic(),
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

    #[cfg(feature = "dispatch-profile")]
    #[test]
    fn profile_counts_only_dispatched_words_and_survives_pauses() {
        let program = Program::verify_literals(
            2,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                Plus.abc(0, 0, 1),
                Return.abc(0, 0, 0),
            ],
            vec![6.0, 7.0],
            vec![],
        )
        .unwrap();
        for (step, expected) in [(1, 4), (4, 2)] {
            let mut task = Task::start(&program, 4096).unwrap();
            for _ in 0..(4 / step - 1) {
                let mut fuel = step;
                assert_eq!(task.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
            }
            let mut fuel = step;
            assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(13.0)));
            assert_eq!(fuel, 0);
            assert_eq!(
                task.dispatch_counts().map(|(_, n)| n).sum::<u64>(),
                expected
            );
            for (i, (op, _)) in task.dispatch_counts().enumerate() {
                assert_eq!(op as usize, i);
            }
            task.profile_from_script(1);
            assert!(task.dispatch_counts().all(|(_, n)| n == 0));
        }
    }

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
    fn absent_primitive_indices_need_no_realm_or_heap() {
        let program = Program::verify_literals(
            3,
            vec![
                Text.indexed(0, 0),
                Constant.indexed(1, 0),
                Get.abc(2, 0, 1),
                Return.abc(2, 0, 0),
            ],
            vec![99.],
            vec![vec![65]],
        )
        .unwrap();
        let mut task = Task::with_limits(&program, 4096, 0).unwrap();
        assert_eq!(task.resume(&mut 4), Progress::Done(Value::Undefined));
        assert_eq!(task.heap_stats().allocations, 0);
        assert!(task.strings.realm().is_none());
    }

    #[test]
    fn read_keys_reuse_only_cleared_storage_across_collection() {
        for len in [40, 2048, 2049] {
            let p = Program::verify_literals(
                5,
                vec![
                    NewObject.abc(0, 0, 0),
                    Text.indexed(1, 0),
                    Text.indexed(2, 2),
                    Constant.indexed(3, 0),
                    Plus.abc(1, 1, 2),
                    Define.abc(0, 1, 3),
                    Has.abc(4, 1, 0),
                    Text.indexed(1, 1),
                    Constant.indexed(3, 1),
                    Plus.abc(1, 1, 2),
                    Define.abc(0, 1, 3),
                    Has.abc(4, 1, 0),
                    Get.abc(4, 0, 1),
                    Return.abc(4, 0, 0),
                ],
                vec![17., 42.],
                vec![vec![97; len - 1], vec![98; len - 1], vec![99]],
            )
            .unwrap();
            let mut t = Task::start(&p, 1 << 18).unwrap();
            assert_eq!(t.resume(&mut 7), Progress::Paused);
            assert!(matches!(t.frame.slots()[1], Value::String(key) if key.dynamic().is_some()));
            let buffer = &t.service_state.read_key;
            assert!(buffer.is_empty());
            assert_eq!(buffer.capacity(), if len <= 2048 { len } else { 0 });
            let address = buffer.as_ptr();
            t.collect().unwrap();
            assert_eq!(t.resume(&mut 7), Progress::Done(Value::Number(42.)));
            assert!(t.service_state.read_key.is_empty());
            assert_eq!(t.service_state.read_key.as_ptr(), address);
        }
    }

    #[test]
    fn literal_plan_preserves_registers_fuel_and_heap_charges() {
        for count in [4u8, 8, 12] {
            let mut words = vec![Constant.indexed(3, 0), NewObject.abc(0, 0, 0)];
            let mut names = vec![];
            for i in 0..count {
                names.push(vec![97 + u16::from(i)]);
                words.extend([
                    Text.indexed(1, u16::from(i)),
                    Copy.abc(2, 3, 0),
                    Define.abc(0, 1, 2),
                ]);
            }
            words.extend([Get.abc(0, 0, 1), Plus.abc(0, 0, 2), Return.abc(0, 0, 0)]);
            let n = words.len() as u64;
            let p = Program::verify_literals(4, words, vec![21.], names).unwrap();
            let mut fast = Task::start(&p, 65536).unwrap();
            let mut budget = n;
            assert_eq!(fast.resume(&mut budget), Progress::Done(Value::Number(42.)));
            assert_eq!(fast.hints.plans.len(), usize::from(shortcuts::LITERAL));
            assert_eq!(budget, 0);
            let peak = fast.heap_stats().peak_bytes;
            for split in 1..n {
                let mut task = Task::start(&p, 65536).unwrap();
                let mut fuel = split;
                assert_eq!(task.resume(&mut fuel), Progress::Paused);
                assert_eq!(task.position(), split as usize);
                assert_eq!(fuel, 0);
                assert_eq!(
                    task.resume(&mut (n - split)),
                    Progress::Done(Value::Number(42.))
                );
                assert_eq!(task.heap_stats().peak_bytes, peak);
            }
        }
    }

    #[test]
    fn ordinary_numeric_writes_preserve_aliases_and_every_fuel_cut() {
        for store in [Set, StrictSet] {
            let words = vec![
                NewObject.abc(0, 0, 0),
                Text.indexed(1, 0),
                Constant.indexed(2, 0),
                Define.abc(0, 1, 2),
                GetLiteral.abc(2, 0, 0),
                Constant.indexed(3, 1),
                Times.abc(2, 2, 3),
                store.abc(0, 1, 2),
                Copy.abc(4, 0, 0),
                Text.indexed(1, 1),
                GetLiteral.abc(2, 4, 0),
                Constant.indexed(3, 2),
                Plus.abc(2, 2, 3),
                store.abc(4, 1, 2),
                GetLiteral.abc(0, 4, 0),
                Return.abc(0, 0, 0),
            ];
            let n = words.len() as u64;
            let p =
                Program::verify_literals(5, words, vec![10., 4., 2.], vec![vec![120], vec![120]])
                    .unwrap();
            let mut slow = Task::start(&p, 65536).unwrap();
            for cut in 1..n {
                let mut fast = Task::start(&p, 65536).unwrap();
                let mut fuel = cut;
                assert_eq!(slow.resume(&mut 1), Progress::Paused);
                assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                for (a, b) in fast.frame.slots().iter().zip(slow.frame.slots().iter()) {
                    if !matches!((a, b), (Value::Object(_), Value::Object(_))) {
                        assert_eq!(a, b);
                    }
                }
                fast.collect().unwrap();
                assert_eq!(
                    fast.resume(&mut (n - cut)),
                    Progress::Done(Value::Number(42.))
                );
            }
        }
    }

    #[test]
    fn shared_reads_and_arithmetic_observe_every_fuel_cut() {
        let mut words = vec![Constant.indexed(3, 0), NewObject.abc(0, 0, 0)];
        let mut names = vec![];
        for k in 0..4u8 {
            names.push(vec![97 + u16::from(k)]);
            words.extend([
                Text.indexed(1, u16::from(k)),
                Copy.abc(2, 3, 0),
                Define.abc(0, 1, 2),
            ]);
        }
        words.extend([
            GetLiteral.abc(1, 0, 0),
            GetLiteral.abc(2, 0, 1),
            Plus.abc(1, 1, 2),
            GetLiteral.abc(2, 0, 2),
            Minus.abc(1, 1, 2),
            GetLiteral.abc(0, 0, 3),
            Plus.abc(0, 1, 0),
            Return.abc(0, 0, 0),
        ]);
        let n = words.len() as u64;
        let p = Program::verify_literals(4, words, vec![21.], names).unwrap();
        for split in 14..n {
            let mut task = Task::start(&p, 65536).unwrap();
            let mut fuel = split;
            assert_eq!(task.resume(&mut fuel), Progress::Paused);
            assert_eq!(fuel, 0);
            assert_eq!(task.position(), split as usize);
            task.collect().unwrap();
            assert_eq!(
                task.resume(&mut (n - split)),
                Progress::Done(Value::Number(42.))
            );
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
    fn numeric_immediates_preserve_fuel_aliases_and_live_constants() {
        for (dst, lhs, expected) in [(0, 0, 15.), (1, 0, 24.), (0, 1, 12.)] {
            let p = Program::verify(
                2,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 1),
                    Times.abc(dst, lhs, 1),
                    Plus.abc(0, dst, 1),
                    Return.abc(0, 0, 0),
                ],
                vec![4., 3.],
            )
            .unwrap();
            for split in 0..=4 {
                let mut task = Task::start(&p, 4096).unwrap();
                let mut fuel = split;
                assert_eq!(task.resume(&mut fuel), Progress::Paused);
                assert_eq!(task.position(), split as usize);
                assert_eq!(
                    task.resume(&mut (5 - split)),
                    Progress::Done(Value::Number(expected))
                );
            }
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

pub use ruvex_heap::HostRequest;

/// A scalar or UTF-16 slice borrowed only for the completion call.
/// Invalid surrogate pairs are preserved as individual code units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostValue<'a> {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Text(&'a [u16]),
}

/// Dispatch a request synchronously and settle it later on the task owner.
pub type AsyncHostFunction<'a> =
    dyn Fn(HostRequest, HostArguments<'_, '_>) -> Result<(), Exception> + Sync + 'a;

/// A synchronous host function sees only borrowed primitive arguments.
pub type HostFunction<'a> =
    dyn Fn(HostArguments<'_, '_>) -> Result<HostReturn, Exception> + Sync + 'a;

/// Read-only arguments valid for the duration of a host callback.
pub struct HostArguments<'a, 'p>(&'a services::Invocation<'p>);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HostArgument<'a> {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Text(&'a [u16]),
    Opaque,
}

/// Returning an argument preserves identity and never allocates guest storage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HostReturn {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Argument(u32),
}

impl<'a, 'p> HostArguments<'a, 'p> {
    #[doc(hidden)]
    pub fn from_invocation(call: &'a services::Invocation<'p>) -> Self {
        Self(call)
    }

    pub fn len(&self) -> u32 {
        self.0.count
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Missing arguments are undefined. No conversion or guest lookup runs.
    pub fn get(&self, index: u32) -> Result<HostArgument<'_>, Exception> {
        if index >= self.len() {
            return Ok(HostArgument::Undefined);
        }
        let arg = self.0.argument(index).map_err(|_| Exception::TypeError)?;
        Ok(match arg {
            Value::Undefined => HostArgument::Undefined,
            Value::Null => HostArgument::Null,
            Value::Boolean(v) => HostArgument::Boolean(v),
            Value::Number(v) => HostArgument::Number(v),
            Value::String(_) => {
                HostArgument::Text(self.0.string_units(arg).ok_or(Exception::TypeError)?)
            }
            _ => HostArgument::Opaque,
        })
    }
}

/// Task-local exports. Guest code never receives a native address.
#[derive(Clone, Copy)]
pub enum ExportValue<'a> {
    Null,
    Boolean(bool),
    Number(f64),
    Text(&'a str),
    Function {
        arity: u8,
        call: &'a HostFunction<'a>,
    },
    AsyncFunction {
        arity: u8,
        call: &'a AsyncHostFunction<'a>,
    },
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

/// Calendar properties of a year-month, including boundary months where
/// the reference day can lie beyond the range of a complete date.
#[cfg(feature = "temporal-provider")]
pub struct YearMonthFields {
    pub year: i32,
    pub month: u8,
    pub month_code: [u8; 4],
    pub era: Option<[u8; 16]>,
    pub era_year: Option<i32>,
    pub days_in_month: u16,
    pub days_in_year: u16,
    pub months_in_year: u16,
    pub leap: bool,
}

/// Calendar projection of an ISO date. Text fields use zero-padded ASCII.
#[cfg(feature = "temporal-provider")]
pub struct CalendarFields {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub month_code: [u8; 4],
    pub era: Option<[u8; 16]>,
    pub era_year: Option<i32>,
    pub ordinal: u16,
    pub week: Option<u8>,
    pub week_year: Option<i32>,
    pub days_in_month: u16,
    pub days_in_year: u16,
    pub months_in_year: u16,
    pub leap: bool,
}

/// Borrowed guest fields. Absent fields are merged only when a base date exists.
#[cfg(feature = "temporal-provider")]
pub struct DateFields<'a> {
    pub base: Option<(i32, u8, u8)>,
    pub year: Option<i32>,
    pub month: Option<u8>,
    pub code: Option<&'a str>,
    pub era: Option<(&'a str, i32)>,
    pub day: Option<u8>,
    pub reject: bool,
}

/// ISO civil coordinates without a time zone or calendar-specific fields.
#[cfg(feature = "temporal-provider")]
pub type IsoDateTime = ((i32, u8, u8), [i64; 6]);

/// Normalized calendar difference options. Units and modes use ECMAScript spellings.
#[cfg(feature = "temporal-provider")]
pub struct DateDifference {
    pub largest: &'static str,
    pub smallest: &'static str,
    pub increment: u32,
    pub rounding: &'static str,
    pub since: bool,
}

/// Trusted parsers receive borrowed UTF-16 and return checked ISO components.
/// Clock fields are hour, minute, second, millisecond, microsecond, nanosecond.
#[cfg(feature = "temporal-provider")]
pub trait TemporalProvider {
    fn year_month_fields(&self, _date: (i32, u8, u8), _id: &str) -> Option<YearMonthFields> {
        None
    }
    fn project_partial(
        &self,
        _date: (i32, u8, u8),
        _id: &str,
        _year_month: bool,
    ) -> Option<(i32, u8, u8)> {
        None
    }
    fn complete_partial(
        &self,
        _date: (i32, u8, u8),
        _id: &str,
        _year_month: bool,
        _field: Option<i32>,
        _era: Option<(&str, i32)>,
    ) -> Option<(i32, u8, u8)> {
        None
    }
    fn partial_reference(&self, _text: &[u16], _year_month: bool) -> Option<(i32, u8, u8)> {
        None
    }
    fn shift_year_month(
        &self,
        _date: (i32, u8, u8),
        _id: &str,
        _fields: &[i128; 10],
        _subtract: bool,
        _reject: bool,
    ) -> Option<(i32, u8, u8)> {
        None
    }
    fn year_month_difference(
        &self,
        _start: (i32, u8, u8),
        _end: (i32, u8, u8),
        _id: &str,
        _options: DateDifference,
    ) -> Option<(i128, i128)> {
        None
    }
    fn annotated_date_time(&self, _text: &[u16]) -> Option<(IsoDateTime, &'static str)> {
        None
    }
    fn date_time_difference(
        &self,
        _start: IsoDateTime,
        _end: IsoDateTime,
        _id: &str,
        _options: DateDifference,
    ) -> Option<[i128; 10]> {
        None
    }
    fn shift_date_time(
        &self,
        _start: IsoDateTime,
        _id: &str,
        _duration: &[i128; 10],
        _subtract: bool,
        _reject: bool,
    ) -> Option<IsoDateTime> {
        None
    }
    fn date_difference(
        &self,
        _start: (i32, u8, u8),
        _end: (i32, u8, u8),
        _id: &str,
        _options: DateDifference,
    ) -> Option<[i128; 4]> {
        None
    }
    fn shift_date(
        &self,
        _iso: (i32, u8, u8),
        _id: &str,
        _duration: &[i128; 10],
        _subtract: bool,
        _reject: bool,
    ) -> Option<(i32, u8, u8)> {
        None
    }
    fn calendar_name(&self, _input: &[u16]) -> Option<&'static str> {
        None
    }
    fn partial_from_fields(
        &self,
        _id: &str,
        _input: DateFields<'_>,
        _year_month: bool,
    ) -> Option<(i32, u8, u8)> {
        None
    }
    fn date_from_fields(&self, _id: &str, _fields: DateFields<'_>) -> Option<(i32, u8, u8)> {
        None
    }
    fn annotated_date(&self, _input: &[u16]) -> Option<(i32, u8, u8, &'static str)> {
        None
    }
    fn calendar_fields(&self, _iso: (i32, u8, u8), _id: &str) -> Option<CalendarFields> {
        None
    }

    fn instant_ns(&self, input: &[u16]) -> Option<i128>;
    fn date(&self, input: &[u16]) -> Option<(i32, u8, u8)>;
    fn time(&self, input: &[u16]) -> Option<[i64; 6]>;
    fn date_time(&self, input: &[u16]) -> Option<((i32, u8, u8), [i64; 6])>;
}

/// Task-local language services. No guest handles cross the boundary.
#[cfg(feature = "intl")]
pub trait LocaleProvider: Sync {
    /// Consume one UTF-16 segment from a known boundary, charging lookahead to work.
    fn next_segment(
        &self,
        _locale: &str,
        _granularity: &str,
        _input: &[u16],
        _work: &mut u64,
    ) -> Option<(usize, bool)> {
        None
    }

    /// Resolve a validated code. The caller applies the configured fallback.
    fn display_name(
        &self,
        _locale: &str,
        _kind: &str,
        _code: &str,
        _style: &str,
        _dialect: bool,
    ) -> Option<alloc::borrow::Cow<'static, str>> {
        None
    }

    /// With no plural category, look up a literal for an exact offset.
    /// Otherwise return the appropriate numeric pattern, optionally containing {0}.
    fn relative_pattern(
        &self,
        _locale: &str,
        _unit: &str,
        _style: &str,
        _value: f64,
        _category: Option<&str>,
    ) -> Option<&'static str> {
        None
    }

    /// Pair, start, middle and end patterns, each as (separator, suffix).
    fn list_patterns(
        &self,
        _locale: &str,
        _kind: &str,
        _style: &str,
    ) -> Option<&'static [(&'static str, &'static str); 4]> {
        None
    }

    /// Sorted, unique canonical identifiers for an ECMA-402 supportedValuesOf key.
    fn supported_values(&self, _key: &str) -> &[&str] {
        &[]
    }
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
    /// Closest offset change at or beyond the inclusive Unix second in the
    /// requested direction. Abbreviation-only changes do not qualify.
    fn time_zone_transition(&self, _name: &str, _second: i64, _forward: bool) -> Option<i64> {
        None
    }
    /// Stable (identifier, primary identifier) pairs, sorted ignoring ASCII case.
    fn zone_identifiers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
    fn time_zones(&self, region: &str) -> &[&str];
    fn preferences(&self, language: &str, region: &str) -> RegionPreferences<'_>;
    /// Some(true) denotes right-to-left, Some(false) left-to-right.
    fn right_to_left(&self, tag: &str) -> Option<bool>;
    fn canonicalize(&self, tag: &str) -> Option<alloc::string::String>;
    /// Return a canonical locale or None if no likely subtags are available.
    fn likely_subtags(&self, tag: &str, minimize: bool) -> Option<alloc::string::String>;
}
