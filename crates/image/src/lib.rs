//! Experimental portable register program images. No I/O and no unchecked entry.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use ruvex_bytecode::{
    Function, FunctionText, Invalid, MAX_CONSTANTS, MAX_LIMBS, MAX_SLOTS, MAX_SOURCE_BYTES,
    MAX_UNITS, MAX_WORDS, Program,
};

mod disasm;
pub use disasm::disassemble;
#[cfg(test)]
mod tests;

const HEADER: usize = 48;
const VERSION: u16 = 1;
const LE: u8 = 1;
const INTEGERS: u32 = 1;
const OPERATORS: u32 = 2;
const EXCEPTIONS: u32 = 4;
const PROPERTIES: u32 = 8;
const OBJECTS: u32 = 16;
const UPDATES: u32 = 32;
const SPREAD: u32 = 64;
const POWER: u32 = 128;
const FUNCTIONS: u32 = 256;
const ACCESSORS: u32 = 512;
const ARRAYS: u32 = 1024;
const GLOBALS: u32 = 2048;
const TYPEOF: u32 = 4096;
const HANDLERS: u32 = 8192;
const INSTANCEOF: u32 = 16384;
const ITERATION_CELLS: u32 = 32768;
const SCRIPT_NAMES: u32 = 65536;
const CLOSURE_NAMES: u32 = 131072;
const ENUMERATION: u32 = 262144;
const REFERENCE_KEY: u32 = 1 << 19;
const ITERATION: u32 = 1 << 20;
const EXCLUSIONS: u32 = 1 << 21;
const PARAMETER_PATTERNS: u32 = 1 << 22;
const ARRAY_PREFIX: u32 = 1 << 23;
const INDEX_READ: u32 = 1 << 24;
const LITERAL_READ: u32 = 1 << 25;
const CLASSES: u32 = 1 << 26;
const HERITAGE: u32 = 1 << 27;
const SUPER_PROPERTIES: u32 = 1 << 28;
const PRIVATE_ELEMENTS: u32 = 1 << 29;
const GENERATORS: u32 = 1 << 30;
const TEMPLATES: u32 = 1 << 31;

fn features(p: &Program) -> u32 {
    use ruvex_bytecode::Op::*;
    let mut bits = if p.integers().is_empty() { 0 } else { INTEGERS };
    if !p.functions().is_empty() {
        bits |= FUNCTIONS;
        if p.functions().iter().any(|f| f.class_constructor) {
            bits |= CLASSES;
        }
        if p.functions().iter().any(|f| f.derived) {
            bits |= HERITAGE;
        }
        if p.functions().iter().any(|f| f.parameter_patterns) {
            bits |= PARAMETER_PATTERNS;
        }
    }
    for pc in 0..p.words().len() {
        match p.at(pc).expect("verified").op {
            TextModule | BytesModule | RegisterModule | BeginModule | PublishModule
            | NewNamespace | BindImport | BindExport | SealNamespace => bits |= OBJECTS | FUNCTIONS,
            ImportMeta | RegisterResource | ModuleJoin | ImportFunction | Call | EvalCall
            | StrictEvalCall | Construct | Closure | InitCell | LoadCell | StoreCell | Receiver
            | Arguments | MapArgument => bits |= FUNCTIONS,
            NamedClosure | GetterClosure | SetterClosure => bits |= FUNCTIONS | CLOSURE_NAMES,
            LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal | MissingGlobal => {
                bits |= GLOBALS
            }
            OpenVars | EvalScope | BeginScript | DeclareName | InitName | LoadName | DeleteName
            | ScopedLoad | ScopedStore | ScopedDelete | ShadowsScope | CaptureLoose
            | ResolveLoose | MissingName | ProbeName | StoreName | PutLoose | StoreLoose => {
                bits |= SCRIPT_NAMES
            }
            Enumerate | NextKey => bits |= ENUMERATION,
            ReferenceKey => bits |= REFERENCE_KEY | OBJECTS,
            IteratorKey | AsyncIteratorKey | SyncContinuation | RequireObject => bits |= ITERATION,
            ArrayPrefix => bits |= ARRAY_PREFIX | ITERATION | ARRAYS,
            TypeOf => bits |= TYPEOF,
            Guard | Throw => bits |= HANDLERS,
            InstanceOf => bits |= INSTANCEOF,
            FreshCells | NextCells => bits |= ITERATION_CELLS | FUNCTIONS,
            NewArray | Elide | Append | Extend => bits |= ARRAYS,
            CallList | EvalList | StrictEvalList | ConstructList | Rest => {
                bits |= ARRAYS | FUNCTIONS
            }
            Getter | Setter => bits |= ACCESSORS,
            ClassGetter | ClassSetter => bits |= CLASSES | ACCESSORS | OBJECTS,
            PrivateName | PrivateField | PrivateMethod | PrivateGetter | PrivateSetter
            | PrivateGet | PrivateSet | PrivateHas => bits |= PRIVATE_ELEMENTS | OBJECTS,
            HomePrototype | GetSuper | SetSuper | StrictSetSuper => {
                bits |= SUPER_PROPERTIES | OBJECTS
            }
            ToText => bits |= TEMPLATES,
            RegExpLiteral => bits |= OBJECTS,
            TemplateObject => bits |= TEMPLATES | OBJECTS | ARRAYS,
            ModuleAwait | GeneratorStart | Yield | YieldResult | ResumeKind => {
                bits |= GENERATORS | FUNCTIONS | ITERATION | OBJECTS
            }
            NewTarget => bits |= HERITAGE | FUNCTIONS,
            CheckHeritage | Inherit | SuperBase | SuperCall | BindThis => {
                bits |= HERITAGE | CLASSES | FUNCTIONS | OBJECTS
            }
            SuperList => bits |= HERITAGE | CLASSES | FUNCTIONS | OBJECTS | ARRAYS,
            ClassMethod => bits |= CLASSES | OBJECTS,
            Raise => bits |= EXCEPTIONS,
            Get => bits |= PROPERTIES,
            GetIndex => bits |= PROPERTIES | INDEX_READ,
            GetLiteral => bits |= PROPERTIES | LITERAL_READ,
            Spread => bits |= SPREAD,
            SpreadExcept => bits |= SPREAD | EXCLUSIONS,
            Power => bits |= POWER,
            ToNumeric | Increment | Decrement => bits |= UPDATES,
            NewObject | Define | Set | StrictSet | SetPrototype | Has | Delete | StrictDelete
            | ToKey => bits |= OBJECTS,
            BitNot | BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight | Equal
            | NotEqual => bits |= OPERATORS,
            _ => {}
        }
    }
    bits
}
const CHECK: usize = HEADER - 4;
pub const MAX_BYTES: usize = HEADER
    + MAX_WORDS * 4
    + MAX_CONSTANTS * 16
    + MAX_UNITS * 2
    + MAX_LIMBS * 4
    + 4
    + MAX_CONSTANTS * 14
    + MAX_METADATA;
const MAX_METADATA: usize = 4 + MAX_CONSTANTS * 8 + MAX_SOURCE_BYTES;
const SYNTHETIC_TAG: [u8; 4] = *b"STXT";
const SOURCE_TAG: [u8; 4] = *b"FTXT";
const LARGE_SOURCE_TAG: [u8; 4] = *b"LTXT";

fn large_source(ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|&(a, b)| b.saturating_sub(a) as usize > ruvex_bytecode::MAX_FUNCTION_BYTES)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Magic,
    Version,
    ByteOrder,
    Features,
    Layout,
    Limit,
    Truncated,
    Checksum,
    Allocation,
    Invalid(Invalid),
}

struct Layout {
    registers: u16,
    functions: Option<usize>,
    words: usize,
    numbers: usize,
    strings: usize,
    units: usize,
    integers: usize,
    limbs: usize,
    metadata: usize,
}
impl Layout {
    fn length(&self) -> Result<usize, Error> {
        if self.registers == 0 || self.words == 0 {
            return Err(Error::Layout);
        }
        if self.registers > MAX_SLOTS
            || self
                .functions
                .is_some_and(|n| n > MAX_CONSTANTS || n > self.words)
            || self.words > MAX_WORDS
            || self.numbers > MAX_CONSTANTS
            || self.strings > MAX_CONSTANTS
            || self.units > MAX_UNITS
            || self.integers > MAX_CONSTANTS
            || self.metadata > MAX_METADATA
            || self.limbs > MAX_LIMBS
        {
            return Err(Error::Limit);
        }
        if self.metadata != 0 {
            let count = self.functions.ok_or(Error::Features)?;
            if count < 2 || self.metadata <= 4 + 8 * count {
                return Err(Error::Layout);
            }
            if self.metadata - (4 + 8 * count) > MAX_SOURCE_BYTES {
                return Err(Error::Limit);
            }
        }
        // All operands are bounded above. Their sum fits a 32-bit address space.
        Ok(HEADER
            + self.metadata
            + self.functions.map_or(0, |n| 4 + 14 * n)
            + self.words * 4
            + self.numbers * 8
            + self.strings * 4
            + self.units * 2
            + self.integers * 4
            + self.limbs * 4)
    }
}

// Four consecutive CRC-32/ISO-HDLC byte transitions, generated at compile time.
static CRC: [[u32; 256]; 4] = {
    let mut tables = [[0; 256]; 4];
    let mut i = 0;
    while i < 256 {
        let mut x = i as u32;
        let mut n = 0;
        while n < 4 {
            let mut bit = 0;
            while bit < 8 {
                x = (x >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(x & 1));
                bit += 1;
            }
            tables[n][i] = x;
            n += 1;
        }
        i += 1;
    }
    tables
};

fn checksum(bytes: &[u8]) -> u32 {
    let mut x = u32::MAX;
    for part in [&bytes[..CHECK], &bytes[HEADER..]] {
        let mut chunks = part.chunks_exact(4);
        for word in &mut chunks {
            let [a, b, c, d] =
                (x ^ u32::from_le_bytes([word[0], word[1], word[2], word[3]])).to_le_bytes();
            x = CRC[3][a as usize] ^ CRC[2][b as usize] ^ CRC[1][c as usize] ^ CRC[0][d as usize];
        }
        for &b in chunks.remainder() {
            x = (x >> 8) ^ CRC[0][(x as u8 ^ b) as usize];
        }
    }
    !x
}

fn reserved<T>(count: usize) -> Result<Vec<T>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(count).map_err(|_| Error::Allocation)?;
    Ok(v)
}

pub fn encode(program: &Program) -> Result<Vec<u8>, Error> {
    let offsets = program.synthetic_offsets();
    let extra = if offsets.is_empty() {
        0
    } else {
        4 + offsets.len() * 4
    };
    let flags = features(program);
    let layout = Layout {
        functions: (flags & FUNCTIONS != 0).then_some(program.functions().len()),
        registers: program.slots() as u16,
        words: program.words().len(),
        numbers: program.numbers().len(),
        strings: program.strings().len(),
        units: program.strings().iter().map(Vec::len).sum(),
        integers: program.integers().len(),
        limbs: program.integers().iter().map(Vec::len).sum(),
        metadata: program.function_text().map_or(0, |data| {
            4 + 8 * data.ranges.len() + data.text.len() + extra
        }),
    };
    let len = layout.length()?;
    let mut out = reserved(len)?;
    out.extend_from_slice(b"RVBC");
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&[LE, HEADER as u8]);

    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&layout.registers.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    for n in [
        layout.words,
        layout.numbers,
        layout.strings,
        layout.units,
        layout.metadata,
        len,
        layout.integers,
        0,
    ] {
        out.extend_from_slice(&(n as u32).to_le_bytes());
    }
    if let Some(n) = layout.functions {
        out.extend_from_slice(&(n as u32).to_le_bytes());
        for f in program.functions() {
            out.extend_from_slice(&f.start.to_le_bytes());
            for v in [f.slots, f.parent, f.cells] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&[
                f.parameters,
                u8::from(f.strict),
                f.length,
                u8::from(f.constructible)
                    | (u8::from(f.parameter_patterns) << 1)
                    | (u8::from(f.class_constructor) << 2)
                    | (u8::from(f.derived) << 3)
                    | (u8::from(f.generator) << 4)
                    | (u8::from(f.asynchronous) << 5),
            ]);
        }
    }
    for word in program.words() {
        out.extend_from_slice(&word.to_le_bytes());
    }
    for number in program.numbers() {
        out.extend_from_slice(&number.to_bits().to_le_bytes());
    }
    for text in program.strings() {
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for u in text {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    for integer in program.integers() {
        out.extend_from_slice(&(integer.len() as u32).to_le_bytes());
        for &word in integer {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    if let Some(data) = program.function_text() {
        out.extend_from_slice(if !offsets.is_empty() {
            if large_source(&data.ranges) {
                return Err(Error::Limit);
            }
            &SYNTHETIC_TAG
        } else if large_source(&data.ranges) {
            &LARGE_SOURCE_TAG
        } else {
            &SOURCE_TAG
        });
        for &(start, end) in &data.ranges {
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(&end.to_le_bytes());
        }
        if !offsets.is_empty() {
            out.extend_from_slice(&(offsets.len() as u32).to_le_bytes());
            for offset in offsets {
                out.extend_from_slice(&offset.to_le_bytes());
            }
        }
        out.extend_from_slice(data.text.as_bytes());
    }
    debug_assert_eq!(out.len(), len);
    let crc = checksum(&out);
    out[CHECK..HEADER].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}

struct Input<'a>(&'a [u8]);
impl Input<'_> {
    fn next<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let Some((head, tail)) = self.0.split_first_chunk::<N>() else {
            return Err(Error::Truncated);
        };
        self.0 = tail;
        Ok(*head)
    }
    fn word(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.next()?))
    }
    fn count(&mut self) -> Result<usize, Error> {
        usize::try_from(self.word()?).map_err(|_| Error::Limit)
    }
}

pub fn decode(bytes: &[u8]) -> Result<Program, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    let mut input = Input(bytes);
    if input.next::<4>()? != *b"RVBC" {
        return Err(Error::Magic);
    }
    if u16::from_le_bytes(input.next()?) != VERSION {
        return Err(Error::Version);
    }
    if input.next::<1>()? != [LE] {
        return Err(Error::ByteOrder);
    }
    if input.next::<1>()? != [HEADER as u8] {
        return Err(Error::Layout);
    }
    let flags = input.word()?;
    // All 32 bits are assigned. The decoded program must reproduce
    // the exact capability word before the loader can return it.
    let registers = u16::from_le_bytes(input.next()?);
    if input.next::<2>()? != [0, 0] {
        return Err(Error::Layout);
    }
    let mut layout = Layout {
        registers,
        functions: None,
        words: input.count()?,
        numbers: input.count()?,
        strings: input.count()?,
        units: input.count()?,
        metadata: input.count()?,
        integers: 0,
        limbs: 0,
    };
    let size = input.count()?;
    layout.integers = input.count()?;
    if (flags & INTEGERS != 0) != (layout.integers != 0) {
        return Err(Error::Layout);
    }
    let expected = input.word()?;
    if flags & FUNCTIONS != 0 {
        layout.functions = Some(input.count()?);
    }
    if layout.integers != 0 {
        let extra = size.checked_sub(layout.length()?).ok_or(Error::Layout)?;
        if extra % 4 != 0 {
            return Err(Error::Layout);
        }
        layout.limbs = extra / 4;
    }
    if layout.length()? != size || bytes.len() > size {
        return Err(Error::Layout);
    }
    if bytes.len() < size {
        return Err(Error::Truncated);
    }
    if checksum(bytes) != expected {
        return Err(Error::Checksum);
    }

    // No allocation until the complete envelope has been checked.
    let mut functions = reserved(layout.functions.unwrap_or_default())?;
    for _ in 0..layout.functions.unwrap_or_default() {
        functions.push(Function {
            start: input.word()?,
            slots: u16::from_le_bytes(input.next()?),
            parent: u16::from_le_bytes(input.next()?),
            cells: u16::from_le_bytes(input.next()?),
            parameters: input.next::<1>()?[0],
            strict: match input.next::<1>()?[0] {
                0 => false,
                1 => true,
                _ => return Err(Error::Features),
            },
            length: input.next::<1>()?[0],
            ..Function::default()
        });
        let attributes = input.next::<1>()?[0];
        if attributes & !63 != 0 {
            return Err(Error::Features);
        }
        let function = functions.last_mut().expect("record");
        function.constructible = attributes & 1 != 0;
        function.parameter_patterns = attributes & 2 != 0;
        function.class_constructor = attributes & 4 != 0;
        function.derived = attributes & 8 != 0;
        function.generator = attributes & 16 != 0;
        function.asynchronous = attributes & 32 != 0;
    }
    let mut words = reserved(layout.words)?;
    for _ in 0..layout.words {
        words.push(input.word()?);
    }
    let mut numbers = reserved(layout.numbers)?;
    for _ in 0..layout.numbers {
        numbers.push(f64::from_bits(u64::from_le_bytes(input.next()?)));
    }
    let mut texts = reserved(layout.strings)?;
    let mut remaining = layout.units;
    for _ in 0..layout.strings {
        let len = input.count()?;
        remaining = remaining.checked_sub(len).ok_or(Error::Layout)?;
        let mut text = reserved(len)?;
        for _ in 0..len {
            text.push(u16::from_le_bytes(input.next()?));
        }
        texts.push(text);
    }
    if remaining != 0 {
        return Err(Error::Layout);
    }
    let mut integers = reserved(layout.integers)?;
    let mut remaining = layout.limbs;
    for _ in 0..layout.integers {
        let n = input.count()?;
        remaining = remaining.checked_sub(n).ok_or(Error::Layout)?;
        let mut words = reserved(n)?;
        for _ in 0..n {
            words.push(input.word()?);
        }
        integers.push(words);
    }
    if remaining != 0 || input.0.len() != layout.metadata {
        return Err(Error::Layout);
    }
    let program = Program::verify_unit(registers, words, numbers, texts, integers, functions)
        .map_err(Error::Invalid)?;
    if features(&program) != flags {
        return Err(Error::Features);
    }
    if layout.metadata == 0 {
        return Ok(program);
    }
    let tag = input.next::<4>()?;
    if !matches!(tag, SOURCE_TAG | LARGE_SOURCE_TAG | SYNTHETIC_TAG) {
        return Err(Error::Features);
    }
    let count = program.functions().len();
    let mut ranges = reserved(count)?;
    for _ in 0..count {
        ranges.push((input.word()?, input.word()?));
    }
    if large_source(&ranges) != (tag == LARGE_SOURCE_TAG) {
        return Err(Error::Layout);
    }
    let mut offsets = Vec::new();
    if tag == SYNTHETIC_TAG {
        let count = input.count()?;
        if count == 0 || count > input.0.len() / 9 {
            return Err(Error::Layout);
        }
        offsets = reserved(count)?;
        for _ in 0..count {
            offsets.push(input.word()?);
        }
    }
    let mut bytes = reserved(input.0.len())?;
    bytes.extend_from_slice(input.0);
    let text = alloc::string::String::from_utf8(bytes).map_err(|_| Error::Layout)?;
    let source = FunctionText { text, ranges };
    if tag == LARGE_SOURCE_TAG {
        program.with_large_function_text(source)
    } else {
        program
            .with_function_text(source)
            .and_then(|p| p.with_synthetic_offsets(offsets))
    }
    .map_err(Error::Invalid)
}
