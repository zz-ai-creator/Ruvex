//! Thread-independent, task-local numeric compiler. No feedback specialization.
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("This optional executable-memory host requires Linux x86-64");
mod pages;
mod pipeline;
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
pub use pipeline::ORDER;
use pipeline::Pipeline;
use ruvex_bytecode::{Op, Program};
use ruvex_jit::{
    Entry, Unit,
    ir::{Graph, Verified},
};
use ruvex_vm::jit::{Accelerator, BURST, NumericStep, Stats, WINDOW};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
    time::Instant,
};

enum Sites {
    Plain(Vec<bool>),
    Packed(Vec<u64>),
}
impl Sites {
    fn contains(&self, offset: usize) -> bool {
        match self {
            Self::Plain(v) => v.get(offset).copied().unwrap_or(false),
            Self::Packed(bits) => bits
                .get(offset / 64)
                .is_some_and(|x| x & (1 << (offset % 64)) != 0),
        }
    }
    fn new(v: Vec<bool>, pack: bool) -> Self {
        if !pack {
            return Self::Plain(v);
        }
        let mut bits = vec![0; v.len().div_ceil(64)];
        for (i, set) in v.into_iter().enumerate() {
            if set {
                bits[i / 64] |= 1 << (i % 64)
            }
        }
        Self::Packed(bits)
    }
}
struct Code {
    span: usize,
    bounds: Vec<u8>,
    start: usize,
    enabled: Sites,
    reads: Vec<Vec<u8>>,
    prepared: Vec<Option<Vec<u8>>>,
    inputs: Vec<u8>,
    osr_inputs: Option<(usize, Vec<u8>)>,
    pages: pages::Pages,
    bytes: usize,
}

impl Code {
    // Payload capacity only, excluding tree and allocator bookkeeping.
    fn metadata(&self) -> usize {
        let sites = match &self.enabled {
            Sites::Plain(x) => x.capacity(),
            Sites::Packed(x) => 8 * x.capacity(),
        };
        sites
            + self.bounds.capacity()
            + self.inputs.capacity()
            + self.reads.capacity() * size_of::<Vec<u8>>()
            + self.reads.iter().map(Vec::capacity).sum::<usize>()
            + self.prepared.capacity() * size_of::<Option<Vec<u8>>>()
            + self
                .prepared
                .iter()
                .flatten()
                .map(Vec::capacity)
                .sum::<usize>()
            + self.osr_inputs.as_ref().map_or(0, |(_, v)| v.capacity())
    }
}
fn indexed<'a>(dense: &'a [Option<Code>], sparse: &'a [(u16, Code)], id: u16) -> Option<&'a Code> {
    if sparse.is_empty() {
        dense.get(id as usize)?.as_ref()
    } else {
        sparse
            .binary_search_by_key(&id, |pair| pair.0)
            .ok()
            .map(|i| &sparse[i].1)
    }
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
    let passes = Pipeline::through(phase);
    let folded = passes.has(116).then(|| plan.constants());
    let aliases = passes.has(118).then(|| plan.available_values());
    let region = phase >= 105;
    let mut inputs = std::collections::BTreeSet::new();
    let mut targets = BTreeMap::new();
    for &(block, at, d) in &blocks {
        if region {
            inputs.extend(d.register_effects()?.0);
            targets.insert(at, block);
        }
    }
    if let Some(a) = &aliases {
        inputs.extend(a.iter().flatten().copied());
    }
    let loops = if phase >= 109 {
        plan.natural_loops().ok()?
    } else {
        vec![]
    };
    let mut links: std::collections::BTreeSet<_> =
        loops.iter().map(|l| (l.latch, l.header)).collect();
    // Irreducible edges need no loop transformation. Both endpoints must
    // already be verified and the native cursor checks fuel on every edge.
    if passes.has(165) {
        for &(_, pc, d) in &blocks {
            if matches!(d.op, Op::Jump | Op::IfTrue | Op::IfFalse) {
                let to = (pc + 1).checked_add_signed(d.displacement() as isize)?;
                if to <= pc && targets.contains_key(&to) && plan.unit().live_in(to).is_some() {
                    links.insert((pc, to));
                }
            }
        }
    }
    // Acyclic forward edges have known successor lengths in reverse order.
    // A licensed backedge uses the hard cap. Unsupported successors exit.
    let mut bounds = Vec::new();
    if passes.has(157) {
        bounds.resize(range.len(), 0u8);
        for &(_, at, d) in blocks.iter().rev() {
            let continuation = |to: usize| -> u8 {
                if !targets.contains_key(&to) {
                    0
                } else if to > at {
                    bounds[to - range.start]
                } else if links.contains(&(at, to)) {
                    WINDOW as u8
                } else {
                    0
                }
            };
            let fall = continuation(at + 1);
            let next = match d.op {
                Op::IfFalse | Op::IfTrue | Op::Jump => {
                    let to = (at + 1).checked_add_signed(d.displacement() as isize)?;
                    if d.op == Op::Jump {
                        continuation(to)
                    } else {
                        continuation(to).max(fall)
                    }
                }
                _ => fall,
            };
            bounds[at - range.start] = next.saturating_add(1).min(WINDOW as u8);
        }
    }
    let flags = cranelift_codegen::ir::MemFlags::new();
    // A variable is initialized in the ABI entry block, which dominates
    // every switch arm. Cranelift adds joins for overwritten carried values.
    let mut vars = [None; 256];
    if phase >= 112 {
        let mut carried: std::collections::BTreeSet<_> = loops
            .iter()
            .flat_map(|l| l.carried.iter().copied())
            .collect();
        // Cranelift variables receive ABI defaults for every external entry.
        // Select values live at control-flow joins first, then local temporaries.
        if passes.has(158) {
            for &(_, at, d) in &blocks {
                if matches!(d.op, Op::IfTrue | Op::IfFalse | Op::Jump) {
                    let to = (at + 1).checked_add_signed(d.displacement() as isize)?;
                    if let Some(live) = plan.unit().live_in(to) {
                        carried.extend(
                            inputs
                                .iter()
                                .copied()
                                .filter(|&r| live.contains(r as usize)),
                        );
                    }
                }
            }
        }
        if passes.has(160) {
            carried.extend(inputs.iter().copied());
        }
        // Prefer loop-carried locations when all live values would exceed
        // the SSA parameter budget. Others continue through the scalar bank.
        if passes.has(166) && carried.len() * blocks.len() > 32768 {
            let mut rank = [0u32; 256];
            for l in &loops {
                for &r in &l.carried {
                    rank[r as usize] += 1;
                }
            }
            let mut regs: Vec<_> = carried.intersection(&inputs).copied().collect();
            regs.sort_by_key(|&r| core::cmp::Reverse(rank[r as usize]));
            carried = regs.into_iter().take(32768 / blocks.len()).collect();
        }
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
    // Pure scalar constants can be materialized above all loop entries.
    // Nothing depending on a mutable slot is moved above the switch.
    let mut invariants = BTreeMap::new();
    if passes.has(119)
        && !loops.is_empty()
        && let Some(values) = &folded
    {
        for value in values.iter().flatten() {
            invariants
                .entry(value.to_bits())
                .or_insert_with(|| b.ins().f64const(*value));
        }
    }
    if passes.has(137) {
        b.set_cold_block(fallback);
    }
    let cursor = b.declare_var(I32);
    let zero = b.ins().iconst(I32, 0);
    b.def_var(cursor, zero);
    let shared = passes.has(138).then(|| b.create_block());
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
        let v = if let Some(value) = folded.as_ref().and_then(|v| v[at - range.start]) {
            invariants
                .get(&value.to_bits())
                .copied()
                .unwrap_or_else(|| b.ins().f64const(value))
        } else if let Some(r) = aliases.as_ref().and_then(|a| a[at - range.start]) {
            read(&mut b, r)
        } else {
            match d.op {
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
                Copy | Positive | ToNumeric => x,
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
                        StrictEq | Equal => FloatCC::Equal,
                        StrictNe | NotEqual => FloatCC::NotEqual,
                        _ => return None,
                    };
                    let yes = b.ins().fcmp(cc, x, y);
                    let one = b.ins().f64const(1.0);
                    let zero = b.ins().f64const(0.0);
                    b.ins().select(yes, one, zero)
                }
            }
        };
        let branch = matches!(d.op, Jump | IfTrue | IfFalse);
        // Dead bank stores have no observable effect. The recovery
        // trace remains intact even for a cut immediately after this PC.
        let dead = passes.has(117)
            && !branch
            && plan
                .unit()
                .live_in(at + 1)
                .is_some_and(|l| !l.contains(d.a as usize));
        if !branch && !dead {
            if let Some(var) = vars[d.a as usize] {
                b.def_var(var, v);
            } else {
                b.ins().store(flags, v, bank, i32::from(d.a) * 8);
            }
        }
        if region {
            // Cursor starts at zero. Only a strictly smaller-than-limit
            // cursor reaches another instruction. The legacy limit is BURST,
            // opt-in regions cap at WINDOW and the actual remaining fuel.
            let index = b.use_var(cursor);
            let wide = b.ins().uextend(I64, index);
            let off = b.ins().ishl_imm(wide, 3);
            let addr = b.ins().iadd(bank, off);
            b.ins().store(flags, v, addr, 256 * 8);
            let used = b.ins().iadd_imm(index, 1);
            b.def_var(cursor, used);
            let done = shared.unwrap_or_else(|| b.create_block());

            let more = b.ins().icmp(
                cranelift_codegen::ir::condcodes::IntCC::UnsignedLessThan,
                used,
                limit,
            );
            if passes.has(137) {
                b.set_cold_block(done);
            }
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
                if shared.is_none() {
                    b.switch_to_block(done);
                    b.ins().return_(&[used]);
                }
                continue;
            }
            // When one arm leaves the region, combine fuel and direction.
            if passes.has(159) && matches!(d.op, IfTrue | IfFalse) {
                let to = (at + 1).checked_add_signed(d.displacement() as isize)?;
                let target = if to > at || links.contains(&(at, to)) {
                    targets.get(&to).copied().unwrap_or(done)
                } else {
                    done
                };
                if target == done || fall == done {
                    let zero = b.ins().f64const(0.);
                    let dir = b.ins().fcmp(
                        if target == done {
                            FloatCC::Equal
                        } else {
                            FloatCC::NotEqual
                        },
                        v,
                        zero,
                    );
                    let go = b.ins().band(dir, more);
                    let next = if target == done { fall } else { target };
                    b.ins().brif(go, next, &[], done, &[]);
                    if shared.is_none() {
                        b.switch_to_block(done);
                        b.ins().return_(&[used]);
                    }
                    continue;
                }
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
            if shared.is_none() {
                b.switch_to_block(done);
                b.ins().return_(&[used]);
            }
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
            let done = shared.unwrap_or_else(|| b.create_block());
            b.ins().brif(more, next, &[], done, &[]);
            b.switch_to_block(done);
        }
        b.ins().return_(&[used]);
    }
    if let Some(done) = shared {
        b.switch_to_block(done);
        let n = b.use_var(cursor);
        b.ins().return_(&[n]);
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
    // Bound aggregate construction per unit. Missing liveness uses the full bank plan.
    let prepared = if passes.has(153) && inputs.len().max(1) * range.len() <= 16384 {
        range
            .clone()
            .map(|at| {
                plan.unit().live_in(at).map(|live| {
                    inputs
                        .iter()
                        .copied()
                        .filter(|&r| live.contains(r as usize))
                        .collect()
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(Code {
        span: range.len(),
        bounds,
        prepared,
        osr_inputs,
        reads,
        inputs: inputs.into_iter().collect(),
        start: range.start,
        enabled: Sites::new(enabled, passes.has(135)),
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
    threshold: usize,
    last: u64,
    code: Option<Code>,
}
#[derive(Default)]
struct Compiler<const HOT: usize = 128> {
    cache: BTreeMap<(u16, Option<usize>), Slot>,
    stats: Stats,
    frozen: bool,
    phase: u8,
    passes: Pipeline,
    calls: pipeline::Calls,
    timer: Option<Instant>,
    boundary: Option<Instant>,
    clock: u64,
    scratch: Option<Box<[f64; 256 + WINDOW]>>,
    index: Vec<Option<Code>>,
    sparse: Vec<(u16, Code)>,
}
pub const fn evaluation_phase() -> u8 {
    if cfg!(feature = "g1-third") {
        178
    } else if cfg!(feature = "g1-second") {
        140
    } else {
        0
    }
}
/// Both formal drivers use this exact compile-time installation.
pub fn install_evaluation(task: &mut ruvex_vm::Task<'_>) {
    match evaluation_phase() {
        0 => install::<128>(task),
        phase => experiment::<128>(task, phase),
    }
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
        self.passes = Pipeline::through(phase);
    }
    fn committed(&mut self, paid: usize, requested: usize, entry: Option<Entry>) {
        if let Some(now) = self.timer.take() {
            self.stats.timing[3] += now.elapsed().as_nanos();
        }
        if paid > 0 && self.passes.has(147) {
            if paid <= BURST {
                self.stats.lengths[paid - 1] += 1;
            } else {
                let i = paid - BURST - 1;
                self.stats.long_lengths[i / BURST][i % BURST] += 1;
            }
        }
        self.stats.retired += paid as u64;
        self.stats.osr += u64::from(paid > 0 && matches!(entry, Some(Entry::Backedge { .. })));
        self.stats.deopts += u64::from(paid != requested);
    }
    fn classify(&self) -> bool {
        self.passes.has(163)
    }
    fn filter_sites(&self) -> bool {
        self.passes.has(168) && self.bridge() == 0
    }
    fn options(&self) -> Option<ruvex_vm::jit::Options> {
        self.passes.has(151).then(|| ruvex_vm::jit::Options {
            verify: self.passes.has(152),
            coalesce: self.passes.has(154),
            batch: self.passes.has(155),
            prefix: self.passes.has(156),
            exits: self.passes.has(162),
        })
    }
    fn sites(&self, visit: &mut dyn FnMut(usize)) {
        for code in self
            .index
            .iter()
            .flatten()
            .chain(self.sparse.iter().map(|pair| &pair.1))
            .chain(self.cache.values().filter_map(|s| s.code.as_ref()))
        {
            for i in 0..code.span {
                if code.enabled.contains(i) {
                    visit(code.start + i);
                }
            }
        }
    }
    fn contracted(&mut self, count: usize) {
        self.stats.contracted += count as u64;
    }
    fn observing(&self) -> bool {
        self.passes.has(145) && !self.passes.has(146)
    }
    fn measure(&mut self, paid: Option<usize>) {
        if let Some(n) = paid {
            if let Some(start) = self.boundary.take() {
                self.stats.boundary_ns[usize::from(n > 0)] += start.elapsed().as_nanos();
            }
        } else {
            self.boundary = Some(Instant::now());
        }
    }
    fn available(&mut self, function: u16, pc: usize, entry: Option<Entry>) -> bool {
        if self.frozen
            && self.passes.has(167)
            && let Some(Entry::Backedge { branch }) = entry
        {
            // Do not use a function entry proof for an OSR predecessor.
            let ok = self
                .cache
                .get(&(function, Some(branch)))
                .and_then(|v| v.code.as_ref())
                .is_some_and(|c| {
                    c.osr_inputs.as_ref().is_some_and(|(at, _)| *at == pc)
                        && pc
                            .checked_sub(c.start)
                            .is_some_and(|i| c.enabled.contains(i))
                });
            if !ok {
                self.stats.refused[5] += 1;
            }
            return ok;
        }
        if !self.frozen
            || !(self.passes.has(148) || self.passes.has(149))
            || matches!(entry, Some(Entry::Backedge { .. }))
            || function >= 4096
        {
            return true;
        }
        // Immutable negative cache only after freeze. No value-dependent negatives.
        let Some(code) = indexed(&self.index, &self.sparse, function) else {
            if !self.passes.has(148) {
                return true;
            }
            if self.passes.has(147) {
                self.stats.refused[0] += 1;
            }
            return false;
        };
        if self.passes.has(149)
            && !pc
                .checked_sub(code.start)
                .is_some_and(|i| code.enabled.contains(i))
        {
            if self.passes.has(147) {
                self.stats.refused[1] += 1;
            }
            return false;
        }
        true
    }
    fn sparse_args(&self) -> bool {
        self.passes.has(172)
    }
    fn guarded_calls(&self) -> bool {
        self.passes.has(174)
    }
    fn execute_leaf(
        &mut self,
        p: &Program,
        site: ruvex_vm::jit::CallSite,
        s: NumericStep<'_>,
        out: &mut [f64; BURST],
    ) -> usize {
        if !self.passes.has(171) || !self.frozen || !self.calls.linked(site) {
            return self.execute(p, s, out);
        }
        // Fully proved, straight-line callee. VM has already resolved the
        // target and checked frame capacity, fuel, and the return instruction.
        let Some(code) = indexed(&self.index, &self.sparse, site.callee) else {
            return 0;
        };
        if s.pc != code.start
            || !(1..=BURST).contains(&s.limit)
            || s.limit.checked_add(1) != Some(code.span)
            || !(0..s.limit).all(|i| code.enabled.contains(i))
        {
            return 0;
        }
        let bank = self
            .scratch
            .get_or_insert_with(|| Box::new([0.; 256 + WINDOW]));
        s.load_inputs(&code.inputs, bank.as_mut(), p.live_in(s.pc));
        self.stats.entries += 1;
        let n = code.pages.call(s.pc as u32, bank, s.limit as u32) as usize;
        if n != s.limit {
            self.stats.deopts += 1;
            return 0;
        }
        out[..n].copy_from_slice(&bank[256..256 + n]);
        self.stats.linked_calls += 1;
        n
    }
    fn calls(&self) -> bool {
        (self.passes.has(169) || self.phase == 237 || !self.passes.has(150)) && self.passes.has(121)
    }
    fn admit_call(&mut self, p: &Program, site: ruvex_vm::jit::CallSite) -> bool {
        self.calls
            .admit(p, site, self.passes, self.frozen, &mut self.stats)
    }
    fn returned(&mut self, _steps: usize) {
        self.stats.native_calls += 1;
        self.stats.helpers += 1;
    }
    fn transfer(&self, recursive: bool) -> bool {
        (self.passes.has(173) && recursive || self.phase == 238 || !self.passes.has(150))
            && self.passes.has(if recursive { 125 } else { 124 })
    }
    fn entered(&mut self, recursive: bool) {
        self.stats.transfers += 1;
        self.stats.recursive_entries += u64::from(recursive);
    }
    fn fused(&mut self, words: u64) {
        if self.passes.has(133) {
            self.stats.fused_words += words;
        }
    }
    fn helper_paid(&mut self) {
        self.stats.helpers += 1;
    }
    fn safepoint(&mut self, _pc: usize, roots: usize, error: bool) {
        self.stats.helper_exceptions += u64::from(error);
        self.stats.root_visits += roots as u64;
    }
    fn bridge(&self) -> u8 {
        if self.passes.has(150) && self.phase != 239 {
            return 0;
        }
        for (pass, level) in [(132, 6), (131, 5), (130, 4), (129, 3)] {
            if self.passes.has(pass) {
                return level;
            }
        }
        if self.passes.has(128) {
            2
        } else if self.passes.has(127) {
            1
        } else {
            0
        }
    }
    fn extended(&self) -> bool {
        self.passes.has(139)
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
                    if self.passes.has(177) {
                        if let Some(code) = slot.code.take() {
                            self.sparse.push((f, code));
                        }
                        continue;
                    }
                    if self.index.len() <= f as usize {
                        self.index.resize_with(f as usize + 1, || None);
                    }
                    self.index[f as usize] = slot.code.take();
                }
            }
        }
        if !self.frozen && self.passes.has(176) {
            self.cache.retain(|_, slot| slot.code.is_some());
            self.calls.compact();
            self.index.shrink_to_fit();
            self.sparse.shrink_to_fit();
            if self.stats.functions == 0 {
                self.scratch = None;
            }
        }
        if self.passes.has(163) || self.passes.has(177) {
            self.stats.metadata = self.index.capacity() * size_of::<Option<Code>>()
                + self.sparse.capacity() * size_of::<(u16, Code)>()
                + self.cache.len() * size_of::<Slot>()
                + self
                    .index
                    .iter()
                    .flatten()
                    .chain(self.sparse.iter().map(|x| &x.1))
                    .chain(self.cache.values().filter_map(|s| s.code.as_ref()))
                    .map(Code::metadata)
                    .sum::<usize>();
        }
        self.frozen = true;
    }
    fn stats(&self) -> Stats {
        self.stats
    }
    fn wide(&self) -> bool {
        self.passes.has(161)
    }
    fn execute_window(
        &mut self,
        p: &Program,
        s: NumericStep<'_>,
        out: &mut [f64; WINDOW],
    ) -> usize {
        self.dispatch(p, s, out)
    }
    fn execute(&mut self, p: &Program, s: NumericStep<'_>, out: &mut [f64; BURST]) -> usize {
        self.dispatch(p, s, out)
    }
}
impl<const HOT: usize> Compiler<HOT> {
    fn dispatch(&mut self, p: &Program, s: NumericStep<'_>, out: &mut [f64]) -> usize {
        let watch = (self.passes.has(145) && !self.passes.has(146)).then(Instant::now);
        let n = self.run(p, s, out).unwrap_or(0);
        if n == 0
            && let Some(t) = watch
        {
            self.stats.miss_ns += t.elapsed().as_nanos();
        }
        n
    }
}
impl<const HOT: usize> Compiler<HOT> {
    fn run(&mut self, p: &Program, s: NumericStep<'_>, out: &mut [f64]) -> Option<usize> {
        if self.passes.has(133) {
            self.stats.probes += 1;
        }
        let profile = self.phase == 97 || (self.passes.has(145) && !self.passes.has(146));
        let start = profile.then(Instant::now);
        let branch = match s.entry {
            Some(Entry::Backedge { branch }) => Some(branch),
            _ => None,
        };
        let key = (s.function, branch);
        if self.passes.has(136) && !self.frozen {
            self.clock = self.clock.saturating_add(1);
            if (self.cache.len() >= MAX_FUNCTIONS || self.stats.bytes >= CACHE_BYTES)
                && !self.cache.contains_key(&key)
                && let Some(&victim) = self
                    .cache
                    .iter()
                    .min_by_key(|(_, slot)| slot.last)
                    .map(|(k, _)| k)
                && let Some(old) = self.cache.remove(&victim)
                && let Some(code) = old.code
            {
                self.stats.bytes -= code.bytes;
            }
        }
        let code = if self.frozen && self.phase >= 99 && branch.is_none() && s.function < 4096 {
            indexed(&self.index, &self.sparse, s.function)
        } else {
            let slot = if self.frozen || self.cache.len() >= MAX_FUNCTIONS {
                match self.cache.get_mut(&key) {
                    Some(slot) => slot,
                    None => {
                        if self.phase == 98 || self.passes.has(147) {
                            self.stats.misses[3] += 1;
                        }
                        return None;
                    }
                }
            } else {
                self.cache.entry(key).or_default()
            };
            if !self.frozen {
                slot.last = self.clock;
            }
            if !self.frozen && slot.threshold == 0 {
                slot.threshold = if self.passes.has(134) {
                    self.passes.threshold(
                        &Unit::new(p, s.function, s.entry.unwrap_or(Entry::Function))?,
                        HOT,
                    )
                } else {
                    HOT.max(1)
                };
            }
            if !self.frozen && slot.hits < slot.threshold {
                slot.hits += 1;
                if self.passes.has(147) && slot.hits < slot.threshold {
                    self.stats.refused[2] += 1;
                    return None;
                }
                if slot.hits == slot.threshold {
                    let time = Instant::now();
                    slot.code = (|| {
                        let unit = Unit::new(p, s.function, s.entry.unwrap_or(Entry::Function))?;
                        if unit.range().len() > 2048 {
                            self.stats.rejected[0] += 1;
                            return None;
                        }
                        if self.passes.has(133) {
                            self.stats.compile_units += 1;
                            self.stats.compile_words += unit.range().len() as u64;
                        }
                        let mut plan = if self.passes.has(115) {
                            Verified::from_unit(unit).ok()?
                        } else {
                            let graph = Graph::build(&unit).ok()?;
                            Verified::new(unit, graph).ok()?
                        };
                        if self.phase >= 103 {
                            plan.prove_scalars(self.phase, self.passes.has(164)).ok()?;
                        }
                        if plan.operations().next().is_none() {
                            self.stats.rejected[1] += 1;
                            return None;
                        }
                        let result = lower(&plan, CACHE_BYTES - self.stats.bytes, self.phase)
                            .filter(|code| !self.passes.has(177) || code.metadata() <= 128 * 1024);
                        if result.is_none() {
                            self.stats.rejected[2] += 1
                        }
                        result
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
            if self.phase == 98 || self.passes.has(147) {
                self.stats.misses[0] += 1;
            }
            return None;
        };
        let offset = s.pc.checked_sub(code.start)?;
        if self.passes.has(140)
            && self.frozen
            && s.limit > 1
            && !code.enabled.contains(offset + 1)
            && !p
                .at(s.pc)
                .is_some_and(|d| matches!(d.op, Op::Jump | Op::IfFalse | Op::IfTrue))
        {
            if self.passes.has(147) {
                self.stats.refused[4] += 1;
            }
            return None;
        }
        if !code.enabled.contains(offset) {
            if self.phase == 98 || self.passes.has(147) {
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
                .get_or_insert_with(|| Box::new([0.; 256 + WINDOW]))
                .as_mut()
        } else {
            local = [0.; 256 + WINDOW];
            &mut local
        };
        if self.phase >= 105 {
            // Over-approximate all possible live-ins. Only statically
            // proven operands are consumed. VM rechecks each before commit.
            let incoming = match &code.osr_inputs {
                Some((pc, live)) if *pc == s.pc => live,
                Some(_) => {
                    if self.passes.has(147) {
                        self.stats.refused[5] += 1;
                    }
                    return None;
                }
                None => &code.inputs,
            };
            let live = if self.passes.has(120) {
                p.live_in(s.pc)
            } else {
                None
            };
            if self.passes.has(167) && code.osr_inputs.is_some() {
                s.load_inputs(incoming, bank, None);
            } else if let Some(Some(regs)) = code.prepared.get(offset) {
                s.load_inputs(regs, bank, None);
            } else if self.passes.has(128) {
                s.load_inputs(incoming, bank, live);
            } else {
                for &r in incoming {
                    if live.as_ref().is_some_and(|l| !l.contains(r as usize)) {
                        continue;
                    }
                    bank[r as usize] = s.scalar(r).unwrap_or(0.);
                }
            }
            self.stats.entries += 1;
            if let Some(t) = prep {
                self.stats.timing[1] += t.elapsed().as_nanos();
            }
            let native = profile.then(Instant::now);
            let allowance = code
                .bounds
                .get(offset)
                .map_or(s.limit, |&n| s.limit.min(n as usize))
                .min(out.len());
            if allowance == 0 {
                return None;
            }
            let used = code.pages.call(s.pc as u32, bank, allowance as u32) as usize;
            if let Some(t) = native {
                self.stats.timing[2] += t.elapsed().as_nanos();
            }
            if used == 0 || used > allowance {
                self.stats.deopts += 1;
                if self.passes.has(147) {
                    self.stats.refused[3] += 1;
                }
                return None;
            }
            self.timer = profile.then(Instant::now);
            out[..used].copy_from_slice(&bank[256..256 + used]);
            return Some(used);
        }
        let mut defined = [false; 256];
        let mut count = 0;
        for pc in s.pc..s.pc + s.limit {
            if !code.enabled.contains(pc - code.start) {
                break;
            }
            let d = p.at(pc)?;
            let mut load = |r: u8| -> Option<()> {
                let i = usize::from(r);
                if !defined[i] {
                    let Some(n) = s.number(r) else {
                        if self.phase == 98 || self.passes.has(147) {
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
