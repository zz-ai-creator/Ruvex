//! Read options in observable order before validating the current view.
//! Non-throwing chunks remain committed on a later syntax failure.
use super::*;
use ruvex_heap::{Data, PayloadKey};
use standard::octets::{self, Last};

const SYNTAX: Failure = Failure::Thrown(Exception::SyntaxError);

fn option(c: &mut Invocation<'_>, opts: Slot, name: &str) -> Result<Option<Slot>, Failure> {
    match opts {
        Value::Undefined => Ok(Some(Value::Undefined)),
        Value::Object(o) => Ok(c
            .descriptor_field(o, name)?
            .map(|v| v.unwrap_or(Value::Undefined))),
        _ => Err(TYPE),
    }
}

fn matches_name(c: &Invocation<'_>, v: Slot, name: &str) -> bool {
    c.string_units(v)
        .is_some_and(|u| u.iter().copied().eq(name.encode_utf16()))
}

pub(in crate::library) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    let static_method = matches!(method, FromBase64 | FromHex);
    let encode = matches!(method, ToHex | ToBase64);
    let hex = matches!(method, FromHex | ToHex | SetFromHex);
    let receiver = if static_method {
        None
    } else {
        let h = object(c.receiver)?;
        if c.heap.element(h)? != Some(ruvex_heap::Element::Uint8)
            || (!encode && c.heap.immutable_view(h)?)
        {
            return Err(TYPE);
        }
        Some(h)
    };
    if !encode && !matches!(first, Value::String(_)) {
        return Err(TYPE);
    }
    let mut last = Last::Loose;
    let mut omit = false;
    if !hex {
        let opts = if encode { first } else { c.argument(1)? };
        if c.cursor == 0 {
            let Some(v) = option(c, opts, "alphabet")? else {
                return Ok(None);
            };
            c.length = if matches!(v, Value::Undefined) || matches_name(c, v, "base64") {
                0
            } else if matches_name(c, v, "base64url") {
                1
            } else {
                return Err(TYPE);
            };
            c.cursor = 1;
            return Ok(None);
        }
        if encode {
            let Some(v) = option(c, opts, "omitPadding")? else {
                return Ok(None);
            };
            omit = c.truthy(v);
        } else {
            let Some(v) = option(c, opts, "lastChunkHandling")? else {
                return Ok(None);
            };
            last = if matches!(v, Value::Undefined) || matches_name(c, v, "loose") {
                Last::Loose
            } else if matches_name(c, v, "strict") {
                Last::Strict
            } else if matches_name(c, v, "stop-before-partial") {
                Last::Stop
            } else {
                return Err(TYPE);
            };
        }
    }
    let url = c.length == 1;
    let view = if let Some(h) = receiver {
        let r = c.heap.view_range(h)?.ok_or(TYPE)?;
        let b = c.heap.view_buffer(h)?.ok_or(TYPE)?;
        if encode {
            let block = c.heap.block(b)?.ok_or(TYPE)?;
            let mut snapshot = alloc::vec::Vec::new();
            let data = if block.external() {
                if r.len() > c.heap.available() {
                    return Err(StorageError::Limit.into());
                }
                snapshot
                    .try_reserve_exact(r.len())
                    .map_err(StorageError::from)?;
                snapshot.resize(r.len(), 0);
                block.read_into(r.start, &mut snapshot).map_err(|_| TYPE)?;
                &snapshot[..]
            } else {
                &block.bytes().map_err(|_| TYPE)?[r]
            };
            let text = octets::encode(
                data,
                hex,
                url,
                omit,
                c.heap.available().saturating_sub(snapshot.capacity()),
            )?;
            return Ok(Some(Value::String(PayloadKey::Dynamic(
                c.heap.insert(text)?,
            ))));
        }
        Some((b, r))
    } else {
        None
    };
    let max = view.as_ref().map_or(usize::MAX, |(_, r)| r.len());
    let input = c.string_units(first).ok_or(TYPE)?;
    let budget = c.heap.available();
    let decoded = if hex {
        octets::decode_hex(input, max, budget)?
    } else {
        octets::decode(input, url, last, max, budget)?
    };
    if let Some((b, r)) = view {
        let n = decoded.bytes.len();
        c.heap.write_buffer(b, r.start, &decoded.bytes[..n])?;
        if decoded.invalid {
            return Err(SYNTAX);
        }
        drop(decoded.bytes);
        let result = c.heap.object()?;
        for (name, number) in [("read", decoded.read), ("written", n)] {
            let mut key = c.heap.buffer(name.len())?;
            key.extend(name.encode_utf16());
            c.heap
                .define_initial(result, key, Data::ordinary(Value::Number(number as f64)))?;
        }
        Ok(Some(Value::Object(result)))
    } else {
        if decoded.invalid {
            return Err(SYNTAX);
        }
        let (_, parent) = standard::binary_constructor(c.heap, ArrayBuffer)?;
        let (_, proto) = standard::binary_constructor(c.heap, Uint8Array)?;
        let b = c.heap.buffer_from_bytes(parent, decoded.bytes)?;
        Ok(Some(Value::Object(
            c.heap.indexed_bytes(proto, b, 0, None)?,
        )))
    }
}
