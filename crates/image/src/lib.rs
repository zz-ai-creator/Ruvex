//! Experimental portable register program images. No I/O and no unchecked entry.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use ruvex_bytecode::{
    Function, Invalid, MAX_CONSTANTS, MAX_LIMBS, MAX_SLOTS, MAX_UNITS, MAX_WORDS, Program,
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

fn features(p: &Program) -> u32 {
    use ruvex_bytecode::Op::*;
    let mut bits = if p.integers().is_empty() { 0 } else { INTEGERS };
    if !p.functions().is_empty() {
        bits |= FUNCTIONS;
    }
    for pc in 0..p.words().len() {
        match p.at(pc).expect("verified").op {
            Call | Construct | Closure | InitCell | LoadCell | StoreCell | Receiver | Arguments
            | MapArgument => bits |= FUNCTIONS,
            NamedClosure | GetterClosure | SetterClosure => bits |= FUNCTIONS | CLOSURE_NAMES,
            LoadGlobal | StoreGlobal => bits |= GLOBALS,
            BeginScript | DeclareName | InitName | LoadName | ProbeName | StoreName
            | StoreLoose => bits |= SCRIPT_NAMES,
            Enumerate | NextKey => bits |= ENUMERATION,
            ReferenceKey => bits |= REFERENCE_KEY | OBJECTS,
            TypeOf => bits |= TYPEOF,
            Guard | Throw => bits |= HANDLERS,
            InstanceOf => bits |= INSTANCEOF,
            FreshCells | NextCells => bits |= ITERATION_CELLS | FUNCTIONS,
            NewArray | Elide | Append | Extend => bits |= ARRAYS,
            CallList | ConstructList | Rest => bits |= ARRAYS | FUNCTIONS,
            Getter | Setter => bits |= ACCESSORS,
            Raise => bits |= EXCEPTIONS,
            Get => bits |= PROPERTIES,
            Spread => bits |= SPREAD,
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
    + MAX_CONSTANTS * 14;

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
            || self.limbs > MAX_LIMBS
        {
            return Err(Error::Limit);
        }
        // All operands are bounded above. Their sum fits a 32-bit address space.
        Ok(HEADER
            + self.functions.map_or(0, |n| 4 + 14 * n)
            + self.words * 4
            + self.numbers * 8
            + self.strings * 4
            + self.units * 2
            + self.integers * 4
            + self.limbs * 4)
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut x = u32::MAX;
    for b in bytes[..CHECK].iter().chain(&bytes[HEADER..]) {
        x ^= u32::from(*b);
        for _ in 0..8 {
            x = (x >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(x & 1));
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
        0,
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
                u8::from(f.constructible),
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
    if flags
        & !(INTEGERS
            | OPERATORS
            | EXCEPTIONS
            | PROPERTIES
            | OBJECTS
            | UPDATES
            | SPREAD
            | POWER
            | FUNCTIONS
            | ACCESSORS
            | ARRAYS
            | GLOBALS
            | TYPEOF
            | HANDLERS
            | INSTANCEOF
            | ITERATION_CELLS
            | SCRIPT_NAMES
            | CLOSURE_NAMES
            | ENUMERATION
            | REFERENCE_KEY)
        != 0
    {
        return Err(Error::Features);
    }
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
        integers: 0,
        limbs: 0,
    };
    if input.word()? != 0 {
        return Err(Error::Features);
    } // future debug section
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
            constructible: match input.next::<1>()?[0] {
                0 => false,
                1 => true,
                _ => return Err(Error::Features),
            },
        });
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
    if remaining != 0 || !input.0.is_empty() {
        return Err(Error::Layout);
    }
    let program = Program::verify_unit(registers, words, numbers, texts, integers, functions)
        .map_err(Error::Invalid)?;
    if features(&program) != flags {
        return Err(Error::Features);
    }
    Ok(program)
}
