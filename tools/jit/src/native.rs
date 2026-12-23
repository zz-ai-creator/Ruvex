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
use ruvex_vm::jit::{Compiler, Kernel, Region};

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
mod platform;
mod tier;
pub struct Backend {
    worker: std::sync::Arc<std::sync::atomic::AtomicBool>,
    isa: OwnedTargetIsa,
    dump: bool,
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
        })
    }
    fn lower(&self, r: &Region) -> Option<Vec<u8>> {
        self.lower_linked(r, None)
    }
    fn lower_linked(&self, r: &Region, child: Option<&Mapping>) -> Option<Vec<u8>> {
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
            let mut invalid = b.ins().iconst(cranelift_codegen::ir::types::I8, 0);
            let (ret, ops) = r.instructions().split_last()?;
            if ret.op != Return {
                return None;
            }
            for (i, d) in ops.iter().enumerate() {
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
                    Plus | Minus | Times => {
                        let x = slots[d.b as usize]?;
                        let y = slots[d.c as usize]?;
                        let (v, overflow) = match d.op {
                            Plus => b.ins().sadd_overflow(x, y),
                            Minus => b.ins().ssub_overflow(x, y),
                            _ => b.ins().smul_overflow(x, y),
                        };
                        invalid = b.ins().bor(invalid, overflow);
                        if d.op == Times {
                            let zero = b.ins().icmp_imm(IntCC::Equal, v, 0);
                            let sign = b.ins().bxor(x, y);
                            let negative = b.ins().icmp_imm(IntCC::SignedLessThan, sign, 0);
                            let negzero = b.ins().band(zero, negative);
                            invalid = b.ins().bor(invalid, negzero);
                        }
                        v
                    }
                    _ => return None,
                };
                slots[d.a as usize] = Some(v);
            }
            let ok = b.create_block();
            let fail = b.create_block();
            b.ins().brif(invalid, fail, &[], ok, &[]);
            b.switch_to_block(fail);
            b.seal_block(fail);
            let no = b.ins().iconst(I64, 0);
            b.ins().return_(&[no]);
            b.switch_to_block(ok);
            b.seal_block(ok);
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
            let invariant: Vec<_> = r
                .instructions()
                .iter()
                .enumerate()
                .map(|(i, d)| match d.op {
                    Constant => Some(b.ins().f64const(r.constants()[i])),
                    GetLiteral | LoadCell => {
                        Some(
                            b.ins()
                                .load(F64, MemFlags::trusted(), cells, (8 * i) as i32),
                        )
                    }
                    _ => None,
                })
                .collect();
            // Carry a pair of independent accumulators across backedges.
            // The induction variable is the only RHS, and neither lane can
            // be read by the comparison or changed by the increment.
            let lanes = if let [a, d, inc, cmp, jump] = r.instructions()
                && matches!(a.op, Plus | Minus | Times | Quotient)
                && a.op == d.op
                && a.a == a.b
                && d.a == d.b
                && a.a != d.a
                && inc.op == Increment
                && inc.a == inc.b
                && a.c == inc.a
                && d.c == inc.a
                && matches!(jump.op, IfTrue | IfFalse)
                && ![inc.a, cmp.a, cmp.b, cmp.c]
                    .iter()
                    .any(|x| *x == a.a || *x == d.a)
            {
                let v = b.declare_var(F64X2);
                let x = b.use_var(vars[a.a as usize]);
                let y = b.use_var(vars[d.a as usize]);
                let pair = b.ins().splat(F64X2, x);
                let pair = b.ins().insertlane(pair, y, 1);
                b.def_var(v, pair);
                Some((v, a.a, d.a))
            } else {
                None
            };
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
            // Give each forward target a block. Cranelift's sealed SSA
            // construction resolves live-in variables at joins and the loop header.
            let blocks: Vec<_> = if r.control_flow() {
                (0..=ops.len()).map(|_| b.create_block()).collect()
            } else {
                Vec::new()
            };
            if r.control_flow() {
                b.ins().jump(blocks[0], &[]);
            }
            let mut paired = false;
            for (i, d) in ops.iter().enumerate() {
                if paired {
                    paired = false;
                    continue;
                }
                // Independent same-op lanes only. No reassociation of a sum,
                // no speculative branch execution, and no FMA contraction.
                if !r.control_flow()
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
                    let (x, y) = if let Some((v, _, _)) = lanes {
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
                    if let Some((v, _, _)) = lanes {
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
                    b.seal_block(blocks[i]);
                }
                let value = match d.op {
                    Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe => {
                        let x = b.use_var(vars[d.b as usize]);
                        let y = b.use_var(vars[d.c as usize]);
                        let flag = b.ins().fcmp(compare(d.op)?, x, y);
                        let bit = b.ins().uextend(I64, flag);
                        b.ins().fcvt_from_sint(F64, bit)
                    }
                    Call => {
                        // Only a private immutable child mapping is callable.
                        // Child input and output slots fit in the reserved
                        // 16-word window, no pointer is read from guest data.
                        let region = r.linked()?;
                        if region.control_flow()
                            || region.integer()
                            || region.inputs() != [2]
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
                        let arg = b.use_var(vars[d.b as usize]);
                        let window = b.ins().iadd_imm(regs, 240 * 8);
                        b.ins().store(MemFlags::trusted(), arg, window, 16);
                        let signature = b.import_signature(b.func.signature.clone());
                        let addr = b.ins().iconst(I64, child?.ptr as i64);
                        let one = b.ins().iconst(I64, 1);
                        b.ins()
                            .call_indirect(signature, addr, &[window, cells, one]);
                        b.ins()
                            .load(F64, MemFlags::trusted(), window, 8 * i32::from(d.c))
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
                        let target = blocks[i + 1 + distance as usize];
                        let prior = b.use_var(skipped);
                        let new = b.ins().iadd_imm(prior, i64::from(distance));
                        if d.op == Jump {
                            b.def_var(skipped, new);
                            b.ins().jump(target, &[]);
                        } else {
                            let x = b.use_var(vars[d.a as usize]);
                            let z = b.ins().f64const(0.);
                            let cc = if d.op == IfTrue {
                                FloatCC::NotEqual
                            } else {
                                FloatCC::Equal
                            };
                            let flag = b.ins().fcmp(cc, x, z);
                            let next = b.ins().select(flag, new, prior);
                            b.def_var(skipped, next);
                            b.ins().brif(flag, target, &[], blocks[i + 1], &[]);
                        }
                        continue;
                    }
                    Get => {
                        let offset = b.ins().isub(limit, left);
                        let offset = b.ins().band_imm(offset, 63);
                        let offset = b.ins().ishl_imm(offset, 3);
                        let address = b.ins().iadd(cells, offset);
                        b.ins().load(F64, MemFlags::new().with_notrap(), address, 0)
                    }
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
                b.def_var(vars[d.a as usize], value);
                if r.control_flow() {
                    b.ins().jump(blocks[i + 1], &[]);
                }
            }
            if r.control_flow() {
                let last = *blocks.last()?;
                b.switch_to_block(last);
                b.seal_block(last);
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
                if let Some((v, a, d)) = lanes {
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
        let code = ctx
            .compile(&*self.isa, &mut Default::default())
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
        if !code.buffer.relocs().is_empty() || !code.buffer.traps().is_empty() {
            return None;
        }
        Some(code.code_buffer().to_vec())
    }
}
impl Compiler for Backend {
    fn compile(&mut self, r: &Region) -> Option<Box<dyn Kernel>> {
        let start = std::time::Instant::now();
        let mut result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let child = if let Some(leaf) = r.linked() {
                Some(Box::new(Mapping::new(&self.lower(leaf)?)?))
            } else {
                None
            };
            let mut parent = Mapping::new(&self.lower_linked(r, child.as_deref())?)?;
            parent.child = child;
            Some(parent)
        }))
        .ok()??;
        // The Get region has one masked read and no other cell loads.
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
        if result.child.is_some() {
            return Some(Box::new(result));
        }
        Some(Box::new(tier::Tier::new(result, r, self.worker.clone())))
    }
}

struct Mapping {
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
            ptr,
            len,
            ns: 0,
            window: false,
            child: None,
        })
    }
}
impl Kernel for Mapping {
    fn compile_ns(&self) -> u64 {
        self.ns
    }
    fn bytes(&self) -> usize {
        self.len + self.child.as_ref().map_or(0, |m| m.len)
    }
    fn run_window(&self, regs: &mut [f64; 256], bytes: &[u8; 512]) -> Option<(u64, bool)> {
        if !self.window {
            return None;
        }
        type Entry = unsafe extern "C" fn(*mut f64, *const u8, u64) -> u64;
        // SAFETY: only validated Get mappings have window set. The emitted
        // load is unaligned, reads 8 bytes at (index & 63)*8, and never
        // writes through the second pointer. Both borrows outlive the call.
        let v = unsafe {
            let f: Entry = std::mem::transmute(self.ptr);
            f(regs.as_mut_ptr(), bytes.as_ptr(), 64)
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
        let v = unsafe { f(regs.as_mut_ptr(), cells.as_ptr(), limit.clamp(1, 1 << 24)) };
        (v >> 1, v & 1 != 0)
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: sole owner, exact original base and length, no active calls.
        unsafe {
            platform::release(self.ptr, self.len);
        }
    }
}
