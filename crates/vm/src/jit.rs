//! Optional host compiler for closed, single-backedge numeric regions.
//! Only numeric copies cross the boundary. No pointers into the guest heap.
use super::*;
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use ruvex_bytecode::Decoded;

/// Machine code is task local. Hosts must not reuse it across different regions.
pub trait Compiler {
    fn compile(&mut self, region: &Region) -> Option<Box<dyn Kernel>>;
}

/// Execute at most limit whole iterations. Return (iterations, backedge taken).
pub trait Kernel {
    fn run(&self, values: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool);
    /// Executable memory, including page rounding.
    fn bytes(&self) -> usize;
    fn compile_ns(&self) -> u64 {
        0
    }
}

pub struct Region {
    ops: Vec<Decoded>,
    constants: Vec<f64>,
    inputs: Vec<u8>,
    outputs: Vec<u8>,
    cells: Vec<usize>,
    indexed: Vec<usize>,
}
impl Region {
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

    fn decode(program: &Code<'_>, start: usize, end: usize) -> Option<Self> {
        use Op::*;
        let mut region = Self {
            ops: Vec::new(),
            constants: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            cells: Vec::new(),
            indexed: Vec::new(),
        };
        let branch = program.at(end - 1)?;
        let cmp = program.at(end - 2)?;
        if !matches!(branch.op, IfTrue | IfFalse)
            || cmp.a != branch.a
            || !matches!(
                cmp.op,
                Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe
            )
        {
            return None;
        }
        for pc in start..end - 1 {
            let d = program.at(pc)?;
            let mut constant = 0.;
            let reads = match d.op {
                Constant => {
                    constant = program.constant(d.bc())?;
                    0
                }
                // A read may appear anywhere in a pure body. Both address
                // operands must still have their loop-entry values. Results
                // are ordinary SSA inputs to any subsequent arithmetic.
                Get => {
                    if region.outputs.contains(&d.b) || region.outputs.contains(&d.c) {
                        return None;
                    }
                    region.indexed.push(pc - start);
                    0
                }
                LoadCell => {
                    region.cells.push(pc - start);
                    0
                }
                Copy | ToNumeric | Positive | Increment | Decrement | Negate => 1,
                Plus | Minus | Times | Quotient => 2,
                _ if pc == end - 2 => 2,
                _ => return None,
            };
            for r in [d.b, d.c].into_iter().take(reads) {
                if !region.outputs.contains(&r) && !region.inputs.contains(&r) {
                    region.inputs.push(r);
                }
            }
            if pc != end - 2 && !region.outputs.contains(&d.a) {
                region.outputs.push(d.a);
            }
            region.ops.push(d);
            region.constants.push(constant);
        }
        // The comparison writes a Boolean, never a numeric loop-carried input.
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
    pub native_fuel: u64,
    pub indexed_reads: u64,
}
struct Site {
    region: Region,
    heat: u32,
    kernel: Option<Box<dyn Kernel>>,
}
pub(super) struct State {
    compiler: Box<dyn Compiler>,
    sites: BTreeMap<usize, Option<Site>>,
    stats: Stats,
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
            stats: Stats::default(),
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
            s.frozen = true
        }
    }
    pub fn report_jit_on_drop(&mut self, f: fn(Stats)) {
        if let Some(s) = &mut self.jit {
            s.report = Some(f)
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
        let entry = s.sites.entry(end).or_insert_with(|| {
            let Some(region) = Region::decode(&self.program, start, end) else {
                s.stats.rejected += 1;
                return None;
            };
            Some(Site {
                region,
                heat: 0,
                kernel: None,
            })
        });
        let Some(site) = entry else { return false };
        let r = &site.region;
        if site.kernel.is_none() {
            if s.frozen {
                return false;
            }
            site.heat = site.heat.saturating_add(1);
            if site.heat < s.threshold {
                // Give existing scalar batching only enough fuel to reach
                // the threshold. Cell loads fall back to ordinary dispatch.
                if r.cells.is_empty() && r.indexed.is_empty() {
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
        // Resolve only side-effect-free own numeric storage. No proxy,
        // accessor, detached buffer, shared memory or coercion is allowed.
        for &pos in &r.indexed {
            let d = r.ops[pos];
            let read = || {
                let Value::Object(h) = slots[d.b as usize] else {
                    return None;
                };
                let Value::Number(index) = slots[d.c as usize] else {
                    return None;
                };
                let i = index as u32;
                if index != f64::from(i) {
                    return None;
                }
                let i = i as usize;
                let end = i.checked_add(1)?;
                if self.strings.indexed_length(h).ok()?.is_some() {
                    self.strings.numeric_view(h, end)?(i)
                } else {
                    self.strings.length(h).ok()??;
                    self.strings.dense_numbers(h, i..end)?.next()?
                }
            };
            let Some(value) = read() else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[pos] = value;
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
        // Snapshot reads are valid for one iteration only. Recheck the
        // receiver, index and bounds on the next entry.
        let limit = if r.indexed.is_empty() {
            (*budget / width as u64).min(1 << 24)
        } else {
            1
        };
        let (n, taken) = site
            .kernel
            .as_ref()
            .unwrap()
            .run(&mut values, &cells, limit);
        if n == 0 || n > limit || (taken && n != limit) {
            return false;
        }
        for &a in &r.outputs {
            slots[a as usize] = Value::Number(values[a as usize]);
        }
        slots[branch.a as usize] = Value::Boolean(taken == (branch.op == Op::IfTrue));
        *budget -= n * width as u64;
        self.pc = if taken { start } else { end };
        s.stats.entries += 1;
        s.stats.native_fuel = s.stats.native_fuel.saturating_add(n * width as u64);
        s.stats.indexed_reads = s.stats.indexed_reads.saturating_add(r.indexed.len() as u64);
        s.stats.iterations = s.stats.iterations.saturating_add(n);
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
