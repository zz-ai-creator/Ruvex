//! No external symbols, calls, unbounded indexing or guest addresses.
//! All machine code is local to this process and owned by a single task.
use cranelift_codegen::{
    Context,
    ir::{
        AbiParam, InstBuilder, MemFlags, Value,
        condcodes::{FloatCC, IntCC},
        types::{F64, I32, I64},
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
pub struct Backend {
    isa: OwnedTargetIsa,
    dump: bool,
}
impl Backend {
    pub fn new(dump: bool) -> Option<Self> {
        let mut flags = settings::builder();
        flags.set("opt_level", "speed").ok()?;
        flags.set("enable_verifier", "true").ok()?;
        let isa = cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(flags))
            .ok()?;
        Some(Self { isa, dump })
    }
    fn lower(&self, r: &Region) -> Option<Mapping> {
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
        let vars: Vec<_> = (0..256).map(|_| b.declare_var(F64)).collect();
        for &slot in r.inputs() {
            let x = b
                .ins()
                .load(F64, MemFlags::trusted(), regs, 8 * i32::from(slot));
            b.def_var(vars[slot as usize], x);
        }
        let skipped = b.declare_var(I64);
        let zero = b.ins().iconst(I64, 0);
        b.def_var(skipped, zero);
        let mut diamond = None;
        b.ins().jump(body, &[limit.into()]);
        b.switch_to_block(body);
        let left = b.block_params(body)[0];
        let (branch, words) = r.instructions().split_last()?;
        let (cmp, ops) = if branch.op == Return {
            (branch, words)
        } else {
            words.split_last()?
        };
        for (i, d) in ops.iter().enumerate() {
            let value = match d.op {
                Less => {
                    let x = b.use_var(vars[d.b as usize]);
                    let y = b.use_var(vars[d.c as usize]);
                    let flag = b.ins().fcmp(FloatCC::LessThan, x, y);
                    let bit = b.ins().uextend(I64, flag);
                    b.ins().fcvt_from_sint(F64, bit)
                }
                IfFalse => {
                    let yes = b.create_block();
                    let no = b.create_block();
                    let join = b.create_block();
                    diamond = Some((no, join));
                    let x = b.use_var(vars[d.a as usize]);
                    let z = b.ins().f64const(0.);
                    let flag = b.ins().fcmp(FloatCC::Equal, x, z);
                    b.ins().brif(flag, no, &[], yes, &[]);
                    b.switch_to_block(yes);
                    b.seal_block(yes);
                    continue;
                }
                Jump => {
                    let (no, join) = diamond?;
                    b.ins().jump(join, &[]);
                    b.switch_to_block(no);
                    b.seal_block(no);
                    let n = b.use_var(skipped);
                    let n = b.ins().iadd_imm(n, 1);
                    b.def_var(skipped, n);
                    continue;
                }
                Get => {
                    let offset = b.ins().isub(limit, left);
                    let offset = b.ins().band_imm(offset, 63);
                    let offset = b.ins().ishl_imm(offset, 3);
                    let address = b.ins().iadd(cells, offset);
                    b.ins().load(F64, MemFlags::trusted(), address, 0)
                }
                Constant => b.ins().f64const(r.constants()[i]),
                GetLiteral | LoadCell => {
                    b.ins()
                        .load(F64, MemFlags::trusted(), cells, (8 * i) as i32)
                }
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
                                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => {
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
            if i == 5
                && let Some((_, join)) = diamond
            {
                b.ins().jump(join, &[]);
                b.switch_to_block(join);
                b.seal_block(join);
            }
        }
        let result = if branch.op == Return {
            b.seal_block(body);
            let v = b.use_var(vars[branch.a as usize]);
            b.ins()
                .store(MemFlags::trusted(), v, regs, 8 * i32::from(branch.a));
            b.ins().iconst(I64, 2)
        } else {
            let x = b.use_var(vars[cmp.b as usize]);
            let y = b.use_var(vars[cmp.c as usize]);
            let cc = match cmp.op {
                Less => FloatCC::LessThan,
                AtMost => FloatCC::LessThanOrEqual,
                Greater => FloatCC::GreaterThan,
                AtLeast => FloatCC::GreaterThanOrEqual,
                Equal | StrictEq => FloatCC::Equal,
                NotEqual | StrictNe => FloatCC::NotEqual,
                _ => return None,
            };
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
            for &slot in r.outputs() {
                let x = b.use_var(vars[slot as usize]);
                b.ins()
                    .store(MemFlags::trusted(), x, regs, 8 * i32::from(slot));
            }
            if diamond.is_some() {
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
        Mapping::new(code.code_buffer())
    }
}
impl Compiler for Backend {
    fn compile(&mut self, r: &Region) -> Option<Box<dyn Kernel>> {
        let start = std::time::Instant::now();
        let mut result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.lower(r))).ok()??;
        result.ns = start.elapsed().as_nanos() as u64;
        if self.dump {
            eprintln!("compile_ns={}", start.elapsed().as_nanos())
        }
        Some(Box::new(result))
    }
}

struct Mapping {
    ptr: *mut libc::c_void,
    len: usize,
    ns: u64,
}
impl Mapping {
    fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > 65536 {
            return None;
        }
        // SAFETY: Linux x86-64 anonymous private pages, 4 KiB granularity.
        // No Rust references alias this fresh allocation. No RWX mapping.
        unsafe {
            let len = bytes.len().next_multiple_of(4096);
            let ptr = libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            if ptr == libc::MAP_FAILED {
                return None;
            }
            let map = Self { ptr, len, ns: 0 };
            if ptr.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            if libc::mprotect(ptr, len, libc::PROT_READ | libc::PROT_EXEC) != 0 {
                return None;
            }
            Some(map)
        }
    }
}
impl Kernel for Mapping {
    fn compile_ns(&self) -> u64 {
        self.ns
    }
    fn bytes(&self) -> usize {
        self.len
    }
    fn run(&self, regs: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool) {
        type Entry = unsafe extern "C" fn(*mut f64, *const f64, u64) -> u64;
        // SAFETY: only lower() publishes mappings. SysV x86-64, two pointers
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
            libc::munmap(self.ptr, self.len);
        }
    }
}
