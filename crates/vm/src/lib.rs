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
mod scalar;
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

pub struct Task<'p> {
    program: Code<'p>,
    frame: Window,
    calls: calls::Calls,
    library: Option<&'static services::Library>,
    strings: Heap,
    // Only offsets, never guest objects. Entries survive GC and suspension
    // because every hit checks the spelling and current descriptor.
    hints: objects::FieldHints,
    recycle: bool,
    previous: Option<ruvex_heap::Handle>,
    reused: u64,
    pc: usize,
    script: u16,
    wall_clock: Option<fn() -> i64>,
    imports: Option<&'p [DataModule<'p>]>,
    unavailable_globals: &'p [&'p str],
    #[cfg(feature = "host-memory")]
    memory: Option<&'p memory::MemoryNamespace<'p>>,
    #[cfg(feature = "host-memory")]
    sink: Option<&'p memory::TextSink<'p>>,

    result: Option<Result<Slot, Failure>>,
    unwinding: Option<Failure>,
    literal_state: services::LiteralState,
    integer_work: u64,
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
        let calls = calls::Calls::new(entry.cells, &mut strings, frame_limit)?;
        Ok(Self {
            program: Code::new(program),
            frame,
            strings,
            hints: objects::FieldHints::EMPTY,
            calls,
            library,
            recycle: true,
            previous: None,
            reused: 0,
            pc: 0,
            script: 0,
            wall_clock: None,
            imports: Some(&[]),
            unavailable_globals: &[],
            #[cfg(feature = "host-memory")]
            memory: None,
            #[cfg(feature = "host-memory")]
            sink: None,

            result: None,
            unwinding: None,
            literal_state: Default::default(),
            integer_work: ruvex_integer::DEFAULT_WORK,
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
        if self.pc != 0 || self.strings.realm().is_some() {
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
    /// disables scheduling, while hard-limit retracing is always enabled.
    pub fn set_collection_interval(&mut self, interval: Option<core::num::NonZeroU32>) {
        self.strings.set_collection_interval(interval);
    }
    /// Recycle an overwritten, unaliased flat buffer on a subsequent join.
    /// Disable to run against tracing alone with identical register code.
    pub fn set_text_reuse(&mut self, enabled: bool) {
        self.recycle = enabled;
        self.previous = None;
    }
    pub fn reused_text_buffers(&self) -> u64 {
        self.reused
    }
    pub fn heap_stats(&self) -> HeapStats {
        self.strings.stats()
    }

    /// At a pause the stored PC is the next unpaid word. A terminal
    /// result is a separate root, even after the register file is dead.
    pub fn collect(&mut self) -> Result<HeapStats, StorageError> {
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

    #[inline]
    pub fn resume(&mut self, budget: &mut u64) -> Progress<'_> {
        while self.result.is_none() {
            if let Some(failure) = self.unwinding {
                if !self.unwind_step(failure, budget) {
                    return Progress::Paused;
                }
                continue;
            }
            self.result = match self.dispatch(budget) {
                Ok(None) => return Progress::Paused,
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
            self.unwind_caller();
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
        while *budget > 0 {
            let ins = self.program.at(self.pc).expect("verified instruction");
            let dst = usize::from(ins.a);
            let x = usize::from(ins.b);
            let y = usize::from(ins.c);
            *budget -= 1;
            self.pc += 1;
            use Op::*;
            match ins.op {
                ModuleAwait | GeneratorStart | Yield | YieldResult | ResumeKind | CheckHeritage
                | Inherit | NewTarget | SuperBase | SuperCall | SuperList | BindThis | EvalCall
                | StrictEvalCall | EvalList | StrictEvalList | Call | Construct | CallList
                | ConstructList | LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal
                | MissingGlobal | DeclareName | InitName | LoadName | DeleteName | ScopedLoad
                | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut | MissingName
                | ProbeName | StoreName | StoreLoose | Rest | Closure | NamedClosure
                | GetterClosure | SetterClosure | Receiver | Arguments | RegisterModule
                | BeginModule | PublishModule | NewNamespace | BindImport | BindExport
                | SealNamespace | MapArgument | LoadCell | StoreCell | InitCell | FreshCells
                | NextCells | Enumerate | NextKey => {
                    self.control(ins)?;
                    continue;
                }
                OpenVars => {
                    self.strings
                        .open_variables(self.calls.eval_environment().ok_or(StorageError::Kind)?)?;
                    continue;
                }
                BeginScript => {
                    self.script = ins.bc();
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
                            == match self.frame.slots()[dst] {
                                Value::Boolean(b) => b,
                                Value::Object(_) => true,
                                v => view(&v, &self.program, &self.strings).truthy(),
                            }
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
            if let Some(output) = scalar::evaluate(ins, slots, &self.program, &self.strings) {
                if self.recycle && self.calls.depth() == 0 {
                    if let Value::String(Key::Dynamic(old)) = slots[dst] {
                        self.previous = Some(old);
                    }
                }
                slots[dst] = output;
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
                    continue;
                }
                GetIndex if !self.strings.collection_due() => match slots[x] {
                    Value::Object(h) if self.calls.global != Some(h) => {
                        self.strings.load_index(h, u32::from(ins.c))?
                    }
                    _ => None,
                },
                Get | GetLiteral if !self.strings.collection_due() => objects::own_literal(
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
                if self.recycle && self.calls.depth() == 0 {
                    if let Value::String(Key::Dynamic(old)) = slots[dst] {
                        self.previous = Some(old);
                    }
                }
                slots[dst] = output;
                continue;
            }
            self.operate(ins)?;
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
pub struct DataModule<'a> {
    pub specifier: &'a str,
    pub exports: &'a [(&'a str, ExportValue<'a>)],
}
