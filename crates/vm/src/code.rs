//! Task-local address space for independently verified register programs.
//! Unit zero is borrowed. Installing a unit never mutates existing bytecode.
use alloc::vec::Vec;
use ruvex_bytecode::{Decoded, Function, LiveIn, MAX_CONSTANTS, MAX_WORDS, Op, Program};
use ruvex_heap::StorageError;
#[derive(Clone, Copy, Default)]
struct Base {
    pc: usize,
    function: usize,
    text: usize,
    integer: usize,
    number: usize,
}
struct Unit {
    base: Base,
    program: Program,
}
pub(super) struct Code<'p> {
    root: &'p Program,
    extra: Vec<Unit>,
    functions: Vec<Function>,
    pub remaining: usize,
}
impl Base {
    fn after(self, p: &Program) -> Self {
        Self {
            pc: self.pc + p.words().len(),
            function: self.function + p.functions().len().max(1),
            text: self.text + p.strings().len(),
            integer: self.integer + p.integers().len(),
            number: self.number + p.numbers().len(),
        }
    }
    fn check(self) -> Result<(), StorageError> {
        if self.pc > MAX_WORDS
            || [self.function, self.text, self.integer, self.number]
                .iter()
                .any(|&n| n > MAX_CONSTANTS)
        {
            return Err(StorageError::Limit);
        }
        Ok(())
    }
}
impl<'p> Code<'p> {
    pub fn new(root: &'p Program) -> Self {
        Self {
            root,
            extra: Vec::new(),
            functions: Vec::new(),
            remaining: 8 << 20,
        }
    }
    /// Publish all address ranges together, after checking the complete unit.
    pub fn install(&mut self, program: Program) -> Result<u16, StorageError> {
        let base = self.extra.last().map_or_else(
            || Base::default().after(self.root),
            |u| u.base.after(&u.program),
        );
        base.after(&program).check()?;
        // The charge includes the function index and per-word verifier tables.
        let cost = core::mem::size_of::<Unit>()
            + program.map_bytes()
            + program.words().len() * 12
            + program.numbers().len() * 8
            + program.functions().len() * (2 * core::mem::size_of::<Function>() + 16)
            + program
                .strings()
                .iter()
                .map(|v| core::mem::size_of_val(v) + v.capacity() * 2)
                .sum::<usize>()
            + program
                .integers()
                .iter()
                .map(|v| core::mem::size_of_val(v) + v.capacity() * 4)
                .sum::<usize>()
            + program.function_text().map_or(0, |t| t.text.capacity())
            + if self.extra.is_empty() {
                base.function * core::mem::size_of::<Function>()
            } else {
                0
            };
        let remaining = self
            .remaining
            .checked_sub(cost)
            .ok_or(StorageError::Limit)?;
        self.extra
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        let n = program.functions().len().max(1);
        self.functions
            .try_reserve(if self.extra.is_empty() {
                base.function + n
            } else {
                n
            })
            .map_err(|_| StorageError::Allocation)?;
        if self.extra.is_empty() {
            self.functions.push(self.root.entry());
            self.functions
                .extend_from_slice(self.root.functions().get(1..).unwrap_or_default());
        }
        for mut f in
            core::iter::once(program.entry()).chain(program.functions().iter().skip(1).copied())
        {
            f.start += base.pc as u32;
            f.parent += base.function as u16;
            self.functions.push(f);
        }
        self.extra.push(Unit { base, program });
        self.remaining = remaining;
        Ok(base.function as u16)
    }
    #[inline]
    pub fn functions(&self) -> &[Function] {
        if self.extra.is_empty() {
            self.root.functions()
        } else {
            &self.functions
        }
    }
    pub fn next_function(&self) -> Result<u16, StorageError> {
        self.functions()
            .len()
            .max(1)
            .checked_add(1)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(StorageError::Limit)
    }
    fn locate(&self, index: usize, start: impl Fn(Base) -> usize) -> (&Program, Base) {
        let n = self.extra.partition_point(|u| start(u.base) <= index);
        if n == 0 {
            (self.root, Base::default())
        } else {
            let u = &self.extra[n - 1];
            (&u.program, u.base)
        }
    }
    #[inline]
    pub fn at(&self, pc: usize) -> Option<Decoded> {
        if pc < self.root.words().len() {
            return self.root.at(pc);
        }
        self.dynamic_word(pc)
    }
    #[inline(never)]
    fn dynamic_word(&self, pc: usize) -> Option<Decoded> {
        use Op::*;
        let (p, base) = self.locate(pc, |b| b.pc);
        let mut d = p.at(pc - base.pc)?;
        let offset = match d.op {
            Constant => base.number,
            BigInt => base.integer,
            Closure | NamedClosure | GetterClosure | SetterClosure => base.function,
            EvalScope | RegisterModule | DeclareName | InitName | Text | RegExpLiteral
            | TemplateObject | LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal
            | MissingGlobal | LoadName | DeleteName | ScopedLoad | ScopedStore | ScopedDelete
            | ScopedResolve | ScopedPut | ProbeScope | MissingName | ProbeName | StoreName
            | StoreLoose => base.text,
            _ => return Some(d),
        };
        [d.b, d.c] = d.bc().checked_add(offset as u16)?.to_le_bytes();
        Some(d)
    }
    pub fn literal(&self, pc: usize, id: u8) -> u16 {
        let base = if pc < self.root.words().len() {
            0
        } else {
            self.locate(pc, |b| b.pc).1.text
        };
        (base + usize::from(id)) as u16
    }
    pub fn raw(&self, pc: usize, n: usize) -> Option<&[u32]> {
        let (p, b) = self.locate(pc, |b| b.pc);
        p.words().get(pc - b.pc..pc - b.pc + n)
    }
    pub fn handler(&self, pc: usize) -> Option<(usize, u8)> {
        let (p, b) = self.locate(pc, |b| b.pc);
        p.handler(pc - b.pc).map(|(target, r)| (target + b.pc, r))
    }
    pub fn live_in(&self, pc: usize) -> Option<LiveIn<'_>> {
        let (p, b) = self.locate(pc, |b| b.pc);
        p.live_in(pc - b.pc)
    }
    pub fn tail_call(&self, pc: usize) -> bool {
        let (p, b) = self.locate(pc, |b| b.pc);
        p.tail_call(pc - b.pc)
    }
    pub fn observes_arguments(&self, id: u16) -> bool {
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.observes_arguments(id - b.function as u16)
    }
    pub fn function_source(&self, id: u16) -> Option<&str> {
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.function_source(id - b.function as u16)
    }
    pub fn text(&self, id: u16) -> Option<&[u16]> {
        let (p, b) = self.locate(id.into(), |b| b.text);
        p.text(id - b.text as u16)
    }
    pub fn integer(&self, id: u16) -> Option<&[u32]> {
        let (p, b) = self.locate(id.into(), |b| b.integer);
        p.integer(id - b.integer as u16)
    }
    pub fn constant(&self, id: u16) -> Option<f64> {
        let (p, b) = self.locate(id.into(), |b| b.number);
        p.constant(id - b.number as u16)
    }
}
