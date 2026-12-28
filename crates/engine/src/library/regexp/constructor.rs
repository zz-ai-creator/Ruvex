use super::*;

fn prototype(c: &mut Invocation<'_>) -> Result<bool, Failure> {
    if let Some(target) = c.alternate_target
        && c.length == 0
    {
        let Some(proto) = c.descriptor_field(target, "prototype")? else {
            return Ok(false);
        };
        if let Some(Value::Object(p)) = proto {
            c.prototype = Some(p)
        } else if c.heap.has_realms() || c.heap.has_proxies() {
            c.prototype = Some(in_target_realm(c, |heap| {
                let key = b"RegExp".map(u16::from);
                standard::install_global(heap, &key)?;
                let Value::Object(proto) = heap
                    .own(heap.realm().ok_or(StorageError::Kind)?.registry, &key)?
                    .ok_or(StorageError::Kind)?
                    .value
                else {
                    return Err(StorageError::Kind);
                };
                Ok(proto)
            })?);
        }
        c.length = 1;
    }
    Ok(true)
}

fn part(c: &mut Invocation<'_>, source: PayloadKey) -> Result<Slot, Failure> {
    let raw = c.string_units(Value::String(source)).ok_or(UNKNOWN)?;
    let end = raw.iter().rposition(|&v| v == 47).ok_or(UNKNOWN)?;
    let span = 1..end;
    let mut buf = c.heap.buffer(span.len())?;
    buf.extend_from_slice(&c.string_units(Value::String(source)).ok_or(UNKNOWN)?[span]);
    Ok(Value::String(PayloadKey::Dynamic(c.heap.insert(buf)?)))
}

fn as_text(c: &mut Invocation<'_>, v: Slot) -> Step {
    if matches!(v, Value::Undefined) {
        Ok(Some(Value::String(PayloadKey::Empty)))
    } else {
        c.string_step(v)
    }
}

pub(in crate::library) fn create(c: &mut Invocation<'_>, pattern: Slot) -> Step {
    let mut flags = c.argument(1)?;
    let default = matches!(flags, Value::Undefined);
    let mut body = pattern;
    if let Value::Object(h) = pattern {
        let internal = c.heap.regexp_source(h)?;
        if c.phase == 0 {
            standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            let sym = c
                .heap
                .well_known(&b"match".map(u16::from))?
                .ok_or(UNKNOWN)?;
            let Some(kind) = c.symbol_field(h, pattern, sym)? else {
                return Ok(None);
            };
            let regex = match kind {
                None | Some(Value::Undefined) => internal.is_some(),
                Some(v) => c.truthy(v),
            };
            c.phase = if regex && default && !c.construct {
                1
            } else if regex {
                2
            } else {
                5
            };
        }
        if c.phase == 1 {
            let Some(ctor) = c.descriptor_field(h, "constructor")? else {
                return Ok(None);
            };
            if matches!(ctor,Some(Value::Object(f)) if f==c.callee) {
                return Ok(Some(pattern));
            }
            c.phase = 2;
        }
        if let Some(key) = internal {
            if default {
                // GetPrototypeFromConstructor may run a getter that recompiles the input.
                let Value::String(key) = *c.saved.get_or_insert(Value::String(key)) else {
                    return Err(UNKNOWN);
                };
                if !prototype(c)? {
                    return Ok(None);
                }
                let raw = match key.kind() {
                    ruvex_heap::PayloadKind::Dynamic(raw) => raw,
                    _ => {
                        let s = c.string_units(Value::String(key)).ok_or(UNKNOWN)?;
                        let mut buf = c.heap.buffer(s.len())?;
                        buf.extend_from_slice(c.string_units(Value::String(key)).ok_or(UNKNOWN)?);
                        c.heap.insert(buf)?
                    }
                };
                return object(c, raw);
            }
            if c.saved.is_none() {
                c.saved = Some(part(c, key)?)
            }
            c.phase = 6;
        } else if c.phase == 2 {
            let Some(src) = c.descriptor_field(h, "source")? else {
                return Ok(None);
            };
            c.saved = Some(src.unwrap_or(Value::Undefined));
            c.phase = 3;
        }
        if c.phase == 3 {
            if default {
                let Some(f) = c.descriptor_field(h, "flags")? else {
                    return Ok(None);
                };
                // Both getters precede either conversion. Keep the flags rooted
                // across calls to user-provided source coercion hooks.
                let holder = c.heap.object()?;
                field(c, holder, "flags", f.unwrap_or(Value::Undefined))?;
                c.output = Some(holder);
            }
            c.phase = 4;
        }
        if c.phase == 4 {
            body = c.saved.ok_or(UNKNOWN)?
        }
        if let Some(holder) = c.output {
            flags = c
                .heap
                .own(holder, &b"flags".map(u16::from))?
                .ok_or(UNKNOWN)?
                .value
        }
    }
    if !prototype(c)? {
        return Ok(None);
    }
    if c.phase != 6 {
        let Some(src) = as_text(c, body)? else {
            return Ok(None);
        };
        c.saved = Some(src);
        c.phase = 6;
    }
    let Some(f) = as_text(c, flags)? else {
        return Ok(None);
    };
    let src = c.saved.ok_or(UNKNOWN)?;
    build(c, src, f)
}
pub(super) fn build(c: &mut Invocation<'_>, src: Slot, f: Slot) -> Step {
    let raw = compile_pattern(c, src, f)?;
    object(c, raw)
}

pub(in crate::library) fn recompile(c: &mut Invocation<'_>, pattern: Slot) -> Step {
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.can_recompile(target, c.callee)? {
        return Err(TYPE);
    }
    let flags = c.argument(1)?;
    if let Value::Object(other) = pattern
        && c.heap.regexp_source(other)?.is_some()
    {
        if !matches!(flags, Value::Undefined) {
            return Err(TYPE);
        }
        c.heap.copy_regexp_pattern(target, other)?;
    } else {
        let body = if let Some(body) = c.saved {
            body
        } else {
            let Some(body) = as_text(c, pattern)? else {
                return Ok(None);
            };
            c.saved = Some(body);
            c.phase = 0;
            body
        };
        let Some(flags) = as_text(c, flags)? else {
            return Ok(None);
        };
        let raw = compile_pattern(c, body, flags)?;
        c.heap.replace_regexp_pattern(target, raw)?;
    }
    // The internal slots change before Set(lastIndex, +0, true) can throw.
    if !c
        .heap
        .replace_data(target, &b"lastIndex".map(u16::from), Value::Number(0.0))?
    {
        return Err(TYPE);
    }
    Ok(Some(c.receiver))
}

fn compile_pattern(c: &mut Invocation<'_>, src: Slot, f: Slot) -> Result<Handle, Failure> {
    let raw = c.with_string_work(src, f, |s, flags, work| {
        if flags.len() > 8
            || flags
                .iter()
                .any(|&x| x > 127 || !b"dgimsuvy".contains(&(x as u8)))
        {
            return Err(Failure::Thrown(Exception::SyntaxError));
        }
        if s.len() > 65536 {
            return Err(StorageError::Limit.into());
        }
        *work = work
            .checked_sub((s.len() + flags.len()) as u64)
            .ok_or(StorageError::Work)?;
        let mut buf = alloc::vec::Vec::new();
        buf.try_reserve_exact(2 + s.len() * 6 + flags.len() + 4)
            .map_err(|_| StorageError::Allocation)?;
        buf.push(47);
        if s.is_empty() {
            buf.extend("(?:)".encode_utf16())
        }
        let mut escaped = false;
        let mut class = false;
        for &ch in s {
            if !escaped {
                match ch {
                    91 => class = true,
                    93 => class = false,
                    47 if !class => buf.push(92),
                    _ => {}
                }
            }
            if matches!(ch, 10 | 13 | 0x2028 | 0x2029) {
                if escaped && flags.iter().any(|&flag| matches!(flag, 117 | 118)) {
                    return Err(Failure::Thrown(Exception::SyntaxError));
                }
                if !escaped {
                    buf.push(92)
                }
                buf.extend(
                    match ch {
                        10 => "n",
                        13 => "r",
                        0x2028 => "u2028",
                        _ => "u2029",
                    }
                    .encode_utf16(),
                );
            } else {
                buf.push(ch)
            }
            escaped = ch == 92 && !escaped;
        }
        if escaped {
            return Err(Failure::Thrown(Exception::SyntaxError));
        }
        buf.push(47);
        buf.extend_from_slice(flags);
        Compiled::new(0, &buf)?;
        Ok(buf)
    })?;
    Ok(c.heap.insert(raw)?)
}

fn object(c: &mut Invocation<'_>, raw: Handle) -> Step {
    let mut key = c.heap.buffer(9)?;
    key.extend("lastIndex".encode_utf16());
    let h = c.heap.regexp_dynamic(raw, key)?;
    if c.alternate_target.is_some_and(|t| t != c.callee) {
        c.heap.mark_derived_regexp(h)?;
    }
    if c.alternate_target.is_some()
        && let Some(p) = c.prototype
        && !c.heap.set_prototype(h, ruvex_heap::Prototype::Link(p))?
    {
        return Err(TYPE);
    }
    Ok(Some(Value::Object(h)))
}

pub(in crate::library) fn escape(c: &mut Invocation<'_>, input: Slot) -> Step {
    let len = c.string_length(input).ok_or(TYPE)?;
    let mut out = c
        .heap
        .buffer(len.checked_mul(6).ok_or(StorageError::Limit)?)?;
    let text = c.string_units(input).ok_or(TYPE)?;
    let mut i = 0;
    while i < len {
        let ch = text[i];
        let ascii = if ch <= 127 { ch as u8 } else { 0 };
        if (0xd800..=0xdbff).contains(&ch) && matches!(text.get(i + 1), Some(0xdc00..=0xdfff)) {
            out.extend_from_slice(&text[i..i + 2]);
            i += 2;
            continue;
        }
        let control = match ch {
            9 => Some(b't'),
            10 => Some(b'n'),
            11 => Some(b'v'),
            12 => Some(b'f'),
            13 => Some(b'r'),
            _ => None,
        };
        if let Some(code) = control {
            out.extend([92, u16::from(code)])
        } else if b"^$\\.*+?()[]{}|/".contains(&ascii) {
            out.extend([92, ch])
        } else if (i == 0 && ascii.is_ascii_alphanumeric())
            || b",-=<>#&!%:;@~'\"\x60".contains(&ascii)
            || matches!(ch,32|160|0x1680|0x2000..=0x200a|0x2028|0x2029|0x202f|0x205f|0x3000|0xfeff|0xd800..=0xdfff)
        {
            out.extend([92, if ch <= 255 { 120 } else { 117 }]);
            let digits = if ch <= 255 { 2 } else { 4 };
            for shift in (0..digits).rev() {
                out.push(u16::from(
                    b"0123456789abcdef"[usize::from((ch >> (4 * shift)) & 15u16)],
                ))
            }
        } else {
            out.push(ch)
        }
        i += 1;
    }
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(out)?,
    ))))
}
