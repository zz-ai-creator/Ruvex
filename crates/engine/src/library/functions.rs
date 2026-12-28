//! Function and Reflect invocation. A private dense list
//! separates observable argument collection from the eventual call.
use super::*;

/// Reading [[SourceText]] must not access a user property or unwrap a proxy.
/// The verified program bounds the UTF-8 input to a single parse unit.
pub(super) fn source_text(c: &mut Invocation<'_>) -> Step {
    use ruvex_heap::{CallTarget, PayloadKey};
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    let units = {
        let source = match c.heap.call_target(target)? {
            CallTarget::Absent => return Err(TYPE),
            CallTarget::Guest(f) => c.function_units(f.index),
            CallTarget::Bound(_) | CallTarget::Native(_) => None,
        };
        if let Some(text) = source {
            let mut output = c.heap.buffer(text.clone().count())?;
            output.extend(text);
            output
        } else {
            let label = c.heap.initial_name(target)?;
            let head = "function ";
            let tail = "() { [native code] }";
            let mut output = c.heap.buffer(head.len() + label.len() + tail.len())?;
            output.extend(head.encode_utf16());
            output.extend_from_slice(label);
            output.extend(tail.encode_utf16());
            output
        }
    };
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}

pub(super) fn forward(c: &mut Invocation<'_>, this_arg: Slot, apply: bool) -> Step {
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(target)? {
        return Err(TYPE);
    }
    if !apply {
        c.forward_rest(target, this_arg);
        return Ok(None);
    }

    let source = c.argument(1)?;
    match source {
        Value::Null | Value::Undefined => {
            c.forward_list(target, this_arg, None)?;
            return Ok(None);
        }
        Value::Object(_) => {}
        _ => return Err(TYPE),
    }

    list_call(c, target, this_arg, source, None)
}

/// Validate both targets before even reading the argument list length.
pub(super) fn reflect(c: &mut Invocation<'_>, target: Slot, op: Method) -> Step {
    let Value::Object(target) = target else {
        return Err(TYPE);
    };
    let (this_arg, source, new_target) = if op == Method::ReflectApply {
        if c.phase == 0 && !c.heap.is_callable(target)? {
            return Err(TYPE);
        }
        (c.argument(1)?, c.argument(2)?, None)
    } else {
        if c.phase == 0 && !c.is_constructor(target)? {
            return Err(TYPE);
        }
        let new_target = if c.count < 3 {
            target
        } else {
            let Value::Object(h) = c.argument(2)? else {
                return Err(TYPE);
            };
            if c.phase == 0 && !c.is_constructor(h)? {
                return Err(TYPE);
            }
            h
        };
        (Value::Undefined, c.argument(1)?, Some(new_target))
    };
    if !matches!(source, Value::Object(_)) {
        return Err(TYPE);
    }
    c.phase = 1;
    list_call(c, target, this_arg, source, new_target)
}

fn list_call(
    c: &mut Invocation<'_>,
    target: ruvex_heap::Handle,
    this_arg: Slot,
    source: Slot,
    new_target: Option<ruvex_heap::Handle>,
) -> Step {
    if c.output.is_none() {
        // A getter may return an object that itself requires two method
        // lookups. Keep the result live, and never read length twice.
        let length = if let Some(value) = c.saved {
            value
        } else {
            let Some(value) = c.read_from(source, None)? else {
                return Ok(None);
            };
            c.saved = Some(value);
            value
        };
        let Some(number) = c.number_step(length)? else {
            return Ok(None);
        };
        c.length = (number as u64).min((1u64 << 53) - 1);
        c.saved = None;
        if c.length != 0 {
            // Only native operations with no user conversions on numeric
            // input may retain the original list. Bound the worst-case
            // materialization when a late accessor invalidates the probe.
            if new_target.is_none()
                && c.length <= 16 * 1024
                && let Value::Object(h) = source
                && !c.protected_global(h)
                && let ruvex_heap::CallTarget::Native(id) = c.heap.call_target(target)?
                && matches!(
                    Method::resolve(id),
                    Some(
                        Method::FromCharCode
                            | Method::FromCodePoint
                            | Method::Max
                            | Method::Min
                            | Method::Hypot
                    )
                )
                && c.heap
                    .length(h)?
                    .is_some_and(|length| u64::from(length.value) == c.length)
                && c.heap.index_count(h)? as u64 == c.length
            {
                c.output = Some(h);
                // Spend the same steps as the resumable scan and forward.
                // Stop before the first observable read or conversion.
                let end = c.private_allowance().min(c.length as usize);
                if !cfg!(feature = "disable-numeric-scan") && end != 0 {
                    let count = c
                        .heap
                        .dense_numbers(h, 0..end)
                        .map_or(0, |values| values.take_while(Option::is_some).count());
                    c.cursor = c.debit_private_chunks(count);
                    if c.cursor as u64 == c.length && c.debit_private_chunks(1) != 0 {
                        c.forward_list(target, this_arg, Some(h))?;
                    }
                }
            } else {
                c.output = Some(c.heap.array()?);
            }
            return Ok(None);
        }
    }
    if (c.cursor as u64) < c.length {
        if let Value::Object(h) = source
            && c.output == Some(h)
            && c.scan_numeric_arguments(h)?
        {
            return Ok(None);
        }
        if c.cursor >= u32::MAX as usize {
            return Err(StorageError::Limit.into());
        }
        let Some(value) = c.read_from(source, Some(c.cursor as u64))? else {
            return Ok(None);
        };
        standard::append(c.heap, c.output.ok_or(StorageError::Kind)?, value)?;
        c.cursor += 1;
        c.extend_argument_list(source)?;
    } else if let Some(h) = new_target {
        c.construct_list(target, h, c.output)?;
    } else {
        c.forward_list(target, this_arg, c.output)?;
    }
    Ok(None)
}

fn fallback(heap: &mut ruvex_heap::Heap, op: Method) -> Result<ruvex_heap::Handle, StorageError> {
    use Method::*;
    use ruvex_heap::Scalar;
    let realm = heap.realm().ok_or(StorageError::Kind)?;
    Ok(match op {
        Array => realm.array,
        Object => realm.object,
        String => realm.string,
        Boolean => standard::scalar_prototype(heap, Scalar::Boolean(false))?,
        Number => standard::scalar_prototype(heap, Scalar::Number(0.))?,
        Iterator => standard::iterator_family(heap)?.1,
        AsyncDisposableStack | DisposableStack => {
            standard::disposable_family(heap, op == AsyncDisposableStack)?.1
        }
        Instant => standard::instant_prototype(heap)?,
        Duration => standard::duration_prototype(heap)?,
        PlainYearMonth => standard::year_month_prototype(heap)?,
        PlainMonthDay => standard::month_day_prototype(heap)?,
        PlainDateTime => standard::plain_date_time_prototype(heap)?,
        ZonedDateTime => standard::zoned_date_time_prototype(heap)?,
        PlainDate => standard::plain_date_prototype(heap)?,
        PlainTime => standard::plain_time_prototype(heap)?,
        Date => {
            standard::install_global(heap, &b"Date".map(u16::from))?;
            let Value::Object(proto) = heap
                .own(realm.registry, &b"Date.prototype".map(u16::from))?
                .ok_or(StorageError::Kind)?
                .value
            else {
                return Err(StorageError::Kind);
            };
            proto
        }
        _ => {
            let error = standard::error(heap, op, None)?;
            let ruvex_heap::Prototype::Link(proto) = heap.prototype(error)? else {
                return Err(StorageError::Kind);
            };
            proto
        }
    })
}

// Resolve immediately after Get: later argument conversions can revoke
// the proxy, and a suspended constructor must not repeat the lookup.
fn constructor_parent(
    c: &mut Invocation<'_>,
    op: Method,
    proto: Option<Slot>,
) -> Result<Slot, Failure> {
    if let Some(p @ Value::Object(_)) = proto {
        return Ok(p);
    }
    if c.heap.has_realms() || op == Method::Iterator {
        return Ok(Value::Object(in_target_realm(c, |heap| {
            fallback(heap, op)
        })?));
    }
    if c.heap.has_proxies() {
        c.function_target(c.alternate_target.ok_or(UNKNOWN)?)?;
    }
    Ok(Value::Undefined)
}

/// A non-object prototype falls back to the new target's realm.
/// Keep a pending result rooted while an inherited getter executes.
pub(super) fn alternate(
    c: &mut Invocation<'_>,
    op: Method,
    first: Slot,
    target: ruvex_heap::Handle,
) -> Step {
    use Method::*;
    const PROTOTYPE: u8 = u8::MAX;
    let (value, proto) = match op {
        Object | Array | Iterator | AsyncDisposableStack | DisposableStack | Error | RangeError
        | SyntaxError | TypeError | ReferenceError | EvalError | AggregateError
        | SuppressedError | URIError => {
            if c.saved.is_none() {
                let Some(p) = c.property_field(target, &b"prototype".map(u16::from))? else {
                    return Ok(None);
                };
                c.saved = Some(constructor_parent(c, op, p)?);
            }
            let Some(v) = invoke(c, op, first)? else {
                return Ok(None);
            };
            (v, c.saved)
        }
        Boolean | Number | String | Date | Instant | Duration | PlainYearMonth | PlainMonthDay
        | ZonedDateTime | PlainDateTime | PlainTime | PlainDate => {
            if c.phase != PROTOTYPE {
                let Some(v) = invoke(c, op, first)? else {
                    return Ok(None);
                };
                c.saved = Some(v);
                c.phase = PROTOTYPE;
            }
            let Some(proto) = c.property_field(target, &b"prototype".map(u16::from))? else {
                return Ok(None);
            };
            (
                c.saved.ok_or(StorageError::Kind)?,
                Some(constructor_parent(c, op, proto)?),
            )
        }
        _ => return invoke(c, op, first),
    };
    let Value::Object(h) = value else {
        return Err(StorageError::Kind.into());
    };
    let parent = match proto {
        Some(Value::Object(p)) => p,
        _ => return Ok(Some(value)),
    };
    if !c
        .heap
        .set_prototype(h, ruvex_heap::Prototype::Link(parent))?
    {
        return Err(TYPE);
    }
    Ok(Some(value))
}

fn bound_length(value: Option<Slot>, count: u32) -> f64 {
    let Some(Value::Number(n)) = value else {
        return 0.;
    };
    if n.is_nan() || n <= 0. {
        return 0.;
    }
    let whole = if n < (1u64 << 53) as f64 {
        (n as u64) as f64
    } else {
        n
    };
    (whole - f64::from(count)).max(0.)
}

/// BoundFunctionCreate snapshots the prototype before reading length and
/// name. The private record is traced even when a getter runs guest code.
pub(super) fn bind(c: &mut Invocation<'_>, receiver: Slot) -> Step {
    use ruvex_heap::{LENGTH, PayloadKey};
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(target)? {
        return Err(TYPE);
    }
    let Some(wrapper) = c.output else {
        let (wrapper, record) = c.heap.begin_binding(target, receiver)?;
        c.output = Some(wrapper);
        c.saved = Some(Value::Object(record));
        c.cursor = 1;
        return Ok(None);
    };
    if c.cursor < c.count as usize {
        let Some(Value::Object(record)) = c.saved else {
            return Err(StorageError::Kind.into());
        };
        let value = c.argument(c.cursor as u32)?;
        standard::append(c.heap, record, value)?;
        c.cursor += 1;
        return Ok(None);
    }
    // The wrapper is private until all observable reads finish. Proxy
    // internal methods may suspend, throw, or mutate later properties.
    const PROTOTYPE: u8 = 3;
    const OWN_LENGTH: u8 = 4;
    if c.phase == 0 {
        c.saved = None;
        if c.heap.is_proxy(target)? {
            let f = standard::internal_method(c.heap, Method::ReflectGetPrototypeOf)?;
            c.call_one(f, Value::Undefined, c.receiver);
            c.phase = PROTOTYPE;
            return Ok(None);
        }
        c.phase = if c.heap.member(target, LENGTH)?.is_some() {
            1
        } else {
            2
        };
    }
    if c.phase == PROTOTYPE {
        use ruvex_heap::Prototype;
        let parent = match c.callback_result()? {
            Value::Object(h) => Prototype::Link(h),
            Value::Null => Prototype::Null,
            _ => return Err(TYPE),
        };
        if !c.heap.set_prototype(wrapper, parent)? {
            return Err(TYPE);
        }
        let f = standard::internal_method(c.heap, Method::ReflectGetOwnPropertyDescriptor)?;
        let mut units = c.heap.buffer(LENGTH.len())?;
        units.extend_from_slice(LENGTH);
        let key = Value::String(PayloadKey::Dynamic(c.heap.insert(units)?));
        c.call_two(f, Value::Undefined, [c.receiver, key]);
        c.phase = OWN_LENGTH;
        return Ok(None);
    }
    if c.phase == OWN_LENGTH {
        c.phase = if matches!(c.callback_result()?, Value::Undefined) {
            2
        } else {
            1
        };
    }
    if c.phase == 1 {
        let Some(value) = c.descriptor_field(target, "length")? else {
            return Ok(None);
        };
        c.length = bound_length(value, c.count.saturating_sub(1)).to_bits();
        c.phase = 2;
        return Ok(None);
    }
    let Some(name) = c.descriptor_field(target, "name")? else {
        return Ok(None);
    };
    let units = name.and_then(|v| c.string_units(v)).unwrap_or_default();
    let mut text = c
        .heap
        .buffer(units.len().checked_add(6).ok_or(StorageError::Limit)?)?;
    text.extend("bound ".encode_utf16());
    text.extend_from_slice(units);
    let key = PayloadKey::Dynamic(c.heap.insert(text)?);
    c.heap
        .finish_binding(wrapper, f64::from_bits(c.length), key)?;
    Ok(Some(Value::Object(wrapper)))
}

// Arguments can call guest code. Keep the converted values in a traced list
// until every conversion has completed, before reporting a grammar error.
pub(super) fn dynamic(c: &mut Invocation<'_>, method: Method) -> Step {
    use ruvex_compiler::EvalSource;
    if c.cursor < c.count as usize {
        let Some(s) = c.string_step(c.argument(c.cursor as u32)?)? else {
            return Ok(None);
        };
        if c.output.is_none() {
            c.output = Some(c.heap.array()?);
        }
        standard::append(c.heap, c.output.ok_or(UNKNOWN)?, s)?;
        c.cursor += 1;
        return Ok(None);
    }
    if c.cursor > c.count as usize {
        let fun = c.output.ok_or(UNKNOWN)?;
        let Some(p) = c.descriptor_field(c.alternate_target.ok_or(UNKNOWN)?, "prototype")? else {
            return Ok(None);
        };
        let parent = match p {
            Some(Value::Object(parent)) => Some(parent),
            _ if c.heap.has_realms() || c.heap.has_proxies() => {
                Some(in_target_realm(c, |heap| match method {
                    Method::Function => Ok(heap.realm().ok_or(StorageError::Kind)?.function),
                    Method::AsyncFunctionCtor => standard::async_prototype(heap),
                    _ => Ok(standard::generator_family(
                        heap,
                        method == Method::AsyncGeneratorFunctionCtor,
                    )?
                    .0),
                })?)
            }
            _ => None,
        };
        if let Some(parent) = parent {
            c.heap
                .set_prototype(fun, ruvex_heap::Prototype::Link(parent))?;
        }
        return Ok(Some(Value::Object(fun)));
    }
    if c.compilation_budget() == 0 {
        return Err(StorageError::Limit.into());
    }
    let mut parameters = EvalSource::default();
    let mut body = EvalSource::default();
    let mut size = 0usize;
    for i in 0..c.count {
        let last = i + 1 == c.count;
        let limit = c
            .compilation_budget()
            .min(ruvex_bytecode::MAX_FUNCTION_BYTES);
        let (out, available) = if last {
            (
                &mut body,
                limit
                    .checked_sub(parameters.text().len())
                    .ok_or(StorageError::Limit)?,
            )
        } else {
            (&mut parameters, limit)
        };
        let s = c
            .heap
            .load_index(c.output.ok_or(UNKNOWN)?, i)?
            .ok_or(UNKNOWN)?;
        let units = c.string_units(s).ok_or(UNKNOWN)?;
        size = size
            .checked_add(units.len() + 1)
            .ok_or(StorageError::Limit)?;
        if size > ruvex_bytecode::MAX_FUNCTION_BYTES || size > c.compilation_budget() {
            return Err(StorageError::Limit.into());
        }
        out.append_with_limit(units, !last && i != 0, available)
            .map_err(source_error)?;
    }
    let expanded = body.text().len() + parameters.text().len();
    if expanded > ruvex_bytecode::MAX_FUNCTION_BYTES || expanded > c.compilation_budget() {
        return Err(StorageError::Limit.into());
    }
    c.charge_compilation((3 * size).max(expanded) as u64 + 1)?;
    use ruvex_compiler::DynamicKind;
    let kind = match method {
        Method::Function => DynamicKind::Ordinary,
        Method::AsyncFunctionCtor => DynamicKind::Async,
        Method::GeneratorFunctionCtor => DynamicKind::Generator,
        Method::AsyncGeneratorFunctionCtor => DynamicKind::AsyncGenerator,
        _ => return Err(UNKNOWN),
    };
    let program = parameters
        .compile_constructor(kind, body)
        .map_err(source_error)?;
    let result = c.dynamic_function(program)?;
    if c.alternate_target.is_none() {
        return Ok(Some(result));
    }
    // Install the unit before running user code. A nested constructor can
    // allocate more units, and the pending function must retain its identity.
    let Value::Object(fun) = result else {
        return Err(UNKNOWN);
    };
    c.output = Some(fun);
    c.cursor += 1;
    Ok(None)
}

pub(super) fn evaluate(c: &mut Invocation<'_>, input: Slot, script: bool) -> Step {
    let direct = !script && c.direct_eval();
    let mut strict = c.strict_global_eval();
    if direct && c.reuse_eval(input)? {
        return Ok(None);
    }
    let mut names = alloc::vec::Vec::new();
    let mut aliases = alloc::vec::Vec::new();
    if direct {
        let (flag, mut rest) = c
            .eval_scope()
            .and_then(|s| s.split_first())
            .ok_or(UNKNOWN)?;
        strict = match *flag {
            83 => true,
            76 => false,
            _ => return Err(UNKNOWN),
        };
        while !rest.is_empty() {
            let [depth, index, kind, tail @ ..] = rest else {
                return Err(UNKNOWN);
            };
            let len = tail.iter().position(|u| *u == 0).ok_or(UNKNOWN)?;
            if len == 0 || names.len() >= 256 {
                return Err(UNKNOWN);
            }
            let mut name = alloc::string::String::new();
            name.try_reserve(len * 3)
                .map_err(|_| StorageError::Allocation)?;
            for unit in char::decode_utf16(tail[..len].iter().copied()) {
                name.push(unit.map_err(|_| UNKNOWN)?)
            }
            use ruvex_compiler::EvalAccess;
            let access = match kind {
                87 if name == "[[With]]" => EvalAccess::ObjectEnvironment,
                67 => EvalAccess::Constant,
                77 => EvalAccess::Mutable,
                76 => EvalAccess::Lexical,
                72 => EvalAccess::CatchParameter,
                75 => EvalAccess::LexicalConstant,
                86 => EvalAccess::Variable,
                73 => EvalAccess::FunctionName,
                80 => EvalAccess::Parameter,
                _ => return Err(UNKNOWN),
            };
            names.try_reserve(1).map_err(|_| StorageError::Allocation)?;
            aliases
                .try_reserve(1)
                .map_err(|_| StorageError::Allocation)?;
            names.push((name, access));
            aliases.push((
                u8::try_from(*depth).map_err(|_| UNKNOWN)?,
                u8::try_from(*index).map_err(|_| UNKNOWN)?,
                matches!(
                    access,
                    EvalAccess::ObjectEnvironment
                        | EvalAccess::Constant
                        | EvalAccess::FunctionName
                        | EvalAccess::LexicalConstant
                ),
            ));
            rest = &tail[len + 1..];
        }
    }

    let units = c.string_units(input).ok_or(UNKNOWN)?;
    let n = units.len();
    if n > ruvex_bytecode::MAX_FUNCTION_BYTES || n >= c.compilation_budget() {
        return Err(StorageError::Limit.into());
    }
    let mut encoded = ruvex_compiler::EvalSource::default();
    // The length check above guarantees one unit for the compilation charge.
    encoded
        .append_with_limit(units, false, c.compilation_budget() - 1)
        .map_err(source_error)?;
    let source = encoded.text();
    c.charge_compilation(source.len() as u64 + 1)?;
    // REVIEW: compiling trivia must not charge for a retained unit.
    // Empty eval has no declarations, code or environment to retain. Keep
    // the same input and work checks, including the dynamic-code grant.
    if !script && ruvex_compiler::is_trivia_only(source) {
        return Ok(Some(Value::Undefined));
    }
    let program = if script {
        encoded.compile_script()
    } else {
        encoded.compile(strict, direct.then_some(names.as_slice()))
    }
    .map_err(source_error)?;
    if !script && let Some(value) = c.detached_eval_literal(&program)? {
        return Ok(Some(value));
    }
    c.execute_eval(program, aliases, direct.then_some((input, source.len())))?;
    Ok(None)
}

fn source_error(error: ruvex_compiler::DynamicError) -> Failure {
    use ruvex_compiler::DynamicError;
    match error {
        DynamicError::Syntax => Failure::Thrown(Exception::SyntaxError),
        DynamicError::Unsupported => UNKNOWN,
        DynamicError::Limit => StorageError::Limit.into(),
        DynamicError::Allocation => StorageError::Allocation.into(),
    }
}
