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
    use Op::*;
    use Value::{Boolean, Number};
    let x = usize::from(ins.b);
    let y = usize::from(ins.c);
    Some(match ins.op {
        Constant => Number(program.constant(ins.bc()).expect("verified constant")),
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
        // Updates are allocation points for integer operands. A requested
        // trace still runs at the original word, even for a number.
        Increment | Decrement if !heap.collection_due() => {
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
        BitNot if !heap.collection_due() => {
            let Number(a) = slots[x] else { return None };
            Number(f64::from(!super::integer::unsigned(a) as i32))
        }
        BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => {
            let (Number(a), Number(b)) = (slots[x], slots[y]) else {
                return None;
            };
            Number(super::integer::bitwise(ins.op, a, b))
        }
        Plus | Minus | Times | Quotient | Rem | StrictEq | StrictNe | Equal | NotEqual | Less
        | AtMost | Greater | AtLeast => {
            let (Number(a), Number(b)) = (slots[x], slots[y]) else {
                return None;
            };
            match ins.op {
                Plus => Number(a + b),
                Minus => Number(a - b),
                Times => Number(a * b),
                Quotient => Number(a / b),
                Rem => Number(a % b),
                StrictEq | Equal => Boolean(a == b),
                StrictNe | NotEqual => Boolean(a != b),
                Less => Boolean(a < b),
                AtMost => Boolean(a <= b),
                Greater => Boolean(a > b),
                AtLeast => Boolean(a >= b),
                _ => unreachable!(),
            }
        }
        _ => return None,
    })
}
