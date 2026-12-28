//! One observable conversion per paid step. The reduction never stops
//! early on NaN or infinity because a later conversion may throw.
use super::*;
use ruvex_value::elementary;
use standard::math::{self, Rounding};

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, op: Method) -> Step {
    use Method::*;
    match op {
        Max => return reduce::<true, false>(c),
        Min => return reduce::<false, false>(c),
        Hypot => return reduce::<false, true>(c),
        Pow | Atan2 => {
            let input = if c.cursor == 0 { first } else { c.argument(1)? };
            let Some(n) = c.number_step(input)? else {
                return Ok(None);
            };
            if c.cursor == 0 {
                c.saved = Some(Value::Number(n));
                c.cursor = 1;
                c.phase = 0;
                return Ok(None);
            }
            let Some(Value::Number(left)) = c.saved else {
                return Err(StorageError::Kind.into());
            };
            let result = if op == Pow {
                ruvex_value::exponentiate(left, n)
            } else {
                math::atan2(left, n)
            };
            return Ok(Some(Value::Number(result)));
        }
        Clz32 | Imul => {
            let input = if c.cursor == 0 { first } else { c.argument(1)? };
            let Some(n) = c.uint32_step(input)? else {
                return Ok(None);
            };
            if op == Clz32 {
                return Ok(Some(Value::Number(f64::from(n.leading_zeros()))));
            }
            if c.cursor == 0 {
                c.length = u64::from(n);
                c.phase = 0;
                c.cursor = 1;
                return Ok(None);
            }
            let product = (c.length as u32).wrapping_mul(n) as i32;
            return Ok(Some(Value::Number(f64::from(product))));
        }
        _ => {}
    }
    let Some(x) = c.number_step(first)? else {
        return Ok(None);
    };
    unary(op, x).map(Some).ok_or(UNKNOWN)
}

// Only operations that consume one Number and finish in the current step.
pub(super) fn unary(op: Method, x: f64) -> Option<Slot> {
    use Method::*;
    let n = match op {
        GlobalFinite => return Some(Value::Boolean(x.is_finite())),
        GlobalNaN => return Some(Value::Boolean(x.is_nan())),
        Abs => x.abs(),
        Acos => math::acos(x),
        Acosh => math::acosh(x),
        Asin => math::asin(x),
        Asinh => math::asinh(x),
        Atan => math::atan2(x, 1.0),
        Atanh => elementary::atanh(x),
        Cbrt => elementary::cbrt(x),
        Cos => math::sin_cos(x).1,
        Cosh => elementary::cosh(x),
        Exp => elementary::exponential(x),
        Expm1 => elementary::expm1(x),
        Log => elementary::ln(x),
        Log1p => elementary::log1p(x),
        Log10 => elementary::log10(x),
        Log2 => elementary::log2(x),
        Sin => math::sin_cos(x).0,
        Sinh => elementary::sinh(x),
        Tan => {
            let (s, c) = math::sin_cos(x);
            s / c
        }
        Tanh => elementary::tanh(x),
        Ceil => math::round(x, Rounding::Up),
        Floor => math::round(x, Rounding::Down),
        Round => math::round(x, Rounding::Nearest),
        Trunc => math::round(x, Rounding::TowardZero),
        Fround => f64::from(x as f32),
        F16round => math::f16round(x),
        Sqrt => math::sqrt(x),
        Sign if x == 0.0 || x.is_nan() => x,
        Sign => 1.0_f64.copysign(x),
        _ => return None,
    };
    Some(Value::Number(n))
}

fn reduce<const MAXIMUM: bool, const HYPOT: bool>(c: &mut Invocation<'_>) -> Step {
    let mut acc = match c.saved {
        Some(Value::Number(n)) => n,
        None if HYPOT => 0.0,
        None if MAXIMUM => f64::NEG_INFINITY,
        None => f64::INFINITY,
        _ => return Err(StorageError::Kind.into()),
    };
    if c.cursor < c.count as usize {
        let input = c.argument(c.cursor as u32)?;
        let Some(x) = c.number_step(input)? else {
            return Ok(None);
        };
        let mut sum_bits = c.length;
        let mut add = |x: f64| {
            if HYPOT {
                let (scale, sum) = math::add_square(acc, f64::from_bits(sum_bits), x);
                acc = scale;
                sum_bits = sum.to_bits();
            } else if x.is_nan()
                || (MAXIMUM && x > acc)
                || (!MAXIMUM && x < acc)
                || (x == 0.0 && acc == 0.0 && x.is_sign_positive() == MAXIMUM)
            {
                acc = x;
            }
        };
        add(x);
        c.cursor += 1;
        c.phase = 0;
        if !cfg!(feature = "disable-math-prefix") && c.cursor < c.count as usize {
            c.consume_numbers(add);
        }
        c.length = sum_bits;
        if c.cursor < c.count as usize {
            c.saved = Some(Value::Number(acc));
            return Ok(None);
        }
    }
    if HYPOT && acc.is_finite() && acc != 0.0 {
        acc *= math::sqrt(f64::from_bits(c.length));
    }
    Ok(Some(Value::Number(acc)))
}

/// With the symbol family still absent, an ordinary array can only have
/// its default iterator. Read exclusively own data properties in this path.
/// A hole or accessor switches to protocol dispatch before any user code
/// runs. Replaying the private numeric prefix has no observable effects.
pub(super) fn sum_precise(c: &mut Invocation<'_>, source: Slot) -> Step {
    if c.phase == 0
        && c.heap.symbol_prototype().is_none()
        && let Value::Object(h) = source
        && let Some(len) = c.heap.length(h)?
        && c.array_iterator(h)?
    {
        let state = match c.output {
            Some(state) => state,
            None => {
                let h = c.heap.start_sum()?;
                c.output = Some(h);
                h
            }
        };
        let i = c.heap.active_sum(state)?.len();
        if i >= u64::from(len.value) {
            return Ok(Some(Value::Number(c.heap.active_sum(state)?.result())));
        }
        if let Some(ruvex_heap::Data {
            value: ruvex_heap::Member::Value(value),
            ..
        }) = c.heap.member(h, &standard::decimal(i as usize)?)?
        {
            let Value::Number(n) = value else {
                return Err(TYPE);
            };
            if !c.heap.active_sum(state)?.push(n) {
                return Err(Failure::Thrown(Exception::RangeError));
            }
            return Ok(None);
        }
        c.output = None;
    }
    iterators::consume::sum(c, source)
}
