use super::*;
pub(super) mod constructor;
pub(super) mod matching;
mod record;
pub(super) mod replace;
pub(super) mod scan;
pub(super) mod statics;
use alloc::string::String;
use ruvex_heap::{Handle, PayloadKey};
use ruvex_regexp::{Error, Pattern};

fn failure(error: Error) -> Failure {
    match error {
        Error::Allocation => StorageError::Allocation.into(),
        Error::Budget => StorageError::Work.into(),
        Error::Limit => StorageError::Limit.into(),
        Error::Invalid | Error::Unsupported => UNKNOWN,
    }
}
fn field(c: &mut Invocation<'_>, h: Handle, name: &str, value: Slot) -> Result<(), Failure> {
    let mut key = c.heap.buffer(name.len())?;
    key.extend(name.encode_utf16());
    if !c.heap.create_data_property(h, key, value)? {
        return Err(TYPE);
    }
    Ok(())
}

pub(super) fn call(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let test = method == Method::RegExpTest;
    let input = if let Some(v) = c.saved {
        v
    } else {
        let Some(v) = c.string_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(v);
        v
    };
    if test {
        if c.phase == 1 {
            return match c.callback_result()? {
                Value::Null => Ok(Some(Value::Boolean(false))),
                Value::Object(_) => Ok(Some(Value::Boolean(true))),
                _ => Err(TYPE),
            };
        }
        if c.phase == 0 {
            let Some(exec) = c.descriptor_field(h, "exec")? else {
                return Ok(None);
            };
            if let Some(Value::Object(f)) = exec
                && c.heap.is_callable(f)?
                && c.heap.native(f)?.and_then(Method::resolve) != Some(Method::RegExpExec)
            {
                c.phase = 1;
                c.call_one(f, c.receiver, input);
                return Ok(None);
            }
            c.phase = 2;
        }
    }
    let Some(source) = c.heap.regexp_source(h)? else {
        return Err(TYPE);
    };
    let key = &[108, 97, 115, 116, 73, 110, 100, 101, 120];
    let last = c.heap.own(h, key)?.ok_or(StorageError::Kind)?.value;
    let Some(number) = c.number_step(last)? else {
        return Ok(None);
    };
    let Search {
        stateful,
        found,
        indices,
        groups,
        names,
    } = c.with_literal_work(
        source,
        input,
        |raw, text, work, cache: &mut LiteralCache| match source {
            PayloadKey::Literal(index) => cache.search(index, raw, text, number, test, work),
            PayloadKey::Dynamic(_) => cache.dynamic(raw, text, number, test, work),
            _ => Err(UNKNOWN),
        },
    )?;
    if stateful
        && !c.heap.replace_data(
            h,
            key,
            Value::Number(found.as_ref().map_or(0, |m| m.end) as f64),
        )?
    {
        return Err(TYPE);
    }
    if let Some(span) = &found
        && let Value::String(key) = input
    {
        let state = c.heap.regexp_statics();
        state.input = key;
        state.subject = key;
        state.span = span.clone();
        if groups.is_empty() {
            state.last = 0..0;
            state.captures.fill(0..0);
        } else {
            state.last = groups.last().cloned().flatten().unwrap_or_default();
            for (i, dest) in state.captures.iter_mut().enumerate() {
                *dest = groups.get(i).cloned().flatten().unwrap_or_default();
            }
        }
    }
    if test {
        return Ok(Some(Value::Boolean(found.is_some())));
    }
    materialize(
        c,
        input,
        Search {
            stateful,
            found,
            indices,
            groups,
            names,
        },
    )
}
fn materialize(c: &mut Invocation<'_>, input: Slot, result: Search) -> Step {
    let Search {
        found,
        indices,
        groups,
        names,
        ..
    } = result;
    let Some(range) = found else {
        return Ok(Some(Value::Null));
    };
    let start = range.start;
    let make_dictionary = |c: &mut Invocation<'_>| -> Result<Handle, Failure> {
        let object = c.heap.object()?;
        c.heap.set_prototype(object, ruvex_heap::Prototype::Null)?;
        Ok(object)
    };
    let named = (!names.is_empty())
        .then(|| make_dictionary(c))
        .transpose()?;
    let named_indices = (indices && named.is_some())
        .then(|| make_dictionary(c))
        .transpose()?;
    let mut labels = names.into_iter().peekable();
    let array = c.heap.array()?;
    let positions = if indices { Some(c.heap.array()?) } else { None };
    for (i, span) in core::iter::once(Some(range)).chain(groups).enumerate() {
        let mut part = Value::Undefined;
        let mut pair = Value::Undefined;
        if let Some(span) = span {
            if positions.is_some() {
                let p = c.heap.array()?;
                field(c, p, "0", Value::Number(span.start as f64))?;
                field(c, p, "1", Value::Number(span.end as f64))?;
                pair = Value::Object(p);
            }
            part = if span.is_empty() {
                Value::String(PayloadKey::Empty)
            } else if span.start == 0 && Some(span.end) == c.string_length(input) {
                input
            } else {
                let mut selected = c.heap.buffer(span.len())?;
                selected.extend_from_slice(&c.string_units(input).ok_or(StorageError::Kind)?[span]);
                Value::String(PayloadKey::Dynamic(c.heap.insert(selected)?))
            };
        }
        if labels.peek().is_some_and(|(number, _)| *number == i) {
            let (_, key) = labels.next().ok_or(StorageError::Kind)?;
            let object = named.ok_or(StorageError::Kind)?;
            // Insert on the first declaration to preserve key order. Only a
            // participating alternative can overwrite an earlier value.
            if c.heap.own(object, &key)?.is_none() || !matches!(part, Value::Undefined) {
                if let Some(indices) = named_indices {
                    let mut label = c.heap.buffer(key.len())?;
                    label.extend_from_slice(&key);
                    if !c.heap.create_data_property(indices, label, pair)? {
                        return Err(TYPE);
                    }
                }
                if !c.heap.create_data_property(object, key, part)? {
                    return Err(TYPE);
                }
            }
        }
        if !array_result::define(c, array, i as u64, part, false)? {
            return Err(TYPE);
        }
        if let Some(list) = positions
            && !array_result::define(c, list, i as u64, pair, false)?
        {
            return Err(TYPE);
        }
    }
    field(c, array, "index", Value::Number(start as f64))?;
    field(c, array, "input", input)?;
    field(
        c,
        array,
        "groups",
        named.map_or(Value::Undefined, Value::Object),
    )?;
    if let Some(list) = positions {
        field(
            c,
            list,
            "groups",
            named_indices.map_or(Value::Undefined, Value::Object),
        )?;
        field(c, array, "indices", Value::Object(list))?;
    }
    Ok(Some(Value::Object(array)))
}

// The generic method observes Get and ToString separately for both
// properties, including mutations performed by the first coercion.
fn display(c: &mut Invocation<'_>, h: Handle) -> Step {
    loop {
        let value = if c.phase == 1 {
            Value::Object(c.prototype.ok_or(UNKNOWN)?)
        } else {
            let name = if c.saved.is_none() { "source" } else { "flags" };
            let Some(v) = c.descriptor_field(h, name)? else {
                return Ok(None);
            };
            let v = v.unwrap_or(Value::Undefined);
            if let Value::Object(o) = v {
                c.prototype = Some(o);
                c.phase = 1;
            }
            v
        };
        let Some(text) = c.string_step(value)? else {
            return Ok(None);
        };
        c.prototype = None;
        c.phase = 0;
        if let Some(source) = c.saved {
            let n = c
                .string_length(source)
                .ok_or(UNKNOWN)?
                .checked_add(c.string_length(text).ok_or(UNKNOWN)?)
                .and_then(|n| n.checked_add(2))
                .ok_or(StorageError::Limit)?;
            let mut buf = c.heap.buffer(n)?;
            for part in [source, text] {
                buf.push(47);
                buf.extend_from_slice(c.string_units(part).ok_or(UNKNOWN)?);
            }
            return Ok(Some(Value::String(PayloadKey::Dynamic(
                c.heap.insert(buf)?,
            ))));
        }
        c.saved = Some(text);
    }
}

pub(super) fn describe(c: &mut Invocation<'_>, method: Method) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    if method == Method::RegExpText {
        return display(c, h);
    }
    const FLAGS: [(&str, Method, u8); 8] = [
        ("hasIndices", Method::RegExpHasIndices, b'd'),
        ("global", Method::RegExpGlobal, b'g'),
        ("ignoreCase", Method::RegExpIgnoreCase, b'i'),
        ("multiline", Method::RegExpMultiline, b'm'),
        ("dotAll", Method::RegExpDotAll, b's'),
        ("unicode", Method::RegExpUnicode, b'u'),
        ("unicodeSets", Method::RegExpUnicodeSets, b'v'),
        ("sticky", Method::RegExpSticky, b'y'),
    ];
    if method == Method::RegExpFlags {
        while let Some(&(name, _, _)) = FLAGS.get(c.cursor) {
            let Some(value) = c.descriptor_field(h, name)? else {
                return Ok(None);
            };
            if value.is_some_and(|v| c.truthy(v)) {
                c.length |= 1 << c.cursor;
            }
            c.cursor += 1;
        }
        let mut result = c.heap.buffer(8)?;
        for (i, (_, _, ch)) in FLAGS.iter().enumerate() {
            if c.length & (1 << i) != 0 {
                result.push(u16::from(*ch));
            }
        }
        return Ok(Some(Value::String(if result.is_empty() {
            PayloadKey::Empty
        } else {
            PayloadKey::Dynamic(c.heap.insert(result)?)
        })));
    }
    let Some(source) = c.heap.regexp_source(h)? else {
        let registry = c.heap.realm().ok_or(StorageError::Kind)?.registry;
        if c.heap
            .own(registry, &b"RegExp".map(u16::from))?
            .is_some_and(|d| matches!(d.value,Value::Object(p) if p==h))
        {
            if method == Method::RegExpSource {
                let mut v = c.heap.buffer(4)?;
                v.extend("(?:)".encode_utf16());
                return Ok(Some(Value::String(PayloadKey::Dynamic(c.heap.insert(v)?))));
            }
            return Ok(Some(Value::Undefined));
        }
        return Err(TYPE);
    };
    let raw = c.string_units(Value::String(source)).ok_or(UNKNOWN)?;
    let cut = raw
        .iter()
        .rposition(|&ch| ch == 47)
        .filter(|&i| i > 0)
        .ok_or(UNKNOWN)?;
    if let Some((_, _, ch)) = FLAGS.iter().find(|(_, m, _)| *m == method) {
        return Ok(Some(Value::Boolean(
            raw[cut + 1..].contains(&u16::from(*ch)),
        )));
    }
    let mut buf = c.heap.buffer(cut - 1)?;
    buf.extend_from_slice(&c.string_units(Value::String(source)).ok_or(UNKNOWN)?[1..cut]);
    Ok(Some(Value::String(if buf.is_empty() {
        PayloadKey::Empty
    } else {
        PayloadKey::Dynamic(c.heap.insert(buf)?)
    })))
}

// Direct mapping bounds retained code to four entries of at most 64 KiB.
// Cache keys are pool indices in a single immutable program. Mutable lastIndex,
// descriptors, inputs and match results always belong to the current call.
#[derive(Default)]
struct LiteralCache {
    entries: [Option<Compiled>; 4],
    // Keep a separate, bounded value key. No managed handles or mutable
    // properties survive a call, even if the original object is collected.
    dynamic: alloc::vec::Vec<(alloc::vec::Vec<u16>, Compiled)>,
    dynamic_bytes: usize,
    scratch: ruvex_regexp::Scratch,
}
struct Compiled {
    index: u16,
    pattern: Pattern,
    stateful: bool,
    indices: bool,
}
impl Compiled {
    fn new(index: u16, raw: &[u16]) -> Result<Self, Failure> {
        let mut literal = String::new();
        literal
            .try_reserve(raw.len() * 3)
            .map_err(|_| StorageError::Allocation)?;
        for unit in char::decode_utf16(raw.iter().copied()) {
            literal.push(unit.map_err(|_| UNKNOWN)?);
        }
        let (body, flags) = literal
            .strip_prefix('/')
            .and_then(|s| s.rsplit_once('/'))
            .ok_or(UNKNOWN)?;
        Ok(Self {
            index,
            pattern: Pattern::compile(body, flags).map_err(|e| {
                if matches!(e, Error::Invalid) {
                    Failure::Thrown(Exception::SyntaxError)
                } else {
                    failure(e)
                }
            })?,
            stateful: flags.contains(['g', 'y']),
            indices: flags.contains('d'),
        })
    }
}

#[derive(Debug, PartialEq, Default)]
struct Search {
    stateful: bool,
    found: Option<core::ops::Range<usize>>,
    indices: bool,
    groups: alloc::vec::Vec<Option<core::ops::Range<usize>>>,
    names: alloc::vec::Vec<(usize, alloc::vec::Vec<u16>)>,
}
impl LiteralCache {
    fn search(
        &mut self,
        index: u16,
        raw: &[u16],
        text: &[u16],
        number: f64,
        test: bool,
        work: &mut u64,
    ) -> Result<Search, Failure> {
        // Keep charging the logical source cost on hits and misses alike.
        *work = work
            .checked_sub(raw.len() as u64)
            .ok_or(StorageError::Work)?;
        let slot = &mut self.entries[usize::from(index) % 4];
        let temporary;
        let compiled = if slot.as_ref().is_some_and(|item| item.index == index) {
            slot.as_ref().ok_or(StorageError::Kind)?
        } else {
            let item = Compiled::new(index, raw)?;
            if item.pattern.reserved_bytes() <= 64 * 1024 {
                slot.insert(item)
            } else {
                temporary = item;
                &temporary
            }
        };
        Self::run(compiled, text, number, test, work, &mut self.scratch)
    }
    fn dynamic(
        &mut self,
        raw: &[u16],
        text: &[u16],
        number: f64,
        test: bool,
        work: &mut u64,
    ) -> Result<Search, Failure> {
        *work = work
            .checked_sub(raw.len() as u64)
            .ok_or(StorageError::Work)?;
        let temp;
        let item = if let Some((_, item)) =
            self.dynamic.iter().find(|(key, _)| key.as_slice() == raw)
        {
            item
        } else {
            let compiled = Compiled::new(0, raw)?;
            if compiled.pattern.reserved_bytes() + core::mem::size_of_val(raw) <= 64 * 1024 {
                let mut key = alloc::vec::Vec::new();
                key.try_reserve_exact(raw.len())
                    .map_err(|_| StorageError::Allocation)?;
                key.extend_from_slice(raw);
                // Evict on insertion only. Alternating short expressions share
                // the same total key and bytecode budget as one large one.
                let bytes = key.capacity() * 2 + compiled.pattern.reserved_bytes();
                if bytes > 64 * 1024 {
                    temp = compiled;
                    &temp
                } else {
                    while self.dynamic.len() >= 4 || self.dynamic_bytes + bytes > 64 * 1024 {
                        let (old, entry) = self.dynamic.remove(0);
                        self.dynamic_bytes -= old.capacity() * 2 + entry.pattern.reserved_bytes();
                    }
                    self.dynamic
                        .try_reserve_exact(1)
                        .map_err(|_| StorageError::Allocation)?;
                    self.dynamic.push((key, compiled));
                    self.dynamic_bytes += bytes;
                    &self.dynamic.last().ok_or(StorageError::Kind)?.1
                }
            } else {
                temp = compiled;
                &temp
            }
        };
        Self::run(item, text, number, test, work, &mut self.scratch)
    }
    fn run(
        compiled: &Compiled,
        text: &[u16],
        number: f64,
        test: bool,
        work: &mut u64,
        scratch: &mut ruvex_regexp::Scratch,
    ) -> Result<Search, Failure> {
        let start = if compiled.stateful {
            number as usize
        } else {
            0
        };
        let mut groups = alloc::vec::Vec::new();
        let found = if !compiled.pattern.has_captures() {
            compiled
                .pattern
                .find_with_scratch(text, start, work, scratch)
        } else {
            compiled
                .pattern
                .find_captures(text, start, work, scratch, &mut groups)
        };
        if scratch.reserved_bytes() > 128 * 1024 {
            *scratch = Default::default();
        }
        let found = found.map_err(failure)?;
        let mut names = alloc::vec::Vec::new();
        if !test && found.is_some() {
            let entries = compiled.pattern.names();
            names
                .try_reserve_exact(entries.len())
                .map_err(|_| StorageError::Allocation)?;
            for (number, label) in entries {
                let mut key = alloc::vec::Vec::new();
                key.try_reserve_exact(label.len())
                    .map_err(|_| StorageError::Allocation)?;
                key.extend(label.encode_utf16());
                names.push((number, key));
            }
        }
        Ok(Search {
            names,
            stateful: compiled.stateful,
            found,
            groups,
            indices: compiled.indices,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    #[test]
    fn dynamic_keys_include_flags_and_preserve_fuel() {
        let mut cache = LiteralCache::default();
        let raw: Vec<_> = "/a/g".encode_utf16().collect();
        let other: Vec<_> = "/a/y".encode_utf16().collect();
        let mut budget = 10000;
        let first = cache
            .dynamic(&raw, &[98, 97], 0., false, &mut budget)
            .unwrap();
        let cost = 10000 - budget;
        assert_eq!(first.found, Some(1..2));
        assert_eq!(
            cache
                .dynamic(&raw, &[98, 97], 0., false, &mut budget)
                .unwrap(),
            first
        );
        assert_eq!(10000 - budget, 2 * cost);
        assert!(
            cache
                .dynamic(&other, &[98, 97], 0., false, &mut budget)
                .unwrap()
                .found
                .is_none()
        );
        assert_eq!(cache.dynamic.last().unwrap().0, other);
        for ch in 'b'..='z' {
            let source = [47, ch as u16, 47];
            cache
                .dynamic(&source, &[97], 0., true, &mut budget)
                .unwrap();
            assert!(cache.dynamic.len() <= 4 && cache.dynamic_bytes <= 64 * 1024);
        }
        assert_eq!(cache.dynamic.len(), 4);
        assert_eq!(cache.dynamic[0].0, [47, 119, 47]);
    }
    #[test]
    fn cache_is_bounded_and_charges_each_call() {
        let mut cache = LiteralCache::default();
        let raw = "/a+/g".encode_utf16().collect::<Vec<_>>();
        let text = [97, 97, 98];
        let mut fuel = 10000;
        let start = fuel;
        assert_eq!(
            cache.search(0, &raw, &text, 0.0, true, &mut fuel),
            Ok(Search {
                stateful: true,
                found: Some(0..2),
                ..Default::default()
            })
        );
        let cold = start - fuel;
        let warm = fuel;
        assert_eq!(
            cache.search(0, &raw, &text, 0.0, true, &mut fuel),
            Ok(Search {
                stateful: true,
                found: Some(0..2),
                ..Default::default()
            })
        );
        assert_eq!(warm - fuel, cold);
        assert!(
            cache
                .search(0, &raw, &text, 0.0, true, &mut (cold - 1))
                .is_err()
        );
        assert_eq!(
            cache.search(0, &raw, &text, 2.0, true, &mut fuel),
            Ok(Search {
                stateful: true,
                found: None,
                ..Default::default()
            })
        );
        let other = "/b/".encode_utf16().collect::<Vec<_>>();
        assert_eq!(
            cache.search(4, &other, &text, 0.0, true, &mut fuel),
            Ok(Search {
                stateful: false,
                found: Some(2..3),
                ..Default::default()
            })
        );
        assert_eq!(
            cache.search(0, &raw, &text, 1.0, true, &mut fuel),
            Ok(Search {
                stateful: true,
                found: Some(1..2),
                ..Default::default()
            })
        );
    }
    #[test]
    fn oversized_patterns_leave_no_retained_scratch() {
        let mut cache = LiteralCache::default();
        let large = alloc::format!("/{}/", "x".repeat(4096))
            .encode_utf16()
            .collect::<Vec<_>>();
        assert_eq!(
            cache.search(0, &large, &[], 0.0, true, &mut 5000),
            Ok(Search {
                stateful: false,
                found: None,
                ..Default::default()
            })
        );
        assert!(cache.entries[0].is_none());
        assert_eq!(cache.scratch.reserved_bytes(), 0);
    }
}
