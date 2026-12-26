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
        Self::analyze(unit, graph)
    }
    /// Internal pipeline: build the canonical graph once. The public
    /// constructor accepting external IR still re-verifies every edge.
    pub fn from_unit(unit: Unit<'p>) -> Result<Self, Error> {
        let graph = Graph::build(&unit)?;
        Self::analyze(unit, graph)
    }
    fn analyze(unit: Unit<'p>, graph: Graph) -> Result<Self, Error> {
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

/// Bottom is a pending edge, never a proof. Unknown includes boxed values.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fact {
    Pending,
    Number,
    Boolean,
    Unknown,
}
impl Fact {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Pending, x) | (x, Self::Pending) => x,
            (a, b) if a == b => a,
            _ => Self::Unknown,
        }
    }
}
impl Verified<'_> {
    /// Monotone SSA analysis. Only a converged solution can extend the
    /// existing set of verified operations. OSR inputs start at top.
    pub fn extend_scalars(&mut self, phase: u8) -> Result<(), Error> {
        self.prove_scalars(phase, false)
    }
    pub fn prove_scalars(&mut self, phase: u8, normal_results: bool) -> Result<(), Error> {
        use Fact::*;
        use Op::*;
        let g = &self.graph;
        let backedges: alloc::collections::BTreeSet<_> = g.backedges.iter().copied().collect();
        let base = self.unit.range().start;
        let mut facts = vec![Pending; g.nodes.len()];
        let mut args: Vec<_> = g
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                vec![
                    if i == g.entry || b.idom.is_none() || phase < 104 {
                        Unknown
                    } else {
                        Pending
                    };
                    b.params.len()
                ]
            })
            .collect();
        let get = |v: Value, defs: &[Fact], args: &[Vec<Fact>]| match v {
            // Only the normal continuation inherits the VM result kind.
            // The producing operation itself still needs its own operand proof.
            Value::Def(pc) if normal_results => match g.nodes[pc - base].op.op {
                StrictEq | StrictNe | Equal | NotEqual | Not | IsNullish | Less | Greater
                | AtLeast | AtMost => Boolean,
                Positive | LogicalRight => Number,
                _ => defs[pc - base],
            },
            Value::Def(pc) => defs[pc - base],
            Value::Param(id, r) => g.blocks[id]
                .params
                .binary_search(&r)
                .map_or(Unknown, |i| args[id][i]),
            Value::Exception(_) => Unknown,
        };
        let mut work = 4_000_000usize;
        loop {
            let mut changed = false;
            for (id, b) in g.blocks.iter().enumerate() {
                if b.idom.is_none() {
                    continue;
                }
                for pc in b.pcs.clone() {
                    let n = &g.nodes[pc - base];
                    work = work.checked_sub(n.inputs.len() + 1).ok_or(Error::Limit)?;
                    let input = n.inputs.iter().map(|&v| get(v, &facts, &args));
                    let value = match n.op.op {
                        Constant => Number,
                        True | False => Boolean,
                        Copy => input.into_iter().next().unwrap_or(Unknown),
                        op if n.effect == Effect::Numeric
                            || (phase >= 139 && matches!(op, Equal | NotEqual | ToNumeric)) =>
                        {
                            let mut kind = Number;
                            for x in input {
                                match x {
                                    Number => {}
                                    Pending => kind = Pending,
                                    _ => {
                                        kind = Unknown;
                                        break;
                                    }
                                }
                            }
                            if kind == Number
                                && matches!(
                                    op,
                                    Less | Greater
                                        | AtLeast
                                        | AtMost
                                        | StrictEq
                                        | StrictNe
                                        | Equal
                                        | NotEqual
                                )
                            {
                                Boolean
                            } else {
                                kind
                            }
                        }
                        _ => Unknown,
                    };
                    let old = &mut facts[pc - base];
                    let next = old.join(value);
                    changed |= next != *old;
                    *old = next;
                }
                for edge in &b.successors {
                    work = work.checked_sub(edge.args.len() + 1).ok_or(Error::Limit)?;
                    for (i, &v) in edge.args.iter().enumerate() {
                        let incoming = if phase < 110 && backedges.contains(&(id, edge.target)) {
                            Unknown
                        } else {
                            get(v, &facts, &args)
                        };
                        let old = &mut args[edge.target][i];
                        let next = old.join(incoming);
                        changed |= next != *old;
                        *old = next;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for b in &g.blocks {
            if b.idom.is_none() {
                continue;
            }
            for pc in b.pcs.clone() {
                let i = pc - base;
                let n = &g.nodes[i];
                self.numeric[i] |= match n.op.op {
                    True | False => phase >= 105,
                    Jump => phase >= 106,
                    IfTrue | IfFalse => {
                        phase >= 106
                            && n.inputs.len() == 1
                            && get(n.inputs[0], &facts, &args) == Boolean
                    }
                    Copy => facts[i] == Number,
                    Equal | NotEqual | ToNumeric => {
                        phase >= 139 && matches!(facts[i], Number | Boolean)
                    }
                    _ => n.effect == Effect::Numeric && matches!(facts[i], Number | Boolean),
                };
            }
        }
        Ok(())
    }
}

/// One dominance backedge with the natural loop's bytecode block starts.
#[derive(Debug)]
pub struct NaturalLoop {
    pub latch: usize,
    pub header: usize,
    pub members: Vec<usize>,
    pub carried: Vec<u8>,
}

impl Verified<'_> {
    pub fn natural_loops(&self) -> Result<Vec<NaturalLoop>, Error> {
        let g = &self.graph;
        let mut budget = 1_000_000usize;
        let mut result = Vec::new();
        for &(tail, head) in &g.backedges {
            let header = &g.blocks[head];
            let latch = &g.blocks[tail];
            if !latch
                .successors
                .iter()
                .any(|e| e.target == head && e.catch.is_none())
            {
                continue;
            }
            budget = budget
                .checked_sub(1 + header.params.len() + latch.successors.len())
                .ok_or(Error::Limit)?;
            let mut members = alloc::collections::BTreeSet::new();
            members.insert(header.pcs.start);
            let mut stack = vec![tail];
            while let Some(id) = stack.pop() {
                let block = &g.blocks[id];
                if block.idom.is_none() || !members.insert(block.pcs.start) {
                    continue;
                }
                budget = budget
                    .checked_sub(block.predecessors.len() + 1)
                    .ok_or(Error::Limit)?;
                stack.extend_from_slice(&block.predecessors);
            }
            result.push(NaturalLoop {
                header: header.pcs.start,
                latch: latch.pcs.end - 1,
                members: members.into_iter().collect(),
                carried: header.params.clone(),
            });
        }
        Ok(result)
    }
}

/// Fold only statically proved scalars. Constants are represented by their
/// exact bits, so joins distinguish both zero signs. Unknown OSR inputs,
/// exceptional edges and unresolved cycles block the proof.
impl Verified<'_> {
    pub fn constants(&self) -> Vec<Option<f64>> {
        use Op::*;
        let g = &self.graph;
        let base = self.unit.range().start;
        let mut result = vec![None; g.nodes.len()];
        let mut params: Vec<Vec<Option<f64>>> = g
            .blocks
            .iter()
            .map(|b| vec![None; b.params.len()])
            .collect();
        let lookup = |v: Value, defs: &[Option<f64>], args: &[Vec<Option<f64>>]| match v {
            Value::Def(pc) => defs[pc - base],
            Value::Param(i, r) => args[i][g.blocks[i].params.binary_search(&r).ok()?],
            _ => None,
        };
        // One conservative forward pass. A later or cyclic predecessor
        // cannot supply a missing value in this pass.
        let mut unreachable = vec![false; g.blocks.len()];
        let mut work = 1_000_000usize;
        for (id, b) in g.blocks.iter().enumerate() {
            if b.idom.is_none() {
                continue;
            }
            if id != g.entry {
                let mut first = true;
                for &pred in &b.predecessors {
                    if unreachable[pred] {
                        continue;
                    }
                    let src = &g.blocks[pred];
                    if src.successors.len() > work {
                        return result;
                    }
                    work -= src.successors.len();
                    for edge in src.successors.iter().filter(|e| e.target == id) {
                        if edge.args.len() > work {
                            return result;
                        }
                        work -= edge.args.len();
                        let last = &g.nodes[src.pcs.end - 1 - base];
                        if edge.catch.is_none()
                            && matches!(last.op.op, IfTrue | IfFalse)
                            && self.numeric[last.pc - base]
                            && let Some(test) = result[last.pc - base]
                        {
                            let target = if test != 0. {
                                (last.pc + 1).checked_add_signed(last.op.displacement() as isize)
                            } else {
                                Some(last.pc + 1)
                            };
                            if Some(b.pcs.start) != target {
                                continue;
                            }
                        }
                        for (k, &v) in edge.args.iter().enumerate() {
                            let value = lookup(v, &result, &params);
                            let old = &mut params[id][k];
                            if first {
                                *old = value
                            } else if old.map(f64::to_bits) != value.map(f64::to_bits) {
                                *old = None
                            }
                        }
                        first = false;
                    }
                }
                if first {
                    unreachable[id] = true;
                    continue;
                }
            }
            for pc in b.pcs.clone() {
                if !self.numeric[pc - base] {
                    continue;
                }
                let n = &g.nodes[pc - base];
                let arg = |i: usize| lookup(*n.inputs.get(i)?, &result, &params);
                let f = || {
                    Some(match n.op.op {
                        Constant => self.unit.constant(n.op.bc())?,
                        True | Jump => 1.,
                        False => 0.,
                        Copy | Positive | ToNumeric | IfTrue => arg(0)?,
                        Negate => -arg(0)?,
                        IfFalse => 1. - arg(0)?,
                        Plus => arg(0)? + arg(1)?,
                        Minus => arg(0)? - arg(1)?,
                        Times => arg(0)? * arg(1)?,
                        Quotient => arg(0)? / arg(1)?,
                        Increment => arg(0)? + 1.,
                        Decrement => arg(0)? - 1.,
                        op => u8::from(match op {
                            Less => arg(0)? < arg(1)?,
                            Greater => arg(0)? > arg(1)?,
                            AtLeast => arg(0)? >= arg(1)?,
                            AtMost => arg(0)? <= arg(1)?,
                            StrictEq | Equal => arg(0)? == arg(1)?,
                            StrictNe | NotEqual => arg(0)? != arg(1)?,
                            _ => return None,
                        }) as f64,
                    })
                };
                result[pc - base] = f().filter(|n| !n.is_nan());
            }
        }
        result
    }
}

impl Verified<'_> {
    /// Reuse a value number only when its original register is still
    /// live on *every* entry, including a resumption at the consumer.
    pub fn available_values(&self) -> Vec<Option<u8>> {
        use Op::*;
        let g = &self.graph;
        let base = self.unit.range().start;
        let mut aliases = vec![None; g.nodes.len()];
        for block in &g.blocks {
            let mut numbers = alloc::collections::BTreeMap::new();
            let mut version = [0usize; 256];
            for pc in block.pcs.clone() {
                let i = pc - base;
                let n = &g.nodes[i];
                let d = n.op;
                if !self.numeric[i] {
                    numbers.clear();
                    continue;
                }
                let Some(dst) = n.dest else { continue };
                if matches!(
                    d.op,
                    Plus | Minus
                        | Times
                        | Quotient
                        | Less
                        | Greater
                        | StrictEq
                        | StrictNe
                        | AtMost
                        | AtLeast
                ) {
                    let key = (
                        d.op as u8,
                        d.b,
                        version[d.b as usize],
                        d.c,
                        version[d.c as usize],
                    );
                    if let Some(&(r, stamp)) = numbers.get(&key)
                        && version[r as usize] == stamp
                        && self
                            .unit
                            .live_in(pc)
                            .is_some_and(|l| l.contains(r as usize))
                    {
                        aliases[i] = Some(r);
                    }
                    numbers.insert(key, (dst, i + 1));
                }
                version[dst as usize] = i + 1;
            }
        }
        aliases
    }
}
