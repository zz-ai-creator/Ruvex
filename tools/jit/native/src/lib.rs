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
    reads: Vec<Vec<u8>>,
    inputs: Vec<u8>,
    osr_inputs: Option<(usize, Vec<u8>)>,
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
fn lower(plan: &Verified<'_>, capacity: usize, phase: u8) -> Option<Code> {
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
    let region = phase >= 105;
    let mut inputs = std::collections::BTreeSet::new();
    let mut targets = BTreeMap::new();
    for &(block, at, d) in &blocks {
        if region {
            inputs.extend(d.register_effects()?.0);
            targets.insert(at, block);
        }
    }
    let loops = if phase >= 109 {
        plan.natural_loops().ok()?
    } else {
        vec![]
    };
    let links: std::collections::BTreeSet<_> = loops.iter().map(|l| (l.latch, l.header)).collect();
    let flags = cranelift_codegen::ir::MemFlags::new();
    // A variable is initialized in the ABI entry block, which dominates
    // every switch arm. Cranelift adds joins for overwritten carried values.
    let mut vars = [None; 256];
    if phase >= 112 {
        let carried: std::collections::BTreeSet<_> = loops
            .iter()
            .flat_map(|l| l.carried.iter().copied())
            .collect();
        // Bound the worst case number of inserted SSA parameters.
        if carried.len() * blocks.len() <= 32_768 {
            for &r in carried.intersection(&inputs) {
                let var = b.declare_var(F64);
                let value = b.ins().load(F64, flags, bank, i32::from(r) * 8);
                b.def_var(var, value);
                vars[r as usize] = Some(var);
            }
        }
    }
    let cursor = b.declare_var(I32);
    let zero = b.ins().iconst(I32, 0);
    b.def_var(cursor, zero);
    switch.emit(&mut b, pc, fallback);
    b.switch_to_block(fallback);
    let zero = b.ins().iconst(I32, 0);
    b.ins().return_(&[zero]);

    for (i, &(block, at, d)) in blocks.iter().enumerate() {
        use Op::*;
        b.switch_to_block(block);
        let read = |b: &mut FunctionBuilder<'_>, r: u8| {
            if let Some(var) = vars[r as usize] {
                b.use_var(var)
            } else {
                b.ins().load(F64, flags, bank, i32::from(r) * 8)
            }
        };
        let x = read(&mut b, d.b);
        let y = read(&mut b, d.c);
        let v = match d.op {
            True | Jump => b.ins().f64const(1.0),
            False => b.ins().f64const(0.0),
            IfTrue | IfFalse => {
                let c = read(&mut b, d.a);
                if d.op == IfTrue {
                    c
                } else {
                    let one = b.ins().f64const(1.0);
                    b.ins().fsub(one, c)
                }
            }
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
        let branch = matches!(d.op, Jump | IfTrue | IfFalse);
        if !branch {
            if let Some(var) = vars[d.a as usize] {
                b.def_var(var, v);
            } else {
                b.ins().store(flags, v, bank, i32::from(d.a) * 8);
            }
        }
        if region {
            // Cursor starts at zero. Only a strictly smaller-than-limit
            // cursor reaches another instruction. limit is at most BURST.
            let index = b.use_var(cursor);
            let wide = b.ins().uextend(I64, index);
            let off = b.ins().ishl_imm(wide, 3);
            let addr = b.ins().iadd(bank, off);
            b.ins().store(flags, v, addr, 256 * 8);
            let used = b.ins().iadd_imm(index, 1);
            b.def_var(cursor, used);
            let done = b.create_block();

            let more = b.ins().icmp(
                cranelift_codegen::ir::condcodes::IntCC::UnsignedLessThan,
                used,
                limit,
            );
            let fall = targets.get(&(at + 1)).copied().unwrap_or(done);
            // A single budget edge suffices when there is only one possible
            // continuation. It cannot escape the VM's poll window.
            if phase >= 113 && (!branch || d.op == Jump) {
                let next = if !branch {
                    fall
                } else {
                    let dest = (at + 1).checked_add_signed(d.displacement() as isize)?;
                    if dest > at || links.contains(&(at, dest)) {
                        targets.get(&dest).copied().unwrap_or(done)
                    } else {
                        done
                    }
                };
                if next == done {
                    b.ins().jump(done, &[]);
                } else {
                    b.ins().brif(more, next, &[], done, &[]);
                }
                b.switch_to_block(done);
                b.ins().return_(&[used]);
                continue;
            }
            let dispatch = b.create_block();
            b.ins().brif(more, dispatch, &[], done, &[]);
            b.switch_to_block(dispatch);
            if branch {
                let dest = (at + 1).checked_add_signed(d.displacement() as isize)?;
                let target = if (phase >= 108 && dest > at)
                    || (phase >= 111 && links.contains(&(at, dest)))
                {
                    targets.get(&dest).copied().unwrap_or(done)
                } else {
                    done
                };
                if d.op == Jump {
                    b.ins().jump(target, &[]);
                } else {
                    let zero = b.ins().f64const(0.);
                    let yes = b.ins().fcmp(FloatCC::NotEqual, v, zero);
                    let no = if phase >= 107 { fall } else { done };
                    b.ins().brif(yes, target, &[], no, &[]);
                }
            } else {
                b.ins().jump(fall, &[]);
            }
            b.switch_to_block(done);
            b.ins().return_(&[used]);
            continue;
        }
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
    let mut reads = Vec::new();
    if (101..105).contains(&phase) {
        reads.resize_with(range.len(), Vec::new);
        for (_, pc, d) in blocks {
            reads[pc - range.start] = d.register_effects()?.0.collect();
        }
    }
    let osr_inputs = if phase >= 114 && matches!(plan.unit().entry(), Entry::Backedge { .. }) {
        let pc = plan.unit().pc();
        let live = plan.unit().live_in(pc)?;
        Some((
            pc,
            inputs
                .iter()
                .copied()
                .filter(|&r| live.contains(r as usize))
                .collect(),
        ))
    } else {
        None
    };
    Some(Code {
        osr_inputs,
        reads,
        inputs: inputs.into_iter().collect(),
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
    phase: u8,
    timer: Option<Instant>,
    scratch: Option<Box<[f64; 256 + BURST]>>,
    index: Vec<Option<Code>>,
}
pub fn install<const HOT: usize>(task: &mut ruvex_vm::Task<'_>) {
    task.install_accelerator::<Compiler<HOT>>();
}
pub fn experiment<const HOT: usize>(task: &mut ruvex_vm::Task<'_>, phase: u8) {
    task.install_experiment::<Compiler<HOT>>(phase);
}
impl<const HOT: usize> Accelerator for Compiler<HOT> {
    fn configure(&mut self, phase: u8) {
        self.phase = phase;
    }
    fn committed(&mut self, paid: usize, requested: usize, entry: Option<Entry>) {
        if let Some(now) = self.timer.take() {
            self.stats.timing[3] += now.elapsed().as_nanos();
        }
        self.stats.retired += paid as u64;
        self.stats.osr += u64::from(paid > 0 && matches!(entry, Some(Entry::Backedge { .. })));
        self.stats.deopts += u64::from(paid != requested);
    }
    fn control(&self) -> bool {
        self.phase >= 105
    }
    fn elide_unchanged(&self) -> bool {
        self.phase >= 102
    }
    fn freeze(&mut self) {
        if self.phase >= 99 && !self.frozen {
            for (&(f, branch), slot) in &mut self.cache {
                if branch.is_none() && f < 4096 {
                    if self.index.len() <= f as usize {
                        self.index.resize_with(f as usize + 1, || None);
                    }
                    self.index[f as usize] = slot.code.take();
                }
            }
        }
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
        let profile = self.phase == 97;
        let start = profile.then(Instant::now);
        let branch = match s.entry {
            Some(Entry::Backedge { branch }) => Some(branch),
            _ => None,
        };
        let key = (s.function, branch);
        let code = if self.frozen && self.phase >= 99 && branch.is_none() && s.function < 4096 {
            self.index.get(s.function as usize).and_then(Option::as_ref)
        } else {
            let slot = if self.frozen || self.cache.len() >= MAX_FUNCTIONS {
                match self.cache.get_mut(&key) {
                    Some(slot) => slot,
                    None => {
                        if self.phase == 98 {
                            self.stats.misses[3] += 1;
                        }
                        return None;
                    }
                }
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
                        let mut plan = Verified::new(unit, graph).ok()?;
                        if self.phase >= 103 {
                            plan.extend_scalars(self.phase).ok()?;
                        }
                        lower(&plan, CACHE_BYTES - self.stats.bytes, self.phase)
                    })();
                    self.stats.compile_ns += time.elapsed().as_nanos();
                    if let Some(code) = &slot.code {
                        self.stats.bytes += code.bytes;
                        self.stats.functions += 1;
                    }
                }
            }
            slot.code.as_ref()
        };
        let Some(code) = code else {
            if self.phase == 98 {
                self.stats.misses[0] += 1;
            }
            return None;
        };
        if !code.enabled.get(s.pc.checked_sub(code.start)?).copied()? {
            if self.phase == 98 {
                self.stats.misses[1] += 1;
            }
            return None;
        }
        if let Some(now) = start {
            self.stats.timing[0] += now.elapsed().as_nanos();
        }
        let prep = profile.then(Instant::now);
        let mut local;
        let bank = if self.phase >= 100 {
            self.scratch
                .get_or_insert_with(|| Box::new([0.; 256 + BURST]))
                .as_mut()
        } else {
            local = [0.; 256 + BURST];
            &mut local
        };
        if self.phase >= 105 {
            // Over-approximate all possible live-ins. Only statically
            // proven operands are consumed. VM rechecks each before commit.
            let incoming = match &code.osr_inputs {
                Some((pc, live)) if *pc == s.pc => live,
                Some(_) => return None,
                None => &code.inputs,
            };
            for &r in incoming {
                bank[r as usize] = s.scalar(r).unwrap_or(0.);
            }
            self.stats.entries += 1;
            let used = code.pages.call(s.pc as u32, bank, s.limit as u32) as usize;
            if used == 0 || used > s.limit {
                self.stats.deopts += 1;
                return None;
            }
            out[..used].copy_from_slice(&bank[256..256 + used]);
            return Some(used);
        }
        let mut defined = [false; 256];
        let mut count = 0;
        for pc in s.pc..s.pc + s.limit {
            if !code.enabled.get(pc - code.start).copied().unwrap_or(false) {
                break;
            }
            let d = p.at(pc)?;
            let mut load = |r: u8| -> Option<()> {
                let i = usize::from(r);
                if !defined[i] {
                    let Some(n) = s.number(r) else {
                        if self.phase == 98 {
                            self.stats.misses[2] += 1;
                        }
                        return None;
                    };
                    bank[i] = n;
                    defined[i] = true;
                }
                Some(())
            };
            if self.phase >= 101 {
                for &r in &code.reads[pc - code.start] {
                    load(r)?;
                }
            } else {
                for r in d.register_effects()?.0 {
                    load(r)?;
                }
            }
            defined[usize::from(d.a)] = true;
            count += 1;
        }
        self.stats.entries += 1;
        if let Some(now) = prep {
            self.stats.timing[1] += now.elapsed().as_nanos();
        }
        let native = profile.then(Instant::now);
        let used = code.pages.call(s.pc as u32, bank, count);
        if let Some(now) = native {
            self.stats.timing[2] += now.elapsed().as_nanos();
            self.timer = Some(Instant::now());
        }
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
