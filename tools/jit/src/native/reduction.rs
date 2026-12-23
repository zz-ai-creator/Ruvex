//! Exact reductions for a guarded prefix of a counted loop.
use super::*;
use cranelift_frontend::Variable;

fn exact(b: &mut FunctionBuilder<'_>, v: Value) -> (Value, Value) {
    let i = b.ins().fcvt_to_sint_sat(I32, v);
    let f = b.ins().fcvt_from_sint(F64, i);
    let ok = b.ins().fcmp(FloatCC::Equal, v, f);
    (b.ins().sextend(I64, i), ok)
}

// Past the first poll the accumulated value may no longer fit in i32.
// Leave ample room for all additions in the next native slice.
fn integral_sum(b: &mut FunctionBuilder<'_>, v: Value) -> Value {
    let t = b.ins().trunc(v);
    let whole = b.ins().fcmp(FloatCC::Equal, t, v);
    let magnitude = b.ins().fabs(v);
    let max = b.ins().f64const((1u64 << 50) as f64);
    let small = b.ins().fcmp(FloatCC::LessThanOrEqual, magnitude, max);
    b.ins().band(whole, small)
}

// Keep the ordinary loop for fractional values, large totals and aliases.
// Require a positive start and positive step value so -0 never survives
// the first addition. The caller caps the trip count at 2^24.
pub(super) fn emit(
    b: &mut FunctionBuilder<'_>,
    r: &Region,
    regs: Value,
    limit: Value,
    vars: &[Variable],
    invariants: &[Option<Value>],
    facts: &[Option<f64>],
) {
    let [prefix @ .., add, inc, cmp, jump] = r.instructions() else {
        return;
    };
    if r.control_flow()
        || jump.op != IfTrue
        || cmp.op != Less
        || cmp.b != inc.a
        || inc.op != Increment
        || inc.a != inc.b
        || add.op != Plus
        || add.a != add.b
        || [inc.a, cmp.c, cmp.a].contains(&add.a)
        || [cmp.a, cmp.c].contains(&inc.a)
        || cmp.c == cmp.a
    {
        return;
    }
    let pair = matches!(prefix,[a] if a.op==Plus && a.a==a.b && a.c==inc.a && add.c==inc.a
        && ![add.a,inc.a,cmp.c,cmp.a].contains(&a.a));
    let step = if pair {
        if r.disabled().simd || r.disabled().pair_loop {
            return;
        }
        None
    } else {
        if r.disabled().constants
            || r.disabled().fold_loop
            || prefix.is_empty()
            || prefix.iter().enumerate().any(|(i, d)| {
                invariants[i].is_none()
                    || matches!(d.op, GetLiteral | LoadCell)
                    || [add.a, inc.a, cmp.c, cmp.a].contains(&d.a)
            })
            || [inc.a, add.a, cmp.a, cmp.c].contains(&add.c)
        {
            return;
        }
        let Some(k) = facts[add.c as usize] else {
            return;
        };
        if !(1.0..=67108864.0).contains(&k) || k.fract() != 0. {
            return;
        }
        Some(k as i64)
    };
    let x = b.use_var(vars[inc.a as usize]);
    let end = b.use_var(vars[cmp.c as usize]);
    let acc = b.use_var(vars[add.a as usize]);
    let (i, ok) = exact(b, x);
    let (stop, z) = exact(b, end);
    let ok = b.ins().band(ok, z);
    let z = integral_sum(b, acc);
    let ok = b.ins().band(ok, z);
    let positive = b.ins().icmp_imm(IntCC::SignedGreaterThan, i, 0);
    let small = b.ins().icmp_imm(IntCC::SignedLessThan, i, 1 << 26);
    let bounded = b.ins().band(positive, small);
    let mut ok = b.ins().band(ok, bounded);
    let other = if pair {
        let v = b.use_var(vars[prefix[0].a as usize]);
        let z = integral_sum(b, v);
        ok = b.ins().band(ok, z);
        Some(v)
    } else {
        None
    };
    let fast = b.create_block();
    let slow = b.create_block();
    b.ins().brif(ok, fast, &[], slow, &[]);
    b.switch_to_block(fast);
    b.seal_block(fast);
    let dist = b.ins().isub(stop, i);
    let one = b.ins().iconst(I64, 1);
    let count = b.ins().smax(dist, one);
    let n = b.ins().umin(count, limit);
    let next = b.ins().iadd(i, n);
    // n <= 2^24, i < 2^26, so even the doubled series sum fits
    // exactly in binary64. Every partial sum is exact as well.
    let delta = if let Some(k) = step {
        b.ins().imul_imm(n, k)
    } else {
        let ends = b.ins().iadd(i, next);
        let ends = b.ins().iadd_imm(ends, -1);
        let product = b.ins().imul(n, ends);
        b.ins().ushr_imm(product, 1)
    };
    let delta = b.ins().fcvt_from_sint(F64, delta);
    let store = |b: &mut FunctionBuilder<'_>, a: u8, v| {
        b.ins()
            .store(MemFlags::trusted(), v, regs, 8 * i32::from(a));
    };
    if let Some(other) = other {
        let v = b.ins().splat(F64X2, acc);
        let v = b.ins().insertlane(v, other, 1);
        let inc = b.ins().splat(F64X2, delta);
        let sum = b.ins().fadd(v, inc);
        let lo = b.ins().extractlane(sum, 0);
        let hi = b.ins().extractlane(sum, 1);
        store(b, add.a, lo);
        store(b, prefix[0].a, hi);
    } else {
        for (j, d) in prefix.iter().enumerate() {
            store(b, d.a, invariants[j].unwrap());
        }
        let sum = b.ins().fadd(acc, delta);
        store(b, add.a, sum);
    }
    let value = b.ins().fcvt_from_sint(F64, next);
    store(b, inc.a, value);
    let more = b.ins().icmp(IntCC::SignedLessThan, next, stop);
    let bit = b.ins().uextend(I64, more);
    let bits = b.ins().ishl_imm(n, 1);
    let result = b.ins().bor(bits, bit);
    b.ins().return_(&[result]);
    b.switch_to_block(slow);
    b.seal_block(slow);
}

// A guarded induction variable and accumulator stay in integer registers
// until the poll or comparison exit. Reject i32::MAX as a starting point
// because even a false initial condition executes one increment here.
pub(super) fn bits(
    b: &mut FunctionBuilder<'_>,
    r: &Region,
    regs: Value,
    cells: Value,
    limit: Value,
) {
    let [op, inc, bound, cmp, jump] = r.instructions() else {
        return;
    };
    if !r.disabled().enabled(30)
        || r.disabled().integer
        || r.control_flow()
        || !matches!(op.op, BitAnd | BitOr | BitXor)
        || op.a != op.b
        || op.c != inc.a
        || inc.op != Increment
        || inc.a != inc.b
        || inc.a == op.a
        || !(bound.op == Constant || r.disabled().enabled(65) && bound.op == LoadCell)
        || [inc.a, op.a].contains(&bound.a)
        || cmp.op != Less
        || cmp.b != inc.a
        || cmp.c != bound.a
        || cmp.a != bound.a
        || jump.op != IfTrue
        || jump.a != cmp.a
    {
        return;
    }
    // Convert the dynamic captured bound once per entry. Failed
    // round trips go through the ordinary floating-point kernel.
    let (bound, valid) = if bound.op == LoadCell {
        let x = b.ins().load(F64, MemFlags::trusted(), cells, 16);
        let (v, test) = exact(b, x);
        (v, Some(test))
    } else {
        let k = r.constants()[2];
        if f64::from(k as i32) != k {
            return;
        }
        (b.ins().iconst(I64, k as i64), None)
    };
    let a = b
        .ins()
        .load(F64, MemFlags::trusted(), regs, 8 * i32::from(op.a));
    let i = b
        .ins()
        .load(F64, MemFlags::trusted(), regs, 8 * i32::from(inc.a));
    let (a, ok) = exact(b, a);
    let (i, z) = exact(b, i);
    let ok = b.ins().band(ok, z);
    let safe = b
        .ins()
        .icmp_imm(IntCC::SignedLessThan, i, i64::from(i32::MAX));
    let ok = b.ins().band(ok, safe);
    let ok = if let Some(v) = valid {
        b.ins().band(ok, v)
    } else {
        ok
    };
    let hot = b.create_block();
    let slow = b.create_block();
    let exit = b.create_block();
    for _ in 0..3 {
        b.append_block_param(hot, I64);
    }
    // Units are exact signed words. Compute the trip count once, including
    // the mandatory first iteration, instead of testing two limits per step.
    let counted = r.disabled().enabled(40);
    let count = if counted {
        let end = bound;
        let diff = b.ins().isub(end, i);
        let one = b.ins().iconst(I64, 1);
        let trips = b.ins().smax(diff, one);
        b.ins().umin(trips, limit)
    } else {
        limit
    };
    b.ins()
        .brif(ok, hot, &[i.into(), a.into(), count.into()], slow, &[]);
    b.switch_to_block(hot);
    let i = b.block_params(hot)[0];
    let a = b.block_params(hot)[1];
    let left = b.block_params(hot)[2];
    let value = match op.op {
        BitAnd => b.ins().band(a, i),
        BitOr => b.ins().bor(a, i),
        _ => b.ins().bxor(a, i),
    };
    let next = b.ins().iadd_imm(i, 1);
    let left = b.ins().iadd_imm(left, -1);
    let room = b.ins().icmp_imm(IntCC::NotEqual, left, 0);
    let again = if counted {
        room
    } else {
        let more = b.ins().icmp(IntCC::SignedLessThan, next, bound);
        b.ins().band(more, room)
    };
    b.ins().brif(
        again,
        hot,
        &[next.into(), value.into(), left.into()],
        exit,
        &[],
    );
    b.seal_block(hot);
    b.switch_to_block(exit);
    b.seal_block(exit);
    for (slot, v) in [(op.a, value), (inc.a, next)] {
        let f = b.ins().fcvt_from_sint(F64, v);
        b.ins()
            .store(MemFlags::trusted(), f, regs, 8 * i32::from(slot));
    }
    let more = b.ins().icmp(IntCC::SignedLessThan, next, bound);
    let n = b.ins().isub(count, left);
    let n = b.ins().ishl_imm(n, 1);
    let bit = b.ins().uextend(I64, more);
    let result = b.ins().bor(n, bit);
    b.ins().return_(&[result]);
    b.switch_to_block(slow);
    b.seal_block(slow);
}

// The ordinary ABI never sets the upper bits. Narrow view entry passes
// the tag and an independently checked multiple of 64 in the low word.
pub(super) fn views(
    b: &mut FunctionBuilder<'_>,
    r: &Region,
    regs: Value,
    cells: Value,
    packed: Value,
) {
    use ViewKind::{F32, I8, I16, I32, U8, U16, U32};
    let [get, add, inc, cmp, _] = r.instructions() else {
        unreachable!()
    };
    let addr = |x: u8| 8 * i32::from(x);
    let mem = MemFlags::trusted();
    let tag = b.ins().ushr_imm(packed, 32);
    let n = b.ins().band_imm(packed, 2047);
    let done = b.create_block();
    b.append_block_param(done, F64);
    b.append_block_param(done, F64);
    for kind in ViewKind::ALL {
        let next = b.create_block();
        let start = b.create_block();
        let body = b.create_block();
        let yes = b.ins().icmp_imm(IntCC::Equal, tag, kind as i64);
        b.ins().brif(yes, start, &[], next, &[]);
        b.switch_to_block(start);
        b.seal_block(start);
        let acc = b.ins().load(F64, mem, regs, addr(add.a));
        for ty in [I64, I64, F64] {
            b.append_block_param(body, ty);
        }
        b.ins().jump(body, &[cells.into(), n.into(), acc.into()]);
        b.switch_to_block(body);
        let ptr = b.block_params(body)[0];
        let left = b.block_params(body)[1];
        let mut sum = b.block_params(body)[2];
        let ty = match kind {
            I8 | U8 => cranelift_codegen::ir::types::I8,
            I16 | U16 => cranelift_codegen::ir::types::I16,
            I32 | U32 => cranelift_codegen::ir::types::I32,
            F32 => cranelift_codegen::ir::types::F32,
        };
        let mut last = sum;
        for offset in 0..4 {
            let raw = b.ins().load(
                ty,
                MemFlags::new().with_notrap(),
                ptr,
                offset * kind.width() as i32,
            );
            last = match kind {
                F32 => b.ins().fpromote(F64, raw),
                I8 | I16 | I32 => {
                    let x = b.ins().sextend(I64, raw);
                    b.ins().fcvt_from_sint(F64, x)
                }
                _ => {
                    let x = b.ins().uextend(I64, raw);
                    b.ins().fcvt_from_uint(F64, x)
                }
            };
            sum = b.ins().fadd(sum, last);
        }
        let ptr = b.ins().iadd_imm(ptr, 4 * kind.width() as i64);
        let rest = b.ins().iadd_imm(left, -4);
        let more = b.ins().icmp_imm(IntCC::NotEqual, rest, 0);
        b.ins().brif(
            more,
            body,
            &[ptr.into(), rest.into(), sum.into()],
            done,
            &[sum.into(), last.into()],
        );
        b.seal_block(body);
        b.switch_to_block(next);
        b.seal_block(next);
    }
    let tail = b.create_block();
    b.ins().jump(tail, &[]);
    b.switch_to_block(done);
    b.seal_block(done);
    let acc = b.block_params(done)[0];
    let last = b.block_params(done)[1];
    let idx = b.ins().load(F64, mem, regs, addr(inc.a));
    let bound = b.ins().load(F64, mem, regs, addr(cmp.c));
    let step = b.ins().fcvt_from_sint(F64, n);
    let next = b.ins().fadd(idx, step);
    for (a, v) in [(get.a, last), (add.a, acc), (inc.a, next)] {
        b.ins().store(mem, v, regs, addr(a));
    }
    let again = b.ins().fcmp(FloatCC::LessThan, next, bound);
    let bit = b.ins().uextend(I64, again);
    let count = b.ins().ishl_imm(n, 1);
    let result = b.ins().bor(count, bit);
    b.ins().return_(&[result]);
    b.switch_to_block(tail);
    b.seal_block(tail);
}
