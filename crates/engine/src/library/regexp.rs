use super::*;
pub(super) mod constructor;
pub(super) mod matching;
mod record;
pub(super) mod replace;
pub(super) mod scan;
pub(super) mod statics;
use alloc::collections::VecDeque;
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

// Only inline the current realm's intrinsic. A foreign executor must
// update its own match statics and create exceptions in its own realm.
fn needs_exec_call(c: &Invocation<'_>, f: Handle) -> Result<bool, Failure> {
    Ok(c.heap.is_callable(f)?
        && (c.heap.native(f)?.and_then(Method::resolve) != Some(Method::RegExpExec)
            || !c.heap.created_in_current_realm(f)?))
}

pub(super) fn call(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let test = method == Method::RegExpTest;
    // exec requires a RegExp before ToString. Generic test must instead
    // coerce the input and consult the receiver's potentially custom exec.
    let direct = if test {
        None
    } else {
        Some(c.heap.regexp_source(h)?.ok_or(TYPE)?)
    };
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
                && needs_exec_call(c, f)?
            {
                c.phase = 1;
                c.call_one(f, c.receiver, input);
                return Ok(None);
            }
            c.phase = 2;
        }
    }
    let source = match direct {
        Some(source) => source,
        None => c.heap.regexp_source(h)?.ok_or(TYPE)?,
    };
    let key = &[108, 97, 115, 116, 73, 110, 100, 101, 120];
    // ToLength may suspend while a getter or conversion hook overwrites
    // lastIndex. Keep the original object rooted until conversion completes.
    let last = if let Some(original) = c.prototype {
        Value::Object(original)
    } else {
        let value = c.heap.own(h, key)?.ok_or(StorageError::Kind)?.value;
        if let Value::Object(original) = value {
            c.prototype = Some(original);
        }
        value
    };
    let Some(number) = c.number_step(last)? else {
        return Ok(None);
    };
    c.prototype = None;
    let metered_hits = c.metered_literal_hits();
    let Search {
        stateful,
        found,
        indices,
        mut groups,
        names,
    } = c.with_literal_work(
        source,
        input,
        |raw, text, work, cache: &mut LiteralCache| match source.kind() {
            ruvex_heap::PayloadKind::Literal(index) => {
                cache.metered_hits = metered_hits;
                cache.search(index, raw, text, number, test, work)
            }
            ruvex_heap::PayloadKind::Dynamic(_) => cache.dynamic(raw, text, number, test, work),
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
    let result = if test {
        Ok(Some(Value::Boolean(found.is_some())))
    } else {
        materialize(c, input, found, indices, &mut groups, names)
    };
    if groups.capacity() != 0 {
        c.literal_cache::<LiteralCache>()?.scratch.recycle(groups);
    }
    result
}

type Captures = alloc::vec::Vec<Option<core::ops::Range<usize>>>;
type Labels = alloc::vec::Vec<(usize, alloc::vec::Vec<u16>)>;

fn materialize(
    c: &mut Invocation<'_>,
    input: Slot,
    found: Option<core::ops::Range<usize>>,
    indices: bool,
    groups: &mut Captures,
    names: Labels,
) -> Step {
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
    for (i, span) in core::iter::once(Some(range))
        .chain(groups.drain(..))
        .enumerate()
    {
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
        // Only read the internal flags if all inherited accessors are intact.
        // A suspended getter may have changed the prototype before returning.
        if c.phase == 0 {
            c.phase = 1;
            if let Some(source) = c.heap.regexp_source(h)?
                && let ruvex_heap::Prototype::Link(proto) = c.heap.prototype(h)?
                && !c.heap.is_proxy(proto)?
                && let Some(realm) = c.heap.realm()
                && c.heap
                    .own(realm.registry, &b"RegExp".map(u16::from))?
                    .is_some_and(|d| d.value == Value::Object(proto))
            {
                let mut intact = true;
                for &(name, expected, _) in &FLAGS {
                    let mut key = [0u16; 12];
                    for (unit, b) in key.iter_mut().zip(name.bytes()) {
                        *unit = u16::from(b);
                    }
                    let key = &key[..name.len()];
                    if c.heap.member(h, key)?.is_some()
                        || !matches!(c.heap.member(proto,key)?.map(|d|d.value),
                            Some(ruvex_heap::Member::Accessor(a)) if a.get().map(|f| c.heap.native(f)).transpose()?.flatten().and_then(Method::resolve)==Some(expected))
                    {
                        intact = false;
                        break;
                    }
                }
                if intact {
                    let raw = c.string_units(Value::String(source)).ok_or(UNKNOWN)?;
                    let cut = raw.iter().rposition(|&u| u == 47).ok_or(UNKNOWN)?;
                    let mut mask = 0;
                    for (i, (_, _, ch)) in FLAGS.iter().enumerate() {
                        if raw[cut + 1..].contains(&u16::from(*ch)) {
                            mask |= 1 << i;
                        }
                    }
                    c.length = mask;
                    c.cursor = FLAGS.len();
                }
            }
        }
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

// A short associative table keeps colliding pool indices independent.
// Bound retained pattern storage to 256 KiB and each pattern to 64 KiB.
// Cache keys are pool indices in a single immutable program. Mutable lastIndex,
// descriptors, inputs and match results always belong to the current call.
#[derive(Default)]
struct LiteralCache {
    metered_hits: bool,
    entries: VecDeque<Compiled>,
    literal_bytes: usize,
    // Keep a separate, bounded value key. No managed handles or mutable
    // properties survive a call, even if the original object is collected.
    dynamic: VecDeque<(alloc::vec::Vec<u16>, Compiled)>,
    dynamic_bytes: usize,
    scratch: MatchScratch,
}

#[derive(Default)]
struct MatchScratch {
    matcher: ruvex_regexp::Scratch,
    groups: Captures,
}

impl MatchScratch {
    fn reserved_bytes(&self) -> usize {
        self.matcher.reserved_bytes()
            + self.groups.capacity() * core::mem::size_of::<Option<core::ops::Range<usize>>>()
    }

    fn recycle(&mut self, mut groups: Captures) {
        groups.clear();
        self.groups = groups;
        if self.reserved_bytes() > 128 * 1024 {
            self.groups = Captures::new();
        }
    }
}
struct Compiled {
    index: u16,
    pattern: Pattern,
    stateful: bool,
    indices: bool,
}
impl Compiled {
    fn new(index: u16, raw: &[u16]) -> Result<Self, Failure> {
        // Most short patterns fit in a temporary UTF-8 window. The parser
        // borrows it only for compilation, never for the cached program.
        let mut bytes = [0u8; 64];
        if let Some(span) = bytes.get_mut(..raw.len())
            && raw.iter().all(|&u| u < 128)
        {
            for (byte, &unit) in span.iter_mut().zip(raw) {
                *byte = unit as u8;
            }
            return Self::compile(index, core::str::from_utf8(span).map_err(|_| UNKNOWN)?);
        }
        let mut literal = String::new();
        if raw.iter().all(|&u| u < 128) {
            literal
                .try_reserve_exact(raw.len())
                .map_err(|_| StorageError::Allocation)?;
            literal.extend(raw.iter().map(|&u| char::from(u as u8)));
        } else {
            literal
                .try_reserve(raw.len() * 3)
                .map_err(|_| StorageError::Allocation)?;
            let flags = raw
                .rsplit(|&v| v == u16::from(b'/'))
                .next()
                .ok_or(UNKNOWN)?;
            let unicode = flags.contains(&u16::from(b'u')) || flags.contains(&u16::from(b'v'));
            let mut remaining = raw.len();
            for unit in char::decode_utf16(raw.iter().copied()) {
                remaining -= 1;
                match unit {
                    Ok(ch) => literal.push(ch),
                    Err(err) => {
                        // Only the compiler input is UTF-8. Keep the original
                        // UTF-16 pattern for source reflection and cache keys.
                        let slashes = literal.bytes().rev().take_while(|&v| v == b'\\').count();
                        if slashes % 2 != 0 {
                            if unicode {
                                return Err(Failure::Thrown(Exception::SyntaxError));
                            }
                            literal.pop();
                        }
                        // Braces prevent merging with an adjacent escaped
                        // surrogate when the original pair was not contiguous.
                        literal
                            .try_reserve(8 + remaining * 3)
                            .map_err(|_| StorageError::Allocation)?;
                        literal.push_str(if unicode { "\\u{" } else { "\\u" });
                        for shift in [12, 8, 4, 0] {
                            let digit = (err.unpaired_surrogate() >> shift) & 15;
                            literal.push(b"0123456789abcdef"[usize::from(digit)] as char);
                        }
                        if unicode {
                            literal.push('}');
                        }
                    }
                }
            }
        }
        Self::compile(index, &literal)
    }

    fn compile(index: u16, literal: &str) -> Result<Self, Failure> {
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
    const MAX_LITERALS: usize = 8;

    fn search(
        &mut self,
        index: u16,
        raw: &[u16],
        text: &[u16],
        number: f64,
        test: bool,
        work: &mut u64,
    ) -> Result<Search, Failure> {
        let cached = self.entries.iter().find(|item| item.index == index);
        // The pool index uniquely identifies immutable source in this task.
        // Pay for a full table probe on a hit, capped at the original cost.
        let cost = if self.metered_hits && cached.is_some() {
            raw.len().min(Self::MAX_LITERALS)
        } else {
            raw.len()
        };
        *work = work.checked_sub(cost as u64).ok_or(StorageError::Work)?;
        let temporary;
        let compiled = if let Some(hit) = cached {
            hit
        } else {
            let item = Compiled::new(index, raw)?;
            let bytes = item.pattern.reserved_bytes();
            if bytes <= 64 * 1024 {
                // Evict only on insertion. Repeated matches never rearrange
                // compiled programs or retain input references.
                while self.entries.len() >= Self::MAX_LITERALS
                    || self.literal_bytes + bytes > 256 * 1024
                {
                    self.literal_bytes -= self
                        .entries
                        .pop_front()
                        .ok_or(StorageError::Kind)?
                        .pattern
                        .reserved_bytes();
                }
                self.entries
                    .try_reserve_exact(1)
                    .map_err(|_| StorageError::Allocation)?;
                self.entries.push_back(item);
                self.literal_bytes += bytes;
                self.entries.back().ok_or(StorageError::Kind)?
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
                        let (old, entry) = self.dynamic.pop_front().ok_or(StorageError::Kind)?;
                        self.dynamic_bytes -= old.capacity() * 2 + entry.pattern.reserved_bytes();
                    }
                    self.dynamic
                        .try_reserve_exact(1)
                        .map_err(|_| StorageError::Allocation)?;
                    self.dynamic.push_back((key, compiled));
                    self.dynamic_bytes += bytes;
                    &self.dynamic.back().ok_or(StorageError::Kind)?.1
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
        scratch: &mut MatchScratch,
    ) -> Result<Search, Failure> {
        let start = if compiled.stateful {
            number as usize
        } else {
            0
        };
        let mut groups = Captures::new();
        let found = if !compiled.pattern.has_captures() {
            compiled
                .pattern
                .find_with_scratch(text, start, work, &mut scratch.matcher)
        } else {
            groups = core::mem::take(&mut scratch.groups);
            compiled
                .pattern
                .find_captures(text, start, work, &mut scratch.matcher, &mut groups)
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
    fn capture_storage_reuses_capacity_without_reusing_values_or_work() {
        let mut cache = LiteralCache::default();
        let raw: Vec<_> = "/(a)|(b)/".encode_utf16().collect();
        let mut work = 10000;
        let first = cache.search(0, &raw, &[97], 0., true, &mut work).unwrap();
        let ptr = first.groups.as_ptr();
        assert_eq!(first.groups, [Some(0..1), None]);
        cache.scratch.recycle(first.groups);
        let mut fresh = LiteralCache::default();
        let mut control = work;
        let second = cache.dynamic(&raw, &[98], 0., false, &mut work).unwrap();
        assert_eq!(second.groups.as_ptr(), ptr);
        assert_eq!(second.groups, [None, Some(0..1)]);
        assert_eq!(
            second,
            fresh.dynamic(&raw, &[98], 0., false, &mut control).unwrap()
        );
        assert_eq!(work, control);
        cache.scratch.recycle(Vec::with_capacity(
            128 * 1024 / core::mem::size_of::<Option<core::ops::Range<usize>>>() + 1,
        ));
        assert_eq!(cache.scratch.groups.capacity(), 0);
    }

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
        assert_eq!(cache.dynamic.back().unwrap().0, other);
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
    fn scratch_and_owned_pattern_sources_agree_at_the_boundary() {
        for n in [60, 61, 62, 63, 64, 65, 128] {
            for unit in [97, 0x03bb] {
                let text = alloc::vec![unit; n];
                let mut literal = alloc::vec![47];
                literal.extend_from_slice(&text);
                literal.extend_from_slice(&[47, 103]);
                let mut cache = LiteralCache::default();
                let mut work = 1_000_000;
                let a = cache
                    .search(0, &literal, &text, 0., true, &mut work)
                    .unwrap();
                let b = cache.dynamic(&literal, &text, 0., true, &mut work).unwrap();
                assert_eq!(a.found, Some(0..n));
                assert!(a.stateful);
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn metered_hits_keep_match_cost_and_pay_again_after_eviction() {
        let mut cache = LiteralCache {
            metered_hits: true,
            ..Default::default()
        };
        let raw = "/[abcdefghijk]/".encode_utf16().collect::<Vec<_>>();
        let mut remaining = 10000;
        for i in 0..=8 {
            cache
                .search(i, &raw, &[97], 0., true, &mut remaining)
                .unwrap();
            if i == 0 {
                let cold = 10000 - remaining;
                let warm = cold - raw.len() as u64 + 8;
                assert!(
                    cache
                        .search(0, &raw, &[97], 0., true, &mut (warm - 1))
                        .is_err()
                );
                cache
                    .search(0, &raw, &[97], 0., true, &mut { warm })
                    .unwrap();
            }
        }
        assert!(cache.search(0, &raw, &[97], 0., true, &mut 8).is_err());
        assert!(!cache.entries.iter().any(|entry| entry.index == 0));
        // Identical UTF-16 contents do not grant a dynamic value an index.
        let before = remaining;
        cache
            .dynamic(&raw, &[97], 0., true, &mut remaining)
            .unwrap();
        let cost = before - remaining;
        assert!(cost > raw.len() as u64);
        assert!(
            cache
                .dynamic(&raw, &[97], 0., true, &mut (cost - 1))
                .is_err()
        );
        let mut exact = cost;
        cache.dynamic(&raw, &[97], 0., true, &mut exact).unwrap();
        assert_eq!(exact, 0);
    }
    #[test]
    fn literal_keys_remain_distinct_across_repeated_evictions() {
        let mut cache = LiteralCache::default();
        let mut work = 2_000_000;
        for i in 0u16..300 {
            for key in [i, i.saturating_sub(4), i] {
                let raw = alloc::format!("/^{key}$/")
                    .encode_utf16()
                    .collect::<Vec<_>>();
                let text = alloc::format!("{key}").encode_utf16().collect::<Vec<_>>();
                let result = cache
                    .search(key * 2, &raw, &text, 0., true, &mut work)
                    .unwrap();
                assert_eq!(result.found, Some(0..text.len()));
            }
        }
    }

    #[test]
    fn literal_indices_share_capacity_without_aliasing() {
        let mut cache = LiteralCache::default();
        let mut fuel = 1_000_000;
        for i in 0..12 {
            let raw = alloc::format!("/{i}/").encode_utf16().collect::<Vec<_>>();
            cache.search(4 * i, &raw, &[], 0., true, &mut fuel).unwrap();
            assert_eq!(cache.entries.len(), usize::from(i + 1).min(8));
        }
        let large = alloc::format!("/{}/", "x".repeat(512))
            .encode_utf16()
            .collect::<Vec<_>>();
        for i in 100..110 {
            cache.search(i, &large, &[], 0., true, &mut fuel).unwrap();
            assert!(cache.literal_bytes <= 256 * 1024);
            assert_eq!(
                cache.literal_bytes,
                cache
                    .entries
                    .iter()
                    .map(|e| e.pattern.reserved_bytes())
                    .sum::<usize>()
            );
        }
        assert!(cache.literal_bytes > 0);
        assert!(cache.entries.len() < 8, "{}", cache.literal_bytes);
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
        assert!(cache.entries.is_empty());
        assert_eq!(cache.scratch.reserved_bytes(), 0);
    }
}
