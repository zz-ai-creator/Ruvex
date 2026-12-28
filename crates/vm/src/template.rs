//! One paid step per fragment pair. The two in-progress arrays are traced
//! as property effects. The realm only sees a fully frozen pair.
use super::*;
use ruvex_heap::{Attributes, Data, Resize};

pub(super) fn step(
    heap: &mut Heap,
    program: &crate::Code<'_>,
    site: u16,
    state: &mut objects::PropertyState,
) -> Result<Option<Slot>, Failure> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let key = [0, u16::from(b't'), site];
    let (cooked, raw) = match (state.keys, state.saved) {
        (None, None) => {
            if let Some(value) = heap.direct_value(registry, &key)? {
                return Ok(Some(value));
            }
            let cooked = heap.array()?;
            let raw = heap.array()?;
            state.keys = Some(cooked);
            state.saved = Some(Value::Object(raw));
            (cooked, raw)
        }
        (Some(cooked), Some(Value::Object(raw))) => (cooked, raw),
        _ => return Err(StorageError::Kind.into()),
    };
    let (table, base) = program.template_table(site).ok_or(StorageError::Kind)?;
    let index = state.cursor;
    let fixed = Attributes {
        configurable: false,
        writable: false,
        enumerable: true,
    };
    if index < table.len() / 2 {
        // The verifier requires both local IDs to precede the site.
        let spelling = base + table[index * 2];
        let text = base + table[index * 2 + 1];
        let value = if text == spelling {
            Value::Undefined
        } else {
            Value::String(Key::Literal(text))
        };
        for (array, item) in [
            (raw, Value::String(Key::Literal(spelling))),
            (cooked, value),
        ] {
            // A retry after a collection may encounter a committed first half.
            if heap.direct_index(array, index as u32)?.is_none() {
                heap.define_initial_key(
                    array,
                    alloc::borrow::Cow::Borrowed(&ruvex_heap::FieldName::index(index as u32)),
                    Data {
                        value: item,
                        attributes: fixed,
                    },
                )?;
            }
        }
        state.cursor += 1;
        return Ok(None);
    }
    let name = calls::word("raw")?;
    if heap.direct_value(cooked, &name)?.is_none() {
        heap.define_initial(
            cooked,
            name,
            Data {
                value: Value::Object(raw),
                attributes: Attributes {
                    enumerable: false,
                    ..fixed
                },
            },
        )?;
    }
    for array in [raw, cooked] {
        if heap.resize_step(array, index as u32, false)? != Resize::Complete(true) {
            return Err(StorageError::Kind.into());
        }
        heap.prevent_extensions(array)?;
    }
    let mut k = heap.buffer(key.len())?;
    k.extend(key);
    let result = Value::Object(cooked);
    heap.define_initial(registry, k, Data::ordinary(result))?;
    Ok(Some(result))
}
