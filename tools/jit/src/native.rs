//! No external symbols, dynamic targets, unbounded indexing or mutable guest addresses.
//! All machine code is local to this process and owned by a single task.
use cranelift_codegen::{
    Context,
    ir::{
        AbiParam, InstBuilder, MemFlags, Value,
        condcodes::{FloatCC, IntCC},
        types::{F64, F64X2, I32, I64},
    },
    isa::OwnedTargetIsa,
    settings::{self, Configurable},
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use ruvex_bytecode::Op::*;
use ruvex_vm::jit::{Compiler, Kernel, Region, ViewKind};

// Reduce in binary64 before truncating. Powers of two keep the
// remainder exact even beyond i64. Saturating conversion maps NaN (also
// infinity minus infinity) to zero as required by ECMAScript ToInt32.
fn int32(b: &mut FunctionBuilder<'_>, x: Value) -> Value {
    let scale = b.ins().f64const(4294967296.);
    let q = b.ins().fdiv(x, scale);
    let q = b.ins().trunc(q);
    let high = b.ins().fmul(q, scale);
    let rem = b.ins().fsub(x, high);
    let n = b.ins().fcvt_to_sint_sat(I64, rem);
    b.ins().ireduce(I32, n)
}
fn compare(op: ruvex_bytecode::Op) -> Option<FloatCC> {
    Some(match op {
        Less => FloatCC::LessThan,
        AtMost => FloatCC::LessThanOrEqual,
        Greater => FloatCC::GreaterThan,
        AtLeast => FloatCC::GreaterThanOrEqual,
        Equal | StrictEq => FloatCC::Equal,
        NotEqual | StrictNe => FloatCC::NotEqual,
        _ => return None,
    })
}
mod abi;
mod platform;
mod reduction;
mod tier;
// Only immutable, relocation-free baseline pages can be shared.
// Weak entries never pin a mapping or outlive their task. Keep charging
// each site in full to avoid undercounting the cache after eviction.
struct Shared(std::rc::Rc<Mapping>, u64);
impl Kernel for Shared {
    fn image(&self) -> &[u8] {
        self.0.image()
    }
    fn bytes(&self) -> usize {
        self.0.bytes()
    }
    fn compile_ns(&self) -> u64 {
        self.1
    }
    fn run(&self, regs: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool) {
        self.0.run(regs, cells, limit)
    }
}
pub struct Backend {
    pages: std::collections::BTreeMap<Vec<u8>, std::rc::Weak<Mapping>>,
    worker: std::sync::Arc<std::sync::atomic::AtomicBool>,
    isa: OwnedTargetIsa,
    dump: bool,
}
fn view_sum(r: &Region) -> bool {
    if let [get, add, inc, cmp, jump] = r.instructions()
        && !r.disabled().unroll
        && get.op == Get
        && add.op == Plus
        && add.a == add.b
        && add.c == get.a
        && inc.op == Increment
        && inc.a == inc.b
        && get.c == inc.a
        && cmp.op == Less
        && cmp.b == inc.a
        && jump.op == IfTrue
        && add.a != get.a
        && cmp.a != get.a
        && cmp.a != add.a
    {
        true
    } else {
        false
    }
}
impl Backend {
    pub fn new(dump: bool) -> Option<Self> {
        Self::with_level(dump, "none")
    }
    fn with_level(dump: bool, level: &str) -> Option<Self> {
        let mut flags = settings::builder();
        flags.set("opt_level", level).ok()?;
        flags.set("enable_verifier", "true").ok()?;
        let isa = cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(flags))
            .ok()?;
        Some(Self {
            isa,
            dump,
            worker: Default::default(),
            pages: Default::default(),
        })
    }
    fn lower(&self, r: &Region) -> Option<Vec<u8>> {
        self.lower_linked(r, None, None)
    }
    fn lower_linked(
        &self,
        r: &Region,
        child: Option<*mut libc::c_void>,
        cold: Option<usize>,
    ) -> Option<Vec<u8>> {
        let mut ctx = Context::new();
        let sig = &mut ctx.func.signature;
        sig.call_conv = self.isa.default_call_conv();
        sig.params.extend([AbiParam::new(I64); 3]);
        sig.returns.push(AbiParam::new(I64));
        let mut fc = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fc);
        let entry = b.create_block();
        let body = b.create_block();
        let exit = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.append_block_param(body, I64);
        b.switch_to_block(entry);
        b.seal_block(entry);
        let [regs, cells, limit] = *b.block_params(entry).first_chunk::<3>()?;
        reduction::bits(&mut b, r, regs, cells, limit);
        // A full validated 64-element window fits in either view. Pack
        // adjacent loads but keep addition order, including -0 and NaNs.
        if let [get, add, inc, cmp, _] = r.instructions()
            && view_sum(r)
        {
            if r.disabled().enabled(73) {
                reduction::views(&mut b, r, regs, cells, limit);
            }
            let full = b.create_block();
            let tail = b.create_block();
            let exact = b
                .ins()
                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, limit, 64);
            b.ins().brif(exact, full, &[], tail, &[]);
            b.switch_to_block(full);
            b.seal_block(full);
            let mem = MemFlags::trusted();
            let flags = MemFlags::new().with_notrap();
            let addr = |a: u8| i32::from(a) * 8;
            let init = b.ins().load(F64, mem, regs, addr(add.b));
            let group = b.create_block();
            let done = b.create_block();
            for ty in [F64, I64, I64] {
                b.append_block_param(group, ty);
            }
            b.ins()
                .jump(group, &[init.into(), cells.into(), limit.into()]);
            b.switch_to_block(group);
            let mut sum = b.block_params(group)[0];
            let ptr = b.block_params(group)[1];
            let left = b.block_params(group)[2];
            let mut last = None;
            // Each host window contains a multiple of 64 elements. Smaller
            // groups reduce code size without reordering floating-point additions.
            let pairs = if r.disabled().enabled(67) {
                if r.disabled().simd {
                    4
                } else if cfg!(target_arch = "x86_64") && cfg!(target_feature = "sse2") {
                    8
                } else {
                    4
                }
            } else if r.disabled().enabled(47) {
                if r.disabled().simd { 2 } else { 4 }
            } else {
                32
            };
            for i in 0..pairs {
                let (lo, hi) = if r.disabled().simd {
                    (
                        b.ins().load(F64, flags, ptr, 16 * i),
                        b.ins().load(F64, flags, ptr, 16 * i + 8),
                    )
                } else {
                    let pair = b.ins().load(F64X2, flags, ptr, 16 * i);
                    (b.ins().extractlane(pair, 0), b.ins().extractlane(pair, 1))
                };
                sum = b.ins().fadd(sum, lo);
                sum = b.ins().fadd(sum, hi);
                last = Some(hi);
            }
            let remaining = b.ins().iadd_imm(left, -2 * i64::from(pairs));
            let again = b.ins().icmp_imm(IntCC::SignedGreaterThan, remaining, 0);
            let next_ptr = b.ins().iadd_imm(ptr, 16 * i64::from(pairs));
            b.ins().brif(
                again,
                group,
                &[sum.into(), next_ptr.into(), remaining.into()],
                done,
                &[],
            );
            b.seal_block(group);
            b.switch_to_block(done);
            b.seal_block(done);
            let index = b.ins().load(F64, mem, regs, addr(inc.a));
            let bound = b.ins().load(F64, mem, regs, addr(cmp.c));
            let step = b.ins().fcvt_from_sint(F64, limit);
            let next = b.ins().fadd(index, step);
            b.ins().store(mem, last?, regs, addr(get.a));
            b.ins().store(mem, sum, regs, addr(add.a));
            b.ins().store(mem, next, regs, addr(inc.a));
            let flag = b.ins().fcmp(FloatCC::LessThan, next, bound);
            let bit = b.ins().uextend(I64, flag);
            let steps = b.ins().ishl_imm(limit, 1);
            let result = b.ins().bor(bit, steps);
            b.ins().return_(&[result]);
            b.switch_to_block(tail);
            b.seal_block(tail);
        }
        // Collapse a pure unit-stride loop. The signed 32-bit round trip
        // guarantees that every intermediate increment is exact in f64.
        if let [inc, bound, cmp, jump] = r.instructions()
            && inc.op == Increment
            && inc.a == inc.b
            && bound.op == LoadCell
            && cmp.op == Less
            && cmp.b == inc.a
            && cmp.c == bound.a
            && jump.op == IfTrue
            && jump.a == cmp.a
            && cmp.a == bound.a
            && inc.a != bound.a
            && !r.control_flow()
            && r.outputs() == [inc.a]
        {
            let fast = b.create_block();
            let generic = b.create_block();
            let offset = 8 * i32::from(inc.a);
            let x = b.ins().load(F64, MemFlags::trusted(), regs, offset);
            let y = b.ins().load(F64, MemFlags::trusted(), cells, 8);
            let mut exact = |v| {
                let i = b.ins().fcvt_to_sint_sat(I32, v);
                let f = b.ins().fcvt_from_sint(F64, i);
                let ok = b.ins().fcmp(FloatCC::Equal, v, f);
                (b.ins().sextend(I64, i), ok)
            };
            let (i, a) = exact(x);
            let (end, z) = exact(y);
            let ok = b.ins().band(a, z);
            b.ins().brif(ok, fast, &[], generic, &[]);
            b.switch_to_block(fast);
            b.seal_block(fast);
            let distance = b.ins().isub(end, i);
            let one = b.ins().iconst(I64, 1);
            let steps = b.ins().smax(distance, one);
            let n = b.ins().umin(steps, limit);
            let next = b.ins().iadd(i, n);
            let value = b.ins().fcvt_from_sint(F64, next);
            b.ins().store(MemFlags::trusted(), value, regs, offset);
            let more = b.ins().icmp(IntCC::SignedLessThan, next, end);
            let bit = b.ins().uextend(I64, more);
            let bits = b.ins().ishl_imm(n, 1);
            let result = b.ins().bor(bits, bit);
            b.ins().return_(&[result]);
            b.switch_to_block(generic);
            b.seal_block(generic);
        }
        if r.integer() {
            // Integer speculation is restricted to effect-free leaf functions.
            // On overflow or a possible negative zero, return without a store.
            let mut slots = [None; 256];
            for &a in r.inputs() {
                let v = b
                    .ins()
                    .load(F64, MemFlags::trusted(), regs, 8 * i32::from(a));
                slots[a as usize] = Some(b.ins().fcvt_to_sint_sat(I32, v));
            }
            let mut invalid = None;
            let mut bounds = [None::<(i64, i64)>; 256];
            for &a in r.inputs() {
                bounds[a as usize] = Some((i32::MIN.into(), i32::MAX.into()));
            }
            let (ret, ops) = r.instructions().split_last()?;
            if ret.op != Return {
                return None;
            }
            for (i, d) in ops.iter().enumerate() {
                let range = match d.op {
                    _ if r.disabled().ranges => None,
                    Constant => {
                        let k = r.constants()[i] as i64;
                        Some((k, k))
                    }
                    Copy => bounds[d.b as usize],
                    // A nonnegative operand bounds the result on either side.
                    BitAnd => [bounds[d.b as usize], bounds[d.c as usize]]
                        .into_iter()
                        .flatten()
                        .filter(|(lo, _)| *lo >= 0)
                        .map(|(_, hi)| (0, hi))
                        .min(),
                    Plus | Minus | Times => bounds[d.b as usize]
                        .zip(bounds[d.c as usize])
                        .and_then(|((a, b), (x, y))| {
                            let (lo, hi) = match d.op {
                                Plus => (a + x, b + y),
                                Minus => (a - y, b - x),
                                _ => {
                                    let products = [a * x, a * y, b * x, b * y];
                                    (*products.iter().min()?, *products.iter().max()?)
                                }
                            };
                            (lo >= i32::MIN as i64 && hi <= i32::MAX as i64).then_some((lo, hi))
                        }),
                    _ => None,
                };
                // Preserve the source bounds until both operands are read:
                // the destination may alias an input. Nonnegative operands
                // cannot produce a negative zero.
                let unsigned_product = d.op == Times
                    && range.is_some()
                    && [d.b, d.c]
                        .iter()
                        .all(|&a| bounds[a as usize].is_some_and(|(lo, _)| lo >= 0));
                bounds[d.a as usize] = range;
                let v = match d.op {
                    Constant => b.ins().iconst(I32, i64::from(r.constants()[i] as i32)),
                    Copy => slots[d.b as usize]?,
                    // Both operands are guarded signed integers. Cranelift
                    // masks shift counts to the low five bits for I32.
                    BitNot => b.ins().bnot(slots[d.b as usize]?),
                    BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight => {
                        let x = slots[d.b as usize]?;
                        let y = slots[d.c as usize]?;
                        match d.op {
                            BitAnd => b.ins().band(x, y),
                            BitOr => b.ins().bor(x, y),
                            BitXor => b.ins().bxor(x, y),
                            ShiftLeft => b.ins().ishl(x, y),
                            _ => b.ins().sshr(x, y),
                        }
                    }
                    Times if unsigned_product => {
                        b.ins().imul(slots[d.b as usize]?, slots[d.c as usize]?)
                    }
                    Plus | Minus if range.is_some() => {
                        let x = slots[d.b as usize]?;
                        let y = slots[d.c as usize]?;
                        if d.op == Plus {
                            b.ins().iadd(x, y)
                        } else {
                            b.ins().isub(x, y)
                        }
                    }
                    Plus | Minus | Times => {
                        let x = slots[d.b as usize]?;
                        let y = slots[d.c as usize]?;
                        let (v, overflow) = match d.op {
                            Plus => b.ins().sadd_overflow(x, y),
                            Minus => b.ins().ssub_overflow(x, y),
                            _ => b.ins().smul_overflow(x, y),
                        };
                        invalid =
                            Some(invalid.map_or(overflow, |prev| b.ins().bor(prev, overflow)));
                        if d.op == Times {
                            let zero = b.ins().icmp_imm(IntCC::Equal, v, 0);
                            let sign = b.ins().bxor(x, y);
                            let negative = b.ins().icmp_imm(IntCC::SignedLessThan, sign, 0);
                            let negzero = b.ins().band(zero, negative);
                            invalid = Some(b.ins().bor(invalid?, negzero));
                        }
                        v
                    }
                    _ => return None,
                };
                slots[d.a as usize] = Some(v);
            }
            // Fully proven integer leaves need no overflow exit.
            if let Some(invalid) = invalid {
                let ok = b.create_block();
                let fail = b.create_block();
                b.ins().brif(invalid, fail, &[], ok, &[]);
                b.switch_to_block(fail);
                b.seal_block(fail);
                let no = b.ins().iconst(I64, 0);
                b.ins().return_(&[no]);
                b.switch_to_block(ok);
                b.seal_block(ok);
            }
            let value = b.ins().fcvt_from_sint(F64, slots[ret.a as usize]?);
            b.ins()
                .store(MemFlags::trusted(), value, regs, 8 * i32::from(ret.a));
            let yes = b.ins().iconst(I64, 2);
            b.ins().return_(&[yes]);
        } else {
            let vars: Vec<_> = (0..256).map(|_| b.declare_var(F64)).collect();
            for &slot in r.inputs() {
                let x = b
                    .ins()
                    .load(F64, MemFlags::trusted(), regs, 8 * i32::from(slot));
                b.def_var(vars[slot as usize], x);
            }
            // Constants and copied cells are invariant for the entire OSR entry.
            // One local value fact per SSA definition. Forget facts on
            // unknown writes and at joins. Keep the original instruction
            // stream for precise fuel and for reconstructing every output.
            let mut facts = [None::<f64>; 256];
            // Only definitions local to this iteration and immutable live-ins
            // qualify. A backedge register is never an invariant input.
            let mut stable = [None; 256];
            let guarded_hoist = r.disabled().enabled(66)
                && r.instructions().len() <= 16
                && r.instructions()
                    .iter()
                    .any(|op| matches!(op.op, Times | Quotient | Negate));
            let hoist = (r.disabled().enabled(44) || guarded_hoist)
                && !r.control_flow()
                && r.instructions().last()?.op != Return;
            if hoist {
                for &slot in r.inputs() {
                    if !r.instructions().iter().any(|op| op.a == slot) {
                        stable[slot as usize] = Some(b.use_var(vars[slot as usize]));
                    }
                }
            }
            let mut invariant = Vec::with_capacity(r.instructions().len());
            for (i, d) in r.instructions().iter().enumerate() {
                let x = facts[d.b as usize];
                let y = facts[d.c as usize];
                let known = match d.op {
                    Constant => Some(r.constants()[i]),
                    _ if r.control_flow() || r.disabled().constants => None,
                    Copy | Positive | ToNumeric => x,
                    Increment => x.map(|v| v + 1.),
                    Decrement => x.map(|v| v - 1.),
                    Negate => x.map(|v| -v),
                    Plus | Minus | Times | Quotient => x.zip(y).map(|(a, b)| match d.op {
                        Plus => a + b,
                        Minus => a - b,
                        Times => a * b,
                        _ => a / b,
                    }),
                    _ => None,
                }
                .filter(|v| v.is_finite());
                facts[d.a as usize] = known;
                let mut fixed = match d.op {
                    Constant => Some(b.ins().f64const(r.constants()[i])),
                    GetLiteral | LoadCell => {
                        Some(
                            b.ins()
                                .load(F64, MemFlags::trusted(), cells, (8 * i) as i32),
                        )
                    }
                    _ => known.map(|v| b.ins().f64const(v)),
                };
                if hoist {
                    let x = stable[d.b as usize];
                    let y = stable[d.c as usize];
                    if fixed.is_none() {
                        fixed = match (d.op, x, y) {
                            (Negate, Some(x), _) if guarded_hoist => Some(b.ins().fneg(x)),
                            (Copy | Positive | ToNumeric, x, _) => x,
                            (Plus, Some(x), Some(y)) => Some(b.ins().fadd(x, y)),
                            (Minus, Some(x), Some(y)) => Some(b.ins().fsub(x, y)),
                            (Times, Some(x), Some(y)) => Some(b.ins().fmul(x, y)),
                            (Quotient, Some(x), Some(y)) => Some(b.ins().fdiv(x, y)),
                            _ => None,
                        };
                    }
                    stable[d.a as usize] = fixed;
                }
                invariant.push(fixed);
            }
            reduction::emit(&mut b, r, regs, limit, &vars, &invariant, &facts);
            // Carry a pair of independent accumulators across backedges.
            // The induction variable is the only RHS, and neither lane can
            // be read by the comparison or changed by the increment.
            let mut lanes = Vec::new();
            if !r.disabled().simd
                && !r.control_flow()
                && let [acc @ .., inc, cmp, jump] = r.instructions()
                && (acc.len() == 2 || (r.disabled().enabled(33) && acc.len() <= 16))
                && acc.len().is_multiple_of(2)
                && matches!(jump.op, IfTrue | IfFalse)
                && inc.op == Increment
                && inc.a == inc.b
                && acc.iter().enumerate().all(|(j, d)| {
                    matches!(d.op, Plus | Minus | Times | Quotient)
                        && d.op == acc[j ^ 1].op
                        && d.a == d.b
                        && d.c == inc.a
                        && ![inc.a, cmp.a, cmp.b, cmp.c].contains(&d.a)
                        && !acc[..j].iter().any(|x| x.a == d.a)
                })
            {
                for pair in acc.chunks_exact(2) {
                    let (a, d) = (pair[0].a, pair[1].a);
                    let v = b.declare_var(F64X2);
                    let x = b.use_var(vars[a as usize]);
                    let y = b.use_var(vars[d as usize]);
                    let packed = b.ins().splat(F64X2, x);
                    let packed = b.ins().insertlane(packed, y, 1);
                    b.def_var(v, packed);
                    lanes.push((v, a, d));
                }
            }
            let skipped = b.declare_var(I64);
            let zero = b.ins().iconst(I64, 0);
            b.def_var(skipped, zero);

            b.ins().jump(body, &[limit.into()]);
            b.switch_to_block(body);
            let left = b.block_params(body)[0];
            let (branch, words) = r.instructions().split_last()?;
            let (cmp, ops) = if branch.op == Return {
                (branch, words)
            } else {
                words.split_last()?
            };
            // An external branch resumes at the last completed header.
            // Capture SSA values, not addresses into the guest frame.
            let restore = (r.side_exit() && r.disabled().enabled(39)).then(|| b.create_block());
            let snapshot = r.side_exit().then(|| {
                let words: Vec<_> = r
                    .outputs()
                    .iter()
                    .map(|&slot| (slot, b.use_var(vars[slot as usize])))
                    .collect();
                (words, b.use_var(skipped))
            });
            // Give each forward target a block. Cranelift's sealed SSA
            // construction resolves live-in variables at joins and the loop header.
            let blocks: Vec<_> = if r.control_flow() {
                (0..=ops.len()).map(|_| b.create_block()).collect()
            } else {
                Vec::new()
            };
            if r.control_flow() {
                if r.disabled().enabled(68) && r.side_exit() {
                    for (i, op) in ops.iter().enumerate() {
                        if op.op == Jump
                            && (i + 1)
                                .checked_add_signed(op.displacement() as isize)
                                .is_some_and(|dst| dst >= r.instructions().len())
                        {
                            b.set_cold_block(blocks[i]);
                        }
                    }
                }
                if let Some(index) = cold {
                    b.set_cold_block(*blocks.get(index)?)
                }
                b.ins().jump(blocks[0], &[]);
            }
            // Expression keys use current SSA definitions. They are local
            // to one straight-line body and never include memory or calls.
            let mut periodic_address = None;
            let mut expressions = std::collections::HashMap::new();
            // A promoted one-branch trace can consume the immediately preceding
            // comparison directly. Retain its value for cold exits and frame stores.
            let mut trace_test = None;
            let mut paired = false;
            for (i, d) in ops.iter().enumerate() {
                if paired {
                    paired = false;
                    continue;
                }
                // Independent same-op lanes only. No reassociation of a sum,
                // no speculative branch execution, and no FMA contraction.
                if !r.disabled().simd
                    && !r.control_flow()
                    && branch.op != Return
                    && matches!(d.op, Plus | Minus | Times | Quotient)
                    && let Some(e) = ops.get(i + 1)
                    && e.op == d.op
                    && ![e.a, e.b, e.c].contains(&d.a)
                {
                    let mut pack = |x: u8, y: u8| {
                        let l = b.use_var(vars[x as usize]);
                        let h = b.use_var(vars[y as usize]);
                        let v = b.ins().splat(F64X2, l);
                        b.ins().insertlane(v, h, 1)
                    };
                    let (x, y) = if let Some(&(v, _, _)) = lanes.get(i / 2) {
                        let x = b.use_var(v);
                        let y = b.use_var(vars[d.c as usize]);
                        (x, b.ins().splat(F64X2, y))
                    } else {
                        (pack(d.b, e.b), pack(d.c, e.c))
                    };
                    let z = match d.op {
                        Plus => b.ins().fadd(x, y),
                        Minus => b.ins().fsub(x, y),
                        Times => b.ins().fmul(x, y),
                        _ => b.ins().fdiv(x, y),
                    };
                    if let Some(&(v, _, _)) = lanes.get(i / 2) {
                        b.def_var(v, z);
                        paired = true;
                        continue;
                    }
                    let lo = b.ins().extractlane(z, 0);
                    let hi = b.ins().extractlane(z, 1);
                    b.def_var(vars[d.a as usize], lo);
                    b.def_var(vars[e.a as usize], hi);
                    paired = true;
                    continue;
                }
                if r.control_flow() {
                    b.switch_to_block(blocks[i]);
                    if !r.cyclic() {
                        b.seal_block(blocks[i]);
                    }
                }
                let division = r.disabled().enabled(60) && d.op == Quotient;
                let key = if (division || r.disabled().enabled(36))
                    && !r.control_flow()
                    && invariant[i].is_none()
                    && matches!(d.op, Plus | Minus | Times | Quotient)
                {
                    let k = (
                        d.op as u8,
                        b.use_var(vars[d.b as usize]),
                        b.use_var(vars[d.c as usize]),
                    );
                    if let Some(&(value, at)) = expressions.get(&k)
                        && (!division || i - at <= 4)
                        && (!r.disabled().enabled(42)
                            || (i - at <= 6 && matches!(d.op, Times | Quotient)))
                    {
                        b.def_var(vars[d.a as usize], value);
                        continue;
                    }
                    Some(k)
                } else {
                    None
                };
                let value = match d.op {
                    _ if invariant[i].is_some() => invariant[i]?,
                    Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe => {
                        let x = b.use_var(vars[d.b as usize]);
                        let y = b.use_var(vars[d.c as usize]);
                        let flag = b.ins().fcmp(compare(d.op)?, x, y);
                        if r.disabled().enabled(80)
                            && cold == Some(i + 2)
                            && !r.cyclic()
                            && branch.op != Return
                            && ops
                                .iter()
                                .filter(|op| matches!(op.op, Jump | IfTrue | IfFalse))
                                .count()
                                == 1
                        {
                            trace_test = Some((i + 1, d.a, flag));
                        }
                        let bit = b.ins().uextend(I64, flag);
                        b.ins().fcvt_from_sint(F64, bit)
                    }
                    Call if r.linked().is_none() => {
                        let x = b.use_var(vars[d.b as usize]);
                        match d.c {
                            0 => b.ins().fabs(x),
                            1 => b.ins().sqrt(x),
                            2 => b.ins().floor(x),
                            3 => b.ins().ceil(x),
                            4 => b.ins().trunc(x),
                            5 => {
                                let y = b.ins().fdemote(cranelift_codegen::ir::types::F32, x);
                                b.ins().fpromote(F64, y)
                            }
                            6 => {
                                let zero = b.ins().f64const(0.);
                                let keep = b.ins().fcmp(FloatCC::UnorderedOrEqual, x, zero);
                                let one = b.ins().f64const(1.);
                                let sign = b.ins().fcopysign(one, x);
                                b.ins().select(keep, x, sign)
                            }
                            _ => return None,
                        }
                    }
                    Call => {
                        // Only a private immutable child mapping is callable.
                        // Child input and output slots fit in the reserved
                        // 16-word window, no pointer is read from guest data.
                        let region = r.linked()?;
                        if region.control_flow()
                            || region.integer()
                            || region.inputs().iter().any(|x| {
                                !(2..if r.disabled().enabled(46) { 8 } else { 6 }).contains(x)
                            })
                            || region.outputs() != [d.c]
                            || d.c >= 16
                            || region.instructions().last()?.op != Return
                            || region
                                .instructions()
                                .iter()
                                .any(|op| matches!(op.op, LoadCell | Get | GetLiteral | Call))
                        {
                            return None;
                        }
                        if abi::eligible(region) {
                            let signature = b.import_signature(abi::signature(self, region));
                            let args: Vec<_> = region
                                .inputs()
                                .iter()
                                .map(|&i| b.use_var(vars[240 + usize::from(i)]))
                                .collect();
                            let addr = b.ins().iconst(I64, child? as i64);
                            let call = b.ins().call_indirect(signature, addr, &args);
                            b.inst_results(call)[0]
                        } else {
                            let window = b.ins().iadd_imm(regs, 240 * 8);
                            for &slot in region.inputs() {
                                let arg = b.use_var(vars[240 + usize::from(slot)]);
                                b.ins().store(
                                    MemFlags::trusted(),
                                    arg,
                                    window,
                                    8 * i32::from(slot),
                                );
                            }
                            let signature = b.import_signature(b.func.signature.clone());
                            let addr = b.ins().iconst(I64, child? as i64);
                            let one = b.ins().iconst(I64, 1);
                            b.ins()
                                .call_indirect(signature, addr, &[window, cells, one]);
                            b.ins()
                                .load(F64, MemFlags::trusted(), window, 8 * i32::from(d.c))
                        }
                    }
                    Return if branch.op == Return => {
                        // Every exit writes the same ABI result slot and
                        // the exact number of skipped bytecode words.
                        let value = b.use_var(vars[d.a as usize]);
                        let prior = b.use_var(skipped);
                        let count = b.ins().iadd_imm(prior, (ops.len() - i) as i64);
                        let refund = b.ins().fcvt_from_sint(F64, count);
                        b.ins()
                            .store(MemFlags::trusted(), value, regs, 8 * i32::from(branch.a));
                        b.ins().store(MemFlags::trusted(), refund, regs, 255 * 8);
                        let done = b.ins().iconst(I64, 2);
                        b.ins().return_(&[done]);
                        continue;
                    }
                    IfTrue | IfFalse | Jump => {
                        let distance = d.displacement();
                        let at = (i + 1).checked_add_signed(distance as isize)?;
                        if at >= r.instructions().len() && d.op == Jump {
                            if let Some(block) = restore {
                                b.ins().jump(block, &[]);
                            } else {
                                let (words, refund) = snapshot.as_ref()?;
                                for &(slot, v) in words {
                                    b.ins().store(
                                        MemFlags::trusted(),
                                        v,
                                        regs,
                                        8 * i32::from(slot),
                                    );
                                }
                                let refund = b.ins().fcvt_from_sint(F64, *refund);
                                b.ins().store(MemFlags::trusted(), refund, regs, 255 * 8);
                                let n = b.ins().isub(limit, left);
                                let bits = b.ins().ishl_imm(n, 1);
                                let result = b.ins().bor_imm(bits, 1);
                                b.ins().return_(&[result]);
                            }
                            continue;
                        }
                        let target = *blocks.get(at)?;
                        let prior = b.use_var(skipped);
                        let new = b.ins().iadd_imm(prior, i64::from(distance));
                        // The scratch window is private until return. Bound speculative
                        // work even if a guest function never terminates.
                        if distance < 0 {
                            let stop = b.create_block();
                            let go = b.create_block();
                            let over = b.ins().icmp_imm(IntCC::SignedLessThan, new, -65536);
                            b.ins().brif(over, stop, &[], go, &[]);
                            b.switch_to_block(stop);
                            b.seal_block(stop);
                            let failed = b.ins().iconst(I64, 0);
                            b.ins().return_(&[failed]);
                            b.switch_to_block(go);
                            b.seal_block(go);
                        }
                        if d.op == Jump {
                            b.def_var(skipped, new);
                            b.ins().jump(target, &[]);
                        } else {
                            let x = b.use_var(vars[d.a as usize]);
                            let z = b.ins().f64const(0.);
                            let cc = if d.op == IfTrue {
                                FloatCC::OrderedNotEqual
                            } else {
                                FloatCC::UnorderedOrEqual
                            };
                            let flag = if let Some((pos, slot, test)) = trace_test
                                && pos == i
                                && slot == d.a
                            {
                                if d.op == IfTrue {
                                    test
                                } else {
                                    b.ins().bxor_imm(test, 1)
                                }
                            } else {
                                b.ins().fcmp(cc, x, z)
                            };
                            let next = b.ins().select(flag, new, prior);
                            b.def_var(skipped, next);
                            b.ins().brif(flag, target, &[], blocks[i + 1], &[]);
                        }
                        continue;
                    }
                    Rem if r.period() != 0 && d.c < 2 => {
                        let ptr = if let Some(address) = periodic_address {
                            address
                        } else {
                            let offset = b.ins().isub(limit, left);
                            let p = i64::from(r.period());
                            let offset = if p > 0 && p <= 32 {
                                // 0 <= offset < 2^24. Rounding 2^32/p up adds
                                // less than 1/256 to the quotient, below 1/p.
                                // Avoid a trapping hardware divide in the native region.
                                if (p as u64).is_power_of_two() {
                                    b.ins().band_imm(offset, p - 1)
                                } else {
                                    let magic = (1u64 << 32).div_ceil(p as u64);
                                    let wide = b.ins().imul_imm(offset, magic as i64);
                                    let q = b.ins().ushr_imm(wide, 32);
                                    let used = b.ins().imul_imm(q, p);
                                    b.ins().isub(offset, used)
                                }
                            } else {
                                return None;
                            };
                            let offset = b.ins().band_imm(offset, 31);
                            let offset = b.ins().ishl_imm(offset, 3);
                            let ptr = b.ins().iadd(cells, offset);
                            if r.disabled().enabled(64) && !r.control_flow() {
                                periodic_address = Some(ptr);
                            }
                            ptr
                        };
                        b.ins()
                            .load(F64, MemFlags::trusted(), ptr, 128 + 256 * i32::from(d.c))
                    }
                    Get => {
                        let offset = b.ins().isub(limit, left);
                        let offset = b.ins().band_imm(offset, 1023);
                        let offset = b.ins().ishl_imm(offset, 3);
                        let address = b.ins().iadd(cells, offset);
                        b.ins().load(F64, MemFlags::new().with_notrap(), address, 0)
                    }
                    Empty if r.control_flow() => b.ins().f64const(0.),
                    Constant | GetLiteral | LoadCell => invariant[i]?,
                    _ => {
                        let x = b.use_var(vars[d.b as usize]);
                        match d.op {
                            Copy | Positive | ToNumeric => x,
                            Negate => b.ins().fneg(x),
                            BitNot => {
                                let n = int32(&mut b, x);
                                let v = b.ins().bnot(n);
                                b.ins().fcvt_from_sint(F64, v)
                            }
                            Increment | Decrement => {
                                let one = b.ins().f64const(1.);
                                if d.op == Increment {
                                    b.ins().fadd(x, one)
                                } else {
                                    b.ins().fsub(x, one)
                                }
                            }
                            _ => {
                                let y = b.use_var(vars[d.c as usize]);
                                match d.op {
                                    BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight
                                    | LogicalRight => {
                                        let a = int32(&mut b, x);
                                        let c = int32(&mut b, y);
                                        let v = match d.op {
                                            BitAnd => b.ins().band(a, c),
                                            BitOr => b.ins().bor(a, c),
                                            BitXor => b.ins().bxor(a, c),
                                            ShiftLeft => b.ins().ishl(a, c),
                                            ShiftRight => b.ins().sshr(a, c),
                                            _ => b.ins().ushr(a, c),
                                        };
                                        if d.op == LogicalRight {
                                            b.ins().fcvt_from_uint(F64, v)
                                        } else {
                                            b.ins().fcvt_from_sint(F64, v)
                                        }
                                    }
                                    Plus => b.ins().fadd(x, y),
                                    Minus => b.ins().fsub(x, y),
                                    Times => b.ins().fmul(x, y),
                                    Quotient => b.ins().fdiv(x, y),
                                    _ => return None,
                                }
                            }
                        }
                    }
                };
                if let Some(k) = key {
                    expressions.insert(k, (value, i));
                }
                b.def_var(vars[d.a as usize], value);
                if r.control_flow() {
                    b.ins().jump(blocks[i + 1], &[]);
                }
            }
            if r.control_flow() {
                if let Some(block) = restore {
                    b.switch_to_block(block);
                    b.set_cold_block(block);
                    b.seal_block(block);
                    let (words, refund) = snapshot.as_ref()?;
                    for &(slot, v) in words {
                        b.ins()
                            .store(MemFlags::trusted(), v, regs, 8 * i32::from(slot));
                    }
                    let refund = b.ins().fcvt_from_sint(F64, *refund);
                    b.ins().store(MemFlags::trusted(), refund, regs, 255 * 8);
                    let n = b.ins().isub(limit, left);
                    let bits = b.ins().ishl_imm(n, 1);
                    let result = b.ins().bor_imm(bits, 1);
                    b.ins().return_(&[result]);
                }
                let last = *blocks.last()?;
                b.switch_to_block(last);
                if r.cyclic() {
                    for &block in &blocks {
                        b.seal_block(block)
                    }
                } else {
                    b.seal_block(last);
                }
            }
            let result = if branch.op == Return {
                b.seal_block(body);
                if r.control_flow() {
                    let count = b.use_var(skipped);
                    let refund = b.ins().fcvt_from_sint(F64, count);
                    b.ins().store(MemFlags::trusted(), refund, regs, 255 * 8);
                }
                let v = b.use_var(vars[branch.a as usize]);
                b.ins()
                    .store(MemFlags::trusted(), v, regs, 8 * i32::from(branch.a));
                b.ins().iconst(I64, 2)
            } else {
                let x = b.use_var(vars[cmp.b as usize]);
                let y = b.use_var(vars[cmp.c as usize]);
                let cc = compare(cmp.op)?;
                let flag = b.ins().fcmp(cc, x, y);
                let taken = if branch.op == IfTrue {
                    flag
                } else {
                    b.ins().bxor_imm(flag, 1)
                };
                let remaining = b.ins().iadd_imm(left, -1);
                let more = b.ins().icmp_imm(IntCC::NotEqual, remaining, 0);
                let repeat = b.ins().band(taken, more);
                b.ins().brif(repeat, body, &[remaining.into()], exit, &[]);
                b.seal_block(body);
                b.switch_to_block(exit);
                b.seal_block(exit);
                for (v, a, d) in lanes {
                    let pair = b.use_var(v);
                    let lo = b.ins().extractlane(pair, 0);
                    let hi = b.ins().extractlane(pair, 1);
                    b.def_var(vars[a as usize], lo);
                    b.def_var(vars[d as usize], hi);
                }
                for &slot in r.outputs() {
                    let x = b.use_var(vars[slot as usize]);
                    b.ins()
                        .store(MemFlags::trusted(), x, regs, 8 * i32::from(slot));
                }
                if r.control_flow() {
                    let n = b.use_var(skipped);
                    let n = b.ins().fcvt_from_sint(F64, n);
                    b.ins().store(MemFlags::trusted(), n, regs, 255 * 8);
                }
                let n = b.ins().isub(limit, remaining);
                let bits = b.ins().ishl_imm(n, 1);
                let bit = b.ins().uextend(I64, taken);
                b.ins().bor(bits, bit)
            };
            b.ins().return_(&[result]);
        }
        b.finalize();
        if self.dump {
            eprintln!("{}", ctx.func.display())
        }
        // Use the host ISA speed pipeline only for branch-heavy regions.
        let speed = if r.disabled().enabled(56) && (r.control_flow() || r.period() > 0) {
            Self::with_level(false, "speed")
        } else {
            None
        };
        // Only share immutable ISA settings, never executable guest code.
        static FAST: std::sync::OnceLock<Option<OwnedTargetIsa>> = std::sync::OnceLock::new();
        static SMALL: std::sync::OnceLock<Option<OwnedTargetIsa>> = std::sync::OnceLock::new();
        let base = speed.as_ref().map_or(&self.isa, |host| &host.isa);
        let isa = if r.disabled().enabled(62) && speed.is_none() && r.period() > 0 {
            FAST.get_or_init(|| Self::with_level(false, "speed").map(|v| v.isa))
                .as_ref()
                .unwrap_or(base)
        } else if r.disabled().enabled(62)
            && speed.is_none()
            && r.control_flow()
            && r.instructions().len() > 32
            && cold.is_none()
        {
            SMALL
                .get_or_init(|| Self::with_level(false, "speed_and_size").map(|v| v.isa))
                .as_ref()
                .unwrap_or(base)
        } else {
            base
        };
        let code = ctx
            .compile(&**isa, &mut Default::default())
            .map_err(|e| {
                if self.dump {
                    eprintln!("{e:?}")
                }
            })
            .ok()?;
        if self.dump {
            eprintln!(
                "relocs={:?} traps={:?}",
                code.buffer.relocs(),
                code.buffer.traps()
            )
        }
        if self.dump && r.disabled().enabled(37) {
            eprint!("machine=");
            for byte in code.code_buffer() {
                eprint!("{byte:02x}");
            }
            eprintln!();
        }
        if !code.buffer.relocs().is_empty() || !code.buffer.traps().is_empty() {
            return None;
        }
        Some(code.code_buffer().to_vec())
    }
}
impl Compiler for Backend {
    fn repack(&mut self, kernels: &mut [&mut dyn Kernel]) -> usize {
        tier::repack(kernels)
    }
    fn unary_builtin(&self, code: core::num::NonZeroU16) -> Option<u8> {
        use ruvex_intrinsics::Method;
        Some(match Method::resolve(code)? {
            Method::Abs => 0,
            Method::Sqrt => 1,
            Method::Floor => 2,
            Method::Ceil => 3,
            Method::Trunc => 4,
            Method::Fround => 5,
            Method::Sign => 6,
            _ => return None,
        })
    }
    fn compile(&mut self, r: &Region) -> Option<Box<dyn Kernel>> {
        let start = std::time::Instant::now();
        // Cheap leaves start with the compact emitter. Hot sites can
        // still be promoted by the same Cranelift worker and cache budget.
        if !self.dump
            && !r.disabled().hybrid
            && let Some(bytes) = crate::baseline::emit(r)
        {
            let compact = r.disabled().promotion
                || (!r.disabled().compact
                    && (!r.disabled().enabled(32) || !r.writes_capture())
                    && r.instructions().len() <= 6
                    && r.instructions().iter().any(|d| d.op == LoadCell));
            // Sharing is opt-in on the new policy: keep the direct Mapping
            // entry for compact hot leaves unless sharing has been requested.
            if compact && r.disabled().enabled(35) && !r.disabled().enabled(41) {
                if let Some(page) = self.pages.get(&bytes).and_then(|p| p.upgrade()) {
                    return Some(Box::new(Shared(page, start.elapsed().as_nanos() as u64)));
                }
                if self.pages.len() >= 64 {
                    self.pages.retain(|_, v| v.strong_count() != 0);
                }
                if self.pages.len() < 64 {
                    let page = std::rc::Rc::new(Mapping::new(&bytes)?);
                    self.pages.insert(bytes, std::rc::Rc::downgrade(&page));
                    return Some(Box::new(Shared(page, start.elapsed().as_nanos() as u64)));
                }
            }
            if let Some(mut page) = Mapping::new(&bytes) {
                page.ns = start.elapsed().as_nanos() as u64;
                if compact {
                    return Some(Box::new(page));
                }
                return Some(Box::new(tier::Tier::new(page, r, self.worker.clone())));
            }
        }
        let mut result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let child = if let Some(leaf) = r.linked() {
                let code = if abi::eligible(leaf) {
                    abi::lower(self, leaf)?
                } else {
                    self.lower(leaf)?
                };
                // Reserve the child at the end of one unpublished page.
                // Fall back to independent mappings when either body does not fit.
                #[cfg(unix)]
                if r.disabled().enabled(55)
                    && code.len() <= 2048
                    && !code.is_empty()
                    && let Some((ptr, len)) =
                        platform::pair(&code, |entry| self.lower_linked(r, Some(entry), None))
                {
                    return Some(Mapping {
                        owner: None,
                        typed: false,
                        image_len: 2048 + code.len(),
                        ptr,
                        len,
                        child: None,
                        ns: 0,
                        window: false,
                    });
                }
                Some(Box::new(Mapping::new(&code)?))
            } else {
                None
            };
            let mut parent =
                Mapping::new(&self.lower_linked(r, child.as_ref().map(|m| m.ptr), None)?)?;
            parent.child = child;
            Some(parent)
        }))
        .ok()??;
        // The Get region has one masked read and no other cell loads.
        result.typed = r.disabled().enabled(73) && view_sum(r);
        result.window = r.instructions().first()?.op == Get
            && !r
                .instructions()
                .iter()
                .any(|d| matches!(d.op, LoadCell | GetLiteral));
        result.ns = start.elapsed().as_nanos() as u64;
        if self.dump {
            eprintln!("compile_ns={}", start.elapsed().as_nanos())
        }
        // Absolute child addresses are private to this mapping and must
        // never enter the asynchronous byte-code publication path.
        if r.linked().is_some() || r.disabled().promotion {
            return Some(Box::new(result));
        }
        Some(Box::new(tier::Tier::new(result, r, self.worker.clone())))
    }
}

struct Mapping {
    owner: Option<std::rc::Rc<Mapping>>,
    typed: bool,
    image_len: usize,
    child: Option<Box<Mapping>>,
    ptr: *mut libc::c_void,
    len: usize,
    ns: u64,
    window: bool,
}
impl Mapping {
    fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > 65536 {
            return None;
        }
        let (ptr, len) = platform::map(bytes)?;
        Some(Self {
            owner: None,
            typed: false,
            image_len: bytes.len(),
            ptr,
            len,
            ns: 0,
            window: false,
            child: None,
        })
    }
}
impl Kernel for Mapping {
    fn image(&self) -> &[u8] {
        // SAFETY: The immutable RX allocation outlives this borrow. Packed
        // images include padding up to the aligned child and no unused tail.
        unsafe { std::slice::from_raw_parts(self.ptr.cast(), self.image_len) }
    }
    fn compile_ns(&self) -> u64 {
        self.ns
    }
    fn bytes(&self) -> usize {
        self.len + self.child.as_ref().map_or(0, |m| m.len)
    }
    fn run_window(&self, regs: &mut [f64; 256], bytes: &[u8; 512]) -> Option<(u64, bool)> {
        self.run_span(regs, bytes)
    }
    fn typed_windows(&self) -> bool {
        self.typed
    }
    fn run_typed(
        &self,
        regs: &mut [f64; 256],
        bytes: &[u8],
        kind: ViewKind,
    ) -> Option<(u64, bool)> {
        let count = bytes.len() / kind.width();
        if !self.typed
            || !(64..=1024).contains(&count)
            || !bytes.len().is_multiple_of(64 * kind.width())
        {
            return None;
        }
        type Entry = unsafe extern "C" fn(*mut f64, *const u8, u64) -> u64;
        let packed = ((kind as u64) << 32) | count as u64;
        // SAFETY: Only a matching view_sum kernel can set typed. Every tag
        // selects exactly count unaligned reads of kind.width() bytes. The
        // synchronous call holds both borrows until the last read completes.
        let v = unsafe {
            let entry: Entry = std::mem::transmute(self.ptr);
            entry(regs.as_mut_ptr(), bytes.as_ptr(), packed)
        };
        Some((v >> 1, v & 1 != 0))
    }
    fn wide_windows(&self) -> bool {
        self.window
    }
    fn run_span(&self, regs: &mut [f64; 256], bytes: &[u8]) -> Option<(u64, bool)> {
        if !self.window
            || bytes.is_empty()
            || bytes.len() > 8192
            || !bytes.len().is_multiple_of(512)
        {
            return None;
        }
        type Entry = unsafe extern "C" fn(*mut f64, *const u8, u64) -> u64;
        // SAFETY: only validated Get mappings have window set. The emitted
        // loads are unaligned and consume checked groups of 512 bytes. The kernel never
        // writes through the second pointer. Both borrows outlive the call.
        let v = unsafe {
            let f: Entry = std::mem::transmute(self.ptr);
            f(regs.as_mut_ptr(), bytes.as_ptr(), (bytes.len() / 8) as u64)
        };
        Some((v >> 1, v & 1 != 0))
    }
    fn run(&self, regs: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool) {
        type Entry = unsafe extern "C" fn(*mut f64, *const f64, u64) -> u64;
        // SAFETY: only lower() publishes mappings. native C ABI, two pointers
        // and a bounded iteration count. All memory offsets are masked to 0..64 or compile-time
        // u8 slots or region indices <96. The borrow pins both arrays and
        // keeps the RX allocation alive for the entire synchronous call.
        let f: Entry = unsafe { std::mem::transmute(self.ptr) };
        let cap = if self.window { 64 } else { 1 << 24 };
        let v = unsafe { f(regs.as_mut_ptr(), cells.as_ptr(), limit.clamp(1, cap)) };
        (v >> 1, v & 1 != 0)
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        if self.owner.is_some() {
            return;
        }
        // SAFETY: sole owner, exact original base and length, no active calls.
        unsafe {
            platform::release(self.ptr, self.len);
        }
    }
}
