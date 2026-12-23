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
// Two bounded, task-local direct eval entries. No heap handles or values
// from a previous activation are retained here.
pub(super) struct EvalKey {
    site: usize,
    source: EvalText,
    pub(super) encoded_len: usize,
    pub(super) aliases: Vec<(u8, u8, bool)>,
}
enum EvalText {
    Inline { data: [u16; 12], len: u8 },
    Long(Vec<u16>),
}
impl EvalText {
    fn units(&self) -> &[u16] {
        match self {
            Self::Inline { data, len } => &data[..usize::from(*len)],
            Self::Long(data) => data,
        }
    }
}
impl EvalKey {
    pub fn new(
        site: usize,
        units: &[u16],
        encoded_len: usize,
        aliases: Vec<(u8, u8, bool)>,
        program: &Program,
    ) -> Option<Self> {
        if units.len() > 128
            || program.words().len() > 128
            || program.functions().len() > 1
            || program.words().iter().any(|&word| {
                matches!(
                    Decoded::decode(word).map(|d| d.op),
                    Some(Op::TemplateObject | Op::PrivateName)
                )
            })
        {
            return None;
        }
        let source = if units.len() <= 12 {
            let mut data = [0; 12];
            data[..units.len()].copy_from_slice(units);
            EvalText::Inline {
                data,
                len: units.len() as u8,
            }
        } else {
            let mut data = Vec::new();
            data.try_reserve_exact(units.len()).ok()?;
            data.extend_from_slice(units);
            EvalText::Long(data)
        };
        Some(Self {
            site,
            source,
            encoded_len,
            aliases,
        })
    }
}

pub(super) struct Code<'p> {
    root: &'p Program,
    extra: Vec<Unit>,
    functions: Vec<Function>,
    pub remaining: usize,
    eval: [Option<(EvalKey, u16)>; 2],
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
            eval: [None, None],
        }
    }
    fn admission(&self, program: &Program) -> Result<(Base, usize), StorageError> {
        let base = self.extra.last().map_or_else(
            || Base::default().after(self.root),
            |u| u.base.after(&u.program),
        );
        base.after(program).check()?;
        // The charge includes the function index and per-word verifier tables.
        let cost = core::mem::size_of::<Unit>()
            + program.synthetic_bytes()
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
        Ok((base, remaining))
    }

    pub(super) fn check_transient(&self, program: &Program) -> Result<(), StorageError> {
        self.admission(program).map(|_| ())
    }

    pub(super) fn cached_eval(&self, site: usize, units: &[u16]) -> Option<(u16, &EvalKey)> {
        self.eval.iter().flatten().find_map(|(key, index)| {
            (key.site == site && key.source.units() == units).then_some((*index, key))
        })
    }

    /// Publish all address ranges together, after checking the complete unit.
    pub fn install(&mut self, program: Program, key: Option<EvalKey>) -> Result<u16, StorageError> {
        let (base, remaining) = self.admission(&program)?;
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
        if let Some(key) = key {
            self.eval[1] = self.eval[0].replace((key, base.function as u16));
        }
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
    #[cfg(feature = "jit")]
    pub(super) fn root_program(&self) -> &'p Program {
        self.root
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
            EvalScope | TextModule | BytesModule | RegisterModule | DeclareName | InitName
            | Text | RegExpLiteral | TemplateObject | LoadGlobal | StoreGlobal
            | StrictStoreGlobal | ProbeGlobal | MissingGlobal | LoadName | DeleteName
            | ScopedLoad | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut | ProbeScope
            | ShadowsScope | CaptureLoose | ResolveLoose | MissingName | ProbeName | StoreName
            | PutLoose | StoreLoose => base.text,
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
    #[inline]
    pub fn direct_result(&self, id: u16) -> bool {
        if usize::from(id) < self.root.functions().len() {
            return self.root.direct_result(id);
        }
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.direct_result(id - b.function as u16)
    }
    #[inline]
    pub fn has_nonterminal_write(&self, id: u16) -> bool {
        if usize::from(id) < self.root.functions().len() {
            return self.root.has_nonterminal_write(id);
        }
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.has_nonterminal_write(id - b.function as u16)
    }
    #[inline]
    pub fn writes_cell(&self, id: u16) -> bool {
        if usize::from(id) < self.root.functions().len() {
            return self.root.writes_cell(id);
        }
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.writes_cell(id - b.function as u16)
    }
    pub fn function_units(&self, id: u16) -> Option<impl Iterator<Item = u16> + Clone + use<'_>> {
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.function_units(id - b.function as u16)
    }
    pub fn function_source(&self, id: u16) -> Option<&str> {
        let (p, b) = self.locate(id.into(), |b| b.function);
        p.function_source(id - b.function as u16)
    }
    // Template tables contain local string indices even when the instruction
    // addressing the table has already been relocated.
    pub fn template_table(&self, site: u16) -> Option<(&[u16], u16)> {
        let (p, b) = self.locate(site.into(), |b| b.text);
        let base = u16::try_from(b.text).ok()?;
        Some((p.text(site.checked_sub(base)?)?, base))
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
        self.root.constant(id).or_else(|| self.dynamic_constant(id))
    }
    #[inline(never)]
    fn dynamic_constant(&self, id: u16) -> Option<f64> {
        let (p, b) = self.locate(id.into(), |b| b.number);
        p.constant(id - b.number as u16)
    }
}
