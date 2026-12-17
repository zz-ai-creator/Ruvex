//! Resumable operations, including property effects and guest conversions.
//! Entry follows the fuel debit and retains the original input registers.
use super::*;
use ruvex_bytecode::Decoded;

impl Task<'_> {
    #[inline(never)]
    pub(super) fn operate(&mut self, ins: Decoded) -> Result<(), Failure> {
        use Op::*;
        use Value::{Boolean, Number};
        let dst = usize::from(ins.a);
        let x = usize::from(ins.b);
        let y = usize::from(ins.c);
        let slots = self.frame.slots();
        let work_before = self.integer_work;
        let mut more = false;
        let initial = *self.calls.effects();
        let mut effects = initial;
        let mut invoke = None;
        let global = self.calls.global;
        let mut compute =
            |strings: &mut Heap, slots: &[Slot], work: &mut u64| -> Result<Slot, Failure> {
                let registers = slots;
                let convert = match ins.op {
                    Get | Delete | StrictDelete | Has | InstanceOf | Getter | Setter | Define
                    | Set | StrictSet | SetPrototype | Spread | ReferenceKey | ToKey | Append
                    | Elide | Extend => {
                        // A failed preflight must not consume a returned value,
                        // key or conversion phase on retry.
                        effects = initial;
                        let mut access = objects::Access {
                            library: self.library,
                            heap: strings,
                            global,
                            program: self.program,
                            invoke: &mut invoke,
                            work,
                        };
                        if (ins.op == ReferenceKey
                            && matches!(slots[y], Value::Null | Value::Undefined))
                            || (matches!(ins.op, Set | StrictSet)
                                && matches!(slots[dst], Value::Null | Value::Undefined))
                        {
                            return Err(Failure::Thrown(Exception::TypeError));
                        }
                        let key = match ins.op {
                            Get | Delete | StrictDelete => Some(slots[y]),
                            ReferenceKey | ToKey | Has | Set | StrictSet | Define | Getter
                            | Setter => Some(slots[x]),
                            _ => None,
                        };
                        let key = match key {
                            Some(Value::Object(h)) => {
                                if matches!(ins.op, Get | Delete | StrictDelete)
                                    && matches!(slots[x], Value::Undefined | Value::Null)
                                    || ins.op == Has && !matches!(slots[y], Value::Object(_))
                                {
                                    return Err(Failure::Thrown(Exception::TypeError));
                                }
                                if let Some(v) = effects.saved.filter(|_| effects.native_phase == 1)
                                {
                                    v
                                } else {
                                    if let Some(lib) = access.library {
                                        (lib.install)(access.heap)?;
                                    }
                                    effects.converting_key = true;
                                    let Some(v) = access.coerce_primitive(
                                        h,
                                        &mut effects,
                                        objects::Hint::String,
                                    )?
                                    else {
                                        return Ok(Value::Undefined);
                                    };
                                    effects.conversion = Default::default();
                                    effects.converting_key = false;
                                    if matches!(ins.op, Set | StrictSet) {
                                        effects.native_phase = 1;
                                        effects.saved = Some(v);
                                    }
                                    v
                                }
                            }
                            Some(v) => v,
                            None => Value::Undefined,
                        };
                        return match ins.op {
                            Get | Delete | StrictDelete => access.read(ins.op, slots[x], key),
                            Has => access.read(Has, slots[y], key),
                            InstanceOf => {
                                let target = effects.saved.unwrap_or(slots[y]);
                                if effects.native_phase == 2 {
                                    let value = effects.value.take().ok_or(StorageError::Kind)?;
                                    return Ok(Boolean(
                                        matches!(value, Value::Object(_))
                                            || view(value, access.program, access.heap).truthy(),
                                    ));
                                }
                                if !matches!(target, Value::Object(_)) {
                                    return Err(Failure::Thrown(Exception::TypeError));
                                }
                                if effects.native_phase < 3
                                    && let Some(id) =
                                        access.heap.well_known(&b"hasInstance".map(u16::from))?
                                {
                                    let handler = if effects.native_phase == 1 {
                                        effects.value.take().ok_or(StorageError::Kind)?
                                    } else {
                                        let v = access.read(Get, target, Value::Symbol(id))?;
                                        if access.invoke.is_some() {
                                            effects.native_phase = 1;
                                            return Ok(Value::Undefined);
                                        }
                                        v
                                    };
                                    if !matches!(handler, Value::Null | Value::Undefined) {
                                        let Value::Object(method) = handler else {
                                            return Err(Failure::Thrown(Exception::TypeError));
                                        };
                                        if !access.heap.is_callable(method)? {
                                            return Err(Failure::Thrown(Exception::TypeError));
                                        }
                                        effects.native_phase = 2;
                                        *access.invoke = Some(objects::Invoke {
                                            method,
                                            argument: objects::Argument::Pass(target, slots[x]),
                                        });
                                        return Ok(Value::Undefined);
                                    }
                                    effects.native_phase = 3;
                                }
                                if let Value::Object(h) = target {
                                    if let ruvex_heap::CallTarget::Bound(record) =
                                        access.heap.call_target(h)?
                                    {
                                        effects.saved = Some(calls::item(access.heap, record, 0)?);
                                        effects.native_phase = 0;
                                        more = true;
                                        return Ok(Value::Undefined);
                                    }
                                }
                                access.instance_of(slots[x], target, effects.value)
                            }
                            ReferenceKey | ToKey => access.convert(key),
                            Elide | Append => {
                                access.append(slots[dst], (ins.op == Append).then(|| slots[x]))?;
                                Ok(slots[dst])
                            }
                            Extend => {
                                more = access.extend(slots[dst], slots[x], &mut effects)?;
                                Ok(slots[dst])
                            }
                            Spread => {
                                more = access.spread(slots[dst], slots[x], &mut effects)?;
                                Ok(slots[dst])
                            }
                            _ => {
                                let out = access.write(
                                    ins.op,
                                    slots[dst],
                                    if ins.op == SetPrototype {
                                        slots[x]
                                    } else {
                                        key
                                    },
                                    slots[y],
                                    &mut effects,
                                )?;
                                more = effects.resize.is_some();
                                Ok(out)
                            }
                        };
                    }
                    Not if matches!(slots[x], Value::Object(_)) => return Ok(Boolean(false)),
                    Negate | Positive | BitNot | ToNumeric | Increment | Decrement
                        if matches!(slots[x], Value::Object(_)) =>
                    {
                        Some(false)
                    }
                    StrictEq | StrictNe | Equal | NotEqual
                        if matches!(slots[x], Value::Object(_))
                            || matches!(slots[y], Value::Object(_)) =>
                    {
                        let equal = match (slots[x], slots[y]) {
                            (Value::Object(a), Value::Object(b)) => Some(a == b),
                            (Value::Null | Value::Undefined, _)
                            | (_, Value::Null | Value::Undefined) => Some(false),
                            _ if matches!(ins.op, StrictEq | StrictNe) => Some(false),
                            _ => None,
                        };
                        if let Some(equal) = equal {
                            return Ok(Boolean(equal == matches!(ins.op, StrictEq | Equal)));
                        }
                        Some(true)
                    }
                    Plus | Minus | Times | Power | Quotient | Rem | Less | Greater | AtLeast
                    | AtMost | BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight
                        if matches!(slots[x], Value::Object(_))
                            || matches!(slots[y], Value::Object(_)) =>
                    {
                        Some(true)
                    }
                    _ => None,
                };
                let pair;
                let (slots, x, y): (&[Slot], usize, usize) = if let Some(binary) = convert {
                    effects = initial;
                    let mut access = objects::Access {
                        library: self.library,
                        heap: strings,
                        global,
                        program: self.program,
                        invoke: &mut invoke,
                        work,
                    };
                    let right = if binary { slots[y] } else { Value::Undefined };
                    let hint = if matches!(ins.op, Plus | Equal | NotEqual) {
                        objects::Hint::Default
                    } else if matches!(ins.op, Less | Greater | AtMost | AtLeast) {
                        objects::Hint::Number
                    } else {
                        objects::Hint::Numeric
                    };
                    let mut result = access.operands(slots[x], right, hint, &mut effects);
                    // Only a pristine inherited method needs the default realm.
                    // Retry from the paid reply, without repeating a getter.
                    if matches!(result, Err(Failure::Unsupported(Feature::ObjectCoercion)))
                        && access.heap.realm().is_none()
                    {
                        if let Some(library) = self.library {
                            (library.install)(access.heap)?;
                            effects = initial;
                            result = access.operands(slots[x], right, hint, &mut effects);
                        }
                    }
                    let Some(values) = result? else {
                        return Ok(Value::Undefined);
                    };
                    pair = values;
                    (&pair, 0, 1)
                } else {
                    (slots, x, y)
                };
                if !matches!(
                    ins.op,
                    TypeOf | Not | StrictEq | StrictNe | Equal | NotEqual
                ) && (matches!(slots[x], Value::Symbol(_))
                    || (!matches!(
                        ins.op,
                        Negate | Positive | BitNot | Increment | Decrement | ToNumeric
                    ) && matches!(slots[y], Value::Symbol(_))))
                {
                    return Err(Failure::Thrown(Exception::TypeError));
                }
                let read = |i: usize| view(slots[i], self.program, strings);
                let number = |i: usize| match slots[i] {
                    Number(n) => Ok(n),
                    _ => numeric(read(i), strings.available()),
                };
                let value = match ins.op {
                    Constant | Text | BigInt | Empty | Null | True | False | Copy => {
                        unreachable!("handled before effect setup")
                    }
                    TypeOf => {
                        let word = match slots[x] {
                            Value::Undefined => "undefined",
                            Value::Boolean(_) => "boolean",
                            Value::Number(_) => "number",
                            Value::String(_) => "string",
                            Value::BigInt { .. } => "bigint",
                            Value::Symbol(_) => "symbol",
                            Value::Object(h) if strings.is_callable(h)? => "function",
                            Value::Object(_) | Value::Null => "object",
                        };
                        Value::String(Key::Dynamic(strings.insert(calls::word(word)?)?))
                    }
                    NewArray | Extend | Append | Elide | NewObject | Get | Getter | Setter
                    | Define | Set | StrictSet | SetPrototype | Has | InstanceOf | Delete
                    | StrictDelete | Spread | ReferenceKey | ToKey => {
                        unreachable!("object operation")
                    }
                    Negate if matches!(slots[x], Value::BigInt { .. }) => {
                        let Value::BigInt { negative, words } = slots[x] else {
                            unreachable!()
                        };
                        Value::BigInt {
                            negative: !negative && read(x).truthy(),
                            words,
                        }
                    }
                    Positive if matches!(slots[x], Value::BigInt { .. }) => {
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                    Negate => Number(-number(x)?),
                    Positive => Number(number(x)?),
                    Not => Boolean(!read(x).truthy()),
                    ToNumeric if matches!(slots[x], Value::BigInt { .. }) => slots[x],
                    ToNumeric => Number(number(x)?),
                    BitNot | Increment | Decrement if matches!(slots[x], Value::BigInt { .. }) => {
                        return integer::arithmetic(
                            ins.op,
                            slots[x],
                            slots[x],
                            self.program,
                            strings,
                            work,
                        );
                    }
                    Increment => Number(number(x)? + 1.0),
                    Decrement => Number(number(x)? - 1.0),
                    BitNot => Number(f64::from(!integer::unsigned(number(x)?) as i32)),
                    Plus if matches!(slots[x], Value::String(_))
                        || matches!(slots[y], Value::String(_)) =>
                    {
                        let spare = self.previous.take().and_then(|key| {
                            (convert.is_none()
                                && !registers.iter().any(|v| managed_root(v) == Some(key)))
                            .then(|| strings.take_overwritten(key))
                            .flatten()
                        });
                        let (text, reused) = joined(
                            view(slots[x], self.program, strings),
                            view(slots[y], self.program, strings),
                            strings,
                            spare,
                            work,
                        )?;
                        let result = strings.insert(text)?;
                        if reused {
                            self.reused = self.reused.saturating_add(1);
                        }
                        Value::String(Key::Dynamic(result))
                    }
                    Plus | Minus | Times | Power | Quotient | Rem | BitAnd | BitOr | BitXor
                    | ShiftLeft | ShiftRight | LogicalRight
                        if matches!(slots[x], Value::BigInt { .. })
                            || matches!(slots[y], Value::BigInt { .. }) =>
                    {
                        return integer::arithmetic(
                            ins.op,
                            slots[x],
                            slots[y],
                            self.program,
                            strings,
                            work,
                        );
                    }
                    BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => {
                        let a = integer::unsigned(number(x)?);
                        let b = integer::unsigned(number(y)?);
                        let n = match ins.op {
                            BitAnd => f64::from((a & b) as i32),
                            BitOr => f64::from((a | b) as i32),
                            BitXor => f64::from((a ^ b) as i32),
                            ShiftLeft => f64::from((a << (b & 31)) as i32),
                            ShiftRight => f64::from((a as i32) >> (b & 31)),
                            LogicalRight => f64::from(a >> (b & 31)),
                            _ => unreachable!(),
                        };
                        Number(n)
                    }
                    Equal | NotEqual => Boolean(
                        integer::equal(read(x), read(y), work, strings.available())?
                            == (ins.op == Equal),
                    ),
                    Plus => Number(number(x)? + number(y)?),
                    Minus => Number(number(x)? - number(y)?),
                    Times => Number(number(x)? * number(y)?),
                    Power => Number(ruvex_value::exponentiate(number(x)?, number(y)?)),
                    Quotient => Number(number(x)? / number(y)?),
                    Rem => Number(number(x)? % number(y)?),
                    Less | Greater | AtMost | AtLeast => {
                        let relation = match (read(x), read(y)) {
                            (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
                            (a @ Value::BigInt { .. }, b) => integer::compare(
                                integer::reference(a).unwrap(),
                                b,
                                work,
                                strings.available(),
                            )?,
                            (a, b @ Value::BigInt { .. }) => integer::compare(
                                integer::reference(b).unwrap(),
                                a,
                                work,
                                strings.available(),
                            )?
                            .map(core::cmp::Ordering::reverse),
                            _ => number(x)?.partial_cmp(&number(y)?),
                        };
                        Boolean(relation.is_some_and(|ord| match ins.op {
                            Less => ord.is_lt(),
                            Greater => ord.is_gt(),
                            AtMost => ord.is_le(),
                            _ => ord.is_ge(),
                        }))
                    }
                    StrictEq => Boolean(read(x) == read(y)),
                    StrictNe => Boolean(read(x) != read(y)),
                    Call | Construct | CallList | ConstructList | Rest | Closure | NamedClosure
                    | GetterClosure | SetterClosure | Receiver | Arguments | MapArgument
                    | LoadCell | InitCell | StoreCell | LoadGlobal | StoreGlobal | BeginScript
                    | DeclareName | InitName | LoadName | ProbeName | StoreName | StoreLoose
                    | Jump | IfFalse | Return | Raise | Guard | Throw | FreshCells | NextCells
                    | Enumerate | NextKey => {
                        unreachable!("control handled separately")
                    }
                };
                Ok(value)
            };
        // The supported allocating operators have no guest-visible work
        // before publication. Retry resource preflight once, with the
        // original sources still live and the logical word already paid.
        let scheduled = self.strings.collection_due()
            && (matches!(
                ins.op,
                TypeOf
                    | Append
                    | Extend
                    | Getter
                    | Setter
                    | Define
                    | Set
                    | StrictSet
                    | Spread
                    | ReferenceKey
                    | ToKey
                    | Increment
                    | Decrement
            ) || (matches!(
                ins.op,
                Get | Plus
                    | Minus
                    | Times
                    | Power
                    | Quotient
                    | Rem
                    | BitNot
                    | BitAnd
                    | BitOr
                    | BitXor
                    | ShiftLeft
                    | ShiftRight
            ) && (matches!(slots[x], Value::String(_) | Value::BigInt { .. })
                || matches!(slots[y], Value::String(_) | Value::BigInt { .. }))));
        if scheduled {
            self.calls
                .collect(self.program, self.pc - 1, slots, &mut self.strings)?;
        }
        let mut value = compute(&mut self.strings, slots, &mut self.integer_work);
        // Materialize the default prototypes only upon the first read
        // of an inherited method. Own properties and primitive scripts
        // keep their existing allocation path.
        if ins.op == Get
            && matches!(value, Err(Failure::Unsupported(Feature::ObjectPrototype)))
            && self.strings.realm().is_none()
        {
            if let Some(library) = self.library {
                (library.install)(&mut self.strings)?;
                self.integer_work = work_before;
                value = compute(&mut self.strings, slots, &mut self.integer_work);
            }
        }
        if !scheduled
            && matches!(value, Err(Failure::Storage(StorageError::Limit)))
            && self.strings.used() != 0
        {
            self.calls
                .collect(self.program, self.pc - 1, slots, &mut self.strings)?;
            self.integer_work = work_before;
            value = compute(&mut self.strings, slots, &mut self.integer_work);
        }
        let output = value?;
        if let Some(request) = invoke {
            *self.calls.effects() = effects;
            self.callback(ins, request)?;
            return Ok(());
        }
        if more {
            *self.calls.effects() = effects;
            self.pc -= 1;
            return Ok(());
        }
        if initial.value.is_some()
            || matches!(ins.op, Spread | Extend | Set | StrictSet | InstanceOf)
        {
            *self.calls.effects() = Default::default();
        }
        if self.recycle && self.calls.depth() == 0 {
            if let Value::String(Key::Dynamic(old)) = slots[dst] {
                self.previous = Some(old);
            }
        }
        slots[dst] = output;
        Ok(())
    }
}
