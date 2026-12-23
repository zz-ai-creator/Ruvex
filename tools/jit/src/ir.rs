//! A function CFG with live block arguments (pruned SSA). PC is always the
//! index of the next unpaid instruction in the verified source program.
use crate::Unit;
use alloc::{vec, vec::Vec};
use core::ops::Range;
use ruvex_bytecode::{Decoded, Op};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Param(usize, u8),
    Def(usize),
    Exception(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Pure,
    Numeric, // pure only after a static proof
    Branch,
    Completion,
    Runtime,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub pc: usize,
    pub op: Decoded,
    pub effect: Effect,
    pub inputs: Vec<Value>,
    pub dest: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub target: usize,
    pub catch: Option<u8>,
    pub args: Vec<Value>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub pcs: Range<usize>,
    pub params: Vec<u8>,
    pub successors: Vec<Edge>,
    pub predecessors: Vec<usize>,
    pub idom: Option<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    pub entry: usize,
    pub nodes: Vec<Node>,
    pub blocks: Vec<Block>,
    pub backedges: Vec<(usize, usize)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
}
fn effect(op: Op) -> Effect {
    use Op::*;
    match op {
        Constant | True | False | Null | Empty | Copy => Effect::Pure,
        Plus | Minus | Times | Quotient | Negate | Positive | Increment | Decrement | Less
        | Greater | AtMost | AtLeast | StrictEq | StrictNe => Effect::Numeric,
        Jump | IfFalse | IfTrue => Effect::Branch,
        Return | Raise | Throw => Effect::Completion,
        _ => Effect::Runtime,
    }
}
fn successors(pc: usize, d: Decoded) -> [Option<usize>; 2] {
    use Op::*;
    [
        (!matches!(d.op, Return | Throw | Raise | Jump)).then_some(pc + 1),
        matches!(d.op, Jump | IfTrue | IfFalse)
            .then(|| (pc + 1).checked_add_signed(d.displacement() as isize))
            .flatten(),
    ]
}
impl Graph {
    pub fn build(unit: &Unit<'_>) -> Result<Self, Error> {
        let range = unit.range();
        let base = range.start;
        let n = range.len();
        if n == 0 || n > 65536 {
            return Err(Error::Limit);
        }
        let mut heads = vec![false; n + 1];
        heads[0] = true;
        heads[unit.pc() - base] = true;
        heads[n] = true;
        let mut nodes = Vec::with_capacity(n);
        for pc in range.clone() {
            let op = unit.instruction(pc).ok_or(Error::Invalid)?;
            let effect = effect(op.op);
            if matches!(effect, Effect::Branch | Effect::Completion) {
                heads[pc + 1 - base] = true;
                for target in successors(pc, op).into_iter().flatten() {
                    if !range.contains(&target) {
                        return Err(Error::Invalid);
                    }
                    heads[target - base] = true;
                }
            }
            // Every protected instruction has a conservative exceptional edge.
            if let Some((target, _)) = unit.program.handler(pc) {
                if !range.contains(&target) {
                    return Err(Error::Invalid);
                }
                heads[target - base] = true;
                heads[pc + 1 - base] = true;
            }
            nodes.push(Node {
                pc,
                op,
                effect,
                inputs: Vec::new(),
                dest: None,
            });
        }
        let mut blocks = Vec::new();
        let mut indices = vec![0; n];
        let mut start = base;
        let mut budget = 1_000_000usize;
        for end in (base + 1)..=range.end {
            if !heads[end - base] {
                continue;
            }
            let live = unit.live_in(start).ok_or(Error::Invalid)?;
            let params: Vec<_> = (0..=u8::MAX).filter(|&s| live.contains(s.into())).collect();
            budget = budget.checked_sub(params.len()).ok_or(Error::Limit)?;
            indices[start - base..end - base].fill(blocks.len());
            blocks.push(Block {
                pcs: start..end,
                params,
                successors: vec![],
                predecessors: vec![],
                idom: None,
            });
            start = end;
        }
        for id in 0..blocks.len() {
            let mut env = [None; 256];
            for &r in &blocks[id].params {
                env[r as usize] = Some(Value::Param(id, r));
            }
            let pcs = blocks[id].pcs.clone();
            let last = pcs.end - 1;
            for pc in pcs {
                let node = &mut nodes[pc - base];
                let (reads, dest) = node.op.register_effects().ok_or(Error::Invalid)?;
                for r in reads {
                    budget = budget.checked_sub(1).ok_or(Error::Limit)?;
                    node.inputs.push(env[r as usize].ok_or(Error::Invalid)?);
                }
                node.dest = dest;
                // A throw observes the pre-write environment and the caught value.
                if let Some((target, slot)) = unit.program.handler(pc) {
                    Self::edge(
                        &mut blocks,
                        id,
                        indices[target - base],
                        Some(slot),
                        &env,
                        &mut budget,
                    )?;
                }
                if let Some(r) = dest {
                    env[r as usize] = Some(Value::Def(pc));
                }
            }
            for target in successors(last, nodes[last - base].op)
                .into_iter()
                .flatten()
            {
                Self::edge(
                    &mut blocks,
                    id,
                    indices[target - base],
                    None,
                    &env,
                    &mut budget,
                )?;
            }
        }
        let mut g = Self {
            entry: indices[unit.pc() - base],
            nodes,
            blocks,
            backedges: vec![],
        };
        g.dominance()?;
        Ok(g)
    }
    fn edge(
        blocks: &mut [Block],
        id: usize,
        target: usize,
        catch: Option<u8>,
        env: &[Option<Value>; 256],
        budget: &mut usize,
    ) -> Result<(), Error> {
        *budget = budget
            .checked_sub(blocks[target].params.len())
            .ok_or(Error::Limit)?;
        let mut args = vec![];
        for &r in &blocks[target].params {
            args.push(if catch == Some(r) {
                Value::Exception(blocks[id].pcs.end - 1)
            } else {
                env[r as usize].ok_or(Error::Invalid)?
            });
        }
        blocks[target].predecessors.push(id);
        blocks[id].successors.push(Edge {
            target,
            catch,
            args,
        });
        Ok(())
    }
    fn dominance(&mut self) -> Result<(), Error> {
        // Iterative DFS avoids native stack growth on adversarial control flow.
        let b = &mut self.blocks;
        let mut seen = vec![false; b.len()];
        let mut stack = vec![(self.entry, 0)];
        seen[self.entry] = true;
        let mut order = vec![];
        while let Some((id, i)) = stack.pop() {
            if let Some(e) = b[id].successors.get(i) {
                stack.push((id, i + 1));
                if !seen[e.target] {
                    seen[e.target] = true;
                    stack.push((e.target, 0));
                }
            } else {
                order.push(id);
            }
        }
        order.reverse();
        let mut rank = vec![0; b.len()];
        for (i, &id) in order.iter().enumerate() {
            rank[id] = i;
        }
        let mut dom = vec![None; b.len()];
        dom[self.entry] = Some(self.entry);
        let mut work = 4_000_000usize;
        loop {
            let mut changed = false;
            for &id in &order[1..] {
                let mut parent = None;
                for &pred in &b[id].predecessors {
                    work = work.checked_sub(1).ok_or(Error::Limit)?;
                    if dom[pred].is_none() {
                        continue;
                    }
                    let mut x = parent.unwrap_or(pred);
                    let mut y = pred;
                    while x != y {
                        work = work.checked_sub(1).ok_or(Error::Limit)?;
                        if rank[x] > rank[y] {
                            x = dom[x].ok_or(Error::Invalid)?;
                        } else {
                            y = dom[y].ok_or(Error::Invalid)?;
                        }
                    }
                    parent = Some(x);
                }
                changed |= dom[id] != parent;
                dom[id] = parent;
            }
            if !changed {
                break;
            }
        }
        for &id in &order {
            b[id].idom = dom[id];
            for e in &b[id].successors {
                let mut x = id;
                while rank[x] > rank[e.target] {
                    work = work.checked_sub(1).ok_or(Error::Limit)?;
                    x = dom[x].ok_or(Error::Invalid)?;
                }
                if x == e.target {
                    self.backedges.push((id, x));
                }
            }
        }
        Ok(())
    }
}

/// Sealed lowering input. Re-deriving the canonical graph also rejects
/// reordered effects, forged edges, wrong catch slots and stale PC maps.
pub struct Verified<'p> {
    unit: Unit<'p>,
    graph: Graph,
    numeric: Vec<bool>,
}
impl<'p> Verified<'p> {
    pub fn new(unit: Unit<'p>, graph: Graph) -> Result<Self, Error> {
        if Graph::build(&unit)? != graph {
            return Err(Error::Invalid);
        }
        let base = unit.range().start;
        let mut numeric = vec![false; graph.nodes.len()];
        let mut numbers = vec![false; graph.nodes.len()];
        // A block parameter must be proven on every incoming edge. The
        // entry's live values, exceptional inputs and cyclic unknowns stay boxed.
        let mut params: Vec<Vec<bool>> = graph
            .blocks
            .iter()
            .map(|b| vec![false; b.params.len()])
            .collect();
        let mut work = 4_000_000usize;
        for _ in 0..16 {
            let mut changed = false;
            for (id, b) in graph.blocks.iter().enumerate() {
                if b.idom.is_none() {
                    continue;
                }
                if id != graph.entry {
                    let mut facts = vec![true; b.params.len()];
                    for &pred in &b.predecessors {
                        work = work
                            .checked_sub(graph.blocks[pred].successors.len() + 1)
                            .ok_or(Error::Limit)?;
                        for e in graph.blocks[pred]
                            .successors
                            .iter()
                            .filter(|e| e.target == id)
                        {
                            work = work.checked_sub(e.args.len()).ok_or(Error::Limit)?;
                            for (f, &a) in facts.iter_mut().zip(&e.args) {
                                *f &= known(&graph, &numbers, &params, a);
                            }
                        }
                    }
                    changed |= facts != params[id];
                    params[id] = facts;
                }
                for pc in b.pcs.clone() {
                    use Op::*;
                    let i = pc - base;
                    let n = &graph.nodes[i];
                    let supported =
                        matches!(n.op.op, Constant | Copy) || n.effect == Effect::Numeric;
                    if supported
                        && n.inputs
                            .iter()
                            .all(|&v| known(&graph, &numbers, &params, v))
                    {
                        numeric[i] = true;
                        if !matches!(
                            n.op.op,
                            Less | Greater | AtMost | AtLeast | StrictEq | StrictNe
                        ) {
                            changed |= !numbers[i];
                            numbers[i] = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Ok(Self {
            unit,
            graph,
            numeric,
        })
    }
    pub fn operations(&self) -> impl Iterator<Item = &Node> {
        self.graph
            .nodes
            .iter()
            .zip(&self.numeric)
            .filter_map(|(n, &ok)| ok.then_some(n))
    }
    pub fn unit(&self) -> &Unit<'p> {
        &self.unit
    }
}
fn known(g: &Graph, numbers: &[bool], params: &[Vec<bool>], v: Value) -> bool {
    match v {
        Value::Param(id, r) => g.blocks[id]
            .params
            .binary_search(&r)
            .is_ok_and(|k| params[id][k]),
        Value::Def(pc) => numbers[pc - g.nodes[0].pc],
        Value::Exception(_) => false,
    }
}
