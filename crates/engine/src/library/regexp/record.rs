//! Traced scratch fields for resumable RegExp methods.
use super::*;
pub(super) fn get(c: &Invocation<'_>, key: u16) -> Result<Slot, Failure> {
    Ok(c.heap
        .own(c.output.ok_or(UNKNOWN)?, &[key])?
        .ok_or(UNKNOWN)?
        .value)
}
pub(super) fn put(c: &mut Invocation<'_>, key: u16, v: Slot) -> Result<(), Failure> {
    let h = c.output.ok_or(UNKNOWN)?;
    let mut k = c.heap.buffer(1)?;
    k.push(key);
    if !c.heap.create_data_property(h, k, v)? {
        return Err(UNKNOWN);
    }
    Ok(())
}
pub(super) fn new_list(c: &mut Invocation<'_>, key: u16) -> Result<(), Failure> {
    let h = c.heap.array()?;
    put(c, key, Value::Object(h))
}
pub(super) fn object(v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(h) = v {
        Ok(h)
    } else {
        Err(TYPE)
    }
}
pub(super) fn number(c: &Invocation<'_>, key: u16) -> Result<usize, Failure> {
    if let Value::Number(n) = get(c, key)? {
        Ok(n as usize)
    } else {
        Err(UNKNOWN)
    }
}
pub(super) fn list(c: &Invocation<'_>, key: u16) -> Result<Handle, Failure> {
    object(get(c, key)?)
}
pub(super) fn len(c: &Invocation<'_>, key: u16) -> Result<u32, Failure> {
    Ok(c.heap.length(list(c, key)?)?.ok_or(UNKNOWN)?.value)
}
pub(super) fn at(c: &Invocation<'_>, key: u16, i: u32) -> Result<Slot, Failure> {
    c.heap.load_index(list(c, key)?, i)?.ok_or(UNKNOWN)
}
pub(super) fn push(c: &mut Invocation<'_>, key: u16, v: Slot) -> Result<(), Failure> {
    let h = list(c, key)?;
    standard::append(c.heap, h, v)?;
    Ok(())
}
pub(super) fn units<'a>(c: &'a Invocation<'_>, key: u16) -> Result<&'a [u16], Failure> {
    c.string_units(get(c, key)?).ok_or(UNKNOWN)
}
pub(super) fn read(
    c: &mut Invocation<'_>,
    h: Handle,
    key: &str,
    phase: u8,
) -> Result<bool, Failure> {
    let Some(v) = c.descriptor_field(h, key)? else {
        return Ok(false);
    };
    c.saved = Some(v.unwrap_or(Value::Undefined));
    c.phase = phase;
    Ok(true)
}
