//! Checked wordcode. The initial narrow format refuses all extensions.
#![no_std]
extern crate alloc;
pub mod linked;
mod liveness;
use alloc::vec::Vec;
pub use liveness::LiveIn;

pub const MAX_WORDS: usize = 262_144;
pub const MAX_SLOTS: u16 = 256;
/// Upper bound on the number of element probes charged to one array guard.
pub const MAX_ARRAY_PREFIX: u8 = 16;
pub const MAX_CONSTANTS: usize = 65_536;
pub const MAX_LIMBS: usize = 1 << 18;
pub const MAX_UNITS: usize = 1 << 20;
/// Aggregate UTF-8 budget shared by all functions, including nested ones.
pub const MAX_SOURCE_BYTES: usize = 64 << 20;
pub const MAX_FUNCTION_BYTES: usize = 1 << 16;
pub const MAX_LARGE_FUNCTION_BYTES: usize = 4 << 20;

// Append-only within this image version. One list defines both the
// discriminants and the checked decoder, so a new variant cannot be omitted.
macro_rules! instructions{
    ($($op:ident),+ $(,)?)=>{
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u8)]
        pub enum Op{$($op),+}
        impl Op{
            /// Complete instruction inventory in wire order.
            pub const ALL: &'static [Self] = &[$(Self::$op),+];
            #[inline]
            fn parse(id:u8)->Option<Self>{
                // Match wire discriminants directly without loading a second opcode.
                #[allow(non_upper_case_globals)]
                mod wire { $(pub const $op:u8=super::Op::$op as u8;)+ }
                match id { $(wire::$op=>Some(Self::$op),)+ _=>None }
            }
        }
    };
}
instructions! {
    Constant, Text, Empty, Null, True, False, Copy, Negate, Positive, Not, Plus, Minus,
    Times, Quotient, Rem, Less, Greater, AtMost, AtLeast, StrictEq, StrictNe, IfFalse,
    Jump, Return, BigInt, BitNot, BitAnd, BitOr, BitXor, ShiftLeft, ShiftRight, LogicalRight,
    Equal, NotEqual, Raise, Get,
    NewObject, Define, Set, StrictSet, SetPrototype, Has, Delete, StrictDelete, ToKey,
    ToNumeric, Increment, Decrement, Spread, Power, Closure, Call, LoadCell, InitCell, StoreCell, Receiver, Getter, Setter, Construct, Arguments, MapArgument,
    NewArray, Elide, Append, Extend, Rest, CallList, ConstructList, LoadGlobal, StoreGlobal, TypeOf, Guard, Throw, InstanceOf, FreshCells, NextCells,
    BeginScript, DeclareName, InitName, LoadName, ProbeName, StoreName, StoreLoose,
    NamedClosure, GetterClosure, SetterClosure, Enumerate, NextKey, ReferenceKey, IteratorKey, RequireObject, SpreadExcept, ArrayPrefix, GetIndex, GetLiteral, ClassMethod, ClassGetter, ClassSetter,
    CheckHeritage, Inherit, SuperBase, SuperCall, SuperList, BindThis, NewTarget,
    HomePrototype, GetSuper, SetSuper, StrictSetSuper,
    PrivateName, PrivateField, PrivateMethod, PrivateGetter, PrivateSetter, PrivateGet, PrivateSet, PrivateHas,
    GeneratorStart, Yield, YieldResult, ResumeKind,
    ToText, TemplateObject, RegExpLiteral, AsyncIteratorKey, SyncContinuation, ImportFunction, ModuleAwait, ImportMeta, NewNamespace, BindExport, SealNamespace, PublishModule, BeginModule, RegisterModule, BindImport, ModuleJoin, RegisterResource, MissingName, MissingGlobal, ProbeGlobal, StrictStoreGlobal, EvalCall, EvalList, StrictEvalCall, StrictEvalList, EvalScope, OpenVars, DeleteName, ScopedLoad, ScopedStore, ScopedDelete, ScopedResolve, ScopedPut, BoxScope, ObjectFlag, UnscopablesKey, ProbeScope, IfTrue, PutLoose, ResolveLoose, CaptureLoose, IsNullish, ShadowsScope, TextModule, BytesModule,
}

/// Guest error tags are independent of register indexes and host faults.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exception {
    TypeError = 0,
    RangeError = 1,
    ReferenceError = 2,
    SyntaxError = 3,
}
impl Exception {
    pub fn raise(self) -> u32 {
        Op::Raise.abc(self as u8, 0, 0)
    }
}
impl Op {
    pub const fn abc(self, a: u8, b: u8, c: u8) -> u32 {
        u32::from_le_bytes([self as u8, a, b, c])
    }
    pub const fn indexed(self, a: u8, bc: u16) -> u32 {
        self.abc(a, bc as u8, (bc >> 8) as u8)
    }
    pub fn branch(self, condition: u8, delta: i32) -> Option<u32> {
        match self {
            Self::IfFalse | Self::IfTrue | Self::Guard => {
                Some(self.indexed(condition, i16::try_from(delta).ok()? as u16))
            }
            Self::Jump if condition == 0 && (-8388608..=8388607).contains(&delta) => {
                Some((self as u32) | ((delta as u32) << 8))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Fault {
    Layout,
    Unknown,
    Reserved,
    Register,
    Pool,
    Target,
    Fallthrough,
    Uninitialized,
    Allocation,
    Work,
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Invalid {
    pub pc: usize,
    pub fault: Fault,
}

#[derive(Clone, Copy)]
pub struct Decoded {
    pub op: Op,
    pub a: u8,
    pub b: u8,
    pub c: u8,
}
impl Decoded {
    /// Decode the opcode only. Operand and control-flow validity still require verification.
    #[inline]
    pub fn decode(word: u32) -> Option<Self> {
        let [id, a, b, c] = word.to_le_bytes();
        Some(Self {
            op: Op::parse(id)?,
            a,
            b,
            c,
        })
    }
    pub fn exception(self) -> Option<Exception> {
        if self.op != Op::Raise {
            return None;
        }
        use Exception::*;
        [TypeError, RangeError, ReferenceError, SyntaxError]
            .get(self.a as usize)
            .copied()
    }
    #[inline]
    pub fn bc(self) -> u16 {
        u16::from_le_bytes([self.b, self.c])
    }
    #[inline]
    pub fn displacement(self) -> i32 {
        if self.op == Op::Jump {
            (self.op.abc(self.a, self.b, self.c) as i32) >> 8
        } else {
            self.bc() as i16 as i32
        }
    }
}

/// A contiguous function body sharing the compilation unit's literal pools.
/// Row zero denotes the Script. Its inputs are empty. A callee receives its
/// identity in r0, receiver in r1 and independent argument values from r2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Function {
    pub start: u32,
    pub slots: u16,
    pub parent: u16,
    pub cells: u16,
    pub parameters: u8,
    pub length: u8,
    pub strict: bool,
    pub constructible: bool,
    pub class_constructor: bool,
    pub derived: bool,
    pub parameter_patterns: bool,
    pub generator: bool,
    pub asynchronous: bool,
}

impl Function {
    pub fn suspends(self) -> bool {
        self.generator || self.asynchronous
    }

    /// A pattern can make a parameter list non-simple without changing length.
    pub fn allows_mapping(self) -> bool {
        !self.strict && !self.parameter_patterns && self.parameters == self.length
    }
}

mod transfers;

/// Function text is immutable data. It is never parsed or used to authorize code.
#[derive(Debug)]
pub struct FunctionText {
    pub text: alloc::string::String,
    /// UTF-8 byte offsets, indexed like the function table. (0, 0) means absent.
    pub ranges: Vec<(u32, u32)>,
}

#[derive(Debug)]
pub struct Program {
    source: Option<FunctionText>,
    synthetic: Vec<u32>,
    transfers: transfers::Transfers,
    slots: u16,
    words: Vec<u32>,
    pool: Vec<f64>,
    strings: Vec<Vec<u16>>,
    integers: Vec<Vec<u32>>,
    live: Vec<u8>,
    guards: Vec<u32>,
    functions: Vec<Function>,
}
impl Program {
    pub fn verify(slots: u16, words: Vec<u32>, pool: Vec<f64>) -> Result<Self, Invalid> {
        Self::verify_literals(slots, words, pool, Vec::new())
    }
    pub fn verify_literals(
        slots: u16,
        words: Vec<u32>,
        pool: Vec<f64>,
        strings: Vec<Vec<u16>>,
    ) -> Result<Self, Invalid> {
        Self::verify_pools(slots, words, pool, strings, Vec::new())
    }
    pub fn verify_pools(
        slots: u16,
        words: Vec<u32>,
        pool: Vec<f64>,
        strings: Vec<Vec<u16>>,
        integers: Vec<Vec<u32>>,
    ) -> Result<Self, Invalid> {
        Self::verify_unit(slots, words, pool, strings, integers, Vec::new())
    }
    pub fn verify_unit(
        slots: u16,
        words: Vec<u32>,
        pool: Vec<f64>,
        strings: Vec<Vec<u16>>,
        integers: Vec<Vec<u32>>,
        functions: Vec<Function>,
    ) -> Result<Self, Invalid> {
        Self::verify_context(slots, words, pool, strings, integers, functions, false)
    }

    /// Only for direct eval linked to the three live cells of a derived
    /// constructor. Standalone programs and RVBC must use verify_unit.
    pub fn verify_derived_eval(
        slots: u16,
        words: Vec<u32>,
        pool: Vec<f64>,
        strings: Vec<Vec<u16>>,
        integers: Vec<Vec<u32>>,
        functions: Vec<Function>,
    ) -> Result<Self, Invalid> {
        Self::verify_context(slots, words, pool, strings, integers, functions, true)
    }

    fn verify_context(
        slots: u16,
        words: Vec<u32>,
        pool: Vec<f64>,
        strings: Vec<Vec<u16>>,
        integers: Vec<Vec<u32>>,
        functions: Vec<Function>,
        derived_eval: bool,
    ) -> Result<Self, Invalid> {
        if derived_eval && functions.first().is_none_or(|f| !f.strict || f.cells < 3) {
            return Err(Invalid {
                pc: 0,
                fault: Fault::Layout,
            });
        }
        if functions.len() > MAX_CONSTANTS
            || integers.len() > MAX_CONSTANTS
            || integers.iter().any(|v| v.last() == Some(&0))
            || integers
                .iter()
                .try_fold(0usize, |n, v| n.checked_add(v.len()))
                .is_none_or(|total| total > MAX_LIMBS)
            || strings.len() > MAX_CONSTANTS
            || strings
                .iter()
                .try_fold(0usize, |n, s| n.checked_add(s.len()))
                .is_none_or(|total| total > MAX_UNITS)
            || !(1..=MAX_SLOTS).contains(&slots)
            || words.is_empty()
            || words.len() > MAX_WORDS
            || pool.len() > MAX_CONSTANTS
        {
            return Err(Invalid {
                pc: 0,
                fault: Fault::Layout,
            });
        }
        if !functions.is_empty() {
            let mut width = 0;
            for (i, f) in functions.iter().enumerate() {
                if (f.suspends() && (i == 0 || f.constructible))
                    || (f.class_constructor && (!f.strict || !f.constructible))
                    || (f.derived && (!f.class_constructor || f.cells < 3))
                    || (f.parameter_patterns && f.parameters == 0)
                    || f.length > f.parameters
                    || f.start as usize >= words.len()
                    || !(1..=MAX_SLOTS).contains(&f.slots)
                    || f.cells > MAX_SLOTS
                    || (if i == 0 {
                        f.constructible || f.start != 0 || f.parameters != 0 || f.parent != 0
                    } else {
                        f.start <= functions[i - 1].start
                            || usize::from(f.parent) >= i
                            || u16::from(f.parameters) + 2 > f.slots
                            || (functions[usize::from(f.parent)].strict && !f.strict)
                    })
                {
                    return Err(Invalid {
                        pc: f.start as usize,
                        fault: Fault::Layout,
                    });
                }
                width = width.max(f.slots);
            }
            if width != slots {
                return Err(Invalid {
                    pc: 0,
                    fault: Fault::Layout,
                });
            }
        }
        let mut code = Self {
            source: None,
            synthetic: Vec::new(),
            transfers: Default::default(),
            functions,
            integers,
            live: Vec::new(),
            guards: Vec::new(),
            slots,
            words,
            pool,
            strings,
        };
        let mut owner = 0;
        let mut template_units = 0;
        let mut forward = true;
        for (pc, &raw) in code.words.iter().enumerate() {
            let Some(inst) = Decoded::decode(raw) else {
                return Err(Invalid {
                    pc,
                    fault: Fault::Unknown,
                });
            };
            if code
                .functions
                .get(owner + 1)
                .is_some_and(|f| f.start as usize == pc)
            {
                owner += 1;
            }
            if matches!(inst.op, Op::Jump | Op::IfFalse | Op::IfTrue) && inst.displacement() < 0 {
                forward = false;
            }
            if inst.op == Op::RegExpLiteral {
                let invalid = Invalid {
                    pc,
                    fault: Fault::Pool,
                };
                let units = code.text(inst.bc()).ok_or(invalid)?;
                template_units += units.len();
                if template_units > MAX_UNITS
                    || units.len() < 3
                    || units.first() != Some(&47)
                    || !units[2..].contains(&47)
                {
                    return Err(invalid);
                }
            }
            if inst.op == Op::TemplateObject {
                let invalid = Invalid {
                    pc,
                    fault: Fault::Pool,
                };
                let table = code.text(inst.bc()).ok_or(invalid)?;
                // Bound repeated visits even if many instructions alias a table.
                template_units += table.len();
                if template_units > MAX_UNITS
                    || table.is_empty()
                    || table.len() % 2 != 0
                    || table.iter().any(|id| *id >= inst.bc())
                {
                    return Err(invalid);
                }
            }
            code.structure(pc, inst, owner, derived_eval)
                .map_err(|fault| Invalid { pc, fault })?;
        }
        for (idx, f) in code
            .functions
            .iter()
            .enumerate()
            .filter(|(_, f)| f.suspends())
        {
            let end = code
                .functions
                .get(idx + 1)
                .map_or(code.words.len(), |g| g.start as usize);
            code.verify_generator(f.start as usize, end)?;
        }
        code.guards()?;
        code.definitions(forward)?;
        code.analyze(forward)?;
        code.plan_transfers()?;
        Ok(code)
    }
    /// Attach validated source data without changing the executable tables.
    pub fn with_function_text(self, data: FunctionText) -> Result<Self, Invalid> {
        self.attach_text(data, MAX_FUNCTION_BYTES)
    }

    /// Accept explicitly extended function ranges under the same aggregate cap.
    pub fn with_large_function_text(self, data: FunctionText) -> Result<Self, Invalid> {
        self.attach_text(data, MAX_LARGE_FUNCTION_BYTES)
    }

    fn attach_text(mut self, data: FunctionText, maximum: usize) -> Result<Self, Invalid> {
        let invalid = Invalid {
            pc: 0,
            fault: Fault::Layout,
        };
        if data.text.is_empty()
            || data.text.len() > MAX_SOURCE_BYTES
            || data.ranges.len() != self.functions.len()
            || data.ranges.first() != Some(&(0, 0))
            || data.ranges.iter().all(|&r| r == (0, 0))
        {
            return Err(invalid);
        }
        for &(a, b) in &data.ranges {
            if (a, b) != (0, 0)
                && (a >= b
                    || (b - a) as usize > maximum
                    || data.text.get(a as usize..b as usize).is_none())
            {
                return Err(invalid);
            }
        }
        self.synthetic = Vec::new();
        self.source = Some(data);
        Ok(self)
    }

    /// Discard all retained function spellings, including nested ones.
    pub fn without_function_text(mut self) -> Self {
        self.synthetic = Vec::new();
        self.source = None;
        self
    }

    pub fn function_text(&self) -> Option<&FunctionText> {
        self.source.as_ref()
    }

    /// Byte offsets of synthetic uXXXX or \uXXXX spellings in retained text.
    pub fn synthetic_offsets(&self) -> &[u32] {
        &self.synthetic
    }

    pub fn synthetic_bytes(&self) -> usize {
        self.synthetic.capacity() * core::mem::size_of::<u32>()
    }

    pub fn with_synthetic_offsets(mut self, offsets: Vec<u32>) -> Result<Self, Invalid> {
        let invalid = Invalid {
            pc: 0,
            fault: Fault::Layout,
        };
        let source = self.source.as_ref().ok_or(invalid)?;
        let mut end = 0;
        for &pos in &offsets {
            let start = pos as usize;
            let tail = source.text.get(start..).ok_or(invalid)?;
            let spelling = tail.strip_prefix('\\').unwrap_or(tail);
            let digits = spelling
                .strip_prefix('u')
                .and_then(|s| s.get(..4))
                .ok_or(invalid)?;
            if start < end || !matches!(u16::from_str_radix(digits, 16), Ok(0xd800..=0xdfff)) {
                return Err(invalid);
            }
            end = start + 5 + usize::from(tail.starts_with('\\'));
        }
        if !offsets.is_empty() {
            for &(a, b) in &source.ranges {
                for boundary in [a, b] {
                    let index = offsets.partition_point(|&p| p < boundary);
                    if index > 0 {
                        let start = offsets[index - 1] as usize;
                        let size = 5 + usize::from(source.text.as_bytes()[start] == b'\\');
                        if start + size > boundary as usize {
                            return Err(invalid);
                        }
                    }
                }
            }
        }
        self.synthetic = offsets;
        Ok(self)
    }

    /// Return the original ECMAScript code units, including isolated surrogates.
    pub fn function_units(&self, index: u16) -> Option<impl Iterator<Item = u16> + Clone + '_> {
        let source = self.source.as_ref()?;
        let &(a, b) = source.ranges.get(usize::from(index))?;
        if a == b {
            return None;
        }
        let first = self.synthetic.partition_point(|&p| p < a);
        let last = self.synthetic.partition_point(|&p| p < b);
        let text = source.text.as_str();
        let mut from = a as usize;
        Some((first..=last).flat_map(move |i| {
            let at = if i == last { b } else { self.synthetic[i] } as usize;
            let chunk = &text[from..at];
            let unit = (i != last).then(|| {
                from = at + 5 + usize::from(text.as_bytes()[at] == b'\\');
                u16::from_str_radix(&text[from - 4..from], 16).expect("verified surrogate")
            });
            chunk.encode_utf16().chain(unit)
        }))
    }

    /// UTF-8 parser spelling. Use function_units for observable JS source.
    pub fn function_source(&self, index: u16) -> Option<&str> {
        let data = self.source.as_ref()?;
        let &(a, b) = data.ranges.get(usize::from(index))?;
        (a < b).then(|| &data.text[a as usize..b as usize])
    }

    #[inline]
    pub fn functions(&self) -> &[Function] {
        &self.functions
    }
    #[inline]
    pub fn entry(&self) -> Function {
        self.functions.first().copied().unwrap_or(Function {
            slots: self.slots,
            ..Function::default()
        })
    }
    pub fn slots(&self) -> usize {
        self.slots as usize
    }
    #[inline]
    pub fn at(&self, pc: usize) -> Option<Decoded> {
        Decoded::decode(*self.words.get(pc)?)
    }
    #[inline]
    pub fn constant(&self, index: u16) -> Option<f64> {
        self.pool.get(usize::from(index)).copied()
    }
    #[inline]
    pub fn text(&self, index: u16) -> Option<&[u16]> {
        self.strings.get(usize::from(index)).map(Vec::as_slice)
    }
    pub fn integers(&self) -> &[Vec<u32>] {
        &self.integers
    }
    pub fn integer(&self, index: u16) -> Option<&[u32]> {
        self.integers.get(index as usize).map(Vec::as_slice)
    }
    pub fn numbers(&self) -> &[f64] {
        &self.pool
    }
    pub fn strings(&self) -> &[Vec<u16>] {
        &self.strings
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    /// The parameter prologue executes exactly once, in the original call.
    /// A saved continuation must never reach an instruction reading that caller.
    fn verify_generator(&self, start: usize, end: usize) -> Result<(), Invalid> {
        let split = (start..end)
            .find(|&pc| self.words[pc] as u8 == Op::GeneratorStart as u8)
            .ok_or(Invalid {
                pc: start,
                fault: Fault::Layout,
            })?;
        for pc in start..end {
            let ins = self.at(pc).expect("checked words");
            use Op::*;
            let bad = match ins.op {
                GeneratorStart => pc != split,
                Yield | YieldResult | ResumeKind | Return => pc < split,
                Arguments | Rest | MapArgument => pc > split,
                Jump | Guard | IfFalse | IfTrue => {
                    let target = (pc as i64 + 1 + i64::from(ins.displacement())) as usize;
                    (pc > split) != (target > split)
                }
                _ => false,
            };
            if bad {
                return Err(Invalid {
                    pc,
                    fault: Fault::Layout,
                });
            }
        }
        Ok(())
    }
    fn verify_eval_scope(&self, index: usize, key: u16, derived_eval: bool) -> Result<(), Fault> {
        let data = self.text(key).ok_or(Fault::Pool)?;
        let Some((&flag, mut rest)) = data.split_first() else {
            return Err(Fault::Layout);
        };
        if !matches!(flag, 83 | 76) {
            return Err(Fault::Layout);
        }
        let mut count = 0;
        while !rest.is_empty() {
            let [depth, cell, kind, tail @ ..] = rest else {
                return Err(Fault::Layout);
            };
            count += 1;
            if count > 256
                || *depth > 255
                || *cell > 255
                || !matches!(kind, 67 | 77 | 73 | 80 | 76 | 75 | 86 | 87 | 72)
            {
                return Err(Fault::Layout);
            }
            let mut at = index;
            for _ in 0..*depth {
                if at == 0 {
                    return Err(Fault::Target);
                }
                at = usize::from(self.functions[at].parent);
            }
            if self.functions.get(at).is_none_or(|f| *cell >= f.cells) {
                return Err(Fault::Register);
            }
            let n = tail.iter().position(|&c| c == 0).ok_or(Fault::Layout)?;
            if n == 0
                || (*kind == 87 && tail[..n] != b"[[With]]".map(u16::from))
                || char::decode_utf16(tail[..n].iter().copied()).any(|c| c.is_err())
            {
                return Err(Fault::Layout);
            }
            if tail[..n] == b"[[DerivedConstructor]]".map(u16::from) {
                // The receiver may be initialized exactly once through the
                // live alias. All three aliases must name the same frame.
                if !(at == 0 && derived_eval || self.functions[at].derived) {
                    return Err(Fault::Target);
                }
                let prefix = [83, *depth, 0, 77]
                    .into_iter()
                    .chain("this\0".encode_utf16())
                    .chain([*depth, 1, 67])
                    .chain("new.target\0".encode_utf16())
                    .chain([*depth, 2, 67]);
                if count != 3 || !prefix.eq(data[..data.len() - tail.len()].iter().copied()) {
                    return Err(Fault::Layout);
                }
            }
            rest = &tail[n + 1..];
        }
        Ok(())
    }
    fn structure(
        &self,
        pc: usize,
        inst: Decoded,
        index: usize,
        derived_eval: bool,
    ) -> Result<(), Fault> {
        use Op::*;
        let owner = self
            .functions
            .get(index)
            .copied()
            .unwrap_or_else(|| self.entry());
        let end = self
            .functions
            .get(index + 1)
            .map_or(self.words.len(), |f| f.start as usize);
        let Decoded { op, a, b, c } = inst;
        if !matches!(
            op,
            Jump | Raise | DeclareName | PublishModule | BeginModule | BeginScript
        ) && u16::from(a) >= owner.slots
        {
            return Err(Fault::Register);
        }
        if inst.falls_through() && pc + 1 >= end {
            return Err(Fault::Fallthrough);
        }
        match op {
            Closure | NamedClosure | GetterClosure | SetterClosure => {
                if inst.bc() == 0
                    || self
                        .functions
                        .get(usize::from(inst.bc()))
                        .is_none_or(|f| usize::from(f.parent) != index)
                {
                    return Err(Fault::Pool);
                }
            }
            Call | EvalCall | StrictEvalCall | Construct | SuperCall => {
                if u16::from(b) + u16::from(c) + 2 > owner.slots {
                    return Err(Fault::Register);
                }
            }
            SetSuper | StrictSetSuper => {
                if u16::from(a) + 2 > owner.slots || u16::from(b.max(c)) >= owner.slots {
                    return Err(Fault::Register);
                }
            }
            HomePrototype => {
                if b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            CallList | EvalList | StrictEvalList | ConstructList | SuperList | GetSuper => {
                if u16::from(b) + 2 > owner.slots || u16::from(c) >= owner.slots {
                    return Err(Fault::Register);
                }
            }
            Rest => {
                if index == 0
                    || c != 0
                    || (b.checked_add(1) != Some(owner.parameters)
                        && !(owner.derived && owner.parameters == 0 && b == 0))
                    || owner.length > b
                {
                    return Err(Fault::Reserved);
                }
            }
            GeneratorStart | Yield | YieldResult | ResumeKind => {
                if !owner.suspends()
                    || (!owner.generator && op == YieldResult)
                    || b != 0
                    || c != 0
                    || (op == GeneratorStart && a != 0)
                {
                    return Err(Fault::Reserved);
                }
            }
            ModuleAwait => {
                if index != 0 || b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            Arguments | NewTarget => {
                if index == 0 || b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            BeginModule | PublishModule => {
                if index != 0 {
                    return Err(Fault::Reserved);
                }
                if u16::from(a) >= owner.cells {
                    return Err(Fault::Register);
                }
                if self.text(inst.bc()).is_none() {
                    return Err(Fault::Pool);
                }
            }
            NewNamespace | SealNamespace => {
                if (index != 0 && !owner.asynchronous) || b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            // Static joins bind in the entry frame, deferred joins in async frames.
            BindExport | BindImport => {
                if (index != 0 && !owner.asynchronous)
                    || u16::from(b) >= owner.slots
                    || u16::from(c) >= owner.cells
                {
                    return Err(Fault::Register);
                }
            }
            MapArgument => {
                if index == 0 || !owner.allows_mapping() {
                    return Err(Fault::Reserved);
                }
                if b >= owner.parameters || u16::from(c) >= owner.cells {
                    return Err(Fault::Register);
                }
            }
            FreshCells | NextCells => {
                if a != 0 {
                    return Err(Fault::Reserved);
                }
                if b > c || u16::from(c) >= owner.cells {
                    return Err(Fault::Register);
                }
            }
            SuperBase | BindThis => {
                if c != 0 {
                    return Err(Fault::Reserved);
                }
                let mut at = index;
                for _ in 0..b {
                    if at == 0 {
                        return Err(Fault::Target);
                    }
                    at = usize::from(self.functions[at].parent);
                }
                if !(derived_eval && at == 0) && self.functions.get(at).is_none_or(|f| !f.derived) {
                    return Err(Fault::Target);
                }
            }
            InitCell | StoreCell | LoadCell => {
                if op == InitCell && b != 0 {
                    return Err(Fault::Reserved);
                }
                let mut at = index;
                for _ in 0..b {
                    if at == 0 {
                        return Err(Fault::Target);
                    }
                    at = usize::from(self.functions[at].parent);
                }
                if self
                    .functions
                    .get(at)
                    .is_none_or(|f| u16::from(c) >= f.cells)
                {
                    return Err(Fault::Register);
                }
            }
            Raise => {
                if inst.exception().is_none() || b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            BigInt => {
                if self.integer(inst.bc()).is_none() {
                    return Err(Fault::Pool);
                }
            }
            ImportMeta => {
                if c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            OpenVars => {
                if index == 0 || owner.cells == 0 || a > 1 || b != 0 || c != 0 {
                    return Err(Fault::Layout);
                }
            }
            BeginScript => {
                if index != 0 || a > 1 {
                    return Err(Fault::Reserved);
                }
            }
            EvalScope | TextModule | BytesModule | RegisterModule | DeclareName | InitName
            | Text | RegExpLiteral | TemplateObject | LoadGlobal | StoreGlobal
            | StrictStoreGlobal | ProbeGlobal | MissingGlobal | LoadName | DeleteName
            | ScopedLoad | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut | ProbeScope
            | ShadowsScope | CaptureLoose | ResolveLoose | MissingName | ProbeName | StoreName
            | StoreLoose | PutLoose => {
                if matches!(op, ScopedPut | ProbeScope | PutLoose) && u16::from(a) + 2 > owner.slots
                {
                    return Err(Fault::Register);
                }
                if matches!(
                    op,
                    ScopedLoad
                        | ScopedStore
                        | ScopedDelete
                        | ScopedResolve
                        | ScopedPut
                        | ShadowsScope
                ) {
                    let [depth, slot, mode, name @ ..] = self.text(inst.bc()).ok_or(Fault::Pool)?
                    else {
                        return Err(Fault::Layout);
                    };
                    if name.is_empty()
                        || *depth > 255
                        || (*depth == 0 && index != 0 && *mode < 2)
                        || *slot > 255
                        || *mode > 3
                        || (op == ShadowsScope && *mode != 0)
                    {
                        return Err(Fault::Layout);
                    }
                    let mut at = index;
                    for _ in 0..*depth {
                        if at == 0 {
                            return Err(Fault::Target);
                        }
                        at = usize::from(self.functions[at].parent);
                    }
                    if *slot >= self.functions[at].cells {
                        return Err(Fault::Register);
                    }
                }
                if op == EvalScope {
                    if pc + 1 >= end
                        || !self
                            .at(pc + 1)
                            .is_some_and(|next| matches!(next.op, EvalCall | EvalList))
                    {
                        return Err(Fault::Layout);
                    }
                    self.verify_eval_scope(index, inst.bc(), derived_eval)?;
                }
                if (op == EvalScope && a != 0)
                    || (op == DeclareName && a & 0x7f > 5)
                    || (matches!(
                        op,
                        TextModule | BytesModule | RegisterModule | DeclareName | InitName
                    ) && index != 0)
                {
                    return Err(Fault::Reserved);
                }
                if self.text(inst.bc()).is_none() {
                    return Err(Fault::Pool);
                }
            }
            Constant => {
                if inst.bc() as usize >= self.pool.len() {
                    return Err(Fault::Pool);
                }
            }
            NewObject => {
                if b > 3 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            Empty | Null | True | False | Return | Throw | NewArray | Elide | PrivateName
            | Receiver | IteratorKey | AsyncIteratorKey | UnscopablesKey | RegisterResource
            | ModuleJoin | ImportFunction | SyncContinuation | RequireObject | CheckHeritage => {
                if b != 0 || c != 0 {
                    return Err(Fault::Reserved);
                }
            }
            BoxScope | ObjectFlag | IsNullish | Copy | Negate | Positive | Not | TypeOf
            | BitNot | SetPrototype | Spread | Append | Extend | ToKey | ToText | ToNumeric
            | Increment | Decrement | Enumerate | NextKey => {
                if c != 0 {
                    return Err(Fault::Reserved);
                }
                if u16::from(b) >= owner.slots {
                    return Err(Fault::Register);
                }
            }
            ArrayPrefix | GetIndex | GetLiteral => {
                if op == GetLiteral && self.text(u16::from(c)).is_none() {
                    return Err(Fault::Pool);
                }
                if op == ArrayPrefix && !(1..=MAX_ARRAY_PREFIX).contains(&c) {
                    return Err(Fault::Reserved);
                }
                if u16::from(b) >= owner.slots {
                    return Err(Fault::Register);
                }
            }
            Guard | IfTrue | IfFalse | Jump => {
                if op == Guard && inst.displacement() <= 0 {
                    return Err(Fault::Target);
                }
                let next = pc as i64 + 1 + i64::from(inst.displacement());
                if !(i64::from(owner.start)..end as i64).contains(&next) {
                    return Err(Fault::Target);
                }
            }
            Plus | Minus | Times | Power | Quotient | Rem | Less | Greater | AtMost | AtLeast
            | StrictEq | StrictNe | Equal | NotEqual | BitAnd | BitOr | BitXor | ShiftLeft
            | ShiftRight | LogicalRight | Get | Has | ReferenceKey | InstanceOf | Delete
            | StrictDelete | Inherit | ClassMethod | ClassGetter | ClassSetter | Getter
            | Setter | Define | Set | StrictSet | SpreadExcept | PrivateField | PrivateMethod
            | PrivateGetter | PrivateSetter | PrivateGet | PrivateSet | PrivateHas => {
                if u16::from(b.max(c)) >= owner.slots {
                    return Err(Fault::Register);
                }
            }
        }
        Ok(())
    }
    // A guard covers the following nonempty half-open interval. Its end is
    // the first instruction of its own handler, protected only by parents.
    // The outer guard at a marker doubles as a link, avoiding recursion.
    fn guards(&mut self) -> Result<(), Invalid> {
        if !self.words.iter().any(|w| *w as u8 == Op::Guard as u8) {
            return Ok(());
        }
        self.guards
            .try_reserve_exact(self.words.len())
            .map_err(|_| Invalid {
                pc: 0,
                fault: Fault::Allocation,
            })?;
        let mut parent = u32::MAX;
        for pc in 0..self.words.len() {
            if parent != u32::MAX && self.guard_end(parent as usize) == pc {
                parent = self.guards[parent as usize];
            }
            self.guards.push(parent);
            if self.words[pc] as u8 == Op::Guard as u8 {
                if parent != u32::MAX && self.guard_end(pc) >= self.guard_end(parent as usize) {
                    return Err(Invalid {
                        pc,
                        fault: Fault::Target,
                    });
                }
                parent = pc as u32;
            }
        }
        Ok(())
    }
    fn guard_end(&self, guard: usize) -> usize {
        guard + 1 + self.at(guard).expect("verified marker").bc() as usize
    }
    /// Exceptional successor and the one register defined by that transfer.
    pub fn handler(&self, pc: usize) -> Option<(usize, u8)> {
        let guard = *self.guards.get(pc)?;
        if guard == u32::MAX {
            return None;
        }
        let ins = self.at(guard as usize)?;
        Some((guard as usize + 1 + ins.bc() as usize, ins.a))
    }

    fn definitions(&self, forward: bool) -> Result<(), Invalid> {
        let len = self.words.len();
        let capacity = Invalid {
            pc: 0,
            fault: Fault::Allocation,
        };
        let mut states = Vec::new();
        let mut pending = Vec::new();
        states.try_reserve_exact(len).map_err(|_| capacity)?;
        if !forward {
            pending.try_reserve_exact(len).map_err(|_| capacity)?;
        }
        states.resize(len, Incoming::default());
        states[0].seen = true;
        states[0].queued = true;
        if !forward {
            pending.push(0usize);
        }
        for f in self.functions.iter().skip(1) {
            let start = f.start as usize;
            states[start].seen = true;
            states[start].queued = true;
            for r in 0..2 + u16::from(f.parameters) {
                states[start].mask.set(r as u8);
            }
            if !forward {
                pending.push(start);
            }
        }
        let mut visits = 0;
        // On a forward-only graph, all predecessors have contributed
        // before a word is visited. Skip unreachable, structurally checked code.
        let mut ordered = 0..len;
        while let Some(pc) = if forward {
            ordered.next()
        } else {
            pending.pop()
        } {
            if !states[pc].seen {
                continue;
            }
            let err = |fault| Invalid { pc, fault };
            visits += 1;
            if visits > 4_000_000 {
                return Err(err(Fault::Work));
            }
            states[pc].queued = false;
            let mut assigned = states[pc].mask;
            let inst = self.at(pc).ok_or_else(|| err(Fault::Unknown))?;
            let (reads, write) = inst.use_def();
            for index in reads {
                if !assigned.contains(index) {
                    return Err(err(Fault::Uninitialized));
                }
            }
            if let Some(dst) = write {
                assigned.set(dst)
            }
            let op = inst.op;
            use Op::*;
            let mut exceptional = states[pc].mask;
            let mut send = |next: usize, assigned: Mask| {
                let dest = &mut states[next];
                let changed = !dest.seen || dest.mask.intersect(assigned);
                if !dest.seen {
                    dest.mask = assigned;
                    dest.seen = true;
                }
                if !forward && changed && !dest.queued {
                    pending.push(next);
                    dest.queued = true;
                }
            };
            if let Some((next, reg)) = self.handler(pc) {
                exceptional.set(reg);
                send(next, exceptional);
            }
            if matches!(op, IfFalse | IfTrue | Jump) {
                send(
                    (pc as i64 + 1 + i64::from(inst.displacement())) as usize,
                    assigned,
                );
            }
            if inst.falls_through() {
                send(pc + 1, assigned);
            }
        }
        Ok(())
    }
}
#[derive(Default, Clone, Copy, Eq, PartialEq)]
struct Mask([u64; 4]);
impl Mask {
    fn contains(self, index: u8) -> bool {
        self.0[(index >> 6) as usize] & (1 << (index & 63)) != 0
    }
    fn set(&mut self, index: u8) {
        self.0[(index >> 6) as usize] |= 1 << (index & 63);
    }
    fn intersect(&mut self, other: Self) -> bool {
        let old = *self;
        for (here, there) in self.0.iter_mut().zip(other.0) {
            *here &= there;
        }
        *self != old
    }
}
#[derive(Default, Clone, Copy)]
struct Incoming {
    seen: bool,
    queued: bool,
    mask: Mask,
}

#[cfg(test)]
mod tests {
    use super::*;
    use Op::*;
    use alloc::vec;
    fn rejected(input: Vec<u32>) -> Fault {
        Program::verify(2, input, vec![]).unwrap_err().fault
    }
    #[test]
    fn standalone_units_cannot_claim_a_derived_eval_activation() {
        let root = Function {
            slots: 2,
            cells: 3,
            strict: true,
            ..Function::default()
        };
        for op in [SuperBase, BindThis] {
            let words = vec![NewObject.abc(0, 0, 0), op.abc(0, 0, 0), Return.abc(0, 0, 0)];
            assert_eq!(
                Program::verify_unit(2, words.clone(), vec![], vec![], vec![], vec![root])
                    .unwrap_err()
                    .fault,
                Fault::Target
            );
            Program::verify_derived_eval(2, words, vec![], vec![], vec![], vec![root]).unwrap();
        }
        let marker = "S\0\u{2}C[[DerivedConstructor]]\0".encode_utf16().collect();
        let words = vec![
            EvalScope.indexed(0, 0),
            EvalCall.abc(0, 0, 0),
            Return.abc(0, 0, 0),
        ];
        assert_eq!(
            Program::verify_unit(2, words, vec![], vec![marker], vec![], vec![root])
                .unwrap_err()
                .fault,
            Fault::Target
        );
    }

    #[test]
    fn namespace_operations_check_reserved_fields_and_root_cells() {
        let done = Return.abc(0, 0, 0);
        assert_eq!(
            rejected(vec![BindImport.abc(0, 1, 0), done]),
            Fault::Register
        );
        for op in [BeginModule, PublishModule] {
            assert_eq!(rejected(vec![op.indexed(0, 0), done]), Fault::Register);
        }
        for op in [TextModule, BytesModule] {
            assert_eq!(rejected(vec![op.indexed(0, 0), done]), Fault::Pool);
            assert_eq!(rejected(vec![op.indexed(2, 0), done]), Fault::Register);
        }
        for op in [NewNamespace, SealNamespace] {
            assert_eq!(rejected(vec![op.abc(0, 1, 0), done]), Fault::Reserved);
            assert_eq!(rejected(vec![op.abc(0, 0, 1), done]), Fault::Reserved);
        }
        assert_eq!(
            rejected(vec![
                NewNamespace.abc(0, 0, 0),
                BindExport.abc(0, 0, 0),
                done
            ]),
            Fault::Register
        );
        assert_eq!(
            rejected(vec![
                NewNamespace.abc(0, 0, 0),
                BindExport.abc(0, 2, 0),
                done
            ]),
            Fault::Register
        );
    }

    #[test]
    fn raised_edges_never_reach_a_join() {
        let err = Exception::SyntaxError.raise();
        let p = Program::verify(
            1,
            vec![
                True.abc(0, 0, 0),
                IfFalse.branch(0, 1).unwrap(),
                err,
                Return.abc(0, 0, 0),
            ],
            vec![],
        )
        .unwrap();
        assert!(p.live_in(1).unwrap().contains(0));
        assert!(!p.live_in(2).unwrap().contains(0));
        assert_eq!(p.at(2).unwrap().exception(), Some(Exception::SyntaxError));
        assert_eq!(p.at(1).unwrap().exception(), None);
        assert!(Program::verify(1, vec![err], vec![]).is_ok());
        for raw in [Raise.abc(4, 0, 0), Raise.abc(0, 1, 0), Raise.abc(1, 0, 1)] {
            assert_eq!(rejected(vec![err, raw]), Fault::Reserved);
        }
    }
    #[test]
    fn checks_even_dead_words() {
        let done = Return.abc(0, 0, 0);
        assert_eq!(
            rejected(vec![True.abc(0, 0, 0), done, 0xff]),
            Fault::Unknown
        );
        assert_eq!(
            rejected(vec![done, False.abc(0, 1, 0), done]),
            Fault::Reserved
        );
        assert_eq!(rejected(vec![True.abc(2, 0, 0), done]), Fault::Register);
        assert_eq!(rejected(vec![Constant.indexed(0, 0), done]), Fault::Pool);
        assert_eq!(rejected(vec![Text.indexed(0, 0), done]), Fault::Pool);
        assert_eq!(rejected(vec![BigInt.indexed(0, 0), done]), Fault::Pool);
        assert_eq!(
            Program::verify_pools(
                1,
                vec![BigInt.indexed(0, 0), done],
                vec![],
                vec![],
                vec![vec![1, 0]]
            )
            .unwrap_err()
            .fault,
            Fault::Layout
        );
        let p = Program::verify_literals(
            1,
            vec![Text.indexed(0, 0), done],
            vec![],
            vec![vec![0xd800]],
        )
        .unwrap();
        assert_eq!(p.text(0), Some([0xd800].as_slice()));
        assert_eq!(rejected(vec![Jump.branch(0, -2).unwrap()]), Fault::Target);
        assert_eq!(rejected(vec![True.abc(0, 0, 0)]), Fault::Fallthrough);
    }
    #[test]
    fn join_requires_all_predecessors() {
        let done = Return.abc(1, 0, 0);
        let mut code = vec![
            True.abc(0, 0, 0),
            IfFalse.branch(0, 1).unwrap(),
            Null.abc(1, 0, 0),
            done,
        ];
        assert_eq!(rejected(code.clone()), Fault::Uninitialized);
        code.insert(0, Null.abc(1, 0, 0));
        assert!(Program::verify(2, code, vec![]).is_ok());
    }
    #[test]
    fn signed_edges_and_upper_lane() {
        assert!(Jump.branch(0, -8388609).is_none());
        assert!(IfFalse.branch(2, 32768).is_none());
        assert!(
            Program::verify(
                256,
                vec![
                    True.abc(255, 0, 0),
                    IfFalse.branch(255, -2).unwrap(),
                    Return.abc(255, 0, 0)
                ],
                vec![]
            )
            .is_ok()
        );
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use Op::*;
    use alloc::vec;
    #[test]
    fn ordered_analysis_agrees_with_the_worklist_at_joins_and_handlers() {
        for high in [2, 7, 8, 63, 64, 127, 128, 199, 255] {
            let mut p = Program::verify(
                u16::from(high) + 1,
                vec![
                    True.abc(0, 0, 0),
                    Null.abc(high, 0, 0),
                    Guard.branch(1, 5).unwrap(),
                    IfFalse.branch(0, 2).unwrap(),
                    Get.abc(high, 0, 0),
                    Jump.branch(0, 1).unwrap(),
                    Copy.abc(high, 0, 0),
                    Return.abc(high, 0, 0),
                    Plus.abc(0, high, 1),
                    Return.abc(0, 0, 0),
                ],
                vec![],
            )
            .unwrap();
            let ordered = core::mem::take(&mut p.live);
            p.definitions(false).unwrap();
            p.analyze(false).unwrap();
            assert_eq!(ordered, p.live);
            p.words[6] = Empty.abc(0, 0, 0);
            p.words[1] = Empty.abc(0, 0, 0);
            for forward in [true, false] {
                assert_eq!(
                    p.definitions(forward).unwrap_err().fault,
                    Fault::Uninitialized
                );
            }
        }
    }
    #[test]
    fn exceptional_destination_does_not_define_an_ordinary_result() {
        let p = Program::verify(
            3,
            vec![
                True.abc(0, 0, 0),
                Null.abc(1, 0, 0),
                Guard.branch(2, 2).unwrap(),
                Get.abc(0, 1, 1),
                Return.abc(1, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![],
        )
        .unwrap();
        assert_eq!(p.handler(2), None);
        assert_eq!(p.handler(3), Some((5, 2)));
        assert_eq!(p.handler(5), None);
        assert!(p.live_in(3).unwrap().contains(0));
        assert!(!p.live_in(3).unwrap().contains(2));
        for words in [
            vec![
                Guard.branch(1, 1).unwrap(),
                True.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![
                Guard.branch(1, 1).unwrap(),
                Return.abc(1, 0, 0),
                Return.abc(1, 0, 0),
            ],
            vec![Throw.abc(0, 0, 0)],
        ] {
            assert_eq!(
                Program::verify(2, words, vec![]).unwrap_err().fault,
                Fault::Uninitialized
            );
        }
    }
    #[test]
    fn reject_crossing_regions_and_invalid_landing_sites() {
        for (outer, inner) in [(2, 2), (2, 1), (0, 1), (-1, 1), (4, 1)] {
            let words = vec![
                Guard.branch(0, outer).unwrap(),
                Guard.branch(0, inner).unwrap(),
                True.abc(0, 0, 0),
                Return.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ];
            assert_eq!(
                Program::verify(1, words, vec![]).unwrap_err().fault,
                Fault::Target
            )
        }
    }
    #[test]
    fn all_wire_tags_preserve_operands_and_reject_unknown_opcodes() {
        for tag in 0..=u8::MAX {
            let word = u32::from_le_bytes([tag, 0xff, 0x80, 0x01]);
            let decoded = super::Decoded::decode(word);
            assert_eq!(
                decoded.map(|d| d.op),
                super::Op::ALL.get(tag as usize).copied()
            );
            if let Some(d) = decoded {
                assert_eq!(d.op as u8, tag);
                assert_eq!([d.a, d.b, d.c], [255, 128, 1]);
                assert_eq!(d.bc(), 384);
            }
        }
    }
}
