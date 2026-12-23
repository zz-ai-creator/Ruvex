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
