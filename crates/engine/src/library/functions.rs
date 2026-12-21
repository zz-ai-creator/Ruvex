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
    let source = match c.heap.call_target(target)? {
        CallTarget::Absent => return Err(TYPE),
        CallTarget::Guest(f) => c.function_source(f.index),
        CallTarget::Bound(_) | CallTarget::Native(_) => None,
    };
    let units = if let Some(text) = source {
        let mut output = c.heap.buffer(text.encode_utf16().count())?;
        output.extend(text.encode_utf16());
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
            c.output = Some(c.heap.array()?);
            return Ok(None);
        }
    }
    if (c.cursor as u64) < c.length {
        if c.cursor >= u32::MAX as usize {
            return Err(StorageError::Limit.into());
        }
        let Some(value) = c.read_from(source, Some(c.cursor as u64))? else {
            return Ok(None);
        };
        standard::append(c.heap, c.output.ok_or(StorageError::Kind)?, value)?;
        c.cursor += 1;
    } else if let Some(h) = new_target {
        c.construct_list(target, h, c.output)?;
    } else {
        c.forward_list(target, this_arg, c.output)?;
    }
    Ok(None)
}

/// Built-ins with a different new.target use the intrinsic prototype of
/// the active constructor when the supplied prototype is not an object.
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
                c.saved = Some(p.unwrap_or(Value::Undefined));
            }
            let Some(v) = invoke(c, op, first)? else {
                return Ok(None);
            };
            (v, c.saved)
        }
        Boolean | Number | String | Date | Instant => {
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
            (c.saved.ok_or(StorageError::Kind)?, proto)
        }
        _ => return invoke(c, op, first),
    };
    let Value::Object(h) = value else {
        return Err(StorageError::Kind.into());
    };
    let parent = match proto {
        Some(Value::Object(p)) => p,
        _ if op == Iterator => standard::iterator_family(c.heap)?.1,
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
    if c.phase == 0 {
        c.saved = None;
        c.phase = if c.heap.member(target, LENGTH)?.is_some() {
            1
        } else {
            2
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
    use alloc::string::String;
    use ruvex_compiler::DynamicError;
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
        if let Some(Value::Object(parent)) = p {
            c.heap
                .set_prototype(fun, ruvex_heap::Prototype::Link(parent))?;
        }
        return Ok(Some(Value::Object(fun)));
    }
    if c.compilation_budget() == 0 {
        return Err(StorageError::Limit.into());
    }
    let mut parameters = String::new();
    let mut body = String::new();
    let mut size = 0usize;
    for i in 0..c.count {
        let last = i + 1 == c.count;
        let out = if last { &mut body } else { &mut parameters };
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
        out.try_reserve(3 * units.len() + 1)
            .map_err(|_| StorageError::Allocation)?;
        if !last && i != 0 {
            out.push(',');
        }
        for ch in char::decode_utf16(units.iter().copied()) {
            out.push(ch.map_err(|_| UNKNOWN)?);
        }
    }
    c.charge_compilation(3 * size as u64 + 1)?;
    use ruvex_compiler::DynamicKind;
    let kind = match method {
        Method::Function => DynamicKind::Ordinary,
        Method::AsyncFunctionCtor => DynamicKind::Async,
        Method::GeneratorFunctionCtor => DynamicKind::Generator,
        Method::AsyncGeneratorFunctionCtor => DynamicKind::AsyncGenerator,
        _ => return Err(UNKNOWN),
    };
    let program =
        ruvex_compiler::compile_function(kind, &parameters, &body).map_err(|e| match e {
            DynamicError::Syntax => Failure::Thrown(Exception::SyntaxError),
            DynamicError::Unsupported => UNKNOWN,
            DynamicError::Limit => StorageError::Limit.into(),
            DynamicError::Allocation => StorageError::Allocation.into(),
        })?;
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

pub(super) fn evaluate(c: &mut Invocation<'_>, input: Slot) -> Step {
    use ruvex_compiler::DynamicError;
    let direct = c.direct_eval();
    let mut strict = c.strict_global_eval();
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
            if *kind != 87 && *depth != 0 && c.eval_shadowed(*depth, &tail[..len])? {
                rest = &tail[len + 1..];
                continue;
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
                75 => EvalAccess::LexicalConstant,
                86 => EvalAccess::Variable,
                73 => EvalAccess::FunctionName,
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
    let mut source = alloc::string::String::new();
    source
        .try_reserve(n * 3)
        .map_err(|_| StorageError::Allocation)?;
    for ch in char::decode_utf16(units.iter().copied()) {
        source.push(ch.map_err(|_| UNKNOWN)?);
    }
    c.charge_compilation(n as u64 + 1)?;
    let program = ruvex_compiler::compile_eval(&source, strict, direct.then_some(names.as_slice()))
        .map_err(|e| match e {
            DynamicError::Syntax => Failure::Thrown(Exception::SyntaxError),
            DynamicError::Unsupported => UNKNOWN,
            DynamicError::Limit => StorageError::Limit.into(),
            DynamicError::Allocation => StorageError::Allocation.into(),
        })?;
    c.execute_eval(program, &aliases)?;
    Ok(None)
}
