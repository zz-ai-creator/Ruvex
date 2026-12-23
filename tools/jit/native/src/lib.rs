//! Thread-independent, task-local numeric compiler. No feedback specialization.
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("This optional executable-memory host requires Linux x86-64");
mod pages;
use cranelift_codegen::{
    Context,
    ir::{
        AbiParam, InstBuilder,
        condcodes::FloatCC,
        types::{F64, I32, I64},
    },
    isa::TargetIsa,
    settings,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use ruvex_bytecode::{Op, Program};
use ruvex_jit::{
    Entry, Unit,
    ir::{Graph, Verified},
};
use ruvex_vm::jit::{Accelerator, BURST, NumericStep, Stats};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
    time::Instant,
};

struct Code {
    start: usize,
    enabled: Vec<bool>,
    pages: pages::Pages,
    bytes: usize,
}

fn isa() -> Option<&'static dyn TargetIsa> {
    static ISA: OnceLock<Option<Arc<dyn TargetIsa>>> = OnceLock::new();
    ISA.get_or_init(|| {
        cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(settings::builder()))
            .ok()
    })
    .as_deref()
}
#[allow(unsafe_code)]
fn lower(plan: &Verified<'_>, capacity: usize) -> Option<Code> {
    let isa = isa()?;
    let mut ctx = Context::new();
    let sig = &mut ctx.func.signature;
    sig.call_conv = isa.default_call_conv();
    sig.params.extend([I32, I64, I32].map(AbiParam::new));
    sig.returns.push(AbiParam::new(I32));
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
    let head = b.create_block();
    b.switch_to_block(head);
    b.append_block_params_for_function_params(head);
    let args = b.block_params(head).to_vec();
    let (pc, bank, limit) = (args[0], args[1], args[2]);
    let fallback = b.create_block();
    let mut switch = Switch::new();
    let mut blocks = vec![];
    let range = plan.unit().range();
    let mut enabled = vec![false; range.len()];
    for n in plan.operations() {
        let block = b.create_block();
        switch.set_entry(n.pc as u128, block);
        enabled[n.pc - range.start] = true;
        blocks.push((block, n.pc, n.op));
    }
    if blocks.is_empty() {
        return None;
    }
    switch.emit(&mut b, pc, fallback);
    b.switch_to_block(fallback);
    let zero = b.ins().iconst(I32, 0);
    b.ins().return_(&[zero]);
    let flags = cranelift_codegen::ir::MemFlags::new();
    for (i, &(block, at, d)) in blocks.iter().enumerate() {
        use Op::*;
        b.switch_to_block(block);
        // All offsets are constants derived from u8 operands. The final
        // BURST cells form a ring of intermediate writes indexed by PC.
        let x = b.ins().load(F64, flags, bank, i32::from(d.b) * 8);
        let y = b.ins().load(F64, flags, bank, i32::from(d.c) * 8);
        let v = match d.op {
            Constant => {
                let bits = b
                    .ins()
                    .iconst(I64, plan.unit().constant(d.bc())?.to_bits() as i64);
                b.ins()
                    .bitcast(F64, cranelift_codegen::ir::MemFlags::new(), bits)
            }
            Copy | Positive => x,
            Negate => b.ins().fneg(x),
            Plus => b.ins().fadd(x, y),
            Minus => b.ins().fsub(x, y),
            Times => b.ins().fmul(x, y),
            Quotient => b.ins().fdiv(x, y),
            Increment | Decrement => {
                let one = b.ins().f64const(1.0);
                if d.op == Increment {
                    b.ins().fadd(x, one)
                } else {
                    b.ins().fsub(x, one)
                }
            }
            op => {
                let cc = match op {
                    Less => FloatCC::LessThan,
                    Greater => FloatCC::GreaterThan,
                    AtMost => FloatCC::LessThanOrEqual,
                    AtLeast => FloatCC::GreaterThanOrEqual,
                    StrictEq => FloatCC::Equal,
                    StrictNe => FloatCC::NotEqual,
                    _ => return None,
                };
                let yes = b.ins().fcmp(cc, x, y);
                let one = b.ins().f64const(1.0);
                let zero = b.ins().f64const(0.0);
                b.ins().select(yes, one, zero)
            }
        };
        b.ins().store(flags, v, bank, i32::from(d.a) * 8);
        b.ins()
            .store(flags, v, bank, ((256 + at % BURST) * 8) as i32);
        let here = b.ins().iconst(I32, (at + 1) as i64);
        let used = b.ins().isub(here, pc);
        if let Some(&(next, next_pc, _)) = blocks.get(i + 1)
            && next_pc == at + 1
        {
            let more = b.ins().icmp(
                cranelift_codegen::ir::condcodes::IntCC::UnsignedLessThan,
                used,
                limit,
            );
            let done = b.create_block();
            b.ins().brif(more, next, &[], done, &[]);
            b.switch_to_block(done);
        }
        b.ins().return_(&[used]);
    }
    b.seal_all_blocks();
    b.finalize();
    ctx.verify(isa).ok()?;
    let code = ctx.compile(isa, &mut Default::default()).ok()?;
    if !code.buffer.relocs().is_empty() {
        return None;
    }
    let data = code.code_buffer();
    let bytes = data.len().next_multiple_of(4096);
    if bytes > capacity {
        return None;
    }
    Some(Code {
        start: range.start,
        enabled,
        // SAFETY: verified System V code above has no external relocations.
        // Loads and stores are restricted to the borrowed numeric bank.
        pages: unsafe { pages::Pages::publish(data)? },
        bytes,
    })
}

const CACHE_BYTES: usize = 4 << 20;
const MAX_FUNCTIONS: usize = 256;
#[derive(Default)]
struct Slot {
    hits: usize,
    code: Option<Code>,
}
#[derive(Default)]
struct Compiler<const HOT: usize = 128> {
    cache: BTreeMap<(u16, Option<usize>), Slot>,
    stats: Stats,
    frozen: bool,
}
pub fn install<const HOT: usize>(task: &mut ruvex_vm::Task<'_>) {
    task.install_accelerator::<Compiler<HOT>>();
}
impl<const HOT: usize> Accelerator for Compiler<HOT> {
    fn committed(&mut self, paid: usize, requested: usize, entry: Option<Entry>) {
        self.stats.retired += paid as u64;
        self.stats.osr += u64::from(paid > 0 && matches!(entry, Some(Entry::Backedge { .. })));
        self.stats.deopts += u64::from(paid != requested);
    }
    fn freeze(&mut self) {
        self.frozen = true;
    }
    fn stats(&self) -> Stats {
        self.stats
    }
    fn execute(&mut self, p: &Program, s: NumericStep<'_>, out: &mut [f64; BURST]) -> usize {
        self.run(p, s, out).unwrap_or(0)
    }
}
impl<const HOT: usize> Compiler<HOT> {
    fn run(&mut self, p: &Program, s: NumericStep<'_>, out: &mut [f64; BURST]) -> Option<usize> {
        let branch = match s.entry {
            Some(Entry::Backedge { branch }) => Some(branch),
            _ => None,
        };
        let key = (s.function, branch);
        let slot = if self.frozen || self.cache.len() >= MAX_FUNCTIONS {
            self.cache.get_mut(&key)?
        } else {
            self.cache.entry(key).or_default()
        };
        if !self.frozen && slot.hits < HOT.max(1) {
            slot.hits += 1;
            if slot.hits == HOT.max(1) {
                let time = Instant::now();
                slot.code = (|| {
                    let unit = Unit::new(p, s.function, s.entry.unwrap_or(Entry::Function))?;
                    if unit.range().len() > 2048 {
                        return None;
                    }
                    let graph = Graph::build(&unit).ok()?;
                    let plan = Verified::new(unit, graph).ok()?;
                    lower(&plan, CACHE_BYTES - self.stats.bytes)
                })();
                self.stats.compile_ns += time.elapsed().as_nanos();
                if let Some(code) = &slot.code {
                    self.stats.bytes += code.bytes;
                    self.stats.functions += 1;
                }
            }
        }
        let code = slot.code.as_ref()?;
        if !code.enabled.get(s.pc.checked_sub(code.start)?).copied()? {
            return None;
        }
        let mut bank = [0.; 256 + BURST];
        let mut defined = [false; 256];
        let mut count = 0;
        for pc in s.pc..s.pc + s.limit {
            if !code.enabled.get(pc - code.start).copied().unwrap_or(false) {
                break;
            }
            let d = p.at(pc)?;
            for r in d.register_effects()?.0 {
                let i = usize::from(r);
                if !defined[i] {
                    let n = s.number(r)?;
                    bank[i] = n;
                    defined[i] = true;
                }
            }
            defined[usize::from(d.a)] = true;
            count += 1;
        }
        self.stats.entries += 1;
        let used = code.pages.call(s.pc as u32, &mut bank, count);
        if used != count {
            self.stats.deopts += 1;
            return None;
        }
        for (i, v) in out.iter_mut().take(used as usize).enumerate() {
            *v = bank[256 + (s.pc + i) % BURST];
        }
        Some(used as usize)
    }
}
