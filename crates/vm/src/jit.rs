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
    diamond: Option<u8>,
    inline: Option<(usize, usize)>,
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
            diamond: None,
            inline: None,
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
        // A single reconvergent diamond. Both arms read identical
        // numeric operands and write the same slot. Slot 255 counts skipped jumps.
        if !leaf && end - start == 9 && program.at(start + 2)?.op == IfFalse {
            let [k, test, cond, yes, jump, no, inc] =
                core::array::from_fn::<_, 7, _>(|i| program.at(start + i).unwrap());
            if k.op != Constant
                || test.op != Less
                || test.a != k.a
                || cond.a != k.a
                || cond.bc() != 2
                || jump.op != Jump
                || (jump.a, jump.b, jump.c) != (1, 0, 0)
                || !matches!(yes.op, Plus | Minus | Times)
                || !matches!(no.op, Plus | Minus | Times)
                || (yes.a, yes.b, yes.c) != (no.a, no.b, no.c)
                || inc.op != Increment
                || [yes.a, yes.b, yes.c, inc.a, inc.b, cmp.a, cmp.b, cmp.c].contains(&k.a)
                || (start..end).any(|p| {
                    program
                        .at(p)
                        .is_none_or(|d| d.a == 255 || d.b == 255 || (p != end - 1 && d.c == 255))
                })
            {
                return None;
            }
            region.diamond = Some(k.a);
        }
        let mut first = start;
        if let Some(target) = callee {
            // Only inline a closed, one-argument numeric leaf. Reserve the top
            // sixteen slots for local SSA temporaries, never guest frame writes.
            let load = program.at(start)?;
            let empty = program.at(start + 1)?;
            let arg = program.at(start + 2)?;
            let call = program.at(start + 3)?;
            let a = load.a;
            if a >= 237
                || empty.op != Empty
                || empty.a != a + 1
                || branch.a != a + 1
                || arg.op != Copy
                || arg.a != a + 2
                || arg.b == a
                || arg.b == a + 1
                || arg.b >= 240
                || call.a != a
                || call.b != a
                || call.c != 1
                || start + 4 > end - 2
            {
                return None;
            }
            let ret =
                (target..target + 32).find(|&i| program.at(i).is_some_and(|d| d.op == Return))?;
            let inner = Self::decode(program, target, ret + 1, true, None)?;
            if inner.inputs != [2] || inner.ops.len() + end - start > 96 {
                return None;
            }
            region.inline = Some((target, inner.ops.len()));
            region.inputs.push(arg.b);
            region.outputs.extend([arg.a, a]);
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
            for (&mut_d, &k) in inner.ops.iter().zip(&inner.constants) {
                let mut d = mut_d;
                d.a = d.a.checked_add(240)?;
                if d.op != Constant {
                    d.b = d.b.checked_add(240)?;
                    d.c = d.c.checked_add(240)?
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
            first += 4;
        }
        for pc in first..end - 1 {
            let d = program.at(pc)?;
            if callee.is_some() && d.a.max(d.b).max(d.c) >= 240 {
                return None;
            }
            let mut constant = 0.;
            let reads = match d.op {
                Less if region.diamond.is_some() && pc == start + 1 => 2,
                IfFalse | Jump if region.diamond.is_some() => 0,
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
                LoadCell if !leaf => {
                    region.cells.push(region.ops.len());
                    0
                }
                BitNot | Copy | ToNumeric | Positive | Increment | Decrement | Negate => 1,
                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight | Plus | Minus
                | Times | Quotient => 2,
                _ if !leaf && pc == end - 2 => 2,
                _ => return None,
            };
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
}
struct Site {
    region: Region,
    hints: [u16; 4],
    heat: u32,
    kernel: Option<Box<dyn Kernel>>,
}
pub(super) struct State {
    compiler: Box<dyn Compiler>,
    sites: BTreeMap<usize, Option<Site>>,
    leaves: BTreeMap<usize, Option<Site>>,
    scratch: [f64; 256],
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
            leaves: BTreeMap::new(),
            scratch: [0.; 256],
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
        let resolve = || {
            let load = self.program.at(start)?;
            if load.op != Op::LoadCell
                || self.program.at(start + 3)?.op != Op::Call
                || self.program.tail_call(start + 3)
            {
                return None;
            }
            let Value::Object(h) = self
                .strings
                .cell(self.calls.jit_env().1?, load.b, load.c)
                .ok()??
            else {
                return None;
            };
            let (pc, count, _) = self.calls.scalar_callback_body(
                &self.strings,
                &self.program,
                h,
                core::mem::size_of_val(self.frame.slots()),
            )?;
            (count == 1).then_some(pc)
        };
        let mut resolve = resolve;
        let entry = s.sites.entry(end).or_insert_with(|| {
            let Some(region) = Region::decode(&self.program, start, end, false, resolve()) else {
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
        if let Some((target, extra)) = r.inline {
            if resolve() != Some(target) {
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
                    && r.diamond.is_none()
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
        let mut limit = (*budget / width as u64).min(1 << 24);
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
            let hint = &mut site.hints[h.cache_hint() as usize % 4];
            let Ok(Some(Value::Number(x))) =
                self.strings.load_literal(h, key, hint, self.calls.global)
            else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[0] = x;
        }
        if first.op == Op::Get {
            // Only consecutive integer indices. Copy a bounded window, so no
            // generated instruction ever addresses a backing store.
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
                let count = limit.min(64).min((bound - index) as u64) as usize;
                if count == 0 {
                    return None;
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
        if let Some(a) = r.diamond {
            let skipped = values[255] as u64;
            slots[a as usize] = Value::Boolean(values[a as usize] != 0.);
            *budget -= n * (width as u64 - 1) - skipped.min(n);
        } else {
            *budget -= n * width as u64;
        }
        slots[branch.a as usize] = Value::Boolean(taken == (branch.op == Op::IfTrue));

        self.pc = if taken { start } else { end };
        s.stats.entries += 1;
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

impl State {
    pub(super) fn leaf(
        &mut self,
        program: &Code<'_>,
        start: usize,
        args: &[Slot],
        budget: u64,
    ) -> Option<(f64, u64)> {
        if (self.frozen || self.leaves.len() >= 512) && !self.leaves.contains_key(&start) {
            return None;
        }
        let entry = self.leaves.entry(start).or_insert_with(|| {
            let ret = (start..start + 32)
                .find(|&pc| program.at(pc).is_some_and(|d| d.op == Op::Return))?;
            let region = Region::decode(program, start, ret + 1, true, None)?;
            Some(Site {
                region,
                heat: 0,
                hints: [0; 4],
                kernel: None,
            })
        });
        let site = entry.as_mut()?;
        let r = &site.region;
        let spent = r.ops.len() as u64;
        if spent > budget {
            return None;
        }
        if site.kernel.is_none() {
            if self.frozen {
                return None;
            }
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
            self.scratch[a as usize] = *x;
        }
        if site.kernel.as_ref()?.run(&mut self.scratch, &[0.; 96], 1) != (1, false) {
            return None;
        }
        self.stats.leaf_calls += 1;
        Some((self.scratch[r.outputs[0] as usize], spent))
    }
}
