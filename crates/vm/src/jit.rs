//! Optional safe execution boundary. The task remains the canonical frame.
//! Backends may request a transition but cannot manufacture a completion.
use super::{Op, Program, Slot, Task, Value, managed_root, scalar, taken_target, write_scalar};
use ruvex_bytecode::{Decoded, LiveIn};
mod contract;
pub(crate) use contract::Contracts;
pub use contract::Options;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Function,
    /// The branch has already been charged.
    Backedge {
        branch: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operand {
    Number(f64),
    Boolean(bool),
    Undefined,
    Null,
    /// Index in the current frame only. No heap address escapes.
    Root(u8),
    Literal(u8),
}

/// Read-only view valid until the next commit. All register locations are
/// identity mappings. Environments and parent frames stay in Task::calls.
pub struct FrameState<'a> {
    pub pc: usize,
    pub function: u16,
    pub depth: usize,
    pub handler: Option<(usize, u8)>,
    pub remaining: u64,
    pub instruction: Decoded,
    slots: &'a [Slot],
    live: LiveIn<'a>,
}

impl FrameState<'_> {
    pub fn operand(&self, index: u8) -> Option<Operand> {
        let i = usize::from(index);
        if !self.live.contains(i) {
            return None;
        }
        let slot = self.slots.get(i)?;
        Some(match *slot {
            Value::Number(v) => Operand::Number(v),
            Value::Boolean(v) => Operand::Boolean(v),
            Value::Null => Operand::Null,
            Value::Undefined => Operand::Undefined,
            _ if managed_root(slot).is_some() => Operand::Root(index),
            _ => Operand::Literal(index),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Validate a predicted successor before committing, or let the VM select it.
    Execute(Option<usize>),
    Helper,
    Deopt,
    Yield,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Continue,
    Helper,
    Deopt,
    FuelExhausted,
    Safepoint,
    Backedge,
}

/// Observational only. No API installs an exit into a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pc: usize,
    reason: Reason,
    retired: u64,
}
impl Exit {
    pub fn pc(self) -> usize {
        self.pc
    }
    pub fn reason(self) -> Reason {
        self.reason
    }
    pub fn retired(self) -> u64 {
        self.retired
    }
}

/// Completion values and exceptions must be read through Task::resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Step {
    Advanced,
    Finished,
    FuelExhausted,
    Suspended,
}

/// Exclusive borrow pins the activation throughout each backend call.
/// Only immutable unit zero is eligible. Installed units stay interpreted.
pub struct Session<'t, 'p> {
    task: &'t mut Task<'p>,
}

impl<'t, 'p> Session<'t, 'p> {
    pub fn new(task: &'t mut Task<'p>) -> Self {
        Self { task }
    }

    fn active(&self) -> Option<(u16, usize)> {
        let t = &self.task;
        if t.result.is_some()
            || t.unwinding.is_some()
            || t.waiting_ms.is_some()
            || t.waiting_host
            || t.next_service.is_some()
            || t.calls.in_callback()
            || t.calls.thrown.is_some()
        {
            return None;
        }
        let p = t.program.root_program();
        let id = t.calls.jit_function();
        let i = usize::from(id);
        let f = if i == 0 {
            p.entry()
        } else {
            *p.functions().get(i)?
        };
        let start = f.start as usize;
        let end = p
            .functions()
            .get(i + 1)
            .map_or(p.words().len(), |f| f.start as usize);
        (start..end).contains(&t.pc).then_some((id, start))
    }

    pub fn position(&self) -> usize {
        self.task.pc
    }

    pub fn candidate(&self) -> Option<(&'p Program, u16, Entry)> {
        let (id, start) = self.active()?;
        let entry = self.task.jit_entry?;
        if entry == Entry::Function && self.task.pc != start {
            return None;
        }
        Some((self.task.program.root_program(), id, entry))
    }

    /// One ordinary interpreter slice. Calls, exceptions, waits, completion
    /// values and all effectful operations are owned by run_slice.
    pub fn helper(&mut self, fuel: &mut u64) -> Step {
        if self.task.result.is_some() {
            return Step::Finished;
        }
        if *fuel == 0 {
            return Step::FuelExhausted;
        }
        let mut one = 1;
        let done = self.task.run_slice(&mut one);
        *fuel -= 1 - one;
        if done {
            Step::Finished
        } else if one != 0 || self.task.waiting_host || self.task.waiting_ms.is_some() {
            Step::Suspended
        } else {
            Step::Advanced
        }
    }

    pub fn collect(&mut self) -> Result<super::HeapStats, super::StorageError> {
        self.task.collect()
    }

    pub fn run(
        &mut self,
        fuel: &mut u64,
        mut poll: impl FnMut() -> bool,
        mut decide: impl FnMut(&FrameState<'_>) -> Action,
    ) -> Exit {
        let initial = *fuel;
        let reason = loop {
            if *fuel == 0 {
                break Reason::FuelExhausted;
            }
            let Some((function, _)) = self.active() else {
                break Reason::Deopt;
            };
            let t = &mut self.task;
            if poll() || t.strings.collection_due() {
                break Reason::Safepoint;
            }
            let pc = t.pc;
            let ins = t.program.at(pc).expect("verified pc");
            let slots = t.frame.slots();
            let action = decide(&FrameState {
                pc,
                function,
                depth: t.calls.depth(),
                remaining: *fuel,
                handler: t.program.handler(pc),
                instruction: ins,
                slots,
                live: t.program.live_in(pc).expect("verified pc"),
            });
            let predicted = match action {
                Action::Execute(next) => next,
                Action::Helper => break Reason::Helper,
                Action::Deopt => break Reason::Deopt,
                Action::Yield => break Reason::Continue,
            };
            let dst = usize::from(ins.a);
            let mut next = pc + 1;
            let write = match ins.op {
                Op::Jump | Op::IfTrue | Op::IfFalse => {
                    next = taken_target(ins, next, slots, &t.program, &t.strings).unwrap_or(next);
                    None
                }
                _ => match scalar::evaluate(ins, slots, &t.program, &t.strings) {
                    Some(v) => Some(v),
                    None => break Reason::Helper,
                },
            };
            if predicted.is_some_and(|p| p != next) {
                break Reason::Deopt;
            }
            // No failure or polling between materialization and charging.
            if let Some(output) = write {
                write_scalar(
                    &mut slots[dst],
                    output,
                    t.recycle,
                    &t.calls,
                    &mut t.previous,
                );
            }
            t.pc = next;
            *fuel -= 1;
            t.jit_entry = (next <= pc).then_some(Entry::Backedge { branch: pc });
            if t.jit_entry.is_some() {
                break Reason::Backedge;
            }
        };
        Exit {
            pc: self.task.pc,
            reason,
            retired: initial - *fuel,
        }
    }
}

/// Trusted host compiler. Only verified arithmetic may be committed.
/// This bound limits both guest work and the native output window.
pub const BURST: usize = 32;
/// Absolute output bound for opt-in region backends. Guest fuel is always tighter.
pub const WINDOW: usize = 4 * BURST;
pub trait Accelerator: Send + Sync {
    fn execute(
        &mut self,
        program: &Program,
        step: NumericStep<'_>,
        out: &mut [f64; BURST],
    ) -> usize;
    /// Only the VM knows how many returned writes it accepted.
    fn committed(&mut self, paid: usize, requested: usize, entry: Option<Entry>);
    fn configure(&mut self, _phase: u8) {}
    fn wide(&self) -> bool {
        false
    }
    fn execute_window(
        &mut self,
        _p: &Program,
        _step: NumericStep<'_>,
        _out: &mut [f64; WINDOW],
    ) -> usize {
        0
    }
    fn classify(&self) -> bool {
        false
    }
    fn filter_sites(&self) -> bool {
        false
    }
    fn options(&self) -> Option<Options> {
        None
    }
    fn sites(&self, _visit: &mut dyn FnMut(usize)) {}
    fn contracted(&mut self, _count: usize) {}
    fn observing(&self) -> bool {
        false
    }
    fn measure(&mut self, _paid: Option<usize>) {}
    fn available(&mut self, _function: u16, _pc: usize, _entry: Option<Entry>) -> bool {
        true
    }
    fn sparse_args(&self) -> bool {
        false
    }
    fn guarded_calls(&self) -> bool {
        false
    }
    fn execute_leaf(
        &mut self,
        p: &Program,
        _site: CallSite,
        step: NumericStep<'_>,
        out: &mut [f64; BURST],
    ) -> usize {
        self.execute(p, step, out)
    }
    fn calls(&self) -> bool {
        false
    }
    fn admit_call(&mut self, _program: &Program, _call: CallSite) -> bool {
        false
    }
    fn returned(&mut self, _steps: usize) {}
    fn transfer(&self, _recursive: bool) -> bool {
        false
    }
    fn entered(&mut self, _recursive: bool) {}
    fn fused(&mut self, _words: u64) {}
    fn safepoint(&mut self, _pc: usize, _roots: usize, _error: bool) {}
    fn helper_paid(&mut self) {}
    fn bridge(&self) -> u8 {
        0
    }
    fn extended(&self) -> bool {
        false
    }
    fn control(&self) -> bool {
        false
    }
    fn elide_unchanged(&self) -> bool {
        false
    }
    fn freeze(&mut self);
    fn stats(&self) -> Stats;
}
/// Arguments and results remain in VM-owned frames. A call site carries
/// identities, never object pointers or a cached dynamic target.
#[derive(Clone, Copy)]
pub struct CallSite {
    pub pc: usize,
    pub caller: u16,
    pub callee: u16,
    pub depth: usize,
    pub fuel: u64,
}
pub struct NumericStep<'a> {
    pub function: u16,
    pub pc: usize,
    pub entry: Option<Entry>,
    pub limit: usize,
    slots: &'a [Slot],
}
impl NumericStep<'_> {
    /// No heap reference crosses this boundary. The VM validates the
    /// static kind again when committing each result.
    pub fn load_inputs(&self, registers: &[u8], bank: &mut [f64], live: Option<LiveIn<'_>>) {
        for &r in registers {
            let i = r as usize;
            if live.as_ref().is_some_and(|l| !l.contains(i)) {
                continue;
            }
            bank[i] = match self.slots.get(i) {
                Some(Value::Number(x)) => *x,
                Some(Value::Boolean(b)) => u8::from(*b) as f64,
                _ => 0.,
            }
        }
    }
    pub fn scalar(&self, r: u8) -> Option<f64> {
        match self.slots.get(usize::from(r))? {
            Value::Boolean(b) => Some(u8::from(*b) as f64),
            _ => self.number(r),
        }
    }
    pub fn number(&self, r: u8) -> Option<f64> {
        match self.slots.get(usize::from(r))? {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub timing: [u128; 4],
    pub misses: [u64; 4],
    pub retired: u64,
    pub entries: u64,
    pub deopts: u64,
    pub osr: u64,
    pub bytes: usize,
    pub metadata: usize,
    pub fused_words: u64,
    pub rejected: [u64; 3],
    pub contracted: u64,
    pub paths: [u64; 10],
    pub probes: u64,
    pub boundary_ns: [u128; 2],
    pub miss_ns: u128,
    pub refused: [u64; 6],
    pub lengths: [u64; 32],
    pub long_lengths: [[u64; 32]; 3],
    pub transfers: u64,
    pub compile_units: u64,
    pub compile_words: u64,
    pub helper_exceptions: u64,
    pub root_visits: u64,
    pub helpers: u64,
    pub linked_calls: u64,
    pub call_sites: u64,
    pub frames: u64,
    pub static_calls: u64,
    pub native_calls: u64,
    pub recursive_entries: u64,
    pub summaries: u64,
    pub compile_ns: u128,
    pub functions: usize,
}

#[derive(Default)]
pub(super) struct Routing {
    enabled: bool,
    paths: [u64; 10],
    sites: Option<alloc::vec::Vec<u64>>,
}
impl Routing {
    pub(super) fn permits(&mut self, pc: usize) -> bool {
        let Some(bits) = &self.sites else { return true };
        let ok = bits.get(pc / 64).is_some_and(|b| b & (1 << (pc % 64)) != 0);
        if !ok && self.enabled {
            self.paths[0] += 1;
        }
        ok
    }
}
impl Task<'_> {
    /// Each installation creates a fresh task-local cache. There is no
    /// extraction or reuse API for a previously bound accelerator.
    pub fn install_accelerator<A: Accelerator + Default + 'static>(&mut self) {
        self.routing = Routing::default();
        self.contracts = None;
        self.wide_native = false;
        self.observe_native = false;
        self.accelerator = Some(alloc::boxed::Box::<A>::default());
    }
    pub fn install_experiment<A: Accelerator + Default + 'static>(&mut self, phase: u8) {
        let mut a = alloc::boxed::Box::<A>::default();
        a.configure(phase);
        self.routing = Routing::default();
        self.contracts = None;
        self.routing.enabled = a.classify();
        self.wide_native = a.wide();
        self.observe_native = a.observing();
        self.accelerator = Some(a);
    }
    pub fn freeze_accelerator(&mut self) {
        if let Some(a) = &mut self.accelerator {
            a.freeze();
            let words = self.program.root_program().words().len();
            if a.filter_sites() && words <= 1 << 20 {
                let mut map = alloc::vec![0u64;words.div_ceil(64)];
                a.sites(&mut |pc| {
                    if pc < words {
                        map[pc / 64] |= 1 << (pc % 64);
                    }
                });
                self.routing.sites = Some(map);
            }
            self.contracts = Contracts::new(self.program.root_program(), a.as_ref());
        }
    }
    pub fn accelerator_stats(&self) -> Stats {
        let mut stats = self
            .accelerator
            .as_ref()
            .map_or_else(Stats::default, |a| a.stats());
        stats.paths = self.routing.paths;
        stats.metadata += self.routing.sites.as_ref().map_or(0, |v| 8 * v.capacity())
            + self.contracts.as_ref().map_or(0, Contracts::metadata);
        stats
    }
    /// Nonallocating shared-helper ABI. Only pure VM operations may run
    /// here. A miss leaves PC, frame and fuel untouched.
    pub(super) fn bridge_scalar(&mut self, ins: Decoded) -> bool {
        use Op::*;
        let min = match ins.op {
            Null | Empty => 1,
            IsNullish | Copy => 2,
            Rem | BitNot | BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => 3,
            Equal | NotEqual | ToNumeric
                if !self.accelerator.as_ref().is_some_and(|a| a.extended()) =>
            {
                3
            }
            Get | GetLiteral | GetIndex => 4,
            Text | BigInt | Not => 5,
            _ => return false,
        };
        let level = self.accelerator.as_ref().map_or(0, |a| a.bridge());
        if level < min || self.strings.collection_due() || Session::new(self).active().is_none() {
            return false;
        }
        let slots = self.frame.slots();
        let x = ins.b as usize;
        // Read-only direct helpers do not invoke user code. On a miss or
        // error dispatch the original word with the original budget.
        let value = match ins.op {
            Get | GetLiteral => super::objects::read_direct(
                &self.strings,
                &mut self.hints,
                &self.program,
                self.calls.global,
                slots[x],
                if ins.op == GetLiteral {
                    Value::String(super::Key::Literal(self.program.literal(self.pc, ins.c)))
                } else {
                    slots[ins.c as usize]
                },
            )
            .ok()
            .flatten(),
            GetIndex => match slots[x] {
                Value::Object(h) if Some(h) != self.calls.global => {
                    self.strings.load_index(h, ins.c as u32).ok().flatten()
                }
                _ => None,
            },
            _ => scalar::evaluate(ins, slots, &self.program, &self.strings),
        };
        let Some(value) = value else { return false };
        write_scalar(
            &mut slots[ins.a as usize],
            value,
            self.recycle,
            &self.calls,
            &mut self.previous,
        );
        self.pc += 1;
        self.accelerator.as_mut().unwrap().helper_paid();
        true
    }
    /// A call can allocate or throw. Preserve the canonical frame and
    /// count live roots before the VM transfer. Never retain any handle.
    pub(super) fn bridge_call(&mut self, ins: Decoded) -> Result<(), super::Failure> {
        let pc = self.pc - 1;
        let level = self.accelerator.as_ref().map_or(0, |a| a.bridge());
        let guarded = self.accelerator.as_ref().is_some_and(|a| a.guarded_calls());
        if (level < 5 && !guarded) || pc >= self.program.root_program().words().len() {
            return self.control(ins);
        }
        let mut roots = 0;
        if (level >= 6 || guarded)
            && let Some(live) = self.program.live_in(pc)
        {
            for (i, v) in self.frame.slots().iter().enumerate() {
                if live.contains(i) && managed_root(v).is_some() {
                    roots += 1
                }
            }
        }
        let result = self.control(ins);
        if let Some(a) = self.accelerator.as_mut() {
            a.helper_paid();
            if guarded && result.is_err() {
                // The caller's Call is paid. No stale OSR continuation may
                // survive an exceptional transfer into the VM unwinder.
                self.jit_entry = None;
            }
            if level >= 6 || guarded {
                a.safepoint(pc, roots, result.is_err());
            }
        }
        result
    }
    /// The VM has already established the new activation and charged
    /// Call. Transfer through the iterative dispatcher, never native stack
    /// recursion. A rejected entry has no guest-visible effect.
    pub(super) fn transfer_call(&mut self, caller: u16, budget: &mut u64) -> bool {
        if *budget == 0 || self.jit_entry != Some(Entry::Function) {
            return false;
        }
        let recursive = caller == self.calls.jit_function();
        if !self
            .accelerator
            .as_ref()
            .is_some_and(|a| a.transfer(recursive))
        {
            return false;
        }
        let Some((_, _, entry)) = Session::new(self).candidate() else {
            return false;
        };
        let Some(d) = self.program.at(self.pc) else {
            return false;
        };
        let paid = self.try_native(d, Some(entry), *budget);
        if paid != 0 {
            *budget -= paid as u64;
            self.accelerator.as_mut().unwrap().entered(recursive);
        }
        paid == 0
    }
    pub(super) fn try_native(&mut self, ins: Decoded, entry: Option<Entry>, fuel: u64) -> usize {
        if self.routing.enabled {
            let paid = self.attempt_native(ins, entry, fuel);
            use Op::*;
            let bucket = if paid == 0 {
                if self.strings.collection_due() {
                    1
                } else if matches!(ins.op, Call | CallList) {
                    2
                } else if eligible(ins.op)
                    || matches!(
                        ins.op,
                        True | False | Jump | IfTrue | IfFalse | Equal | NotEqual | ToNumeric
                    )
                {
                    3
                } else {
                    4
                }
            } else if paid as u64 == fuel {
                5
            } else if paid == WINDOW {
                6
            } else {
                match self.program.at(self.pc).map(|d| d.op) {
                    Some(Call | CallList) => 7,
                    Some(Return) => 8,
                    _ => 9,
                }
            };
            self.routing.paths[bucket] += 1;
            return paid;
        }
        if !self.observe_native {
            return self.attempt_native(ins, entry, fuel);
        }
        self.accelerator.as_mut().unwrap().measure(None);
        let paid = self.attempt_native(ins, entry, fuel);
        self.accelerator.as_mut().unwrap().measure(Some(paid));
        paid
    }
    fn attempt_native(&mut self, ins: Decoded, entry: Option<Entry>, fuel: u64) -> usize {
        if !(eligible(ins.op)
            || (matches!(ins.op, Op::Equal | Op::NotEqual | Op::ToNumeric)
                && self.accelerator.as_ref().is_some_and(|a| a.extended()))
            || (matches!(
                ins.op,
                Op::True | Op::False | Op::IfTrue | Op::IfFalse | Op::Jump
            ) && self.accelerator.as_ref().is_some_and(|a| a.control())))
            || self.strings.collection_due()
        {
            return 0;
        }
        let id = self.calls.jit_function();
        if !self
            .accelerator
            .as_mut()
            .is_some_and(|a| a.available(id, self.pc, entry))
        {
            return 0;
        }
        let Some((function, _)) = Session::new(self).active() else {
            return 0;
        };
        let slots = self.frame.slots();
        let limit = fuel.min(if self.wide_native { WINDOW } else { BURST } as u64) as usize;
        let step = NumericStep {
            function,
            pc: self.pc,
            entry,
            limit,
            slots,
        };
        let mut out = [0.; WINDOW];
        let p = self.program.root_program();
        let count = self.accelerator.as_mut().map_or(0, |a| {
            if self.wide_native {
                a.execute_window(p, step, &mut out)
            } else {
                a.execute(p, step, (&mut out[..BURST]).try_into().unwrap())
            }
        });
        if count == 0 {
            return 0;
        }
        let paid = if count > limit {
            0
        } else if let Some(n) = self.commit_region(&out[..count]) {
            self.accelerator.as_mut().unwrap().contracted(n);
            n
        } else {
            self.apply_native(&out[..count])
        };
        self.accelerator
            .as_mut()
            .expect("installed backend")
            .committed(paid, count, entry);
        paid
    }
    fn apply_native(&mut self, out: &[f64]) -> usize {
        use Op::*;
        let slots = self.frame.slots();
        let p = self.program.root_program();
        let elide = self
            .accelerator
            .as_ref()
            .is_some_and(|a| a.elide_unchanged());
        for (offset, &n) in out.iter().enumerate() {
            let Some(d) = p.at(self.pc) else {
                return offset;
            };
            if matches!(d.op, Jump | IfTrue | IfFalse) {
                // The machine supplies a direction, never an arbitrary PC.
                // Revalidate in the canonical frame before paying the edge.
                if d.op != Jump && !matches!(slots[usize::from(d.a)], Value::Boolean(_)) {
                    return offset;
                }
                let end = self.pc + 1;
                let taken = taken_target(d, end, slots, &self.program, &self.strings);
                if (n != 0.) != taken.is_some() {
                    return offset;
                }
                let next = taken.unwrap_or(end);
                self.jit_entry = (next < end).then_some(Entry::Backedge { branch: self.pc });
                self.pc = next;
                continue;
            }
            if !eligible(d.op) && !matches!(d.op, True | False | Equal | NotEqual | ToNumeric) {
                return offset;
            }
            let Some((mut inputs, _)) = d.register_effects() else {
                return offset;
            };
            if !inputs.all(|r| matches!(slots[usize::from(r)], Value::Number(_))) {
                return offset;
            }
            let output = match d.op {
                True => Value::Boolean(true),
                False => Value::Boolean(false),
                Less | Greater | AtMost | AtLeast | StrictEq | StrictNe | Equal | NotEqual => {
                    Value::Boolean(n != 0.)
                }
                _ => Value::Number(n),
            };
            #[cfg(debug_assertions)]
            {
                let expected =
                    scalar::evaluate(d, slots, &self.program, &self.strings).expect("pure numeric");
                debug_assert!(match (expected, output) {
                    (Value::Number(a), Value::Number(b)) =>
                        a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
                    (Value::Boolean(a), Value::Boolean(b)) => a == b,
                    _ => false,
                });
            }
            self.pc += 1;
            self.jit_entry = None;
            // An identical primitive has no heap recycling or alias effects.
            if elide
                && match (slots[usize::from(d.a)], output) {
                    (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
                    (Value::Boolean(a), Value::Boolean(b)) => a == b,
                    _ => false,
                }
            {
                continue;
            }
            write_scalar(
                &mut slots[usize::from(d.a)],
                output,
                self.recycle,
                &self.calls,
                &mut self.previous,
            );
        }
        out.len()
    }
}
fn eligible(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Constant
            | Copy
            | Negate
            | Positive
            | Increment
            | Decrement
            | Plus
            | Minus
            | Times
            | Quotient
            | Less
            | Greater
            | AtMost
            | AtLeast
            | StrictEq
            | StrictNe
    )
}

/// VM-owned leaf trampoline. An unsuccessful attempt may touch only
/// scratch registers and compiler state. The caller and budget stay intact.
pub(super) fn invoke_leaf(
    backend: &mut dyn Accelerator,
    p: &Program,
    site: CallSite,
    inputs: &[Slot],
    slots: &mut [Slot],
) -> Option<(Slot, u64)> {
    use Op::*;
    if !backend.admit_call(p, site) {
        return None;
    }
    let f = p.functions().get(usize::from(site.callee))?;
    let start = f.start as usize;
    let end = p
        .functions()
        .get(usize::from(site.callee) + 1)
        .map_or(p.words().len(), |f| f.start as usize);
    let len = end.checked_sub(start + 1)?;
    if !(1..=BURST).contains(&len) || site.fuel <= len as u64 || f.slots as usize > slots.len() {
        return None;
    }
    let ret = p.at(end - 1)?;
    if ret.op != Return {
        return None;
    }
    for pc in start..end - 1 {
        let d = p.at(pc)?;
        if !eligible(d.op) && !matches!(d.op, True | False) {
            return None;
        }
    }
    let mut out = [0.; BURST];
    if backend.sparse_args()
        && let Some(live) = p.live_in(start)
    {
        for (r, &v) in inputs.iter().enumerate() {
            if live.contains(r) {
                slots[r] = v;
            }
        }
    } else {
        slots[..inputs.len()].copy_from_slice(inputs);
    }
    let used = backend.execute_leaf(
        p,
        site,
        NumericStep {
            function: site.callee,
            pc: start,
            entry: Some(Entry::Function),
            limit: len,
            slots,
        },
        &mut out,
    );
    if used == 0 {
        return None;
    }
    let value = (|| {
        if used != len {
            return None;
        }
        for (i, &n) in out[..len].iter().enumerate() {
            let d = p.at(start + i)?;
            if !d
                .register_effects()?
                .0
                .all(|r| matches!(slots[r as usize], Value::Number(_)))
            {
                return None;
            }
            slots[d.a as usize] = match d.op {
                True | False | Less | Greater | AtMost | AtLeast | StrictEq | StrictNe | Equal
                | NotEqual => Value::Boolean(n != 0.),
                _ => Value::Number(n),
            };
        }
        Some(slots[ret.a as usize])
    })();
    backend.committed(
        if value.is_some() { used } else { 0 },
        used,
        Some(Entry::Function),
    );
    let v = value?;
    backend.returned(used);
    Some((v, len as u64 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspended_and_dynamic_frames_stay_with_the_vm() {
        let program = || {
            Program::verify(
                1,
                alloc::vec![Op::True.abc(0, 0, 0), Op::Return.abc(0, 0, 0)],
                alloc::vec![],
            )
            .unwrap()
        };
        let p = program();
        let mut t = Task::start(&p, 4096).unwrap();
        let mut fuel = 2;
        t.waiting_host = true;
        let mut s = Session::new(&mut t);
        assert!(s.candidate().is_none());
        assert_eq!(s.helper(&mut fuel), Step::Suspended);
        assert_eq!(
            s.run(&mut fuel, || false, |_| panic!()).reason(),
            Reason::Deopt
        );
        t.waiting_host = false;
        t.program.install(program(), None).unwrap();
        t.pc = p.words().len();
        let mut s = Session::new(&mut t);
        assert!(s.candidate().is_none());
        assert_eq!(
            s.run(&mut fuel, || false, |_| panic!()).reason(),
            Reason::Deopt
        );
        assert_eq!(fuel, 2);
    }

    #[test]
    fn wrong_direction_commits_only_the_valid_prefix() {
        use Op::*;
        let p = Program::verify(
            1,
            alloc::vec![
                True.abc(0, 0, 0),
                IfTrue.branch(0, 1).unwrap(),
                False.abc(0, 0, 0),
                Return.abc(0, 0, 0)
            ],
            alloc::vec![],
        )
        .unwrap();
        let mut task = Task::start(&p, 4096).unwrap();
        assert_eq!(task.apply_native(&[1., 0., 0.]), 1);
        assert_eq!(task.pc, 1);
        assert_eq!(task.apply_native(&[1.]), 1);
        assert_eq!(task.pc, 3);
    }
}
