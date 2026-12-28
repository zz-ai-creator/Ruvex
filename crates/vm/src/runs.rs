//! Execute short numeric and indexed register loops. Any operation that
//! needs guest code resumes at its own instruction in ordinary dispatch.
use super::*;
use ruvex_bytecode::Decoded;

pub(super) const REGION_LIMIT: usize = 96;

// Equivalent UTF-16 names must evict one another even when the
// bytecode uses distinct literal IDs. Identity is checked separately.
#[inline]
fn field_bucket(key: &[u16]) -> usize {
    // Group related fields such as x/vx and y/vy by component.
    usize::from(key.last().copied().unwrap_or(0) & 1)
}

fn update_shape(read: Decoded, rhs: Decoded, op: Decoded, store: Decoded) -> bool {
    use Op::*;
    (rhs.op == Constant || (rhs.op == GetLiteral && rhs.b == read.b))
        && !(!matches!(store.op, Set | StrictSet)
            || (store.a, store.b, store.c) != (read.b, read.c, read.a)
            || (op.a, op.b, op.c) != (read.a, read.a, rhs.a)
            || !matches!(op.op, Plus | Minus | Times | Quotient | Rem)
            || read.a == rhs.a
            || [read.a, rhs.a].iter().any(|&r| r == read.b || r == read.c))
}

impl Task<'_> {
    /// Decode a closed numeric or record loop once per dispatch. Registers stay in
    /// the frame so a fuel cut or failed type guard needs no reconstruction.
    #[inline(never)]
    pub(super) fn run_numeric_region(
        &mut self,
        end: usize,
        branch: Decoded,
        budget: &mut u64,
    ) -> bool {
        use Op::*;

        if self.calls.in_callback() || self.strings.collection_due() {
            return false;
        }
        let start = self.pc;
        let mut ops = [branch; REGION_LIMIT];
        // Each instruction needs at most one immediate. Keep the exact
        // number bits or the resolved string index in the same slot.
        let mut immediates = [0u64; REGION_LIMIT];

        let mut fields = false;
        let code = &mut ops[..end - start];
        for (i, word) in code.iter_mut().enumerate() {
            let mut d = self.program.at(start + i).expect("verified loop");
            match d.op {
                Constant => {
                    immediates[i] = self
                        .program
                        .constant(d.bc())
                        .expect("verified number")
                        .to_bits()
                }
                GetLiteral => {
                    fields = true;
                    immediates[i] = u64::from(self.program.literal(start + i, d.c));
                }
                IfTrue | IfFalse | Jump => {
                    let dest = i as i32 + 1 + d.displacement();
                    if !(0..=(end - start) as i32).contains(&dest) {
                        return false;
                    }
                    d.b = dest as u8;
                }
                // A forward branch can skip an early return. Stop before
                // executing it so normal dispatch handles unwinding.
                Return if branch.op == Jump => {}
                Get | Text | Set | StrictSet => fields = true,
                Increment | Decrement | Copy | Negate | Positive | ToNumeric | Plus | Minus
                | Times | Quotient | Rem | BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight
                | LogicalRight | Less | Greater | AtMost | AtLeast | Equal | NotEqual
                | StrictEq | StrictNe | Empty | Null | True | False | IsNullish | Not => {}
                _ => return false,
            }
            *word = d;
        }
        if fields {
            return self.run_fields(code, &mut immediates, budget);
        }
        self.run_scalars(code, &immediates, budget)
    }

    #[inline(never)]
    fn run_scalars(
        &mut self,
        code: &[Decoded],
        immediates: &[u64; REGION_LIMIT],
        budget: &mut u64,
    ) -> bool {
        self.execute_region::<false>(code, immediates, budget)
    }

    #[inline(never)]
    fn run_fields(
        &mut self,
        code: &mut [Decoded],
        immediates: &mut [u64; REGION_LIMIT],
        budget: &mut u64,
    ) -> bool {
        // The resolved ID lives in the immediate, leaving the original
        // literal operand available for the forwarding slot.
        for i in 0..code.len() {
            if code[i].op == Op::GetLiteral {
                let key = self
                    .program
                    .text(immediates[i] as u16)
                    .expect("verified key");
                code[i].c = field_bucket(key) as u8;
                // This region cannot install another layout. Keep the
                // literal ID intact for receivers that miss the guard.
                let id = immediates[i] as u16;
                let slot = usize::from(*self.hints.offset(id));
                if let Some(plan) = self.hints.plans.first()
                    && plan.guard(id, slot).is_some()
                {
                    immediates[i] |= ((slot + 1) as u64) << 16;
                }
            } else if code[i].op == Op::Get
                && i + 3 < code.len()
                && update_shape(code[i], code[i + 1], code[i + 2], code[i + 3])
            {
                immediates[i] = 1;
            }
        }
        self.execute_region::<true>(code, immediates, budget)
    }

    #[inline(always)]
    fn execute_region<const FIELDS: bool>(
        &mut self,
        code: &[Decoded],
        immediates: &[u64; REGION_LIMIT],
        budget: &mut u64,
    ) -> bool {
        use Op::*;
        use Value::{Boolean, Number};
        let start = self.pc;
        let slots = self.frame.slots();
        // Scalar words never produce strings. If no
        // destination holds recyclable text on entry, none can acquire it.
        // Ordinary dispatch only recycles overwritten strings at root.
        if !FIELDS && self.recycle && self.calls.depth() == 0 && code.iter().any(|d| {
            !matches!(d.op, Jump | IfTrue | IfFalse)
                && matches!(slots[usize::from(d.a)], Value::String(key) if key.dynamic().is_some())
        }) {
            return false;
        }
        // No guest code, shape changes or collection inside this loop.
        // Forward only committed stores, never across a yield or a miss.
        let mut writes = [None; 2];
        let mut ip = 0;
        let mut left = *budget;
        while ip < code.len() && left != 0 {
            // Commit a literal before dispatching its consumer. A failed
            // guard resumes at that consumer with the literal still visible.
            let first = code[ip];
            if (first.op == Constant || (FIELDS && first.op == Text))
                && left > 1
                && ip + 1 < code.len()
            {
                let dst = &mut slots[usize::from(first.a)];
                if FIELDS && matches!(*dst, Value::String(key) if key.dynamic().is_some()) {
                    break;
                }
                *dst = if FIELDS && first.op == Text {
                    Value::String(Key::Literal(first.bc()))
                } else {
                    Number(f64::from_bits(immediates[ip]))
                };
                ip += 1;
                left -= 1;
                // The literal is already committed, even if the next word
                // aliases its destination or must resume in generic dispatch.
                if !FIELDS {
                    let consumer = code[ip];
                    if consumer.c == first.a
                        && matches!(
                            consumer.op,
                            BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight
                        )
                        && let Number(x) = slots[usize::from(consumer.b)]
                    {
                        let y = f64::from_bits(immediates[ip - 1]);
                        slots[usize::from(consumer.a)] =
                            Number(super::integer::bitwise(consumer.op, x, y));
                        ip += 1;
                        left -= 1;
                        continue;
                    }
                }
            }
            let d = code[ip];
            if d.op == Return {
                break;
            }
            let a = usize::from(d.a);
            let b = usize::from(d.b);
            let value = if FIELDS
                && matches!(d.op, Text | Copy | Get | GetLiteral | Set | StrictSet)
            {
                match d.op {
                    Text => Value::String(Key::Literal(d.bc())),
                    Copy => slots[b],
                    Get | GetLiteral if matches!(slots[b], Value::String(_)) => {
                        let key = if d.op == GetLiteral {
                            Value::String(Key::Literal(immediates[ip] as u16))
                        } else {
                            slots[usize::from(d.c)]
                        };
                        let Ok(Some(value)) = objects::read_direct(
                            &self.strings,
                            &mut self.hints,
                            &self.program,
                            self.calls.global,
                            slots[b],
                            key,
                        ) else {
                            break;
                        };
                        value
                    }
                    Get | GetLiteral => {
                        let Value::Object(h) = slots[b] else { break };
                        if self.calls.global == Some(h) {
                            break;
                        }
                        if d.op == GetLiteral
                            && immediates[ip] >> 16 != 0
                            && let Some(plan) = self.hints.plans.first()
                            && let Ok(Some(fields)) = self.strings.shared_slots(h, plan.layout())
                        {
                            let begin = ip;
                            // Keys use physical slots, even after deletion.
                            // A missing data descriptor or new receiver
                            // leaves that word for the ordinary region path.
                            while left != 0 && ip < code.len() {
                                let op = code[ip];
                                let dst = usize::from(op.a);
                                let value = match op.op {
                                    GetLiteral
                                        if immediates[ip] >> 16 != 0
                                            && matches!(slots[usize::from(op.b)],Value::Object(r) if r==h) =>
                                    {
                                        let Some(value) =
                                            fields.get((immediates[ip] >> 16) as usize - 1)
                                        else {
                                            break;
                                        };
                                        value
                                    }
                                    Plus | Minus | Times | Quotient | Rem => {
                                        let (Number(x), Number(y)) =
                                            (slots[usize::from(op.b)], slots[usize::from(op.c)])
                                        else {
                                            break;
                                        };
                                        Number(super::scalar::arithmetic(op.op, x, y))
                                    }
                                    _ => break,
                                };
                                if matches!(slots[dst], Value::String(key) if key.dynamic().is_some())
                                {
                                    break;
                                }
                                slots[dst] = value;
                                left -= 1;
                                ip += 1;
                            }
                            if ip != begin {
                                continue;
                            }
                        }
                        let id = if d.op == GetLiteral {
                            immediates[ip] as u16
                        } else {
                            match ruvex_heap::payloads(slots[usize::from(d.c)]) {
                                Value::String(ruvex_heap::PayloadKind::Literal(k)) => k,
                                Number(n) if objects::canonical_index(n) => {
                                    if matches!(slots[a], Value::String(key) if key.dynamic().is_some())
                                    {
                                        break;
                                    }
                                    let Ok(Some(item)) = self.strings.load_index_cursor(
                                        h,
                                        n as u32,
                                        self.hints.index_cursor(),
                                    ) else {
                                        break;
                                    };
                                    slots[a] = item;
                                    ip += 1;
                                    left -= 1;
                                    continue;
                                }
                                _ => break,
                            }
                        };
                        if d.op == Get && immediates[ip] != 0 && left >= 4 {
                            let rhs = code[ip + 1];
                            let src = usize::from(rhs.a);
                            if matches!(slots[a], Value::String(key) if key.dynamic().is_some())
                                || matches!(slots[src], Value::String(key) if key.dynamic().is_some())
                            {
                                break;
                            }
                            let Some(fields) = self.strings.number_fields(h) else {
                                break;
                            };
                            let y = if rhs.op == Constant {
                                f64::from_bits(immediates[ip + 1])
                            } else {
                                let k = immediates[ip + 1] as u16;
                                if let Some((owner, name, value)) = writes[usize::from(rhs.c)]
                                    && owner == h
                                    && name == k
                                {
                                    value
                                } else {
                                    let Some(n) = fields.read(
                                        self.program.text(k).expect("verified key"),
                                        self.hints.at(k),
                                    ) else {
                                        break;
                                    };
                                    n
                                }
                            };
                            let key = self.program.text(id).expect("verified key");
                            let Some(x) = fields.writable(key, self.hints.at(id)) else {
                                break;
                            };
                            *x = super::scalar::arithmetic(code[ip + 2].op, *x, y);
                            writes[field_bucket(key)] = Some((h, id, *x));
                            slots[src] = Number(y);
                            slots[a] = Number(*x);
                            left -= 4;
                            ip += 4;
                            continue;
                        }
                        if d.op == GetLiteral
                            && let Some((owner, name, n)) = writes[usize::from(d.c)]
                            && owner == h
                            && name == id
                        {
                            Number(n)
                        } else {
                            let key = self.program.text(id).expect("verified key");
                            // Region writes can only update existing number
                            // fields on non-arrays. A real array length is
                            // stable until a guard exit, yield or callback.
                            if d.op == GetLiteral
                                && key == ruvex_heap::LENGTH
                                && let Ok(Some(length)) = self.strings.length(h)
                            {
                                let n = f64::from(length.value);
                                writes[usize::from(d.c)] = Some((h, id, n));
                                Number(n)
                            } else {
                                let Ok(Some(value)) = self.strings.load_literal(
                                    h,
                                    key,
                                    self.hints.at(id),
                                    self.calls.global,
                                ) else {
                                    break;
                                };
                                value
                            }
                        }
                    }
                    Set | StrictSet => {
                        let (
                            Value::Object(h),
                            Value::String(ruvex_heap::PayloadKind::Literal(id)),
                            Number(n),
                        ) = (
                            slots[a],
                            ruvex_heap::payloads(slots[b]),
                            slots[usize::from(d.c)],
                        )
                        else {
                            break;
                        };
                        if self.calls.global == Some(h) {
                            break;
                        }
                        let key = self.program.text(id).expect("verified key");
                        let Some(target) = self.strings.writable_number(h, key, self.hints.at(id))
                        else {
                            break;
                        };
                        *target = n;
                        writes[field_bucket(key)] = Some((h, id, n));
                        ip += 1;
                        left -= 1;
                        continue;
                    }
                    _ => unreachable!(),
                }
            } else {
                match d.op {
                    Jump => {
                        ip = b;
                        left -= 1;
                        continue;
                    }
                    IfTrue | IfFalse => {
                        let flag = match slots[a] {
                            Boolean(flag) => flag,
                            Number(n) => n != 0.0 && !n.is_nan(),
                            _ => break,
                        };
                        ip = if flag == (d.op == IfTrue) { b } else { ip + 1 };
                        left -= 1;
                        continue;
                    }
                    Empty => Value::Undefined,
                    Null => Value::Null,
                    True | False => Boolean(d.op == True),
                    IsNullish => Boolean(matches!(slots[b], Value::Null | Value::Undefined)),
                    Not => Boolean(match slots[b] {
                        Boolean(x) => !x,
                        Number(x) => x == 0. || x.is_nan(),
                        Value::Null | Value::Undefined => true,
                        _ => break,
                    }),
                    Copy if matches!(slots[b], Boolean(_) | Value::Null | Value::Undefined) => {
                        slots[b]
                    }
                    StrictEq | StrictNe if !matches!(slots[b], Number(_)) => {
                        let rhs = slots[usize::from(d.c)];
                        let same = match slots[b] {
                            Boolean(x) => matches!(rhs, Boolean(y) if x == y),
                            Value::Null => matches!(rhs, Value::Null),
                            Value::Undefined => matches!(rhs, Value::Undefined),
                            _ => break,
                        };
                        Boolean(same == (d.op == StrictEq))
                    }
                    Constant => Number(f64::from_bits(immediates[ip])),
                    _ => {
                        let Number(x) = slots[b] else { break };
                        match d.op {
                            Increment => Number(x + 1.),
                            Decrement => Number(x - 1.),
                            Negate => Number(-x),
                            Copy | Positive | ToNumeric => Number(x),
                            _ => {
                                let Number(y) = slots[usize::from(d.c)] else {
                                    break;
                                };
                                match d.op {
                                    Plus => Number(x + y),
                                    Minus => Number(x - y),
                                    Times => Number(x * y),
                                    Quotient => Number(x / y),
                                    Rem => Number(super::integer::remainder(x, y)),
                                    Less | Greater | AtMost | AtLeast | Equal | StrictEq
                                    | NotEqual | StrictNe => {
                                        let flag = super::scalar::compare_numbers(d.op, x, y)
                                            .expect("comparison");
                                        // Commit both words only when the branch consumes this
                                        // register. Other incoming edges still see the branch.
                                        if left >= 2
                                            && (!FIELDS
                                                || !matches!(
                                                    slots[a],
                                                    Value::String(key) if key.dynamic().is_some()
                                                ))
                                            && let Some(next) = code.get(ip + 1)
                                            && next.a == d.a
                                            && matches!(next.op, IfTrue | IfFalse)
                                        {
                                            slots[a] = Boolean(flag);
                                            ip = if flag == (next.op == IfTrue) {
                                                usize::from(next.b)
                                            } else {
                                                ip + 2
                                            };
                                            left -= 2;
                                            continue;
                                        }
                                        Boolean(flag)
                                    }
                                    _ => Number(super::integer::bitwise(d.op, x, y)),
                                }
                            }
                        }
                    }
                }
            };
            if FIELDS && matches!(slots[a], Value::String(key) if key.dynamic().is_some()) {
                break;
            }
            slots[a] = value;
            ip += 1;
            left -= 1;
        }
        self.pc = start + ip;
        *budget = left;
        ip == code.len() || left == 0
    }

    /// The first read is already paid. Commit an adjacent read, arithmetic
    /// and store together only when no callback, collection or fuel cut can
    /// occur between them. On a miss no observable state has changed.
    #[inline(never)]
    pub(super) fn numeric_update(&mut self, read: Decoded) -> Option<()> {
        use Op::*;
        let slots = self.frame.slots();
        let Value::String(ruvex_heap::PayloadKind::Literal(key)) =
            ruvex_heap::payloads(slots[usize::from(read.c)])
        else {
            return None;
        };
        let Value::Object(h) = slots[usize::from(read.b)] else {
            return None;
        };
        if self.calls.global == Some(h) || self.calls.in_callback() || self.strings.collection_due()
        {
            return None;
        }
        let rhs = self.program.at(self.pc)?;
        if !matches!(rhs.op, Constant | GetLiteral) {
            return None;
        }
        let op = self.program.at(self.pc + 1)?;
        let store = self.program.at(self.pc + 2)?;
        if !update_shape(read, rhs, op, store) {
            return None;
        }
        let dst = usize::from(read.a);
        let src = usize::from(rhs.a);
        if self.recycle
            && self.calls.depth() == 0
            && (matches!(slots[dst], Value::String(key) if key.dynamic().is_some())
                || matches!(slots[src], Value::String(key) if key.dynamic().is_some()))
        {
            return None;
        }
        let fields = self.strings.number_fields(h)?;
        let b = match rhs.op {
            Constant => self.program.constant(rhs.bc())?,
            GetLiteral => {
                let id = self.program.literal(self.pc, rhs.c);
                fields.read(self.program.text(id)?, self.hints.at(id))?
            }
            _ => return None,
        };
        let a = fields.writable(self.program.text(key)?, self.hints.at(key))?;
        *a = super::scalar::arithmetic(op.op, *a, b);
        slots[src] = Value::Number(b);
        slots[dst] = Value::Number(*a);
        Some(())
    }

    /// Trace a short loop containing direct writes. Only forward guard
    /// edges are followed while decoding. Their fallthrough paths re-enter
    /// dispatch without speculating about calls, setters or conversions.
    #[inline(never)]
    pub(super) fn run_indexed(
        &mut self,
        end: usize,
        branch: Decoded,
        budget: &mut u64,
    ) -> Result<bool, Failure> {
        use Op::*;
        if self.calls.in_callback() || self.strings.collection_due() {
            return Ok(false);
        }
        let start = self.pc;
        let mut trace = [(branch, 0usize, 0.0); 16];
        let mut pc = start;
        let mut len = 0;
        let mut writes = false;
        while pc < end {
            if len == trace.len() {
                return Ok(false);
            }
            let ins = self.program.at(pc).expect("verified loop");
            let mut constant = 0.;
            trace[len].1 = pc;
            pc += 1;
            match ins.op {
                Constant => constant = self.program.constant(ins.bc()).expect("verified literal"),
                Copy | ToNumeric | Positive | Negate | Increment | Decrement | Plus | Minus
                | Times | Less | AtMost | Greater | AtLeast | StrictEq | StrictNe => {}
                Set | StrictSet => writes = true,
                IfTrue | IfFalse if pc == end => {}
                IfTrue | IfFalse if ins.displacement() > 0 => {
                    pc += ins.displacement() as usize;
                    if pc >= end {
                        return Ok(false);
                    }
                }
                _ => return Ok(false),
            }
            trace[len].0 = ins;
            trace[len].2 = constant;
            len += 1;
        }
        if !writes {
            return Ok(false);
        }
        let slots = self.frame.slots();
        // Resolve copies of loop-invariant object receivers once. Keep
        // the copy word for fuel and for exits before the temporary dies.
        let trace = &mut trace[..len];
        let mut written = [0u8; 256];
        for &(op, _, _) in trace.iter() {
            if !matches!(op.op, Set | StrictSet | IfTrue | IfFalse) {
                written[usize::from(op.a)] += 1;
            }
        }
        // Prove numeric inputs and stable receiver registers across the
        // back edge. A boolean result can only feed a branch, not arithmetic.
        let mut values = [0.; 256];
        let mut kind = [0u8; 256];
        let mut inputs = [0u8; 256];
        const NUMBER: u8 = 1;
        const FLAG: u8 = 2;
        const OBJECT: u8 = 3;
        let mut receiver = [0u8; 256];
        for (ins, _, _) in trace.iter_mut() {
            let dst = usize::from(ins.a);
            if ins.op == Copy
                && written[usize::from(ins.b)] == 0
                && matches!(slots[usize::from(ins.b)], Value::Object(_))
            {
                if matches!(slots[dst], Value::String(key) if key.dynamic().is_some()) {
                    return Ok(false);
                }
                // Empty is a private no-op marker in this decoded trace only.
                ins.op = Empty;
                receiver[dst] = ins.b;
                kind[dst] = OBJECT;
                continue;
            }
            let (reads, output) = match ins.op {
                Set | StrictSet => (2, OBJECT),
                IfFalse | IfTrue => (0, FLAG),
                Constant => (0, NUMBER),
                ToNumeric | Positive | Negate | Increment | Decrement | Copy => (1, NUMBER),
                Plus | Minus | Times => (2, NUMBER),
                _ => (2, FLAG),
            };
            for &r in &[ins.b, ins.c][..reads] {
                let n = usize::from(r);
                if kind[n] == 0 {
                    let Value::Number(v) = slots[n] else {
                        return Ok(false);
                    };
                    values[n] = v;
                    inputs[n] = NUMBER;
                    kind[n] = NUMBER;
                }
                if kind[n] != NUMBER {
                    return Ok(false);
                }
            }
            match ins.op {
                Set | StrictSet => {
                    if kind[dst] == OBJECT {
                        ins.a = receiver[dst];
                    } else if kind[dst] != 0 || written[dst] != 0 {
                        return Ok(false);
                    }
                    let Value::Object(h) = slots[usize::from(ins.a)] else {
                        return Ok(false);
                    };
                    if self.calls.global == Some(h) {
                        return Ok(false);
                    }
                }
                IfFalse | IfTrue => {
                    if kind[dst] != FLAG {
                        return Ok(false);
                    }
                }
                _ => {
                    if !matches!(
                        slots[dst],
                        Value::Boolean(_) | Value::Number(_) | Value::Object(_)
                    ) {
                        return Ok(false);
                    }
                    kind[dst] = output;
                }
            }
        }
        for &(op, _, _) in trace.iter() {
            let r = usize::from(op.a);
            if inputs[r] == NUMBER && kind[r] != NUMBER {
                return Ok(false);
            }
        }
        // Compact dispatch only. The original trace remains authoritative for
        // fuel, partial exits and the types of observable destination slots.
        let mut steps = [(branch, 0u8, None); 16];
        let mut count = 0;
        let mut index = 0;
        while index < len {
            let (ins, _, k) = trace[index];
            let dst = usize::from(ins.a);
            let offset = index as u8;
            index += 1;
            if ins.op == Empty {
                continue;
            }
            if ins.op == Constant && inputs[dst] == 0 && written[dst] == 1 {
                values[dst] = k;
                continue;
            }
            // Numeric proof above rules out user conversions and BigInt.
            // A postfix update writes both the old value and the new one.
            // No exit is possible between these two paid words.
            if matches!(ins.op, ToNumeric | Copy | Positive)
                && let Some(&(next, _, _)) = trace.get(index)
                && matches!(next.op, Increment | Decrement)
                && next.b == ins.a
            {
                // The store is the first observable exit. Keep its own
                // offset for setter fallback, collection and failure.
                if let Some(&(store, _, _)) = trace.get(index + 1)
                    && matches!(store.op, Set | StrictSet)
                    && store.b == ins.a
                    && next.a == ins.b
                    && next.a != ins.a
                {
                    steps[count] = (store, offset + 2, Some(next.op == Increment));
                    count += 1;
                    index += 2;
                    continue;
                }
                let mut update = ins;
                update.c = next.a;
                steps[count] = (update, offset, Some(next.op == Increment));
                count += 1;
                index += 1;
                continue;
            }
            let mut guard = None;
            if matches!(
                ins.op,
                Less | AtMost | Greater | AtLeast | StrictEq | StrictNe
            ) && let Some(&(next, _, _)) = trace.get(index)
                && matches!(next.op, IfTrue | IfFalse)
                && next.a == ins.a
            {
                guard = Some(next.op == IfTrue);
                index += 1;
            }
            steps[count] = (ins, offset, guard);
            count += 1;
        }
        let steps = &steps[..count];
        let mut stores = self.strings.indexed_writes();
        let mut completed = false;
        let mut limit = len;
        let mut failure = None;
        'iterations: while *budget >= len as u64 {
            for &(ins, offset, guard) in steps {
                let offset = usize::from(offset);
                let d = usize::from(ins.a);
                let a = values[usize::from(ins.b)];
                let b = values[usize::from(ins.c)];
                match ins.op {
                    Set | StrictSet => {
                        // Read the RHS after the update: it can alias
                        // either the old index or the incremented binding.
                        let (a, b) = if let Some(increase) = guard {
                            let source = usize::from(trace[offset - 1].0.a);
                            let old = values[source];
                            values[usize::from(ins.b)] = old;
                            values[source] = if increase { old + 1. } else { old - 1. };
                            (old, values[usize::from(ins.c)])
                        } else {
                            (a, b)
                        };
                        let Value::Object(h) = slots[d] else {
                            unreachable!()
                        };
                        let index = a as u32;
                        let result = if index != u32::MAX && f64::from(index) == a {
                            stores.store(h, index, b)
                        } else {
                            Ok(false)
                        };
                        let paid = match result {
                            Ok(true) if !stores.collection_due() => continue,
                            Ok(true) => 1,
                            Ok(false) => 0,
                            Err(e) => {
                                failure = Some(e);
                                1
                            }
                        };
                        limit = offset + paid;
                        *budget -= limit as u64;
                        self.pc = trace[offset].1 + paid;
                        break 'iterations;
                    }
                    ToNumeric | Copy | Positive => {
                        values[d] = a;
                        if let Some(increase) = guard {
                            values[usize::from(ins.c)] = if increase { a + 1. } else { a - 1. };
                        }
                    }
                    IfTrue | IfFalse => {
                        if (values[d] != 0.) != (ins.op == IfTrue) {
                            limit = offset + 1;
                            *budget -= limit as u64;
                            self.pc = trace[offset].1 + 1;
                            break 'iterations;
                        }
                    }
                    Less | AtMost | Greater | AtLeast | StrictEq | StrictNe => {
                        let flag = match ins.op {
                            Less => a < b,
                            AtMost => a <= b,
                            Greater => a > b,
                            AtLeast => a >= b,
                            StrictEq => a == b,
                            StrictNe => a != b,
                            _ => unreachable!(),
                        };
                        values[d] = f64::from(flag);
                        if guard.is_some_and(|expected| flag != expected) {
                            limit = offset + 2;
                            *budget -= limit as u64;
                            self.pc = trace[offset + 1].1 + 1;
                            break 'iterations;
                        }
                    }
                    _ => {
                        values[d] = match ins.op {
                            Constant => trace[offset].2,
                            Negate => -a,
                            Increment => a + 1.,
                            Decrement => a - 1.,
                            Plus => a + b,
                            Minus => a - b,
                            Times => a * b,
                            _ => unreachable!(),
                        }
                    }
                }
            }
            completed = true;
            *budget -= len as u64;
        }
        // Replay only destination types. A partial iteration may have
        // overwritten a comparison register with a number or vice versa.
        for &(op, _, _) in trace
            .iter()
            .take(if completed && limit < len { len } else { 0 })
            .chain(&trace[..limit])
        {
            let d = usize::from(op.a);
            slots[d] = match op.op {
                Set | StrictSet | IfTrue | IfFalse => continue,
                Empty => slots[usize::from(op.b)],
                Less | AtMost | Greater | AtLeast | StrictEq | StrictNe => {
                    Value::Boolean(values[d] != 0.)
                }
                _ => Value::Number(values[d]),
            };
        }
        if let Some(e) = failure {
            return Err(e.into());
        }
        Ok(self.pc == start || completed)
    }
    #[inline(never)]
    pub(super) fn run_block(&mut self, end: usize, branch: Decoded, budget: &mut u64) -> bool {
        use Op::*;
        let start = self.pc;
        let width = end - start;
        if !(3..=12).contains(&width) || self.strings.collection_due() || self.calls.in_callback() {
            return false;
        }
        let test = self.program.at(end - 2).expect("verified comparison");
        if test.a != branch.a
            || !matches!(
                test.op,
                Less | Greater | AtMost | AtLeast | StrictEq | StrictNe | Equal | NotEqual
            )
        {
            return false;
        }
        let slots = self.frame.slots();
        let mut decoded = [(branch, 0.); 10];
        let body = &mut decoded[..width - 2];
        let mut numbers = [0.; 256];
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Source {
            Unseen,
            Register,
            Invariant,
        }
        let mut source = [Source::Unseen; 256];
        for i in 0..=body.len() {
            let ins = self.program.at(start + i).expect("verified instruction");
            let mut literal = 0.;
            let reads = match ins.op {
                Constant => {
                    literal = self.program.constant(ins.bc()).expect("verified number");
                    0
                }
                Copy | Increment | Decrement | Negate | Positive | ToNumeric => 1,
                Plus | Minus | Times | Quotient | Rem => 2,
                _ if i == body.len() => 2,
                _ => return false,
            };
            for &reg in &[ins.b, ins.c][..reads] {
                let r = usize::from(reg);
                if source[r] == Source::Unseen {
                    let Value::Number(n) = slots[r] else {
                        return false;
                    };
                    numbers[r] = n;
                    source[r] = Source::Register;
                }
            }
            if i < body.len() {
                let dst = usize::from(ins.a);
                if !matches!(slots[dst], Value::Number(_) | Value::Boolean(_)) {
                    return false;
                }
                source[dst] = if ins.op == Constant && source[dst] == Source::Unseen {
                    Source::Invariant
                } else {
                    Source::Register
                };
                body[i] = (ins, literal);
            }
        }
        // Iterations retire in full. A unique constant definition with
        // no earlier read can be installed once, even when the final
        // comparison overwrites its slot at the end of every iteration.
        // Keep the original width for fuel and the full body for writeback.
        let mut active = 0;
        let mut spare = source
            .iter()
            .enumerate()
            .filter(|(_, state)| **state == Source::Unseen);
        for i in 0..body.len() {
            let (ins, literal) = body[i];
            if source[usize::from(ins.a)] == Source::Invariant {
                numbers[usize::from(ins.a)] = literal;
                continue;
            }
            // A temporary overwritten by its immediate consumer can use
            // a free numeric lane for the literal. Rewrite both inputs
            // when aliased. No guest register or bytecode is modified.
            if ins.op == Constant
                && let Some((next, _)) = body.get_mut(i + 1)
                && next.op != Constant
                && next.a == ins.a
                && let Some((lane, _)) = spare.next()
            {
                numbers[lane] = literal;
                if next.b == ins.a {
                    next.b = lane as u8;
                }
                if next.c == ins.a {
                    next.c = lane as u8;
                }
                continue;
            }
            body.swap(active, i);
            active += 1;
        }
        let flag = loop {
            for &(op, literal) in &body[..active] {
                let x = numbers[usize::from(op.b)];
                let y = numbers[usize::from(op.c)];
                numbers[usize::from(op.a)] = match op.op {
                    Constant => literal,
                    Copy | Positive | ToNumeric => x,
                    Increment => x + 1.,
                    Decrement => x - 1.,
                    Negate => -x,
                    Plus => x + y,
                    Minus => x - y,
                    Times => x * y,
                    Quotient => x / y,
                    Rem => super::integer::remainder(x, y),
                    _ => unreachable!(),
                };
            }
            let x = numbers[usize::from(test.b)];
            let y = numbers[usize::from(test.c)];
            let flag = match test.op {
                Less => x < y,
                Greater => x > y,
                AtMost => x <= y,
                AtLeast => x >= y,
                Equal | StrictEq => x == y,
                NotEqual | StrictNe => x != y,
                _ => unreachable!(),
            };
            *budget -= width as u64;
            if flag != (branch.op == IfTrue) {
                self.pc = end;
                break flag;
            }
            if *budget < width as u64 {
                break flag;
            }
        };
        for &(ins, _) in body.iter() {
            let i = usize::from(ins.a);
            slots[i] = Value::Number(numbers[i]);
        }
        slots[usize::from(test.a)] = Value::Boolean(flag);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Op::*;
    use alloc::vec;

    #[test]
    fn numeric_property_updates_observe_every_instruction_boundary() {
        for (op, result) in [
            (Plus, 22.),
            (Minus, 18.),
            (Times, 40.),
            (Quotient, 10.),
            (Rem, 0.),
        ] {
            for (rhs, value) in [(Constant.indexed(3, 1), 2.), (GetLiteral.abc(3, 0, 0), 20.)] {
                let expected = if value == 2. {
                    result
                } else {
                    match op {
                        Plus => 40.,
                        Times => 400.,
                        Quotient => 1.,
                        _ => 0.,
                    }
                };
                let p = Program::verify_literals(
                    4,
                    vec![
                        NewObject.abc(0, 0, 0),
                        Text.indexed(1, 0),
                        Constant.indexed(2, 0),
                        Define.abc(0, 1, 2),
                        Get.abc(2, 0, 1),
                        rhs,
                        op.abc(2, 2, 3),
                        StrictSet.abc(0, 1, 2),
                        Return.abc(2, 0, 0),
                    ],
                    vec![20., 2.],
                    vec![vec![120]],
                )
                .unwrap();
                for cut in 4..=8 {
                    let mut t = Task::start(&p, 4096).unwrap();
                    let mut fuel = cut;
                    assert_eq!(t.resume(&mut fuel), Progress::Paused);
                    assert_eq!(fuel, 0);
                    assert_eq!(t.position(), cut as usize);
                    let Value::Object(h) = t.frame.slots()[0] else {
                        panic!()
                    };
                    assert_eq!(
                        t.strings.direct_value(h, &[120]).unwrap(),
                        Some(Value::Number(if cut == 8 { expected } else { 20. }))
                    );
                    if cut >= 6 {
                        assert_eq!(t.frame.slots()[3], Value::Number(value));
                    }
                    let mut rest = 9 - cut;
                    assert_eq!(t.resume(&mut rest), Progress::Done(Value::Number(expected)));
                    assert_eq!(rest, 0);
                }
            }
        }
    }

    #[test]
    fn top_tested_regions_preserve_early_return_and_every_cut() {
        use Op::*;
        let p = Program::verify(
            4,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                Constant.indexed(2, 2),
                Less.abc(3, 0, 1),
                IfFalse.branch(3, 5).unwrap(),
                StrictEq.abc(3, 0, 2),
                IfFalse.branch(3, 1).unwrap(),
                Return.abc(0, 0, 0),
                Increment.abc(0, 0, 0),
                Jump.branch(0, -7).unwrap(),
                Return.abc(1, 0, 0),
            ],
            vec![0., 60., 42.],
        )
        .unwrap();
        let mut slow = Task::start(&p, 4096).unwrap();
        for cut in 1..=260 {
            let mut fast = Task::start(&p, 4096).unwrap();
            let mut fuel = cut;
            let result = slow.resume(&mut 1);
            assert_eq!(fast.resume(&mut fuel), result);
            assert_eq!(fuel, 0);
            if result != Progress::Paused {
                assert_eq!(result, Progress::Done(Value::Number(42.)));
                assert_eq!(cut, 260);
                return;
            }
            assert_eq!(fast.position(), slow.position());
            assert_eq!(fast.frame.slots(), slow.frame.slots());
        }
        panic!("missing early return");
    }

    #[test]
    fn adjacent_branch_uses_its_own_condition_at_every_cut() {
        // The first scalar is truthy, the final comparison is false.
        for (condition, expected, steps) in [(0, 42., 6), (2, 1., 5)] {
            let p = Program::verify(
                3,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 1),
                    Less.abc(2, 0, 1),
                    IfFalse.branch(condition, 1).unwrap(),
                    Copy.abc(1, 0, 0),
                    Return.abc(1, 0, 0),
                ],
                vec![42., 1.],
            )
            .unwrap();
            let mut single = Task::start(&p, 4096).unwrap();
            for cut in 0..steps {
                let mut batch = Task::start(&p, 4096).unwrap();
                let mut fuel = cut;
                assert_eq!(batch.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(batch.position(), single.position());
                assert_eq!(batch.frame.slots(), single.frame.slots());
                let mut remaining = steps - cut;
                assert_eq!(
                    batch.resume(&mut remaining),
                    Progress::Done(Value::Number(expected))
                );
                assert_eq!(remaining, 0);
                single.resume(&mut 1);
            }
        }
    }

    #[test]
    fn scalar_region_protects_recyclable_root_strings() {
        let p = Program::verify_literals(
            1,
            vec![Constant.indexed(0, 0), Return.abc(0, 0, 0)],
            vec![42.],
            vec![],
        )
        .unwrap();
        for reuse in [true, false] {
            let mut task = Task::start(&p, 4096).unwrap();
            task.set_text_reuse(reuse);
            let old = Value::String(Key::Dynamic(task.strings.insert(vec![65]).unwrap()));
            task.frame.slots()[0] = old;
            let mut fuel = 1;
            assert_eq!(
                task.run_numeric_region(1, p.at(0).unwrap(), &mut fuel),
                !reuse
            );
            assert_eq!(fuel, u64::from(reuse));
            assert_eq!(
                task.frame.slots()[0],
                if reuse { old } else { Value::Number(42.) }
            );
            assert_eq!(task.resume(&mut 2), Progress::Done(Value::Number(42.)));
        }
    }

    #[test]
    fn bitwise_literals_respect_branch_entries() {
        for op in [BitAnd, BitOr, BitXor, ShiftLeft, ShiftRight, LogicalRight] {
            for skip in [true, false] {
                let mut code = vec![Constant.indexed(0, 0), Constant.indexed(1, 1)];
                if skip {
                    code.push(Jump.branch(0, 1).unwrap());
                }
                code.extend([Constant.indexed(1, 2), op.abc(1, 0, 1), Return.abc(1, 0, 0)]);
                let end = code.len() - 1;
                let p = Program::verify_literals(2, code, vec![-13., 1., 4294967299.5], vec![])
                    .unwrap();
                let mut slow = Task::start(&p, 4096).unwrap();
                for cut in 1..=4 {
                    assert_eq!(slow.resume(&mut 1), Progress::Paused);
                    let mut fast = Task::start(&p, 4096).unwrap();
                    let mut fuel = cut;
                    assert!(fast.run_numeric_region(end, p.at(end - 1).unwrap(), &mut fuel));
                    assert_eq!(fuel, 0);
                    assert_eq!(fast.position(), slow.position());
                    assert_eq!(fast.frame.slots(), slow.frame.slots());
                }
            }
        }
    }

    #[test]
    fn numeric_postfix_preserves_each_cut_and_negative_zero() {
        let p = Program::verify(
            4,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                ToNumeric.abc(3, 0, 0),
                Increment.abc(0, 3, 0),
                Less.abc(2, 0, 1),
                IfTrue.branch(2, -4).unwrap(),
                Return.abc(3, 0, 0),
            ],
            vec![-0., 64.],
        )
        .unwrap();
        let mut slow = Task::start(&p, 4096).unwrap();
        for cut in 1..=258 {
            assert_eq!(slow.resume(&mut 1), Progress::Paused);
            for region in [true, false] {
                let mut fast = Task::start(&p, 4096).unwrap();
                let mut fuel = cut;
                if region {
                    assert!(fast.run_numeric_region(6, p.at(5).unwrap(), &mut fuel));
                } else {
                    assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                }
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                assert_eq!(fast.frame.slots(), slow.frame.slots());
                if (3..7).contains(&cut) {
                    let Value::Number(old) = fast.frame.slots()[3] else {
                        panic!()
                    };
                    assert_eq!(old.to_bits(), (-0.0f64).to_bits());
                }
            }
        }
    }

    #[test]
    fn numeric_tests_match_single_steps_at_every_fuel_cut() {
        for (test, compare) in [(IfTrue, Less), (IfFalse, AtLeast)] {
            let p = Program::verify_literals(
                4,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 1),
                    Increment.abc(3, 0, 0),
                    Copy.abc(0, 3, 0),
                    compare.abc(2, 0, 1),
                    test.branch(2, -4).unwrap(),
                    Return.abc(0, 0, 0),
                ],
                vec![0., 10.],
                vec![],
            )
            .unwrap();
            let mut slow = Task::start(&p, 4096).unwrap();
            for cut in 1..=42 {
                assert_eq!(slow.resume(&mut 1), Progress::Paused);
                let mut fast = Task::start(&p, 4096).unwrap();
                let mut fuel = cut;
                assert!(fast.run_numeric_region(6, p.at(5).unwrap(), &mut fuel));
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                assert_eq!(fast.frame.slots(), slow.frame.slots());
                assert_eq!(
                    fast.resume(&mut (43 - cut)),
                    Progress::Done(Value::Number(10.))
                );
            }
        }
    }

    #[test]
    fn committed_fields_follow_aliases_duplicate_names_and_receiver_changes() {
        for store in [Set, StrictSet] {
            let p = Program::verify_literals(
                8,
                vec![
                    NewObject.abc(0, 0, 0),
                    NewObject.abc(1, 0, 0),
                    Text.indexed(2, 0),
                    Constant.indexed(3, 0),
                    Define.abc(0, 2, 3),
                    Define.abc(1, 2, 3),
                    Copy.abc(4, 0, 0),
                    Constant.indexed(3, 1),
                    store.abc(0, 2, 3),
                    GetLiteral.abc(5, 4, 0),
                    GetLiteral.abc(6, 1, 0),
                    Text.indexed(2, 1),
                    Constant.indexed(3, 2),
                    store.abc(4, 2, 3),
                    GetLiteral.abc(7, 0, 0),
                    // Duplicate keys must invalidate the earlier negative zero.
                    Get.abc(7, 0, 2),
                    GetLiteral.abc(3, 0, 0),
                    Plus.abc(7, 7, 3),
                    store.abc(0, 2, 7),
                    // Same key on a different receiver must miss.
                    Get.abc(7, 1, 2),
                    GetLiteral.abc(3, 1, 1),
                    Plus.abc(7, 7, 3),
                    store.abc(1, 2, 7),
                    Return.abc(7, 0, 0),
                ],
                vec![1., -0., 42.],
                vec![vec![97], vec![97]],
            )
            .unwrap();
            for cut in 1..=17 {
                let mut t = Task::start(&p, 8192).unwrap();
                assert_eq!(t.resume(&mut 6), Progress::Paused);
                let mut fuel = cut;
                assert!(t.run_numeric_region(23, p.at(22).unwrap(), &mut fuel));
                assert_eq!(fuel, 0);
                assert_eq!(t.pc, 6 + cut as usize);
                if cut >= 4 {
                    let Value::Number(n) = t.frame.slots()[5] else {
                        panic!()
                    };
                    assert_eq!(n.to_bits(), (-0.0f64).to_bits());
                }
                if cut >= 5 {
                    assert_eq!(t.frame.slots()[6], Value::Number(1.));
                }
                if cut == 9 {
                    assert_eq!(t.frame.slots()[7], Value::Number(42.));
                }
                if cut == 13 {
                    assert_eq!(t.frame.slots()[7], Value::Number(84.));
                }
                assert_eq!(t.resume(&mut (18 - cut)), Progress::Done(Value::Number(2.)));
            }
        }
    }

    #[test]
    fn shared_layout_region_matches_single_steps_at_every_cut() {
        let mut words = vec![Constant.indexed(3, 0), NewObject.abc(0, 0, 0)];
        let mut names = vec![];
        for k in 0..4u8 {
            names.push(vec![97 + u16::from(k)]);
            words.extend([
                Text.indexed(1, u16::from(k)),
                Copy.abc(2, 3, 0),
                Define.abc(0, 1, 2),
            ]);
        }
        words.extend([
            Constant.indexed(4, 1),
            Constant.indexed(5, 1),
            Constant.indexed(6, 2),
            GetLiteral.abc(1, 0, 0),
            GetLiteral.abc(2, 0, 3),
            Plus.abc(1, 1, 2),
            Plus.abc(4, 4, 1),
            Increment.abc(5, 5, 0),
            Less.abc(7, 5, 6),
            IfTrue.branch(7, -7).unwrap(),
            Return.abc(4, 0, 0),
        ]);
        let p = Program::verify_literals(8, words, vec![1., 0., 32.], names).unwrap();
        let mut slow = Task::start(&p, 65536).unwrap();
        let total = 17 + 7 * 32 + 1;
        for cut in 1..total {
            let mut fast = Task::start(&p, 65536).unwrap();
            let mut fuel = cut;
            assert_eq!(slow.resume(&mut 1), Progress::Paused);
            assert_eq!(fast.resume(&mut fuel), Progress::Paused);
            assert_eq!(fuel, 0);
            assert_eq!(fast.position(), slow.position());
            assert_eq!(&fast.frame.slots()[1..], &slow.frame.slots()[1..]);
            let mut rest = total - cut;
            assert_eq!(fast.resume(&mut rest), Progress::Done(Value::Number(64.)));
            assert_eq!(rest, 0);
        }
    }

    #[test]
    fn record_region_preserves_stores_and_fuel_at_every_cut() {
        for store in [Set, StrictSet] {
            let p = Program::verify_literals(
                6,
                vec![
                    NewObject.abc(0, 0, 0),
                    Text.indexed(1, 0),
                    Constant.indexed(2, 0),
                    Define.abc(0, 1, 2),
                    Constant.indexed(3, 1),
                    Copy.abc(4, 0, 0),
                    Text.indexed(1, 0),
                    GetLiteral.abc(2, 4, 0),
                    Increment.abc(2, 2, 0),
                    store.abc(4, 1, 2),
                    Get.abc(2, 0, 1),
                    Less.abc(5, 2, 3),
                    IfTrue.branch(5, -8).unwrap(),
                    Return.abc(2, 0, 0),
                ],
                vec![0., 32.],
                vec![vec![120]],
            )
            .unwrap();
            let mut slow = Task::start(&p, 4096).unwrap();
            for cut in 1..=261 {
                let mut fast = Task::start(&p, 4096).unwrap();
                let mut fuel = cut;
                assert_eq!(slow.resume(&mut 1), Progress::Paused);
                assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                let field = |task: &mut Task<'_>| {
                    let Value::Object(h) = task.frame.slots()[0] else {
                        panic!()
                    };
                    task.strings.direct_value(h, &[120]).unwrap()
                };
                assert_eq!(field(&mut fast), field(&mut slow));
                for (a, b) in fast.frame.slots().iter().zip(slow.frame.slots().iter()) {
                    if !matches!((a, b), (Value::Object(_), Value::Object(_))) {
                        assert_eq!(a, b);
                    }
                }
                let mut rest = 262 - cut;
                assert_eq!(fast.resume(&mut rest), Progress::Done(Value::Number(32.)));
                assert_eq!(rest, 0);
            }
        }
    }

    #[test]
    fn number_conditions_in_regions_keep_both_zero_signs_and_nan_falsy() {
        for n in [
            0.,
            -0.,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.,
            f64::from_bits(1),
        ] {
            for op in [IfTrue, IfFalse] {
                let p = Program::verify(
                    5,
                    vec![
                        Constant.indexed(0, 0),
                        Constant.indexed(1, 1),
                        Constant.indexed(2, 2),
                        Constant.indexed(3, 1),
                        op.branch(0, 1).unwrap(),
                        Increment.abc(3, 3, 0),
                        Increment.abc(1, 1, 0),
                        Less.abc(4, 1, 2),
                        IfTrue.branch(4, -5).unwrap(),
                        Return.abc(3, 0, 0),
                    ],
                    vec![n, 0., 64.],
                )
                .unwrap();
                let mut slow = Task::start(&p, 65536).unwrap();
                let mut fast = Task::start(&p, 65536).unwrap();
                let mut fuel = 500;
                let mut steps = 0;
                while slow.resume(&mut 1) == Progress::Paused {
                    steps += 1;
                }
                let expected = if (op == IfTrue) == (n != 0. && !n.is_nan()) {
                    0.
                } else {
                    64.
                };
                assert_eq!(
                    fast.resume(&mut fuel),
                    Progress::Done(Value::Number(expected))
                );
                assert_eq!(500 - fuel, steps + 1);
            }
        }
    }

    #[test]
    fn literal_bitwise_aliases_match_at_every_fuel_boundary() {
        for op in [BitAnd, BitOr, BitXor, ShiftLeft, ShiftRight, LogicalRight] {
            for (dest, source) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
                let program = Program::verify(
                    5,
                    vec![
                        Constant.indexed(0, 0),
                        Constant.indexed(1, 1),
                        Constant.indexed(2, 2),
                        Constant.indexed(3, 3),
                        op.abc(dest, source, 3),
                        Increment.abc(0, 0, 0),
                        Less.abc(4, 0, 1),
                        IfTrue.branch(4, -5).unwrap(),
                        Return.abc(dest, 0, 0),
                    ],
                    vec![0., 40., -4294967299., 33.5],
                )
                .unwrap();
                let mut slow = Task::start(&program, 4096).unwrap();
                for cut in 0..=203 {
                    let mut fast = Task::start(&program, 4096).unwrap();
                    let mut budget = cut;
                    assert_eq!(fast.resume(&mut budget), Progress::Paused);
                    assert_eq!(budget, 0);
                    assert_eq!(fast.position(), slow.position());
                    assert_eq!(fast.frame.slots(), slow.frame.slots());
                    if cut < 203 {
                        assert_eq!(slow.resume(&mut 1), Progress::Paused);
                    }
                }
                assert!(matches!(slow.resume(&mut 1), Progress::Done(_)));
            }
        }
    }

    #[test]
    fn numeric_branches_match_single_steps_at_every_cut() {
        for branch in [IfTrue, IfFalse] {
            let program = Program::verify(
                6,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 1),
                    Constant.indexed(2, 2),
                    Constant.indexed(3, 3),
                    BitAnd.abc(4, 0, 1),
                    StrictEq.abc(5, 4, 1),
                    branch.branch(5, 2).unwrap(),
                    Plus.abc(3, 3, 0),
                    Jump.branch(0, 1).unwrap(),
                    Minus.abc(3, 3, 0),
                    Increment.abc(0, 0, 0),
                    Less.abc(5, 0, 2),
                    IfTrue.branch(5, -9).unwrap(),
                    Return.abc(3, 0, 0),
                ],
                vec![0., 1., 48., 0.],
            )
            .unwrap();
            let mut slow = Task::start(&program, 4096).unwrap();
            for cut in 0..=364 {
                let mut fast = Task::start(&program, 4096).unwrap();
                let mut fuel = cut;
                assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                assert_eq!(fast.frame.slots(), slow.frame.slots());
                if cut < 364 {
                    assert_eq!(slow.resume(&mut 1), Progress::Paused);
                }
            }
        }
    }

    #[test]
    fn literal_boundary_precedes_numeric_type_guard() {
        let p = Program::verify(
            3,
            vec![
                True.abc(0, 0, 0),
                Constant.indexed(1, 0),
                Plus.abc(2, 1, 0),
                Less.abc(2, 1, 2),
                IfTrue.branch(2, -4).unwrap(),
                Return.abc(1, 0, 0),
            ],
            vec![41.],
        )
        .unwrap();
        for allowance in [1, 2, 128] {
            let mut task = Task::start(&p, 4096).unwrap();
            assert_eq!(task.resume(&mut 1), Progress::Paused);
            let mut fuel = allowance;
            assert_eq!(
                task.run_numeric_region(5, p.at(4).unwrap(), &mut fuel),
                allowance == 1
            );
            assert_eq!(fuel, allowance - 1);
            assert_eq!(task.pc, 2);
            assert_eq!(task.frame.slots()[1], Value::Number(41.));
            assert_eq!(task.resume(&mut 1), Progress::Paused);
            assert_eq!(task.frame.slots()[2], Value::Number(42.));
        }
    }

    #[test]
    fn field_immediates_stop_before_a_missing_property() {
        let p = Program::verify_literals(
            4,
            vec![
                NewObject.abc(0, 0, 0),
                Constant.indexed(1, 0),
                Text.indexed(2, 1),
                GetLiteral.abc(3, 0, 1),
                Return.abc(3, 0, 0),
            ],
            vec![-0.0],
            vec![vec![97], vec![98]],
        )
        .unwrap();
        for allowance in [1, 2, 3, 128] {
            let mut task = Task::start(&p, 4096).unwrap();
            assert_eq!(task.resume(&mut 1), Progress::Paused);
            let mut fuel = allowance;
            assert_eq!(
                task.run_numeric_region(4, p.at(3).unwrap(), &mut fuel),
                allowance <= 2
            );
            assert_eq!(fuel, allowance.saturating_sub(2));
            assert_eq!(task.pc, if allowance == 1 { 2 } else { 3 });
            let Value::Number(n) = task.frame.slots()[1] else {
                panic!()
            };
            assert_eq!(n.to_bits(), (-0.0f64).to_bits());
            if allowance > 1 {
                assert_eq!(task.frame.slots()[2], Value::String(Key::Literal(1)));
            }
        }
    }

    #[test]
    fn numeric_region_leaves_conversion_unpaid() {
        let program = Program::verify(
            4,
            vec![
                Constant.indexed(0, 0),
                True.abc(1, 0, 0),
                Increment.abc(0, 0, 0),
                Plus.abc(2, 0, 1),
                Less.abc(3, 0, 2),
                IfTrue.branch(3, -4).unwrap(),
                Return.abc(0, 0, 0),
            ],
            vec![0.],
        )
        .unwrap();
        let mut task = Task::start(&program, 4096).unwrap();
        assert_eq!(task.resume(&mut 2), Progress::Paused);
        let mut fuel = 128;
        assert!(!task.run_numeric_region(6, program.at(5).unwrap(), &mut fuel));
        assert_eq!(fuel, 127);
        assert_eq!(task.pc, 3);
        assert_eq!(task.frame.slots()[0], Value::Number(1.));
        assert_eq!(task.resume(&mut 1), Progress::Paused);
        assert_eq!(task.frame.slots()[2], Value::Number(2.));
    }

    #[test]
    fn invariant_literals_preserve_read_before_write_and_multiple_definitions() {
        for product in [Times.abc(3, 3, 2), Times.abc(3, 2, 3), Times.abc(3, 3, 3)] {
            let p = Program::verify(
                7,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 0),
                    Constant.indexed(2, 1),
                    Constant.indexed(3, 0),
                    Constant.indexed(4, 0),
                    Constant.indexed(5, 0),
                    Plus.abc(1, 1, 2),
                    Constant.indexed(2, 2),
                    Constant.indexed(3, 3),
                    product,
                    Constant.indexed(4, 4),
                    Plus.abc(1, 1, 4),
                    Increment.abc(0, 0, 0),
                    Constant.indexed(5, 5),
                    Less.abc(6, 0, 5),
                    IfTrue.branch(6, -10).unwrap(),
                    Return.abc(1, 0, 0),
                ],
                vec![0., 7., 2., 3., 4., 20.],
            )
            .unwrap();
            let mut reference = Task::start(&p, 4096).unwrap();
            for cut in 0..=206 {
                let mut fast = Task::start(&p, 4096).unwrap();
                let mut fuel = cut;
                assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), reference.position());
                assert_eq!(fast.frame.slots(), reference.frame.slots());
                if cut < 206 {
                    assert_eq!(reference.resume(&mut 1), Progress::Paused);
                }
            }
            assert_eq!(
                reference.resume(&mut 1),
                Progress::Done(Value::Number(125.))
            );
        }
    }

    #[test]
    fn complete_and_partial_iterations_match_single_steps() {
        for branch in [IfTrue, IfFalse] {
            let compare = if branch == IfTrue { Less } else { AtLeast };
            let program = Program::verify(
                4,
                vec![
                    Constant.indexed(0, 0),
                    Constant.indexed(1, 0),
                    Plus.abc(1, 1, 0),
                    Increment.abc(0, 0, 0),
                    Constant.indexed(2, 1),
                    compare.abc(2, 0, 2),
                    branch.branch(2, -5).unwrap(),
                    Return.abc(1, 0, 0),
                ],
                vec![0., 64.],
            )
            .unwrap();
            let mut slow = Task::start(&program, 4096).unwrap();
            for cut in 0..=322 {
                let mut fast = Task::start(&program, 4096).unwrap();
                let mut budget = cut;
                assert_eq!(fast.resume(&mut budget), Progress::Paused);
                assert_eq!(budget, 0);
                assert_eq!(fast.position(), slow.position());
                assert_eq!(fast.frame.slots(), slow.frame.slots());
                let mut rest = 324 - cut;
                assert_eq!(fast.resume(&mut rest), Progress::Done(Value::Number(2016.)));
                assert_eq!(rest, 1);
                if cut < 322 {
                    assert_eq!(slow.resume(&mut 1), Progress::Paused);
                }
            }
        }
    }

    #[test]
    fn direct_array_store_never_overruns_the_budget() {
        let program = Program::verify(
            4,
            vec![
                NewArray.abc(0, 0, 0),
                Constant.indexed(1, 0),
                Constant.indexed(2, 1),
                Set.abc(0, 1, 1),
                Increment.abc(1, 1, 0),
                Less.abc(3, 1, 2),
                IfTrue.branch(3, -4).unwrap(),
                Return.abc(1, 0, 0),
            ],
            vec![0., 40.],
        )
        .unwrap();
        let mut slow = Task::start(&program, 1 << 18).unwrap();
        for cut in 0..=163 {
            let mut fast = Task::start(&program, 1 << 18).unwrap();
            let mut budget = cut;
            assert_eq!(fast.resume(&mut budget), Progress::Paused);
            assert_eq!(budget, 0);
            assert_eq!(fast.position(), slow.position());
            assert_eq!(fast.frame.slots()[1..], slow.frame.slots()[1..]);
            if cut > 0 {
                let Value::Object(h) = fast.frame.slots()[0] else {
                    panic!("missing array")
                };
                let Value::Object(other) = slow.frame.slots()[0] else {
                    panic!("missing array")
                };
                assert_eq!(fast.strings.length(h), slow.strings.length(other));
                let n = fast.strings.length(h).unwrap().unwrap().value;
                assert_eq!(n, (cut as u32) / 4);
                for i in 0..n {
                    assert_eq!(
                        fast.strings.direct_index(h, i).unwrap(),
                        Some(Value::Number(i as f64))
                    );
                }
            }
            if cut < 163 {
                assert_eq!(slow.resume(&mut 1), Progress::Paused);
            }
        }
    }
    #[test]
    fn descending_postfix_exits_before_negative_property_at_every_cut() {
        for store in [Set, StrictSet] {
            let program = Program::verify(
                5,
                vec![
                    NewArray.abc(0, 0, 0),
                    Constant.indexed(1, 0),
                    Constant.indexed(2, 1),
                    ToNumeric.abc(3, 1, 0),
                    Decrement.abc(1, 3, 0),
                    store.abc(0, 3, 1),
                    Greater.abc(4, 1, 2),
                    IfTrue.branch(4, -5).unwrap(),
                    Return.abc(1, 0, 0),
                ],
                vec![39., -2.],
            )
            .unwrap();
            let mut slow = Task::start(&program, 1 << 18).unwrap();
            for cut in 0..=208 {
                let mut fast = Task::start(&program, 1 << 18).unwrap();
                let mut fuel = cut;
                assert_eq!(fast.resume(&mut fuel), Progress::Paused);
                assert_eq!(fuel, 0);
                assert_eq!(fast.position(), slow.position());
                assert_eq!(fast.frame.slots()[1..], slow.frame.slots()[1..]);
                if cut > 0 {
                    let Value::Object(h) = fast.frame.slots()[0] else {
                        panic!()
                    };
                    let Value::Object(other) = slow.frame.slots()[0] else {
                        panic!()
                    };
                    assert_eq!(fast.strings.length(h), slow.strings.length(other));
                    for index in 0..40 {
                        assert_eq!(
                            fast.strings.direct_index(h, index),
                            slow.strings.direct_index(other, index)
                        );
                    }
                    let negative = fast.strings.own(h, &[45, 49]).unwrap().map(|v| v.value);
                    assert_eq!(negative, (cut >= 206).then_some(Value::Number(-2.)));
                }
                assert_eq!(fast.resume(&mut 500), Progress::Done(Value::Number(-2.)));
                if cut < 208 {
                    assert_eq!(slow.resume(&mut 1), Progress::Paused);
                }
            }
        }
    }

    #[test]
    fn indexed_guard_preserves_each_cut_and_collection() {
        for (alias, literal) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut code = vec![
                NewArray.abc(0, 0, 0),
                Constant.indexed(1, 0),
                Constant.indexed(2, 1),
                Constant.indexed(3, 2),
                Constant.indexed(4, 0),
                ToNumeric.abc(5, 1, 0),
                Increment.abc(1, 5, 0),
                StrictSet.abc(if alias { 6 } else { 0 }, 5, 1),
                StrictEq.abc(6, 1, 3),
                IfFalse.branch(6, 1).unwrap(),
                Increment.abc(4, 4, 0),
                Less.abc(6, 1, 2),
                IfTrue.branch(6, if alias { -9 } else { -8 }).unwrap(),
                Return.abc(4, 0, 0),
            ];
            if literal {
                code.insert(8, Constant.indexed(3, 2));
                code[13] = IfTrue.branch(6, if alias { -10 } else { -9 }).unwrap();
            }
            if alias {
                code.insert(5, Copy.abc(6, 0, 0));
            }
            let last = (if alias { 406 } else { 356 }) + if literal { 50 } else { 0 };
            let program = Program::verify(7, code, vec![0., 50., 31.]).unwrap();
            for growth in [None, core::num::NonZeroUsize::new(1040)] {
                let mut slow = Task::start(&program, 1 << 18).unwrap();
                slow.set_collection_growth(growth);
                for cut in 0..=last {
                    let mut fast = Task::start(&program, 1 << 18).unwrap();
                    fast.set_collection_growth(growth);
                    let mut budget = cut;
                    assert_eq!(fast.resume(&mut budget), Progress::Paused);
                    assert_eq!(budget, 0);
                    assert_eq!(slow.position(), fast.position());
                    assert_eq!(slow.frame.slots()[1..6], fast.frame.slots()[1..6]);
                    if matches!(slow.frame.slots()[6], Value::Object(_)) {
                        for task in [&mut slow, &mut fast] {
                            let slots = task.frame.slots();
                            assert_eq!(slots[6], slots[0]);
                        }
                    } else {
                        assert_eq!(slow.frame.slots()[6], fast.frame.slots()[6]);
                    }
                    assert_eq!(slow.heap_stats().collections, fast.heap_stats().collections);
                    if let Value::Object(h) = fast.frame.slots()[0] {
                        let Value::Object(other) = slow.frame.slots()[0] else {
                            panic!("missing receiver")
                        };
                        let n = fast.strings.length(h).unwrap().unwrap().value;
                        assert_eq!(slow.strings.length(other).unwrap().unwrap().value, n);
                        for i in 0..n {
                            assert_eq!(
                                fast.strings.direct_index(h, i).unwrap(),
                                Some(Value::Number((i + 1) as f64))
                            );
                        }
                    }
                    assert_eq!(fast.resume(&mut 500), Progress::Done(Value::Number(1.)));
                    if cut < last {
                        assert_eq!(slow.resume(&mut 1), Progress::Paused);
                    }
                }
            }
        }
    }
}
