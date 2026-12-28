//! Resumable operations, including property effects and guest conversions.
//! Entry follows the fuel debit and retains the original input registers.
use super::*;
use ruvex_bytecode::Decoded;

impl Task<'_> {
    #[inline(never)]
    pub(super) fn operate(&mut self, ins: Decoded, budget: &mut u64) -> Result<(), Failure> {
        use Op::*;
        use Value::{Boolean, Number};
        let dst = usize::from(ins.a);
        let x = usize::from(ins.b);
        let y = usize::from(ins.c);
        let slots = self.frame.slots();
        let work_before = self.integer_work;
        let mut more = false;
        let has_reply = self.calls.effects().value.is_some();
        // A primitive append has no conversion or callback. Leave scheduled
        // tracing, overwrite reuse and quota retries to the general path.
        if !cfg!(feature = "disable-append-dispatch")
            && ins.op == Plus
            && self.recycle
            && !has_reply
            && self.previous.is_none()
            && let (
                Value::String(ruvex_heap::PayloadKind::Dynamic(a)),
                Value::String(ruvex_heap::PayloadKind::Literal(id)),
            ) = (
                ruvex_heap::payloads(slots[x]),
                ruvex_heap::payloads(slots[y]),
            )
            && !self.strings.collection_due()
        {
            let suffix = self.program.text(id).expect("verified string constant");
            match self.strings.extend_units(a, suffix) {
                Ok(Some(result)) => {
                    if self.calls.depth() == 0
                        && let Value::String(key) = slots[dst]
                        && let Some(old) = key.dynamic()
                    {
                        self.previous = Some(old);
                    }
                    slots[dst] = Value::String(Key::Dynamic(result));
                    return Ok(());
                }
                Ok(None) | Err(StorageError::Limit) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut effects = *self.calls.effects();
        let mut invoke = None;
        let global = self.calls.global;
        let names = self.calls.names;
        let mut retry = false;
        let mut compute = |initial: &objects::PropertyState,
                           strings: &mut Heap,
                           slots: &[Slot],
                           work: &mut u64|
         -> Result<Slot, Failure> {
            // The caller retains the committed state until success. Reset
            // only when replaying after a failed attempt.
            if retry {
                effects = *initial;
            }
            retry = true;
            let registers = slots;
            let convert = match ins.op {
                TemplateObject => {
                    if strings.realm().is_none() {
                        let library = self
                            .library
                            .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                        (library.install)(strings)?;
                    }
                    let result = template::step(strings, &self.program, ins.bc(), &mut effects)?;
                    more = result.is_none();
                    return Ok(result.unwrap_or(Value::Undefined));
                }
                PrivateName => return Ok(Value::Symbol(strings.new_symbol(None)?)),
                ProbeScope => {
                    let Value::Object(owner) = slots[dst + 1] else {
                        return Ok(Value::Undefined);
                    };
                    if global == Some(owner) {
                        return Ok(Value::Undefined);
                    }
                    let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
                    return Ok(strings
                        .scope_candidate(owner, name)?
                        .unwrap_or(Value::Undefined));
                }
                PrivateField | PrivateMethod | PrivateGetter | PrivateSetter | PrivateGet
                | PrivateSet | PrivateHas => {
                    return private_access(ins, strings, slots, &mut invoke);
                }
                ImportMeta => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    (lib.install)(strings)?;
                    let registry = strings.realm().ok_or(StorageError::Kind)?.registry;
                    let key = [0, 1, ins.bc()];
                    if let Some(field) = strings.own(registry, &key)? {
                        return Ok(field.value);
                    }
                    let meta = strings.object()?;
                    strings.set_prototype(meta, ruvex_heap::Prototype::Null)?;
                    let mut name = strings.buffer(3)?;
                    name.extend(key);
                    strings.define_initial(
                        registry,
                        name,
                        ruvex_heap::Data::ordinary(Value::Object(meta)),
                    )?;
                    return Ok(Value::Object(meta));
                }
                RegisterResource => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    return Ok(Value::Object((lib.register_resource)(strings)?));
                }
                ModuleJoin => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    return Ok(Value::Object((lib.module_join)(strings)?));
                }
                ImportFunction => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    return Ok(Value::Object((lib.import_function)(strings)?));
                }
                SyncContinuation => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    return Ok(Value::Object((lib.sync_continuation)(strings)?));
                }
                BoxScope => {
                    return enumeration::box_scope(
                        strings,
                        &self.program,
                        self.library,
                        slots[usize::from(ins.b)],
                    );
                }
                ObjectFlag => {
                    return Ok(Value::Boolean(matches!(
                        slots[usize::from(ins.b)],
                        Value::Object(_)
                    )));
                }
                IteratorKey | AsyncIteratorKey | UnscopablesKey => {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    if ins.op == UnscopablesKey {
                        (lib.iterator_key)(strings, false)?;
                        return Ok(Value::Symbol(
                            strings
                                .well_known(&b"unscopables".map(u16::from))?
                                .ok_or(StorageError::Kind)?,
                        ));
                    }
                    return Ok(Value::Symbol((lib.iterator_key)(
                        strings,
                        ins.op == AsyncIteratorKey,
                    )?));
                }
                RequireObject => {
                    return match slots[dst] {
                        v @ Value::Object(_) => Ok(v),
                        _ => Err(Failure::Thrown(Exception::TypeError)),
                    };
                }
                HomePrototype | GetSuper | SetSuper | StrictSetSuper | Get | GetIndex
                | GetLiteral | Delete | StrictDelete | Has | InstanceOf | Getter | ClassMethod
                | ClassGetter | ClassSetter | Setter | Define | Set | StrictSet | SetPrototype
                | Spread | SpreadExcept | ReferenceKey | ToKey | Append | Elide | Extend => {
                    // A failed preflight must not consume a returned value,
                    // key or conversion phase on retry.

                    let mut access = objects::Access {
                        read_key: &mut self.service_state.read_key,
                        library: self.library,
                        heap: strings,
                        global,
                        names,
                        program: &self.program,
                        invoke: &mut invoke,
                        work,
                    };
                    if (ins.op == ReferenceKey
                        && matches!(slots[y], Value::Null | Value::Undefined))
                        || (matches!(ins.op, Set | StrictSet | SetSuper | StrictSetSuper)
                            && matches!(slots[dst], Value::Null | Value::Undefined))
                    {
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                    use objects::PROXY_REPLY;
                    if matches!(
                        ins.op,
                        Has | Delete | StrictDelete | Set | StrictSet | SetSuper | StrictSetSuper
                    ) && effects.native_phase == PROXY_REPLY
                    {
                        let Some(Boolean(ok)) = effects.value else {
                            return Err(StorageError::Kind.into());
                        };
                        if !ok && matches!(ins.op, StrictSet | StrictSetSuper | StrictDelete) {
                            return Err(Failure::Thrown(Exception::TypeError));
                        }
                        return Ok(if matches!(ins.op, Has | Delete | StrictDelete) {
                            Boolean(ok)
                        } else {
                            slots[dst]
                        });
                    }
                    let key = match ins.op {
                        Get | GetSuper | Delete | StrictDelete => Some(slots[y]),
                        ReferenceKey | ToKey | Has | Set | StrictSet | SetSuper
                        | StrictSetSuper | ClassMethod | ClassGetter | ClassSetter | Define
                        | Getter | Setter => Some(slots[x]),
                        _ => None,
                    };
                    let key = match key {
                        Some(Value::Object(h)) => {
                            if matches!(ins.op, Get | GetSuper | Delete | StrictDelete)
                                && matches!(slots[x], Value::Undefined | Value::Null)
                                || ins.op == Has && !matches!(slots[y], Value::Object(_))
                            {
                                return Err(Failure::Thrown(Exception::TypeError));
                            }
                            if let Some(v) = effects.saved.filter(|_| effects.native_phase == 1) {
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
                                if matches!(ins.op, Set | StrictSet | SetSuper | StrictSetSuper) {
                                    effects.native_phase = 1;
                                    effects.saved = Some(v);
                                }
                                v
                            }
                        }
                        Some(v) => v,
                        None => Value::Undefined,
                    };
                    if matches!(ins.op, Define | Spread | SpreadExcept) {
                        let source = if ins.op == Define {
                            slots[dst]
                        } else {
                            slots[x]
                        };
                        if let Value::Object(h) = source
                            && (access.heap.is_proxy(h)?
                                || (ins.op != Define
                                    && (global == Some(h) || access.heap.is_realm_global(h)?)))
                        {
                            if effects.value.is_some() {
                                return Ok(slots[dst]);
                            }
                            let library = access
                                .library
                                .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                            let method = (library.reflect)(access.heap, ins.op)?;
                            let args = if ins.op == Define {
                                [source, key, slots[y]]
                            } else {
                                [
                                    source,
                                    slots[dst],
                                    if ins.op == SpreadExcept {
                                        slots[y]
                                    } else {
                                        Value::Undefined
                                    },
                                ]
                            };
                            *access.invoke = Some(objects::Invoke {
                                method,
                                argument: objects::Argument::Visit(Value::Undefined, args),
                            });
                            return Ok(slots[dst]);
                        }
                    }
                    let base = match ins.op {
                        Delete | StrictDelete => slots[x],
                        Has => slots[y],
                        Set | StrictSet | SetSuper | StrictSetSuper => slots[dst],
                        _ => Value::Undefined,
                    };
                    let original = base;
                    let base = if !matches!(base, Value::Object(_))
                        && matches!(ins.op, Set | StrictSet)
                        && access.heap.has_proxies()
                    {
                        access.primitive_set_base(base, key)?
                    } else {
                        base
                    };
                    // A super store can have an ordinary lookup base and an
                    // exotic receiver. Reflect implements the receiver's own
                    // descriptor and definition steps, including proxy traps.
                    let super_receiver = matches!(ins.op, SetSuper | StrictSetSuper)
                        && matches!(slots[dst + 1], Value::Object(r) if global == Some(r)
                            || access.heap.is_realm_global(r)?
                            || access.heap.is_proxy(r)?);
                    // Ordinary stores resolve inherited descriptors and proxy
                    // boundaries together. Other operations keep their receiver rules.
                    let intercept = matches!(ins.op, Set | StrictSet)
                        && matches!(original, Value::Object(_))
                        && matches!(key, Value::String(_) | Value::Number(_));
                    if let Value::Object(h) = base
                        && !intercept
                        && (super_receiver
                            || access.proxy_path(
                                h,
                                key,
                                matches!(ins.op, Delete | StrictDelete),
                            )?)
                    {
                        let library = access
                            .library
                            .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                        let method = (library.reflect)(access.heap, ins.op)?;
                        let argument = if matches!(ins.op, Has | Delete | StrictDelete) {
                            objects::Argument::Pair(Value::Undefined, [base, key])
                        } else {
                            let receiver = if matches!(ins.op, SetSuper | StrictSetSuper) {
                                slots[dst + 1]
                            } else {
                                original
                            };
                            objects::Argument::Fold([base, key, slots[y], receiver])
                        };
                        *access.invoke = Some(objects::Invoke { method, argument });
                        effects.native_phase = PROXY_REPLY;
                        return Ok(Value::Undefined);
                    }
                    return match ins.op {
                        HomePrototype => access.home_prototype(slots[dst]),
                        GetSuper => access.read_with_receiver(Get, slots[x], key, slots[x + 1]),
                        SetSuper | StrictSetSuper => {
                            access.write_super(
                                ins.op,
                                slots[dst],
                                slots[dst + 1],
                                key,
                                slots[y],
                                &mut effects,
                            )?;
                            more = effects.resize.is_some();
                            Ok(slots[dst])
                        }
                        Get | Delete | StrictDelete => {
                            if let (Get, Value::String(name)) = (ins.op, key)
                                && let Some(id) = name.literal()
                            {
                                access.read_hinted(Get, slots[x], key, self.hints.at(id))
                            } else {
                                access.read(ins.op, slots[x], key)
                            }
                        }
                        GetIndex => access.read(Get, slots[x], Number(f64::from(ins.c))),
                        GetLiteral => {
                            let id = self.program.literal(self.pc - 1, ins.c);
                            access.read_hinted(
                                Get,
                                slots[x],
                                Value::String(Key::Literal(id)),
                                self.hints.at(id),
                            )
                        }
                        Has => access.read(Has, slots[y], key),
                        InstanceOf => {
                            let target = effects.saved.unwrap_or(slots[y]);
                            if effects.native_phase == 2 {
                                let value = effects.value.take().ok_or(StorageError::Kind)?;
                                return Ok(Boolean(crate::truthy(
                                    value,
                                    access.program,
                                    access.heap,
                                )));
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
                            if let Value::Object(h) = target
                                && let ruvex_heap::CallTarget::Bound(record) =
                                    access.heap.call_target(h)?
                            {
                                effects.saved = Some(calls::item(access.heap, record, 0)?);
                                effects.native_phase = 0;
                                more = true;
                                return Ok(Value::Undefined);
                            }
                            if access.heap.has_proxies() {
                                let lib = access
                                    .library
                                    .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                                let method = (lib.reflect)(access.heap, InstanceOf)?;
                                effects.native_phase = 2;
                                *access.invoke = Some(objects::Invoke {
                                    method,
                                    argument: objects::Argument::Pass(target, slots[x]),
                                });
                                return Ok(Value::Undefined);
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
                        Spread | SpreadExcept => {
                            let excluded = if ins.op == SpreadExcept {
                                let Value::Object(h) = slots[y] else {
                                    return Err(Failure::Thrown(Exception::TypeError));
                                };
                                Some(h)
                            } else {
                                None
                            };
                            more = access.spread(slots[dst], slots[x], excluded, &mut effects)?;
                            Ok(slots[dst])
                        }
                        _ => {
                            let out = access.write_operation(
                                ins.op,
                                slots[dst],
                                if ins.op == SetPrototype {
                                    slots[x]
                                } else {
                                    key
                                },
                                slots[y],
                                &mut effects,
                                intercept,
                            )?;
                            more = effects.resize.is_some();
                            Ok(out)
                        }
                    };
                }
                Not if matches!(slots[x], Value::Object(_)) => {
                    return Ok(Boolean(!crate::truthy(slots[x], &self.program, strings)));
                }
                Negate | Positive | BitNot | ToNumeric | Increment | Decrement | ToText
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
                        (Value::Null | Value::Undefined, Value::Object(h))
                        | (Value::Object(h), Value::Null | Value::Undefined) => {
                            Some(matches!(ins.op, Equal | NotEqual) && crate::html_dda(strings, h))
                        }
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
                let mut access = objects::Access {
                    read_key: &mut self.service_state.read_key,
                    library: self.library,
                    heap: strings,
                    global,
                    names,
                    program: &self.program,
                    invoke: &mut invoke,
                    work,
                };
                let right = if binary { slots[y] } else { Value::Undefined };
                let hint = if ins.op == ToText {
                    objects::Hint::String
                } else if matches!(ins.op, Plus | Equal | NotEqual) {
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
                    && let Some(library) = self.library
                {
                    (library.install)(access.heap)?;
                    effects = *initial;
                    result = access.operands(slots[x], right, hint, &mut effects);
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
                    Negate | Positive | BitNot | Increment | Decrement | ToNumeric | ToText
                ) && matches!(slots[y], Value::Symbol(_))))
            {
                return Err(Failure::Thrown(Exception::TypeError));
            }
            let read = |i: usize| view(&slots[i], &self.program, strings);
            let number = |i: usize| match slots[i] {
                Number(n) => Ok(n),
                _ => numeric(read(i), strings.available()),
            };
            let value = match ins.op {
                Constant | Text | BigInt | Empty | Null | True | False | Copy | IsNullish => {
                    unreachable!("handled before effect setup")
                }
                RegExpLiteral | TemplateObject => unreachable!("template operation"),
                ToText if matches!(slots[x], Value::String(_)) => slots[x],
                ToText => {
                    let units = text::key_units(read(x), work, strings.available())?;
                    Value::String(Key::Dynamic(strings.insert(units)?))
                }
                TypeOf => {
                    let word = match slots[x] {
                        Value::Undefined => "undefined",
                        Value::Boolean(_) => "boolean",
                        Value::Number(_) => "number",
                        Value::String(_) => "string",
                        Value::BigInt { .. } => "bigint",
                        Value::Symbol(_) => "symbol",
                        Value::Object(h) if crate::html_dda(strings, h) => "undefined",
                        Value::Object(h) if strings.is_callable(h)? => "function",
                        Value::Object(_) | Value::Null => "object",
                    };
                    // All typeof labels are ASCII and fit the inline UTF-16 payload.
                    let fill = |dst: &mut [u16]| {
                        for (unit, byte) in dst.iter_mut().zip(word.bytes()) {
                            *unit = u16::from(byte);
                        }
                    };
                    let text = match ruvex_heap::PreparedText::inline(word.len(), &mut None, fill) {
                        Some((text, _)) => text,
                        None => {
                            let mut units = [0; 10];
                            fill(&mut units[..word.len()]);
                            strings.copied_text(&units[..word.len()])?
                        }
                    };
                    Value::String(Key::Dynamic(text.publish(strings)?))
                }
                PrivateName | PrivateField | PrivateMethod | PrivateGetter | PrivateSetter
                | PrivateGet | PrivateSet | PrivateHas | HomePrototype | GetSuper | SetSuper
                | StrictSetSuper | NewArray | Extend | Append | Elide | NewObject | Get
                | GetIndex | GetLiteral | ClassMethod | ClassGetter | ClassSetter | Getter
                | Setter | Define | Set | StrictSet | SetPrototype | Has | InstanceOf | Delete
                | StrictDelete | Spread | SpreadExcept | ReferenceKey | ToKey => {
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
                        &self.program,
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
                    // Reclaim independently of buffer reuse to preserve heap admission.
                    let spare = self.previous.take().and_then(|key| {
                        (convert.is_none()
                            && !registers.iter().any(|v| managed_root(v) == Some(key)))
                        .then(|| strings.take_overwritten(key))
                        .flatten()
                    });
                    let spare = spare.filter(|_| !cfg!(feature = "disable-text-buffer-reuse"));
                    let left = if let Value::String(k) = slots[x] {
                        k.dynamic()
                    } else {
                        None
                    };
                    let right = if let Value::String(k) = slots[y] {
                        k.kind()
                    } else {
                        ruvex_heap::PayloadKind::Empty
                    };
                    use ruvex_heap::PayloadKind;
                    if self.recycle
                        && let Some(a) = left
                        && let Some(result) = match right {
                            PayloadKind::Dynamic(h) => strings.extend_prefix(a, h)?,
                            PayloadKind::Literal(id) => strings.extend_units(
                                a,
                                self.program.text(id).expect("verified string constant"),
                            )?,
                            PayloadKind::Unit(u) => strings.extend_units(a, &[u])?,
                            _ => None,
                        }
                    {
                        return Ok(Value::String(Key::Dynamic(result)));
                    }
                    let can_append = self.recycle
                        && matches!(
                            right,
                            PayloadKind::Dynamic(_)
                                | PayloadKind::Literal(_)
                                | PayloadKind::Unit(_)
                        );
                    let inline_suffix = left.is_some()
                        && matches!(right, PayloadKind::Literal(_) | PayloadKind::Unit(_));
                    let prefix = |n: usize| can_append && (n >= 1024 || (n >= 16 && inline_suffix));
                    let (text, reused) = strings.with_text_spares(|strings, take| {
                        joined(
                            view(&slots[x], &self.program, strings),
                            view(&slots[y], &self.program, strings),
                            strings,
                            spare,
                            take,
                            prefix,
                            work,
                        )
                    })?;
                    let result = match text {
                        text::Joined::Inline(short) => short.publish(strings)?,
                        text::Joined::Buffer(text) if prefix(text.len()) => {
                            strings.start_prefix(text)?
                        }
                        text::Joined::Buffer(text) => strings.insert(text)?,
                    };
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
                        &self.program,
                        strings,
                        work,
                    );
                }
                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight => {
                    Number(integer::bitwise(ins.op, number(x)?, number(y)?))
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
                CheckHeritage | Inherit | NewTarget | SuperBase | SuperCall | SuperList
                | BindThis | EvalCall | StrictEvalCall | EvalList | StrictEvalList | Call
                | Construct | CallList | ConstructList | Rest | Closure | NamedClosure
                | GetterClosure | SetterClosure | Receiver | Arguments | TextModule
                | BytesModule | RegisterModule | BeginModule | PublishModule | NewNamespace
                | BindImport | BindExport | SealNamespace | MapArgument | LoadCell | InitCell
                | StoreCell | LoadGlobal | StoreGlobal | StrictStoreGlobal | ProbeGlobal
                | MissingGlobal | EvalScope | OpenVars | BeginScript | DeclareName | InitName
                | LoadName | DeleteName | ScopedLoad | ScopedStore | ScopedDelete
                | ScopedResolve | ScopedPut | ShadowsScope | CaptureLoose | ResolveLoose
                | MissingName | ProbeName | StoreName | PutLoose | StoreLoose | Jump | IfTrue
                | IfFalse | Return | Raise | Guard | Throw | FreshCells | ModuleAwait
                | GeneratorStart | Yield | YieldResult | ResumeKind | NextCells | Enumerate
                | NextKey | RequireObject | ProbeScope | BoxScope | ObjectFlag | UnscopablesKey
                | IteratorKey | AsyncIteratorKey | ImportMeta | RegisterResource | ModuleJoin
                | ImportFunction | SyncContinuation | ArrayPrefix => {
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
                    | GetIndex
                    | GetLiteral
                    | IteratorKey
                    | AsyncIteratorKey
                    | BoxScope
                    | UnscopablesKey
                    | ImportMeta
                    | RegisterResource
                    | ModuleJoin
                    | ImportFunction
                    | SyncContinuation
                    | Append
                    | Extend
                    | Getter
                    | Setter
                    | PrivateName
                    | PrivateField
                    | PrivateMethod
                    | PrivateGetter
                    | PrivateSetter
                    | PrivateGet
                    | PrivateSet
                    | HomePrototype
                    | GetSuper
                    | SetSuper
                    | StrictSetSuper
                    | ClassMethod
                    | ClassGetter
                    | ClassSetter
                    | Define
                    | Set
                    | StrictSet
                    | Spread
                    | SpreadExcept
                    | ReferenceKey
                    | ToKey
                    | ToText
                    | TemplateObject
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
                .collect(&self.program, self.pc - 1, slots, &mut self.strings)?;
        }
        let mut value = compute(
            self.calls.effects(),
            &mut self.strings,
            slots,
            &mut self.integer_work,
        );
        // Materialize the default prototypes only upon the first read
        // of an inherited method. Own properties and primitive scripts
        // keep their existing allocation path.
        if matches!(
            ins.op,
            Get | GetIndex | GetLiteral | HomePrototype | GetSuper | SetSuper | StrictSetSuper
        ) && matches!(value, Err(Failure::Unsupported(Feature::ObjectPrototype)))
            && self.strings.realm().is_none()
            && let Some(library) = self.library
        {
            (library.install)(&mut self.strings)?;
            self.integer_work = work_before;
            value = compute(
                self.calls.effects(),
                &mut self.strings,
                slots,
                &mut self.integer_work,
            );
        }
        if !scheduled
            && matches!(value, Err(Failure::Storage(StorageError::Limit)))
            && self.strings.used() != 0
        {
            self.calls
                .collect(&self.program, self.pc - 1, slots, &mut self.strings)?;
            self.integer_work = work_before;
            value = compute(
                self.calls.effects(),
                &mut self.strings,
                slots,
                &mut self.integer_work,
            );
        }
        let output = value?;
        if let Some(request) = invoke {
            *self.calls.effects() = effects;
            if super::shortcuts::CALL
                && ins.op == GetLiteral
                && !effects.converting_key
                && let objects::Argument::Get(Value::Object(receiver)) = request.argument
                && let Some(result) = self.scalar_getter(request.method, receiver, budget)
            {
                self.complete_call(ins.op, ins.a, false, false, result);
                return Ok(());
            }
            self.callback(ins, request)?;
            return Ok(());
        }
        if more {
            // A validated length assignment has already removed its first
            // element. Continue only pure deletions and retain the final
            // completion instruction, including strict-mode failure.
            if !cfg!(feature = "disable-resize-batch")
                && let Some(target) = effects.resize
                && *budget != 0
                && matches!(ins.op, Set | StrictSet)
                && let Value::Object(h) = slots[dst]
                && matches!(slots[x], Value::String(_))
                && !self.strings.collection_due()
            {
                *budget -= self.strings.remove_index_tail(h, target, *budget)?;
            }
            *self.calls.effects() = effects;
            self.pc -= 1;
            return Ok(());
        }
        if has_reply
            || matches!(
                ins.op,
                TemplateObject
                    | Spread
                    | SpreadExcept
                    | Extend
                    | Set
                    | StrictSet
                    | SetSuper
                    | StrictSetSuper
                    | InstanceOf
            )
        {
            *self.calls.effects() = Default::default();
        }
        if self.recycle
            && self.calls.depth() == 0
            && let Value::String(key) = slots[dst]
            && let Some(old) = key.dynamic()
        {
            self.previous = Some(old);
        }
        slots[dst] = output;
        Ok(())
    }
}

fn private_access(
    ins: Decoded,
    heap: &mut Heap,
    slots: &[Slot],
    invoke: &mut Option<objects::Invoke>,
) -> Result<Slot, Failure> {
    use Op::*;
    use objects::{Argument, Invoke};
    use ruvex_heap::PrivateElement::*;
    const TYPE: Failure = Failure::Thrown(Exception::TypeError);
    let [a, b, c] = [ins.a, ins.b, ins.c].map(|r| slots[usize::from(r)]);
    let (receiver, key) = match ins.op {
        PrivateGet => (b, c),
        PrivateHas => (c, b),
        _ => (a, b),
    };
    let (Value::Object(h), Value::Symbol(k)) = (receiver, key) else {
        return Err(TYPE);
    };
    match ins.op {
        PrivateHas => return Ok(Value::Boolean(heap.private_element(h, k)?.is_some())),
        PrivateGet => match heap.private_element(h, k)?.ok_or(TYPE)? {
            Field(value) => return Ok(value),
            Method(method) => return Ok(Value::Object(method)),
            Accessor {
                get: Some(method), ..
            } => {
                *invoke = Some(Invoke {
                    method,
                    argument: Argument::Get(receiver),
                })
            }
            _ => return Err(TYPE),
        },
        PrivateSet => match heap.private_element(h, k)?.ok_or(TYPE)? {
            Field(_) => {
                if !heap.write_private(h, k, c)? {
                    return Err(TYPE);
                }
            }
            Accessor {
                set: Some(method), ..
            } => {
                *invoke = Some(Invoke {
                    method,
                    argument: Argument::Set(receiver, c),
                })
            }
            _ => return Err(TYPE),
        },
        _ => {
            let member = match (ins.op, c) {
                (PrivateField, v) => Field(v),
                (PrivateMethod, Value::Object(m)) if heap.is_callable(m)? => Method(m),
                (PrivateGetter, Value::Object(m)) if heap.is_callable(m)? => Accessor {
                    get: Some(m),
                    set: None,
                },
                (PrivateSetter, Value::Object(m)) if heap.is_callable(m)? => Accessor {
                    get: None,
                    set: Some(m),
                },
                _ => return Err(TYPE),
            };
            if !heap.add_private(h, k, member)? {
                return Err(TYPE);
            }
        }
    }
    Ok(receiver)
}
