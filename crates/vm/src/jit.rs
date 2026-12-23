//! Optional safe execution boundary. The task remains the canonical frame.
//! Backends may request a transition but cannot manufacture a completion.
use super::{Op, Program, Slot, Task, Value, managed_root, scalar, taken_target, write_scalar};
use ruvex_bytecode::{Decoded, LiveIn};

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
}
