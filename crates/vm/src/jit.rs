//! Optional host compiler for closed, single-backedge numeric regions.
//! Kernels receive numeric copies or a bounded immutable Float64 window.
use super::*;
mod flow;
mod shape;
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use ruvex_bytecode::Decoded;

/// Machine code is task local. Hosts must not reuse it across different regions.
pub trait Compiler {
    fn compile(&mut self, region: &Region) -> Option<Box<dyn Kernel>>;
}

/// Execute at most limit whole iterations. Return (iterations, backedge taken).
pub trait Kernel {
    fn run(&self, values: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool);
    /// Optional direct loads. The slice cannot escape this synchronous call.
    fn run_window(&self, _values: &mut [f64; 256], _bytes: &[u8; 512]) -> Option<(u64, bool)> {
        None
    }
    /// Report completed iterations, or drain all pending compilation
    /// when the host freezes this task. Returns successful promotion time.
    fn observe(&mut self, _n: u64, _freeze: bool) -> Option<u64> {
        None
    }
    /// Executable memory, including page rounding.
    fn bytes(&self) -> usize;
    fn compile_ns(&self) -> u64 {
        0
    }
}

#[derive(Clone)]
pub struct Region {
    ops: Vec<Decoded>,
    constants: Vec<f64>,
    inputs: Vec<u8>,
    outputs: Vec<u8>,
    cells: Vec<usize>,
    captured: Vec<usize>,
    undefined: Option<u8>,
    store: Option<Decoded>,
    integer: bool,
    control_flow: bool,
    booleans: Vec<u8>,
    linked: Option<Box<Region>>,
    inline: Option<(usize, usize)>,
}
impl Region {
    pub fn linked(&self) -> Option<&Region> {
        self.linked.as_deref()
    }
    pub fn integer(&self) -> bool {
        self.integer
    }
    pub fn control_flow(&self) -> bool {
        self.control_flow
    }
    pub fn instructions(&self) -> &[Decoded] {
        &self.ops
    }
    pub fn constants(&self) -> &[f64] {
        &self.constants
    }
    pub fn inputs(&self) -> &[u8] {
        &self.inputs
    }
    pub fn outputs(&self) -> &[u8] {
        &self.outputs
    }

    fn decode(
        program: &Code<'_>,
        start: usize,
        end: usize,
        leaf: bool,
        callee: Option<usize>,
    ) -> Option<Self> {
        use Op::*;
        let mut region = Self {
            ops: Vec::new(),
            constants: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            cells: Vec::new(),
            integer: false,
            control_flow: false,
            captured: Vec::new(),
            undefined: None,
            store: None,
            booleans: Vec::new(),
            inline: None,
            linked: None,
        };
        let branch = program.at(end - 1)?;
        let cmp = program.at(end - 2)?;
        if !leaf
            && (!matches!(branch.op, IfTrue | IfFalse)
                || cmp.a != branch.a
                || !matches!(
                    cmp.op,
                    Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe
                ))
        {
            return None;
        }
        if (start..end - 2).any(|pc| {
            program
                .at(pc)
                .is_some_and(|d| matches!(d.op, IfTrue | IfFalse | Jump))
        }) {
            return region.forward(program, start, end);
        }
        let mut first = start;
        if let Some(target) = callee {
            // The implicit receiver is overwritten by the final comparison.
            // No generated instruction may observe its temporary undefined value.
            let load = program.at(start)?;
            let method = load.op == Copy;
            let base = start + usize::from(method);
            let empty = program.at(start + 1)?;
            let a = if method {
                let get = program.at(start + 2)?;
                // Receiver and key are dead by the backedge. No other
                // writes to the source object or observable calls are allowed.
                if get.op != Get
                    || get.a >= 237
                    || get.b != get.a + 1
                    || get.c != get.a + 2
                    || load.a != get.b
                    || empty.op != Text
                    || empty.a != get.c
                    || (start..end - 1).any(|i| program.at(i).is_none_or(|d| d.a == load.b))
                {
                    return None;
                }
                get.a
            } else {
                load.a
            };
            let arg = program.at(base + 2)?;
            let unary = arg.op == Copy;
            let call = program.at(base + 2 + usize::from(unary))?;
            first += 3 + usize::from(unary) + usize::from(method);
            if a >= 237
                || (!method && (empty.op != Empty || empty.a != a + 1))
                || (method && (!unary || arg.b == a + 2))
                || branch.a != a + 1
                || call.op != Call
                || call.a != a
                || call.b != a
                || call.c != u8::from(unary)
                || first > end - 2
            {
                return None;
            }
            if unary {
                if arg.a != a + 2 || arg.b == a || arg.b == a + 1 || arg.b >= 240 {
                    return None;
                }
                region.inputs.push(arg.b);
                region.outputs.push(arg.a);
                region.ops.extend([
                    arg,
                    Decoded {
                        op: Copy,
                        a: 242,
                        b: arg.a,
                        c: 0,
                    },
                ]);
                region.constants.extend([0.; 2]);
            }
            region.outputs.push(a);
            let ret =
                (target..target + 32).find(|&i| program.at(i).is_some_and(|d| d.op == Return))?;
            region.inline = Some((target, ret + 1 - target));
            if ret == target + 1
                && program.at(target)?.op == Empty
                && program.at(target)?.a == program.at(ret)?.a
            {
                region.undefined = Some(a);
            } else {
                let inner = Self::decode(program, target, ret + 1, true, None)?;
                if inner.ops.iter().any(|d| d.op == GetLiteral)
                    || inner.control_flow
                    || inner.store.is_some()
                    || (!inner.inputs.is_empty() && (!unary || inner.inputs != [2]))
                    || inner.ops.len() + end - start > 96
                {
                    return None;
                }
                // Keep larger closed unary functions out of line. The
                // last 16 numeric slots form the private child ABI window.
                if unary
                    && inner.ops.len() > 8
                    && inner.cells.is_empty()
                    && inner.inputs == [2]
                    && inner.outputs[0] < 16
                {
                    region.ops.push(Decoded {
                        op: Call,
                        a,
                        b: 242,
                        c: inner.outputs[0],
                    });
                    region.constants.push(0.);
                    region.linked = Some(Box::new(inner));
                } else {
                    for (&word, &k) in inner.ops.iter().zip(&inner.constants) {
                        let mut d = word;
                        d.a = d.a.checked_add(240)?;
                        match d.op {
                            Constant => (),
                            LoadCell => region.captured.push(region.ops.len()),
                            _ => {
                                d.b = d.b.checked_add(240)?;
                                d.c = d.c.checked_add(240)?
                            }
                        }
                        region.ops.push(d);
                        region.constants.push(k);
                    }
                    region.ops.push(Decoded {
                        op: Copy,
                        a,
                        b: inner.outputs[0].checked_add(240)?,
                        c: 0,
                    });
                    region.constants.push(0.);
                }
            }
        }
        for pc in first..end - 1 {
            let d = program.at(pc)?;
            if callee.is_some() && d.a.max(d.b).max(d.c) >= 240 {
                return None;
            }
            let mut constant = 0.;
            let reads = match d.op {
                GetLiteral if leaf && d.b >= 2 && !region.outputs.contains(&d.b) => {
                    // A property may only read an unmodified argument. It is
                    // checked afresh before the side-effect-free kernel runs.
                    region.cells.push(region.ops.len());
                    0
                }
                GetLiteral if !leaf && pc == start && callee.is_none() => {
                    // The region is effect-free and must not reassign the receiver.
                    if (start..end - 1).any(|i| program.at(i).is_none_or(|op| op.a == d.b)) {
                        return None;
                    }
                    0
                }
                Get if !leaf && pc == start && end - start == 5 => {
                    let inc = program.at(start + 2)?;
                    if program.at(start + 1)?.op != Plus
                        || inc.op != Increment
                        || inc.a != inc.b
                        || inc.a != d.c
                        || cmp.op != Less
                        || cmp.b != inc.a
                        || branch.op != IfTrue
                        || [d.a, program.at(start + 1)?.a, cmp.a]
                            .iter()
                            .any(|x| [d.b, inc.a, cmp.c].contains(x))
                        || [d.b, cmp.c].contains(&inc.a)
                    {
                        return None;
                    }
                    0
                }
                Constant => {
                    constant = program.constant(d.bc())?;
                    0
                }
                // Only a terminal store of the result can be committed atomically.
                StoreCell if leaf && pc == end - 2 && d.a == branch.a => {
                    region.store = Some(d);
                    continue;
                }
                LoadCell => {
                    region.cells.push(region.ops.len());
                    0
                }
                BitNot | Copy | ToNumeric | Positive | Increment | Decrement | Negate => 1,
                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight | Plus | Minus
                | Times | Quotient => 2,
                _ if !leaf && pc == end - 2 => 2,
                _ => return None,
            };
            if let Some(a) = region.undefined
                && (a == d.a || [d.b, d.c].into_iter().take(reads).any(|b| b == a))
            {
                return None;
            }
            for r in [d.b, d.c].into_iter().take(reads) {
                if !region.outputs.contains(&r) && !region.inputs.contains(&r) {
                    region.inputs.push(r);
                }
            }
            if !matches!(d.op, IfFalse | Jump)
                && (leaf || pc != end - 2)
                && !region.outputs.contains(&d.a)
            {
                region.outputs.push(d.a);
            }
            region.ops.push(d);
            region.constants.push(constant);
        }
        // The comparison writes a Boolean, never a numeric loop-carried input.
        if leaf {
            if !region.outputs.contains(&branch.a) && !region.inputs.contains(&branch.a) {
                region.inputs.push(branch.a)
            }
            region.outputs.clear();
            region.outputs.push(branch.a);
            region.ops.push(branch);
            return Some(region);
        }
        if region.inputs.contains(&branch.a) {
            return None;
        }
        region.outputs.retain(|r| *r != branch.a);
        region.ops.push(branch);
        Some(region)
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub compiled: u64,
    pub compile_ns: u64,
    pub rejected: u64,
    pub guard_misses: u64,
    pub entries: u64,
    pub iterations: u64,
    pub code_bytes: usize,
    pub fuel_exits: u64,
    pub leaf_calls: u64,
    /// Guest fuel actually charged by successful native executions.
    pub native_fuel: u64,
    /// Exits after a kernel has begun, separate from entry guard failures.
    pub deopts: u64,
    /// Committed loop backedges returned to the VM for a fresh guard check.
    pub safepoints: u64,
    pub integer_calls: u64,
    pub direct_windows: u64,
    pub dense_windows: u64,
    pub promotions: u64,
    pub linked_calls: u64,
    pub method_calls: u64,
}
impl Stats {
    fn observe(&mut self, kernel: &mut dyn Kernel, n: u64, freeze: bool) {
        if let Some(ns) = kernel.observe(n, freeze) {
            self.promotions += 1;
            self.compile_ns = self.compile_ns.saturating_add(ns);
        }
    }
}
struct Site {
    region: Region,
    hints: [u16; 4],
    heat: u32,
    kernel: Option<Box<dyn Kernel>>,
}
pub(super) struct State {
    compiler: Box<dyn Compiler>,
    shapes: shape::Shapes,
    sites: BTreeMap<usize, Option<Site>>,
    leaves: BTreeMap<usize, Option<Site>>,
    scratch: [f64; 256],
    stats: Stats,
    poll_iterations: u32,
    threshold: u32,
    cap: usize,
    frozen: bool,
    report: Option<fn(Stats)>,
}
impl Task<'_> {
    /// Install a fresh compiler/cache. Dropping the task releases the cache.
    pub fn install_jit(&mut self, compiler: Box<dyn Compiler>, threshold: u32, cap: usize) {
        self.jit = Some(Box::new(State {
            compiler,
            sites: BTreeMap::new(),
            shapes: shape::Shapes::default(),
            leaves: BTreeMap::new(),
            scratch: [0.; 256],
            stats: Stats::default(),
            poll_iterations: 65536,
            threshold,
            cap,
            frozen: false,
            report: None,
        }));
    }
    pub fn jit_stats(&self) -> Stats {
        self.jit.as_ref().map_or_else(Stats::default, |s| s.stats)
    }
    /// For steady-state measurement, prevent any further compilation.
    pub fn freeze_jit(&mut self) {
        if let Some(s) = &mut self.jit {
            for site in s.sites.values_mut().chain(s.leaves.values_mut()).flatten() {
                if let Some(kernel) = &mut site.kernel {
                    s.stats.observe(kernel.as_mut(), 0, true)
                }
            }
            s.frozen = true
        }
    }
    pub fn report_jit_on_drop(&mut self, f: fn(Stats)) {
        if let Some(s) = &mut self.jit {
            s.report = Some(f)
        }
    }
    /// Cap the duration of one native loop dispatch. The host interrupt
    /// slice and the remaining fuel still provide tighter bounds.
    pub fn set_jit_poll_iterations(&mut self, n: core::num::NonZeroU32) {
        if let Some(state) = &mut self.jit {
            state.poll_iterations = n.get().min(1 << 24)
        }
    }
    pub fn disable_jit(&mut self) {
        self.jit = None;
    }

    // The fused comparison and branch are already paid. Enter at the next
    // loop header. Partial iterations always stay in ordinary dispatch.
    #[inline(never)]
    pub(super) fn native_loop(&mut self, end: usize, budget: &mut u64) -> bool {
        let start = self.pc;
        let width = end - start;
        if !(2..=runs::REGION_LIMIT).contains(&width)
            || *budget < width as u64
            || self.calls.in_callback()
            || self.calls.jit_env().0
            || self.strings.collection_due()
        {
            return false;
        }
        let s = self.jit.as_mut().unwrap();
        if (s.frozen || s.sites.len() >= 1024) && !s.sites.contains_key(&end) {
            return false;
        }
        let resolve = |hint: &mut u16| {
            let load = self.program.at(start)?;
            let method = load.op == Op::Copy;
            if !method && load.op != Op::LoadCell {
                return None;
            }
            let arg = start + 2 + usize::from(method);
            let at = arg + usize::from(self.program.at(arg)?.op == Op::Copy);
            let call = self.program.at(at)?;
            if at >= end - 2 || call.op != Op::Call || self.program.tail_call(at) {
                return None;
            }
            let value = if method {
                let key = self.program.at(start + 1)?;
                if key.op != Op::Text || self.program.at(start + 2)?.op != Op::Get {
                    return None;
                }
                let Value::Object(receiver) = self.frame.slots()[load.b as usize] else {
                    return None;
                };
                if self.calls.global == Some(receiver) {
                    return None;
                }
                self.strings
                    .load_literal(
                        receiver,
                        self.program.text(key.bc())?,
                        hint,
                        self.calls.global,
                    )
                    .ok()??
            } else {
                self.strings
                    .cell(self.calls.jit_env().1?, load.b, load.c)
                    .ok()??
            };
            let Value::Object(h) = value else { return None };
            let (pc, count, env) = self.calls.scalar_callback_body(
                &self.strings,
                &self.program,
                h,
                core::mem::size_of_val(self.frame.slots()),
            )?;
            (count == usize::from(call.c)).then_some((pc, env))
        };
        let mut resolve = resolve;
        let entry = s.sites.entry(end).or_insert_with(|| {
            let Some(region) = Region::decode(
                &self.program,
                start,
                end,
                false,
                resolve(&mut 0).map(|x| x.0),
            ) else {
                s.stats.rejected += 1;
                return None;
            };
            Some(Site {
                region,
                heat: 0,
                hints: [0; 4],
                kernel: None,
            })
        });
        let Some(site) = entry else { return false };
        let r = &site.region;
        let mut width = width;
        let mut closure = None;
        if let Some((target, extra)) = r.inline {
            let actual = resolve(&mut site.hints[0]);
            closure = actual.and_then(|x| x.1);
            if actual.map(|x| x.0) != Some(target) {
                s.stats.guard_misses += 1;
                return false;
            }
            width += extra;
            if *budget < width as u64 {
                return false;
            }
        }
        if site.kernel.is_none() {
            if s.frozen {
                return false;
            }
            site.heat = site.heat.saturating_add(1);
            if site.heat < s.threshold {
                // Give existing scalar batching only enough fuel to reach
                // the threshold. Cell loads fall back to ordinary dispatch.
                if !matches!(r.ops[0].op, Op::Get | Op::GetLiteral)
                    && !r.control_flow
                    && r.inline.is_none()
                    && r.cells.is_empty()
                {
                    let mut part = (*budget).min(u64::from(s.threshold - site.heat) * width as u64);
                    let before = part;
                    let branch = *r.ops.last().unwrap();
                    self.run_numeric_region(end, branch, &mut part);
                    let used = before - part;
                    *budget -= used;
                    if let Some(Some(site)) = self.jit.as_mut().unwrap().sites.get_mut(&end) {
                        site.heat = site.heat.saturating_add((used / width as u64) as u32);
                    }
                }
                return true;
            }
            if s.stats.compiled < 256 && s.stats.code_bytes < s.cap {
                site.kernel = s
                    .compiler
                    .compile(r)
                    .filter(|k| k.bytes() <= 65536 && k.bytes() <= s.cap - s.stats.code_bytes);
            }
            let Some(k) = &site.kernel else {
                *entry = None;
                s.stats.rejected += 1;
                return false;
            };
            s.stats.compiled += 1;
            s.stats.compile_ns = s.stats.compile_ns.saturating_add(k.compile_ns());
            s.stats.code_bytes += k.bytes();
        }
        let slots = self.frame.slots();
        let branch = r.ops.last().unwrap();
        let mut values = [0.; 256];
        let mut cells = [0.; 96];
        for &i in &r.inputs {
            let Value::Number(v) = slots[i as usize] else {
                s.stats.guard_misses += 1;
                return false;
            };
            values[i as usize] = v;
        }
        for &i in &r.captured {
            let d = r.ops[i];
            let Some(env) = closure else { return false };
            let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b, d.c) else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[i] = v;
        }
        for &i in &r.cells {
            let d = r.ops[i];
            let Some(env) = self.calls.jit_env().1 else {
                return false;
            };
            let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b, d.c) else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[i] = v;
        }
        if self.recycle
            && self.calls.depth() == 0
            && r.outputs
                .iter()
                .chain([&branch.a])
                .any(|&a| matches!(slots[a as usize], Value::String(Key::Dynamic(_))))
        {
            return false;
        }
        let mut limit = (*budget / width as u64).min(u64::from(s.poll_iterations));
        let mut side_exit = false;
        let first = r.ops[0];
        if first.op == Op::GetLiteral {
            let Value::Object(h) = slots[first.b as usize] else {
                s.stats.guard_misses += 1;
                return false;
            };
            if self.calls.global == Some(h) {
                return false;
            }
            let key = self
                .program
                .text(self.program.literal(start, first.c))
                .expect("verified literal");
            // Four position hints per site. Never retain a guest handle or
            // value. Recheck descriptor, name and type before each native entry.
            let shape = s.shapes.identify(&self.strings, h, s.frozen);
            let hint = &mut site.hints[shape.unwrap_or_else(|| h.cache_hint()) as usize % 4];
            let Ok(Some(Value::Number(x))) =
                self.strings.load_literal(h, key, hint, self.calls.global)
            else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[0] = x;
        }
        let mut direct = None;
        if first.op == Op::Get {
            // Only a full Float64 window may bypass the numeric scratch copy.
            let fill = || {
                let Value::Object(h) = slots[first.b as usize] else {
                    return None;
                };
                let index = values[first.c as usize];
                let bound = values[r.ops[3].c as usize];
                let i = index as u32;
                if index != f64::from(i) || bound <= index {
                    return None;
                }
                // OSR can execute the valid prefix. Reconstruct the exact
                // loop header before the first potentially effectful read.
                let wanted = limit.min(64).min((bound - index) as u64);
                let Some(len) = self.strings.indexed_length(h).ok()? else {
                    let start = i as usize;
                    let end = start.checked_add(wanted as usize)?;
                    if wanted == 0 {
                        return None;
                    }
                    let dense = self.strings.dense_numbers(h, start..end)?;
                    for (v, out) in dense.zip(&mut cells) {
                        *out = v?
                    }
                    s.stats.dense_windows += 1;
                    return Some(wanted);
                };
                let remaining = len.checked_sub(i)?;
                let count = wanted.min(u64::from(remaining)) as usize;
                side_exit = (count as u64) < wanted;
                if count == 0 {
                    return None;
                }
                if count == 64
                    && let Some(bytes) = self.strings.float_window(h, i as usize)
                {
                    direct = Some(bytes);
                    return Some(64);
                }
                let read = self
                    .strings
                    .numeric_view(h, (i as usize).checked_add(count)?)?;
                for (j, out) in cells[..count].iter_mut().enumerate() {
                    *out = read(i as usize + j)?;
                }
                Some(count as u64)
            };
            let mut fill = fill;
            let Some(n) = fill() else {
                s.stats.guard_misses += 1;
                return false;
            };
            limit = n;
        }
        let kernel = site.kernel.as_ref().unwrap();
        let (n, taken) = if let Some(bytes) = direct {
            let Some(result) = kernel.run_window(&mut values, bytes) else {
                return false;
            };
            s.stats.direct_windows += 1;
            result
        } else {
            kernel.run(&mut values, &cells, limit)
        };
        if n == 0 || n > limit || (taken && n != limit) {
            return false;
        }
        for &a in &r.outputs {
            slots[a as usize] = Value::Number(values[a as usize]);
        }
        if let Some(a) = r.undefined {
            slots[a as usize] = Value::Undefined;
        }
        let before = *budget;
        if r.control_flow {
            for &a in &r.booleans {
                slots[a as usize] = Value::Boolean(values[a as usize] != 0.)
            }
            let skipped = values[255] as u64;
            *budget -= n * width as u64 - skipped.min(n * (width as u64 - 2));
        } else {
            *budget -= n * width as u64;
        }
        slots[branch.a as usize] = Value::Boolean(taken == (branch.op == Op::IfTrue));

        self.pc = if taken { start } else { end };
        s.stats.native_fuel = s.stats.native_fuel.saturating_add(before - *budget);
        if !s.frozen {
            s.stats
                .observe(site.kernel.as_deref_mut().unwrap(), n, false);
        }
        if r.inline.is_some() && self.program.at(start).unwrap().op == Op::Copy {
            s.stats.method_calls = s.stats.method_calls.saturating_add(n)
        }
        if r.linked.is_some() {
            s.stats.linked_calls = s.stats.linked_calls.saturating_add(n)
        }
        s.stats.entries += 1;
        s.stats.iterations = s.stats.iterations.saturating_add(n);
        if taken {
            s.stats.safepoints += 1;
            if side_exit {
                s.stats.deopts += 1;
            }
        }
        if taken && *budget < width as u64 {
            s.stats.fuel_exits += 1
        }
        true
    }
}
impl Drop for State {
    fn drop(&mut self) {
        if let Some(report) = self.report {
            report(self.stats)
        }
    }
}

// Round trips exclude negative zero, non-finite numbers and overflow.
fn exact_int(x: f64) -> bool {
    f64::from(x as i32).to_bits() == x.to_bits()
}
impl State {
    pub(super) fn leaf(
        &mut self,
        program: &Code<'_>,
        start: usize,
        args: &[Slot],
        closure: (&mut Heap, Option<Handle>, Option<Handle>),
        budget: u64,
    ) -> Option<(f64, u64)> {
        if (self.frozen || self.leaves.len() >= 512) && !self.leaves.contains_key(&start) {
            return None;
        }
        let entry = self.leaves.entry(start).or_insert_with(|| {
            // Stop at the first return beyond all outstanding forward
            // edges. A backward branch remains a loop OSR candidate.
            let mut frontier = start;
            let mut ret = None;
            for pc in start..start + 32 {
                let d = program.at(pc)?;
                match d.op {
                    Op::IfTrue | Op::IfFalse | Op::Jump => {
                        frontier = frontier.max(pc + 1 + usize::try_from(d.displacement()).ok()?)
                    }
                    Op::Return if pc >= frontier => {
                        ret = Some(pc);
                        break;
                    }
                    _ => (),
                }
            }
            let ret = ret?;
            let region = Region::decode(program, start, ret + 1, true, None)?;
            Some(Site {
                region,
                heat: 0,
                hints: [0; 4],
                kernel: None,
            })
        });
        let site = entry.as_mut()?;
        let r = &mut site.region;
        let spent = r.ops.len() as u64 + u64::from(r.store.is_some());
        if spent > budget {
            return None;
        }
        if site.kernel.is_none() {
            if self.frozen {
                return None;
            }
            use Op::*;
            if site.heat == 0 {
                r.integer = r.cells.is_empty()
                    && r.store.is_none()
                    && r.ops.iter().all(|d| {
                        matches!(
                            d.op,
                            Constant
                                | Copy
                                | Plus
                                | Minus
                                | Times
                                | BitAnd
                                | BitOr
                                | BitXor
                                | BitNot
                                | ShiftLeft
                                | ShiftRight
                                | Return
                        )
                    })
                    && r.constants.iter().copied().all(exact_int);
            }
            r.integer &= r
                .inputs
                .iter()
                .all(|&a| matches!(args.get(a as usize),Some(Value::Number(x)) if exact_int(*x)));
            site.heat = site.heat.saturating_add(1);
            if site.heat < self.threshold {
                return None;
            }
            if self.stats.compiled < 256 && self.stats.code_bytes < self.cap {
                site.kernel = self.compiler.compile(r).filter(|k| {
                    k.bytes() <= 65536 && k.bytes() <= self.cap - self.stats.code_bytes
                });
            }
            let Some(k) = &site.kernel else {
                *entry = None;
                self.stats.rejected += 1;
                return None;
            };
            self.stats.compiled += 1;
            self.stats.code_bytes += k.bytes();
            self.stats.compile_ns = self.stats.compile_ns.saturating_add(k.compile_ns());
        }
        for &a in &r.inputs {
            let Some(Value::Number(x)) = args.get(a as usize) else {
                self.stats.guard_misses += 1;
                return None;
            };
            if r.integer && !exact_int(*x) {
                self.stats.guard_misses += 1;
                return None;
            }
            self.scratch[a as usize] = *x;
        }
        let (heap, env, global) = closure;
        let mut cells = [0.; 96];
        for &i in &r.cells {
            let d = r.ops[i];
            let value = if d.op == Op::GetLiteral {
                let Value::Object(h) = *args.get(d.b as usize)? else {
                    self.stats.guard_misses += 1;
                    return None;
                };
                if Some(h) == global {
                    return None;
                }
                let key = program.text(program.literal(start + i, d.c))?;
                heap.load_literal(h, key, &mut site.hints[i % 4], global)
                    .ok()?
            } else {
                heap.cell(env?, d.b, d.c).ok()?
            };
            let Some(Value::Number(x)) = value else {
                self.stats.guard_misses += 1;
                return None;
            };
            cells[i] = x;
        }
        if site.kernel.as_ref()?.run(&mut self.scratch, &cells, 1) != (1, false) {
            self.stats.deopts += 1;
            return None;
        }
        if let Some(store) = r.store {
            let value = Value::Number(self.scratch[store.a as usize]);
            if !heap.set_cell(env?, store.b, store.c, value, false).ok()? {
                self.stats.deopts += 1;
                return None;
            }
        }
        let spent = if r.control_flow {
            spent
                .checked_sub(self.scratch[255] as u64)
                .filter(|&n| n > 0)?
        } else {
            spent
        };
        self.stats.native_fuel = self.stats.native_fuel.saturating_add(spent);
        self.stats.integer_calls += u64::from(r.integer);
        if !self.frozen {
            self.stats.observe(site.kernel.as_deref_mut()?, 1, false);
        }
        self.stats.leaf_calls += 1;
        Some((self.scratch[r.outputs[0] as usize], spent))
    }
}
