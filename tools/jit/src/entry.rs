use core::ops::Range;
use ruvex_bytecode::{Decoded, Op, Program};

use crate::Entry;

/// A compilation request includes the whole enclosing function even at OSR.
/// A backedge target is a candidate, not proof that the frame can enter it.
#[derive(Clone)]
pub struct Unit<'p> {
    pub(crate) program: &'p Program,
    function: u16,
    range: Range<usize>,
    entry: Entry,
    pc: usize,
}

impl<'p> Unit<'p> {
    pub fn new(program: &'p Program, function: u16, entry: Entry) -> Option<Self> {
        let functions = program.functions();
        let index = usize::from(function);
        let start = if index == 0 {
            program.entry().start
        } else {
            functions.get(index)?.start
        } as usize;
        let end = functions
            .get(index + 1)
            .map_or(program.words().len(), |f| f.start as usize);
        let range = start..end;
        let pc = match entry {
            Entry::Function => start,
            Entry::Backedge { branch } => {
                let d = program.at(branch)?;
                if !range.contains(&branch) || !matches!(d.op, Op::Jump | Op::IfTrue | Op::IfFalse)
                {
                    return None;
                }
                let target = branch
                    .checked_add(1)?
                    .checked_add_signed(d.displacement() as isize)?;
                if target > branch || !range.contains(&target) {
                    return None;
                }
                target
            }
        };
        Some(Self {
            program,
            function,
            range,
            entry,
            pc,
        })
    }

    pub fn function(&self) -> u16 {
        self.function
    }
    pub fn entry(&self) -> Entry {
        self.entry
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
    pub fn instruction(&self, pc: usize) -> Option<Decoded> {
        if self.range.contains(&pc) {
            self.program.at(pc)
        } else {
            None
        }
    }
    /// Required values for an exit before this instruction. The VM owns
    /// additional roots such as environments and pending completions.
    pub fn live_in(&self, pc: usize) -> Option<ruvex_bytecode::LiveIn<'p>> {
        self.instruction(pc)?;
        self.program.live_in(pc)
    }
    pub fn constant(&self, index: u16) -> Option<f64> {
        self.program.constant(index)
    }
}
