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
            "f{id} @{:06} slots={} parent=f{} cells={} params={} length={} strict={} constructible={} parameter_patterns={} class_constructor={} derived={} generator={} async={}",
            f.start,
            f.slots,
            f.parent,
            f.cells,
            f.parameters,
            f.length,
            f.strict,
            f.constructible,
            f.parameter_patterns,
            f.class_constructor,
            f.derived,
            f.generator,
            f.asynchronous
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
            CallList | EvalList | StrictEvalList | ConstructList | SuperList => {
                writeln!(out, "r{a}, r{b}, args=r{c}")?
            }
            ModuleAwait | GeneratorStart | Yield | YieldResult | ResumeKind | PrivateName => {
                writeln!(out, "r{a}")?
            }
            PrivateGet => writeln!(out, "r{a}, receiver=r{b}, key=r{c}")?,
            PrivateHas => writeln!(out, "r{a}, key=r{b}, receiver=r{c}")?,
            PrivateField | PrivateMethod | PrivateGetter | PrivateSetter | PrivateSet => {
                writeln!(out, "receiver=r{a}, key=r{b}, value=r{c}")?
            }
            HomePrototype => writeln!(out, "r{a}")?,
            GetSuper => writeln!(out, "r{a}, base=r{b}, this=r{}, key=r{c}", b + 1)?,
            SetSuper | StrictSetSuper => {
                writeln!(out, "base=r{a}, this=r{}, key=r{b}, value=r{c}", a + 1)?
            }
            SuperBase | BindThis => writeln!(out, "r{a}, depth={b}")?,
            Rest => writeln!(out, "r{a}, from={b}")?,
            Call | EvalCall | StrictEvalCall | Construct | SuperCall => {
                writeln!(out, "r{a}, r{b}, argc={c}")?
            }
            BeginModule | PublishModule => writeln!(out, "cell={a}, s{}", ins.bc())?,
            BindImport | BindExport => writeln!(out, "r{a}, r{b}, cell={c}")?,
            MapArgument => writeln!(out, "r{a}, argument={b}, cell={c}")?,
            FreshCells | NextCells => writeln!(out, "cells={b}..={c}")?,
            InitCell | StoreCell | LoadCell => writeln!(out, "r{a}, depth={b}, cell={c}")?,
            Constant => writeln!(out, "r{a}, n{}", ins.bc())?,
            BigInt => writeln!(out, "r{a}, i{}", ins.bc())?,
            ImportMeta => writeln!(out, "r{a} module={}", ins.bc())?,
            OpenVars if ins.a == 1 => writeln!(out, " body")?,
            OpenVars => writeln!(out)?,
            EvalScope => writeln!(out, "s{}", ins.bc())?,
            BeginScript => writeln!(out, "script={} strict={}", ins.bc(), ins.a != 0)?,
            DeclareName => writeln!(out, "kind={a}, s{}", ins.bc())?,
            InitName | LoadName | DeleteName | ScopedLoad | ScopedStore | ScopedDelete
            | ScopedResolve | ScopedPut | ProbeScope | ShadowsScope | CaptureLoose
            | ResolveLoose | MissingName | ProbeName | StoreName | PutLoose | StoreLoose | Text
            | RegExpLiteral | TemplateObject | TextModule | BytesModule | RegisterModule
            | LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal | MissingGlobal => {
                writeln!(out, "r{a}, s{}", ins.bc())?
            }
            NewObject => writeln!(out, "r{a}, capacity={b}")?,
            GetLiteral => writeln!(out, "r{a}, r{b}, s{c}")?,
            GetIndex => writeln!(out, "r{a}, r{b}, index={c}")?,
            ArrayPrefix => writeln!(out, "r{a}, r{b}, count={c}")?,
            Raise => writeln!(out, "{:?}", ins.exception().expect("verified"))?,
            Jump => writeln!(out, "-> {:06}", destination())?,
            Guard | IfTrue | IfFalse => writeln!(out, "r{a} -> {:06}", destination())?,
            Empty | True | False | Null | Return | Throw | NewNamespace | SealNamespace
            | NewArray | Elide | NewTarget | Receiver | Arguments | IteratorKey
            | UnscopablesKey | AsyncIteratorKey | RegisterResource | ModuleJoin
            | ImportFunction | SyncContinuation | RequireObject | CheckHeritage => {
                writeln!(out, "r{a}")?
            }
            BoxScope | ObjectFlag | IsNullish | Copy | Negate | Positive | Not | TypeOf
            | BitNot | ToKey | ToText | SetPrototype | Append | Extend | Spread | ToNumeric
            | Increment | Decrement | Enumerate | NextKey => writeln!(out, "r{a}, r{b}")?,
            Plus | Minus | Times | Power | Quotient | Rem | Less | Greater | AtMost | AtLeast
            | StrictEq | StrictNe | Equal | NotEqual | BitAnd | BitOr | BitXor | ShiftLeft
            | ShiftRight | LogicalRight | Get | Has | ReferenceKey | InstanceOf | Delete
            | StrictDelete | Inherit | ClassMethod | ClassGetter | ClassSetter | Getter
            | Setter | Define | Set | StrictSet | SpreadExcept => {
                writeln!(out, "r{a}, r{b}, r{c}")?
            }
        }
    }
    Ok(())
}
