use crate::{Action, Exit, FrameState, Session, Unit};

pub trait Compiler {
    type Code: Executable;
    fn compile(&mut self, unit: &Unit<'_>) -> Option<Self::Code>;
}

/// Policies can only request checked operations. VM completions never
/// traverse the backend. No Rust enum layout is a native ABI.
pub trait Executable {
    fn decide(&self, state: &FrameState<'_>) -> Action;
}

/// An immutable program borrow is the lifetime of this code generation.
/// No guest handles, frame pointers or dynamic code units can be cached.
pub struct Compiled<'p, C> {
    unit: Unit<'p>,
    code: C,
}

impl<'p, C: Executable> Compiled<'p, C> {
    pub fn new(unit: Unit<'p>, compiler: &mut impl Compiler<Code = C>) -> Option<Self> {
        let code = compiler.compile(&unit)?;
        Some(Self { unit, code })
    }

    /// A mismatch declines before polling, charging or touching any slot.
    pub fn run(
        &self,
        session: &mut Session<'_, '_>,
        fuel: &mut u64,
        poll: impl FnMut() -> bool,
    ) -> Option<Exit> {
        let (program, function, entry) = session.candidate()?;
        if !core::ptr::eq(self.unit.program, program)
            || self.unit.pc() != session.position()
            || self.unit.function() != function
            || self.unit.entry() != entry
        {
            return None;
        }
        Some(session.run(fuel, poll, |frame| self.code.decide(frame)))
    }
}
