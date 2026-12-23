//! Register ABI for direct, closed floating-point children. Parent and
//! child derive the signature from the same immutable input list.
use super::*;
use cranelift_codegen::ir::Signature;
pub(super) fn signature(backend: &Backend, r: &Region) -> Signature {
    let mut sig = Signature::new(backend.isa.default_call_conv());
    sig.params
        .extend(r.inputs().iter().map(|_| AbiParam::new(F64)));
    sig.returns.push(AbiParam::new(F64));
    sig
}
pub(super) fn eligible(r: &Region) -> bool {
    r.disabled().enabled(25)
        && !r.control_flow()
        && !r.integer()
        && r.instructions().iter().all(|d| {
            matches!(
                d.op,
                Constant
                    | Copy
                    | Plus
                    | Minus
                    | Times
                    | Quotient
                    | Return
                    | Negate
                    | Increment
                    | Decrement
                    | Positive
                    | ToNumeric
            )
        })
}
pub(super) fn lower(backend: &Backend, r: &Region) -> Option<Vec<u8>> {
    let mut ctx = Context::new();
    ctx.func.signature = signature(backend, r);
    let mut fc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fc);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    b.seal_block(entry);
    let mut vals = [None; 256];
    for (&slot, &arg) in r.inputs().iter().zip(b.block_params(entry)) {
        vals[slot as usize] = Some(arg);
    }
    let (ret, ops) = r.instructions().split_last()?;
    if ret.op != Return {
        return None;
    }
    for (j, d) in ops.iter().enumerate() {
        let x = vals[d.b as usize];
        let y = vals[d.c as usize];
        vals[d.a as usize] = Some(match d.op {
            Constant => b.ins().f64const(r.constants()[j]),
            Copy | Positive | ToNumeric => x?,
            Negate => b.ins().fneg(x?),
            Plus => b.ins().fadd(x?, y?),
            Minus => b.ins().fsub(x?, y?),
            Times => b.ins().fmul(x?, y?),
            Quotient => b.ins().fdiv(x?, y?),
            Increment | Decrement => {
                let delta = b.ins().f64const(if d.op == Increment { 1. } else { -1. });
                b.ins().fadd(x?, delta)
            }
            _ => return None,
        });
    }
    b.ins().return_(&[vals[ret.a as usize]?]);
    b.finalize();
    let code = ctx.compile(&*backend.isa, &mut Default::default()).ok()?;
    if !code.buffer.relocs().is_empty() || !code.buffer.traps().is_empty() {
        return None;
    }
    Some(code.code_buffer().to_vec())
}
