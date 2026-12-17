//! Text output is streamed so output size need not fit a single buffer.
use core::fmt::{self, Write};
use ruvex_bytecode::{Op::*, Program};

pub fn disassemble(p: &Program, out: &mut impl Write) -> fmt::Result {
    writeln!(
        out,
        "RVBC v{} registers={} words={} numbers={} strings={} integers={} features=0x{:x}",
        super::VERSION,
        p.slots(),
        p.words().len(),
        p.numbers().len(),
        p.strings().len(),
        p.integers().len(),
        super::features(p)
    )?;
    for (i, n) in p.numbers().iter().enumerate() {
        writeln!(out, "n{i} = {n:?} [0x{:016x}]", n.to_bits())?;
    }
    for (i, s) in p.strings().iter().enumerate() {
        write!(out, "s{i} = \"")?;
        for unit in s {
            write!(out, "\\u{unit:04x}")?;
        }
        writeln!(out, "\"")?;
    }
    for (i, words) in p.integers().iter().enumerate() {
        write!(out, "i{i} = 0x")?;
        if words.is_empty() {
            write!(out, "0")?;
        }
        for word in words.iter().rev() {
            write!(out, "{word:08x}")?;
        }
        writeln!(out, "n")?;
    }
    for (id, f) in p.functions().iter().enumerate() {
        writeln!(
            out,
            "f{id} @{:06} slots={} parent=f{} cells={} params={} length={} strict={} constructible={}",
            f.start, f.slots, f.parent, f.cells, f.parameters, f.length, f.strict, f.constructible
        )?;
    }
    for (pc, raw) in p.words().iter().enumerate() {
        let ins = p.at(pc).expect("verified");
        let (a, b, c) = (ins.a, ins.b, ins.c);
        let destination = || pc as i64 + 1 + i64::from(ins.displacement());
        write!(out, "{pc:06}  {raw:08x}  {:?} ", ins.op)?;
        match ins.op {
            Closure => writeln!(out, "r{a}, f{}", ins.bc())?,
            NamedClosure | GetterClosure | SetterClosure => {
                writeln!(out, "r{a}, f{}, name=r{a}", ins.bc())?
            }
            CallList | ConstructList => writeln!(out, "r{a}, r{b}, args=r{c}")?,
            Rest => writeln!(out, "r{a}, from={b}")?,
            Call | Construct => writeln!(out, "r{a}, r{b}, argc={c}")?,
            MapArgument => writeln!(out, "r{a}, argument={b}, cell={c}")?,
            FreshCells | NextCells => writeln!(out, "cells={b}..={c}")?,
            InitCell | StoreCell | LoadCell => writeln!(out, "r{a}, depth={b}, cell={c}")?,
            Constant => writeln!(out, "r{a}, n{}", ins.bc())?,
            BigInt => writeln!(out, "r{a}, i{}", ins.bc())?,
            BeginScript => writeln!(out, "script={}", ins.bc())?,
            DeclareName => writeln!(out, "kind={a}, s{}", ins.bc())?,
            InitName | LoadName | ProbeName | StoreName | StoreLoose | Text | LoadGlobal
            | StoreGlobal => writeln!(out, "r{a}, s{}", ins.bc())?,
            Raise => writeln!(out, "{:?}", ins.exception().expect("verified"))?,
            Jump => writeln!(out, "-> {:06}", destination())?,
            Guard | IfFalse => writeln!(out, "r{a} -> {:06}", destination())?,
            Empty | True | False | Null | Return | Throw | NewObject | NewArray | Elide
            | Receiver | Arguments => writeln!(out, "r{a}")?,
            Copy | Negate | Positive | Not | TypeOf | BitNot | ToKey | SetPrototype | Append
            | Extend | Spread | ToNumeric | Increment | Decrement | Enumerate | NextKey => {
                writeln!(out, "r{a}, r{b}")?
            }
            Plus | Minus | Times | Power | Quotient | Rem | Less | Greater | AtMost | AtLeast
            | StrictEq | StrictNe | Equal | NotEqual | BitAnd | BitOr | BitXor | ShiftLeft
            | ShiftRight | LogicalRight | Get | Has | ReferenceKey | InstanceOf | Delete
            | StrictDelete | Getter | Setter | Define | Set | StrictSet => {
                writeln!(out, "r{a}, r{b}, r{c}")?
            }
        }
    }
    Ok(())
}
