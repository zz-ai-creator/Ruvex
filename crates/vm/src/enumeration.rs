//! Enumerate produces an opaque cursor or undefined for a nullish source.
//! NextKey consumes one paid step. An empty string remains a valid result.
use super::*;
use ruvex_heap::{EnumerationStep, Scalar};

fn begin(
    heap: &mut Heap,
    program: &crate::Code<'_>,
    library: Option<&services::Library>,
    input: Slot,
) -> Result<Slot, Failure> {
    if matches!(input, Value::Undefined | Value::Null) {
        return Ok(Value::Undefined);
    }
    let Value::Object(object) = box_scope(heap, program, library, input)? else {
        unreachable!()
    };
    Ok(Value::Object(heap.start_enumeration(object)?))
}
pub(super) fn box_scope(
    heap: &mut Heap,
    program: &crate::Code<'_>,
    library: Option<&services::Library>,
    input: Slot,
) -> Result<Slot, Failure> {
    let missing = Failure::Unsupported(Feature::PrimitivePrototype);
    let object = match input {
        Value::Undefined | Value::Null => return Err(Failure::Thrown(Exception::TypeError)),
        Value::Object(owner) => owner,
        Value::String(key) => {
            if heap.realm().is_none() {
                (library.ok_or(missing)?.install)(heap)?;
            }
            let Value::Object(owner) = services::box_string(heap, program, key)? else {
                return Err(StorageError::Kind.into());
            };
            owner
        }
        _ => {
            let scalar = Scalar::from_value(input).ok_or(missing)?;
            let proto = (library.ok_or(missing)?.scalar_prototype)(heap, scalar)?;
            heap.scalar_object(scalar, proto)?
        }
    };
    Ok(Value::Object(object))
}

fn step(heap: &mut Heap, input: Slot) -> Result<Option<Slot>, Failure> {
    match input {
        Value::Undefined => Ok(Some(Value::Undefined)),
        Value::Object(cursor) => Ok(match heap.advance_enumeration(cursor)? {
            EnumerationStep::Pending => None,
            EnumerationStep::Done => Some(Value::Undefined),
            EnumerationStep::Key(key) => Some(Value::String(key)),
            _ => return Err(StorageError::Kind.into()),
        }),
        _ => Err(StorageError::Kind.into()),
    }
}

impl Task<'_> {
    pub(super) fn enumeration_step(
        &mut self,
        ins: ruvex_bytecode::Decoded,
    ) -> Result<Option<Slot>, Failure> {
        let input = self.frame.slots()[usize::from(ins.b)];
        if ins.op == Op::NextKey {
            return step(&mut self.strings, input);
        }
        if let (Some(h), Some(names)) = (self.calls.global, self.calls.names) {
            if self.library.is_none() && input == Value::Object(h) {
                return Ok(Some(Value::Object(
                    self.strings.enumerate_script_names(names, h)?,
                )));
            }
        }
        begin(&mut self.strings, &self.program, self.library, input).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn next_key_rejects_unbranded_values_and_tolerates_aliases() {
        for source in [Op::True, Op::NewObject, Op::Empty] {
            let program = Program::verify_literals(
                1,
                vec![
                    source.abc(0, 0, 0),
                    Op::NextKey.abc(0, 0, 0),
                    Op::Return.abc(0, 0, 0),
                ],
                vec![],
                vec![],
            )
            .unwrap();
            let mut task = Task::start(&program, 4096).unwrap();
            assert_eq!(
                task.resume(&mut 10),
                if source == Op::Empty {
                    Progress::Done(Value::Undefined)
                } else {
                    Progress::Failed(StorageError::Kind)
                }
            );
        }
    }
}
