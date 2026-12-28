//! Operations which cannot allocate, suspend, run guest code or fail.
//! The caller has already debited the instruction. A miss enters ordinary
//! operand conversion with the original registers and the same debit.
use super::{Key, Op, Slot, Value};
use ruvex_bytecode::Decoded;

#[inline]
pub(super) fn evaluate(
    ins: Decoded,
    slots: &[Slot],
    program: &crate::Code<'_>,
    heap: &ruvex_heap::Heap,
) -> Option<Slot> {
    evaluate_inner(ins, slots, |id| program.constant(id), Some((program, heap)))
}

/// A bounded speculative register window for one-shot execution. Only pure
/// instructions may retire here. A miss leaves all host and guest state intact.
#[inline]
pub fn try_execute_scalar(
    program: &ruvex_bytecode::Program,
    fuel: u64,
    frame_bytes: usize,
) -> Option<ruvex_value::View<'_>> {
    const WIDTH: usize = 16;
    let count = program.words().len();
    if cfg!(feature = "disable-one-shot") || count > 32 || count as u64 > fuel {
        return None;
    }
    let entry = program.entry();
    let width = usize::from(entry.slots);
    if entry.start != 0
        || entry.cells != 0
        || width > WIDTH
        || width * size_of::<Slot>() > frame_bytes
    {
        return None;
    }
    let mut slots = [Value::Undefined; WIDTH];
    for pc in 0..count {
        let ins = program.at(pc)?;
        let dst = usize::from(ins.a);
        match ins.op {
            Op::Return => {
                return Some(match slots[dst] {
                    Value::Number(n) => Value::Number(n),
                    Value::Boolean(b) => Value::Boolean(b),
                    Value::Null => Value::Null,
                    Value::Undefined => Value::Undefined,
                    _ => return None,
                });
            }
            Op::BeginScript | Op::Guard | Op::EvalScope => continue,
            _ => slots[dst] = evaluate_inner(ins, &slots, |id| program.constant(id), None)?,
        }
    }
    None
}

#[inline(always)]
fn evaluate_inner(
    ins: Decoded,
    slots: &[Slot],
    constant: impl FnOnce(u16) -> Option<f64>,
    state: Option<(&crate::Code<'_>, &ruvex_heap::Heap)>,
) -> Option<Slot> {
    use Op::*;
    use Value::{Boolean, Number};
    let x = usize::from(ins.b);
    let y = usize::from(ins.c);
    // Each numeric operator owns its type check and operation in the same
    // dispatch arm. Non-numbers leave the original operands for conversion.
    macro_rules! binary {
        ($variant:ident, |$a:ident,$b:ident| $expr:expr) => {{
            let (Number($a), Number($b)) = (slots[x], slots[y]) else {
                return None;
            };
            $variant($expr)
        }};
    }
    Some(match ins.op {
        Constant => Number(constant(ins.bc()).expect("verified constant")),
        Text => Value::String(Key::Literal(ins.bc())),
        BigInt => Value::BigInt {
            negative: false,
            words: Key::Literal(ins.bc()),
        },
        Empty => Value::Undefined,
        Null => Value::Null,
        True => Boolean(true),
        False => Boolean(false),
        Copy => slots[x],
        IsNullish => Value::Boolean(matches!(slots[x], Value::Null | Value::Undefined)),
        // Updates are allocation points for integer operands. A requested
        // trace still runs at the original word, even for a number.
        Increment | Decrement if state.is_none_or(|(_, heap)| !heap.collection_due()) => {
            let Number(a) = slots[x] else { return None };
            Number(if ins.op == Increment {
                a + 1.0
            } else {
                a - 1.0
            })
        }
        Negate | Positive | ToNumeric => {
            let Number(a) = slots[x] else { return None };
            Number(if ins.op == Negate { -a } else { a })
        }
        BitNot if state.is_none_or(|(_, heap)| !heap.collection_due()) => {
            let Number(a) = slots[x] else { return None };
            Number(f64::from(!super::integer::unsigned(a) as i32))
        }
        BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => {
            let (Number(a), Number(b)) = (slots[x], slots[y]) else {
                return None;
            };
            Number(super::integer::bitwise(ins.op, a, b))
        }
        Plus => {
            let (Number(a), Number(b)) = (slots[x], slots[y]) else {
                // Both operands have already been converted. Empty text
                // cannot change the other immutable UTF-16 sequence.
                if !cfg!(feature = "disable-empty-concat")
                    && let (Value::String(left), Value::String(right)) = (slots[x], slots[y])
                    && let Some((program, heap)) = state
                    && !heap.collection_due()
                {
                    if super::text::string(left, program, heap).is_empty() {
                        return Some(slots[y]);
                    }
                    if super::text::string(right, program, heap).is_empty() {
                        return Some(slots[x]);
                    }
                }
                return None;
            };
            Number(a + b)
        }
        Minus => binary!(Number, |a, b| a - b),
        Times => binary!(Number, |a, b| a * b),
        Quotient => binary!(Number, |a, b| a / b),
        Rem => binary!(Number, |a, b| super::integer::remainder(a, b)),
        StrictEq | Equal => binary!(Boolean, |a, b| a == b),
        StrictNe | NotEqual => binary!(Boolean, |a, b| a != b),
        Less => binary!(Boolean, |a, b| a < b),
        Greater => binary!(Boolean, |a, b| a > b),
        AtMost => binary!(Boolean, |a, b| a <= b),
        AtLeast => binary!(Boolean, |a, b| a >= b),
        _ => return None,
    })
}

#[inline]
pub(super) fn compare_numbers(op: Op, a: f64, b: f64) -> Option<bool> {
    use Op::*;
    Some(match op {
        StrictEq | Equal => a == b,
        StrictNe | NotEqual => a != b,
        Less => a < b,
        AtMost => a <= b,
        Greater => a > b,
        AtLeast => a >= b,
        _ => return None,
    })
}

#[inline(always)]
pub(super) fn arithmetic(op: Op, x: f64, y: f64) -> f64 {
    use Op::*;
    match op {
        Plus => x + y,
        Minus => x - y,
        Times => x * y,
        Quotient => x / y,
        Rem => super::integer::remainder(x, y),
        _ => unreachable!(),
    }
}

// Only numeric arguments and a validated leading cell read are known.
// Any other input must resume ordinary dispatch.
#[inline(never)]
pub(super) fn pair(
    program: &crate::Code<'_>,
    pc: usize,
    a: f64,
    b: f64,
    index: Option<u32>,
    capture: Option<(Decoded, f64)>,
    fuel: u16,
) -> Option<(f64, u16)> {
    use Op::*;
    let mut known = 0b1100u16;
    let mut values = [0.; 16];
    values[2] = a;
    values[3] = b;
    if let Some(i) = index {
        values[4] = f64::from(i);
        known |= 1 << 4;
    }
    if let Some((load, n)) = capture {
        let dst = usize::from(load.a);
        values[dst] = n;
        known |= 1 << dst;
    }
    for offset in 0..fuel.min(32) {
        let ins = program.at(pc + usize::from(offset))?;
        let dst = usize::from(ins.a);
        let get = |reg: u8| (known & (1 << reg) != 0).then_some(values[usize::from(reg)]);
        let result = match ins.op {
            Return => return Some((get(ins.a)?, offset + 1)),
            LoadCell => {
                let (load, n) = capture?;
                if ins.bc() != load.bc() {
                    return None;
                }
                n
            }
            Constant => program.constant(ins.bc())?,
            Copy | Positive | ToNumeric => get(ins.b)?,
            Negate => -get(ins.b)?,
            Plus | Minus | Times | Quotient | Rem => arithmetic(ins.op, get(ins.b)?, get(ins.c)?),
            BitOr | BitXor | BitAnd | ShiftLeft | ShiftRight | LogicalRight => {
                super::integer::bitwise(ins.op, get(ins.b)?, get(ins.c)?)
            }
            _ => return None,
        };
        values[dst] = result;
        known |= 1 << dst;
    }
    None
}
