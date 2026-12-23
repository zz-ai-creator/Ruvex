//! Checked substitutions for single-use calls. No object or environment
//! address is embedded in generated machine code.
use super::*;
use Op::*;
impl Region {
    pub(super) fn arguments(
        p: &Code<'_>,
        start: usize,
        end: usize,
        method: bool,
        flags: Disabled,
    ) -> Option<(usize, u8)> {
        let mut pc = start;
        let mut n = 0;
        while n < 4 && pc < end {
            match p.at(pc)?.op {
                LoadCell
                    if flags.enabled(24)
                        && !flags.property
                        && !method
                        && n == 0
                        && p.at(pc + 1)?.op == Call =>
                {
                    pc += 1
                }
                Copy => pc += 1,
                Constant if !method && !flags.offset => {
                    let op = p.at(pc + 1)?.op;
                    if !(flags.enabled(21)
                        && matches!(
                            op,
                            Plus | Minus | Times | Quotient | BitAnd | BitOr | BitXor
                        )
                        || n == 0 && op == Plus && p.at(pc + 2)?.op == Call)
                    {
                        return None;
                    }
                    pc += 2;
                }
                _ => break,
            }
            n += 1;
        }
        Some((pc, n))
    }

    // The child reads exactly two fresh captures and its sole argument.
    // The only successor outside the loop returns the numeric sum. No
    // reference survives to observe an elided activation, even on a cut:
    // the next header starts by replacing both cells.
    pub(super) fn virtual_capture(
        mut self,
        p: &Code<'_>,
        start: usize,
        end: usize,
    ) -> Option<Self> {
        if end - start != 19 {
            return None;
        }
        let at = |i| p.at(start + i);
        let init = at(0)?;
        let fun = at(7)?;
        let index = fun.bc();
        let body = p.functions().get(usize::from(index))?;
        let child = |i| p.at(body.start as usize + i);
        let t = at(1)?.a;
        let i = at(1)?.b;
        let sum = at(14)?.a;
        let local = at(8)?.a;
        let flag = at(10)?.a;
        let z = at(11)?.a;
        let regs = [t, i, sum, local, flag, z];
        if regs.iter().enumerate().any(|(j, r)| regs[..j].contains(r))
            || init.b >= init.c
            || init.c - init.b != 1
            || body.parameters != 1
            || fun.op != NamedClosure
            || fun.a != t
            || p.tail_call(start + 13)
            || at(1)?.op != Copy
            || at(2)?.op != InitCell
            || at(2)?.a != t
            || at(2)?.b != 0
            || at(2)?.c != init.b
            || at(3)?.op != Constant
            || at(3)?.a != t
            || at(4)?.op != Times
            || at(4)?.a != t
            || at(4)?.b != i
            || at(4)?.c != t
            || at(5)?.op != InitCell
            || at(5)?.a != t
            || at(5)?.b != 0
            || at(5)?.c != init.c
            || at(6)?.op != Text
            || at(6)?.a != t
            || at(8)?.op != Copy
            || at(8)?.b != t
            || at(9)?.op != Copy
            || at(9)?.a != t
            || at(9)?.b != local
            || at(10)?.op != Empty
            || t.checked_add(1)? != flag
            || flag.checked_add(1)? != z
            || at(11)?.op != Constant
            || !matches!(at(12)?.op, Plus | Minus)
            || at(12)?.a != z
            || at(12)?.b != i
            || at(12)?.c != z
            || at(13)?.op != Call
            || at(13)?.a != t
            || at(13)?.b != t
            || at(13)?.c != 1
            || at(14)?.op != Plus
            || at(14)?.b != sum
            || at(14)?.c != t
            || at(15)?.op != Increment
            || at(15)?.a != i
            || at(15)?.b != i
            || at(16)?.op != LoadCell
            || at(16)?.a != flag
            || at(16)?.b == 0
            || at(17)?.op != Less
            || at(17)?.b != i
            || at(17)?.c != flag
            || at(18)?.op != IfTrue
            || at(18)?.a != flag
            || at(19)?.op != Return
            || at(19)?.a != sum
        {
            return None;
        }
        let a = child(0)?;
        let b = child(1)?;
        if a.op != LoadCell
            || b.op != LoadCell
            || a.b != 1
            || b.b != 1
            || a.c != init.b
            || b.c != init.c
            || a.a == b.a
            || a.a <= 2
            || b.a <= 2
            || child(2)?.op != Plus
            || child(2)?.a != a.a
            || child(2)?.b != a.a
            || child(2)?.c != b.a
            || child(3)?.op != Plus
            || child(3)?.a != a.a
            || child(3)?.b != a.a
            || child(3)?.c != 2
            || child(4)?.op != Return
            || child(4)?.a != a.a
        {
            return None;
        }
        self.virtual_body = Some(index);
        self.inputs.extend([sum, i]);
        self.outputs.extend([sum, i, t, z]);
        for j in [3, 4, 11, 12, 7, 13, 14, 15, 16, 17, 18] {
            let d = match j {
                7 => Decoded {
                    op: Plus,
                    a: t,
                    b: i,
                    c: t,
                },
                13 => Decoded {
                    op: Plus,
                    a: t,
                    b: t,
                    c: z,
                },
                _ => at(j)?,
            };
            if d.op == LoadCell {
                self.cells.push(self.ops.len());
            }
            self.constants.push(if d.op == Constant {
                p.constant(d.bc())?
            } else {
                0.
            });
            self.ops.push(d);
        }
        Some(self)
    }

    // A single captured accumulator with no possible alias among the
    // other live-ins (only registers, constants and the guarded callee).
    pub(super) fn mutable_capture(
        mut self,
        p: &Code<'_>,
        first: usize,
        end: usize,
        inner: &Region,
    ) -> Option<Self> {
        let [load, copy, op, rest @ ..] = inner.ops.as_slice() else {
            return None;
        };
        let store = inner.store?;
        if end - first != 5
            || self.ops.len() != 2
            || self.ops[0].op != Copy
            || self.ops[1].a != 242
            || inner.control_flow
            || load.op != LoadCell
            || load.b == 0
            || load.bc() != store.bc()
            || copy.op != Copy
            || copy.b != 2
            || load.a <= 2
            || copy.a == load.a
            || !matches!(op.op, Plus | Minus)
            || op.b != load.a
            || op.c != copy.a
            || op.a != store.a
            || !matches!(rest,[ret] if ret.op==Return)
                && !matches!(rest,[d,ret] if d.op==Copy && d.a==store.a && d.b==store.a && ret.op==Return)
        {
            return None;
        }
        let add = p.at(first)?;
        let inc = p.at(first + 1)?;
        let bound = p.at(first + 2)?;
        let cmp = p.at(first + 3)?;
        let br = p.at(first + 4)?;
        let a = p.at(first - 1)?.a;
        let regs = [a, a + 1, a + 2, inc.a, add.a];
        if regs
            .iter()
            .enumerate()
            .any(|(i, &r)| r >= 239 || regs[..i].contains(&r))
            || self.ops[0].b != inc.a
            || add.op != Plus
            || add.b != add.a
            || add.c != a
            || inc.op != Increment
            || inc.a != inc.b
            || bound.op != Constant
            || bound.a != a + 1
            || cmp.op != Less
            || cmp.b != inc.a
            || cmp.c != bound.a
            || cmp.a != bound.a
            || br.op != IfTrue
        {
            return None;
        }
        self.inputs.extend([239, add.a]);
        self.outputs.extend([239, add.a, inc.a]);
        self.update = Some(store);
        self.ops.extend([
            Decoded {
                op: op.op,
                a: 239,
                b: 239,
                c: 242,
            },
            Decoded {
                op: Copy,
                a,
                b: 239,
                c: 0,
            },
            add,
            inc,
            bound,
            cmp,
            br,
        ]);
        self.constants
            .extend([0., 0., 0., 0., p.constant(bound.bc())?, 0., 0.]);
        Some(self)
    }
}

// Two accumulator methods followed by a read. The only live exit is
// Return(sum). Receiver/key temporaries are dead at both successors.
impl Region {
    pub(super) fn chain(mut self, p: &Code<'_>, start: usize) -> Option<Self> {
        let at = |j| p.at(start + j);
        let sum = at(5)?.a;
        let index = at(17)?.a;
        let tmp = at(2)?.a;
        let flag = tmp.checked_add(1)?;
        let key = tmp.checked_add(2)?;
        if [sum, index, tmp, flag, key].iter().any(|&x| x >= 232)
            || sum == index
            || [tmp, flag, key].iter().any(|&x| x == sum || x == index)
        {
            return None;
        }
        for (j, base) in [0, 6, 12].into_iter().enumerate() {
            let argc = u8::from(j != 2);
            let load = at(base)?;
            let text = at(base + 1)?;
            let get = at(base + 2)?;
            let pc = base + 3 + usize::from(argc);
            let call = at(pc)?;
            let add = at(pc + 1)?;
            if load.op != LoadCell
                || load.a != flag
                || text.op != Text
                || text.a != key
                || get.op != Get
                || get.a != tmp
                || get.b != flag
                || get.c != key
                || call.op != Call
                || call.a != tmp
                || call.b != tmp
                || call.c != argc
                || p.tail_call(start + pc)
                || add.op != Plus
                || add.a != sum
                || add.b != sum
                || add.c != tmp
            {
                return None;
            }
            let reg = 232 + j as u8;
            if argc > 0 {
                if at(base + 3)?.op != Constant || at(base + 3)?.a != key {
                    return None;
                }
                self.ops.push(Decoded {
                    op: Plus,
                    a: reg,
                    b: reg,
                    c: reg + 3,
                });
                self.outputs.push(reg);
            }
            self.ops.push(Decoded {
                op: Plus,
                a: sum,
                b: sum,
                c: reg,
            });
        }
        let inc = at(17)?;
        let load = at(18)?;
        let cmp = at(19)?;
        let jump = at(20)?;
        if inc.op != Increment
            || inc.b != index
            || load.op != LoadCell
            || load.a != flag
            || cmp.op != Less
            || cmp.a != flag
            || cmp.b != index
            || cmp.c != flag
            || jump.op != IfTrue
            || jump.a != flag
            || at(21)?.op != Return
            || at(21)?.a != sum
        {
            return None;
        }
        self.inputs.extend([sum, index, 232, 233, 234, 235, 236]);
        self.outputs.extend([sum, index]);
        self.cells.push(self.ops.len() + 1);
        self.ops.extend([inc, load, cmp, jump]);
        self.constants.resize(self.ops.len(), 0.);
        self.chain = true;
        Some(self)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Capture {
    env: Handle,
    depth: u8,
    key: u8,
    initial: f64,
}
impl Capture {
    fn write(self, heap: &mut Heap, value: f64) -> bool {
        matches!(
            heap.set_cell(self.env, self.depth, self.key, Value::Number(value), false),
            Ok(true)
        )
    }
    pub(super) fn commit(pair: [Self; 2], heap: &mut Heap, regs: &[f64; 256]) -> bool {
        if !pair[0].write(heap, regs[232]) {
            return false;
        }
        if !pair[1].write(heap, regs[233]) {
            // No guest code or collection can interleave these writes.
            assert!(pair[0].write(heap, pair[0].initial));
            return false;
        }
        true
    }
}
impl Task<'_> {
    pub(super) fn guard_chain(
        &mut self,
        start: usize,
        frame: usize,
    ) -> Option<([Capture; 2], [f64; 5])> {
        if self.calls.depth() == 0 || self.calls.forwarded().is_some() || self.strings.has_realms()
        {
            return None;
        }
        let p = &self.program;
        let mut input = [0.; 5];
        let mut pair = [None; 2];
        let env = self.calls.jit_env().1?;
        let bound = p.at(start + 18)?;
        let Value::Number(limit) = self.strings.cell(env, bound.b, bound.c).ok()?? else {
            return None;
        };
        for (j, base) in [0, 6, 12].into_iter().enumerate() {
            let load = p.at(start + base)?;
            let Value::Object(obj) = self.strings.cell(env, load.b, load.c).ok()?? else {
                return None;
            };
            if Some(obj) == self.calls.global {
                return None;
            }
            let name = p.text(p.at(start + base + 1)?.bc())?;
            let Value::Object(h) = self
                .strings
                .load_literal(obj, name, &mut 0, self.calls.global)
                .ok()??
            else {
                return None;
            };
            let ruvex_heap::CallTarget::Guest(f) = self.strings.call_target(h).ok()? else {
                return None;
            };
            let body = p.functions().get(usize::from(f.index))?;
            if body.cells != 0
                || body.generator
                || body.asynchronous
                || body.derived
                || body.class_constructor
                || body.parameters != u8::from(j != 2)
                || body.slots > 16
                || p.observes_arguments(f.index)
                || !self.calls.jit_frame_ok(body.slots, frame)
            {
                return None;
            }
            let instr = |i| p.at(body.start as usize + i);
            let read = instr(0)?;
            if read.op != LoadCell || read.b == 0 || read.a < 2 {
                return None;
            }
            let owner = f.environment?;
            let Value::Number(x) = self.strings.cell(owner, read.b - 1, read.c).ok()?? else {
                return None;
            };
            // Distinct current bit patterns prove disjoint cells, including
            // shared bindings. Equal values fail conservatively.
            if x.to_bits() == limit.to_bits()
                || input[..j].iter().any(|v: &f64| v.to_bits() == x.to_bits())
            {
                return None;
            }
            input[j] = x;
            if j == 2 {
                if instr(1)?.op != Return || instr(1)?.a != read.a {
                    return None;
                }
            } else {
                let copy = instr(1)?;
                let op = instr(2)?;
                let store = instr(3)?;
                let reload = instr(4)?;
                let ret = instr(5)?;
                if read.a == 2
                    || copy.op != Copy
                    || copy.b != 2
                    || copy.a == read.a
                    || !matches!(op.op, Plus | Minus)
                    || op.b != read.a
                    || op.c != copy.a
                    || store.op != StoreCell
                    || store.a != op.a
                    || store.bc() != read.bc()
                    || reload.op != LoadCell
                    || reload.bc() != read.bc()
                    || ret.op != Return
                    || ret.a != reload.a
                {
                    return None;
                }
                let k = p.constant(p.at(start + base + 3)?.bc())?;
                input[3 + j] = if op.op == Minus { -k } else { k };
                pair[j] = Some(Capture {
                    env: owner,
                    depth: read.b - 1,
                    key: read.c,
                    initial: x,
                });
            }
        }
        Some(([pair[0]?, pair[1]?], input))
    }
}
