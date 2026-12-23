//! Branded references and weakly held keys.
use super::*;
use ruvex_heap::Handle;

pub(super) fn target(c: &mut Invocation<'_>, v: Slot) -> Result<Handle, Failure> {
    match v {
        Value::Object(h) => Ok(h),
        Value::Symbol(id)
            if matches!(
                symbols::call(c, v, Method::SymbolKeyFor)?,
                Some(Value::Undefined)
            ) =>
        {
            Ok(id.into())
        }
        _ => Err(TYPE),
    }
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    if method == Method::WeakRefDeref {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        return Ok(Some(c.heap.dereference(h)?.ok_or(TYPE)?));
    }
    if matches!(
        method,
        Method::RegistryRegister | Method::RegistryUnregister
    ) {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        if !c.heap.is_finalization_registry(h)? {
            return Err(TYPE);
        }
        let key = target(c, first)?;
        if method == Method::RegistryUnregister {
            return Ok(Some(Value::Boolean(c.heap.unregister_target(h, key)?)));
        }
        let held = c.argument(1)?;
        if held == first {
            return Err(TYPE);
        }
        let token = match c.argument(2)? {
            Value::Undefined => None,
            v => Some(target(c, v)?),
        };
        c.heap.register_target(h, key, held, token)?;
        return Ok(Some(Value::Undefined));
    }
    if !c.construct {
        return Err(TYPE);
    }
    let finalizer = method == Method::RegistryCtor;
    let target = if finalizer {
        let Value::Object(h) = first else {
            return Err(TYPE);
        };
        if !c.heap.is_callable(h)? {
            return Err(TYPE);
        }
        h
    } else {
        target(c, first)?
    };
    let custom = if let Some(t) = c.alternate_target {
        let Some(p) = c.property_field(t, &b"prototype".map(u16::from))? else {
            return Ok(None);
        };
        p
    } else {
        None
    };
    let proto = match custom {
        Some(Value::Object(p)) => p,
        _ => in_target_realm(c, |heap| standard::reference_family(heap, finalizer))?.1,
    };
    Ok(Some(Value::Object(if finalizer {
        c.heap.finalization_registry(proto, target)?
    } else {
        c.heap.weak_reference(proto, target)?
    })))
}
