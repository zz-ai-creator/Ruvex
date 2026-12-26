//! Development passes in dependency order. IDs select compiler options
//! at installation only. The bytecode and runtime feedback cannot set them.
pub const ORDER: [u8; 59] = [
    133, 134, 115, 120, 127, 128, 121, 122, 123, 124, 125, 126, 129, 130, 131, 132, 116, 117, 118,
    119, 135, 136, 137, 138, 139, 140, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156,
    157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
    176, 177,
];

#[derive(Default, Clone, Copy)]
pub struct Pipeline(u64);
impl Pipeline {
    pub fn through(id: u8) -> Self {
        // Only the separate historical ablation driver exposes these IDs.
        #[cfg(feature = "g1-sweep")]
        if (179..=236).contains(&id) || id == 240 {
            let pos = if id == 240 { 58 } else { id - 179 };
            let base = match pos {
                0..=25 => 140,
                26..=43 => 162,
                44..=49 => 168,
                50..=55 => 174,
                _ => 177,
            };
            return Self(Self::through(base).0 & !(1u64 << pos));
        }
        // Frozen third evaluation. Exclude detailed routing probes and
        // experimental call transfers. Keep the original admission prior.
        if id == 178 {
            let mut options = Self::through(177);
            for removed in [163, 169, 170, 171, 172, 173, 174, 175] {
                options.0 &= !(1u64 << (44 + removed - 163));
            }
            return options;
        }
        if (222..=236).contains(&id) {
            let index = id - 222;
            let end = if index < 6 {
                168
            } else if index < 12 {
                174
            } else {
                177
            };
            return Self(Self::through(end).0 & !(1u64 << (44 + index)));
        }
        if (237..=239).contains(&id) {
            return Self::through(168);
        }
        if let 218..=221 = id {
            let base = Self::through([140, 150, 156, 162][usize::from(id - 218)]);
            return Self((base.0 | (1 << 26)) & !(1 << 27));
        }
        // 200..217 remove one pass from its round endpoint for reverse ablation.
        if (200..218).contains(&id) {
            let index = id - 200;
            let end = 150 + 6 * (index / 6);
            return Self(Self::through(end).0 & !(1u64 << (26 + index)));
        }
        match ORDER.iter().position(|&x| x == id) {
            Some(index) => Self((1 << (index + 1)) - 1),
            None => Self(0),
        }
    }
    pub fn has(self, id: u8) -> bool {
        if (145..=177).contains(&id) {
            return self.0 & (1u64 << (26 + id - 145)) != 0;
        }
        ORDER
            .iter()
            .position(|&x| x == id)
            .is_some_and(|i| self.0 & (1 << i) != 0)
    }
    pub fn threshold(self, unit: &ruvex_jit::Unit<'_>, hot: usize) -> usize {
        if self.has(140) {
            // A conservative admission prior in ns. Charge an estimated
            // 100 us fixed and 4 us/word. Assume at most 8 ns saved per
            // word over 32 further activations. Never accelerate admission
            // below the host threshold; report observed payback separately.
            let words = unit.range().len().clamp(1, 2048);
            if self.has(175) && hot > 1 {
                // Experimental static prior in ns. Include freeze preparation
                // and a fixed handoff per contiguous potential region. No
                // sample timing or guest operand can alter this decision.
                let mut runs = 0usize;
                let mut potential = 0usize;
                let mut in_run = false;
                for pc in unit.range().take(words) {
                    use Op::*;
                    let scalar = unit.instruction(pc).is_some_and(|d| {
                        matches!(
                            d.op,
                            Constant
                                | True
                                | False
                                | Copy
                                | Negate
                                | Positive
                                | Increment
                                | Decrement
                                | Plus
                                | Minus
                                | Times
                                | Quotient
                                | Less
                                | Greater
                                | AtMost
                                | AtLeast
                                | StrictEq
                                | StrictNe
                                | Equal
                                | NotEqual
                                | ToNumeric
                                | Jump
                                | IfTrue
                                | IfFalse
                        )
                    });
                    runs += usize::from(scalar && !in_run);
                    potential += usize::from(scalar);
                    in_run = scalar;
                }
                let cost = 100_000 + 4600 * words;
                let saved = (8 * potential).saturating_sub(24 * runs);
                if saved == 0 {
                    return usize::MAX;
                }
                return hot.max(cost.div_ceil(32 * saved));
            }
            let cost = 100_000 + 4_000 * words;
            let samples = cost.div_ceil(8 * words * 32);
            return if hot <= 1 { 1 } else { hot.max(samples) };
        }
        // Static opportunity, not a claim that this loop will pay back.
        // Keep the usual threshold for large, linear or OSR units.
        if self.has(134)
            && unit.range().len() <= 512
            && unit.entry() == ruvex_jit::Entry::Function
            && unit.range().any(|pc| {
                unit.instruction(pc).is_some_and(|d| {
                    matches!(
                        d.op,
                        ruvex_bytecode::Op::IfFalse
                            | ruvex_bytecode::Op::IfTrue
                            | ruvex_bytecode::Op::Jump
                    ) && d.displacement() < 0
                })
            })
        {
            hot.clamp(1, 2)
        } else {
            hot.max(1)
        }
    }
}

use ruvex_bytecode::{Op, Program};
use ruvex_jit::{
    Entry, Unit,
    ir::{Graph, Value},
};
use ruvex_vm::jit::{CallSite, Stats};
use std::collections::BTreeMap;
#[derive(Default)]
pub struct Calls {
    targets: BTreeMap<u16, Vec<(usize, u16)>>,
    summaries: BTreeMap<u16, Option<usize>>,
}
impl Calls {
    /// A direct target is proven only by a dominating SSA definition.
    /// No dynamic function identity is installed in the caller.
    fn targets(p: &Program, id: u16, follow: bool) -> Option<Vec<(usize, u16)>> {
        let unit = Unit::new(p, id, Entry::Function)?;
        if unit.range().len() > 2048 {
            return None;
        }
        let graph = Graph::build(&unit).ok()?;
        let mut result = vec![];
        let mut work = 8192usize;
        for n in &graph.nodes {
            if n.op.op != Op::Call {
                continue;
            }
            let Some(&Value::Def(mut pc)) = n.inputs.first() else {
                continue;
            };
            // Follow only SSA copies within this verified function. Unknown
            // joins and exception parameters cannot prove a target.
            while follow && unit.instruction(pc)?.op == Op::Copy {
                work = work.checked_sub(1)?;
                let Some(Value::Def(parent)) = graph
                    .nodes
                    .get(pc.checked_sub(unit.range().start)?)?
                    .inputs
                    .first()
                else {
                    break;
                };
                pc = *parent;
            }
            let def = unit.instruction(pc)?;
            if def.op == Op::Closure {
                result.push((n.pc, def.bc()));
            }
        }
        Some(result)
    }
    fn summarize(p: &Program, id: u16) -> Option<usize> {
        let unit = Unit::new(p, id, Entry::Function)?;
        let mut pcs = unit.range();
        let len = pcs.len();
        if !(2..=ruvex_vm::jit::BURST + 1).contains(&len)
            || unit.instruction(pcs.next_back()?)?.op != Op::Return
        {
            return None;
        }
        // Reject any effect, exceptional transfer or unresolved input.
        let graph = Graph::build(&unit).ok()?;
        let mut proof = ruvex_jit::ir::Verified::new(unit, graph).ok()?;
        proof.extend_scalars(114).ok()?;
        (proof
            .operations()
            .filter(|n| n.effect != ruvex_jit::ir::Effect::Branch)
            .count()
            + 1
            == len)
            .then_some(len)
    }
    pub fn compact(&mut self) {
        self.targets.retain(|_, sites| {
            sites.shrink_to_fit();
            !sites.is_empty()
        });
        self.summaries.retain(|_, summary| summary.is_some());
    }
    pub fn linked(&self, site: CallSite) -> bool {
        self.targets
            .get(&site.caller)
            .is_some_and(|sites| sites.binary_search(&(site.pc, site.callee)).is_ok())
    }
    pub fn admit(
        &mut self,
        p: &Program,
        s: CallSite,
        passes: Pipeline,
        frozen: bool,
        stats: &mut Stats,
    ) -> bool {
        stats.call_sites += 1;
        if !passes.has(122) || s.fuel == 0 {
            return false;
        }
        stats.frames += 1;
        if !passes.has(123) {
            return false;
        }
        let now = std::time::Instant::now;
        if !frozen && self.targets.len() < 256 && !self.targets.contains_key(&s.caller) {
            let start = now();
            self.targets.insert(
                s.caller,
                Self::targets(p, s.caller, passes.has(170)).unwrap_or_default(),
            );
            stats.compile_ns += start.elapsed().as_nanos();
        }
        let direct = self
            .targets
            .get(&s.caller)
            .is_some_and(|sites| sites.binary_search(&(s.pc, s.callee)).is_ok());
        if direct {
            stats.static_calls += 1;
        }
        if !passes.has(124) {
            return false;
        }
        // Recursive calls retain VM-owned frames and normal stack checks.
        if s.depth > 0 && !passes.has(125) {
            return false;
        }
        if !passes.has(126) {
            return direct;
        }
        if !frozen && self.summaries.len() < 256 && !self.summaries.contains_key(&s.callee) {
            let start = now();
            self.summaries
                .insert(s.callee, Self::summarize(p, s.callee));
            stats.compile_ns += start.elapsed().as_nanos();
        }
        let admitted = self
            .summaries
            .get(&s.callee)
            .is_some_and(|v| v.is_some_and(|len| len as u64 <= s.fuel));
        stats.summaries += u64::from(admitted);
        admitted && (!passes.has(170) || direct)
    }
}
