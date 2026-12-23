//! Annex B accessor methods use internal property operations. Do not
//! consult replaceable Object or Reflect methods on the global object.
use super::*;

const DEFINED: u8 = 10;
const DESCRIPTOR: u8 = 11;
const PARENT: u8 = 12;

pub(in crate::library) fn run(c: &mut Invocation<'_>, op: Method) -> Step {
    use Method::*;
    let define = matches!(op, DefineGetter | DefineSetter);
    let name = if matches!(op, DefineGetter | LookupGetter) {
        "get"
    } else {
        "set"
    };
    match c.phase {
        DEFINED => {
            c.callback_result()?;
            return Ok(Some(Value::Undefined));
        }
        DESCRIPTOR => {
            match c.callback_result()? {
                Value::Object(desc) => {
                    // A data descriptor shadows all inherited accessors.
                    // Never consult the descriptor object's prototype.
                    let key = if name == "get" { b"get" } else { b"set" };
                    let v = c
                        .heap
                        .own(desc, &key.map(u16::from))?
                        .map_or(Value::Undefined, |d| d.value);
                    return Ok(Some(v));
                }
                Value::Undefined => {
                    let owner = c.output.ok_or(UNKNOWN)?;
                    let f = standard::internal_method(c.heap, ReflectGetPrototypeOf)?;
                    c.call_one(f, Value::Undefined, Value::Object(owner));
                    c.phase = PARENT;
                    return Ok(None);
                }
                _ => return Err(UNKNOWN),
            }
        }
        PARENT => match c.callback_result()? {
            Value::Null => return Ok(Some(Value::Undefined)),
            Value::Object(h) => c.output = Some(h),
            _ => return Err(UNKNOWN),
        },
        _ => {
            let owner = array_text::receiver(c)?;
            if define {
                let accessor = c.argument(1)?;
                method(c, Some(accessor))?.flatten().ok_or(TYPE)?;
                let desc = c.heap.object()?;
                c.heap.set_prototype(desc, Prototype::Null)?;
                for (field, v) in [
                    (name, accessor),
                    ("enumerable", Value::Boolean(true)),
                    ("configurable", Value::Boolean(true)),
                ] {
                    let mut key = c.heap.buffer(field.len())?;
                    key.extend(field.encode_utf16());
                    c.heap.define_initial(desc, key, Data::ordinary(v))?;
                }
                let f = standard::internal_method(c.heap, DefineProperty)?;
                c.call_three(
                    f,
                    Value::Undefined,
                    [Value::Object(owner), c.argument(0)?, Value::Object(desc)],
                );
                c.phase = DEFINED;
                return Ok(None);
            }
            let Some(key) = c.name_step(c.argument(0)?)? else {
                return Ok(None);
            };
            c.saved = Some(match key {
                PropertyKey::Symbol(s) => Value::Symbol(s),
                PropertyKey::Text(t) => {
                    Value::String(ruvex_heap::PayloadKey::Dynamic(c.heap.insert(t)?))
                }
            });
        }
    }
    let f = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
    c.call_two(
        f,
        Value::Undefined,
        [
            Value::Object(c.output.ok_or(UNKNOWN)?),
            c.saved.ok_or(UNKNOWN)?,
        ],
    );
    c.phase = DESCRIPTOR;
    Ok(None)
}
