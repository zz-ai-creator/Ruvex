//! Publish each family only when its prototype or global is first observed.
use super::*;
use ruvex_heap::Scalar;

pub fn scalar_prototype(heap: &mut Heap, value: Scalar) -> Result<Handle, StorageError> {
    if let Some(h) = heap.scalar_prototype(value) {
        return Ok(h);
    }
    install(heap)?;
    let (name, kind, initial, read, show) = match value {
        Scalar::Symbol(_) => return symbols::install_family(heap),
        Scalar::Number(_) => (
            "Number",
            Method::Number,
            Some(Scalar::Number(0.)),
            Method::NumberValue,
            Method::NumberToString,
        ),
        Scalar::Boolean(_) => (
            "Boolean",
            Method::Boolean,
            Some(Scalar::Boolean(false)),
            Method::BooleanValue,
            Method::BooleanToString,
        ),
        Scalar::BigInt { .. } => (
            "BigInt",
            Method::BigInt,
            None,
            Method::BigIntValue,
            Method::BigIntToString,
        ),
    };
    let ctor = callable(heap, name, 1, kind)?;
    let object = heap.realm().ok_or(StorageError::Kind)?.object;
    let proto = if let Some(data) = initial {
        heap.scalar_object(data, object)?
    } else {
        let h = heap.object()?;
        heap.set_prototype(h, Prototype::Link(object))?;
        h
    };
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    if kind == Method::Number {
        for (key, method) in [
            ("isFinite", Method::IsFinite),
            ("isInteger", Method::IsInteger),
            ("isNaN", Method::IsNaN),
            ("isSafeInteger", Method::IsSafeInteger),
        ] {
            declare(heap, ctor, key, 1, method)?;
        }
        declare(heap, ctor, "parseFloat", 1, Method::ParseFloat)?;
        declare(heap, ctor, "parseInt", 2, Method::ParseInt)?;
        for (key, n) in [
            ("MAX_VALUE", f64::MAX),
            ("MIN_VALUE", f64::from_bits(1)),
            ("NaN", f64::NAN),
            ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
            ("POSITIVE_INFINITY", f64::INFINITY),
            ("MAX_SAFE_INTEGER", 9007199254740991.),
            ("MIN_SAFE_INTEGER", -9007199254740991.),
            ("EPSILON", f64::EPSILON),
        ] {
            put(heap, ctor, key, Value::Number(n), FIXED)?;
        }
        for (key, method) in [
            ("toExponential", Method::NumberExponential),
            ("toFixed", Method::NumberFixed),
            ("toPrecision", Method::NumberPrecision),
        ] {
            declare(heap, proto, key, 1, method)?;
        }
    }
    if kind == Method::BigInt {
        symbols::tag(
            heap,
            heap.realm().ok_or(StorageError::Kind)?.registry,
            proto,
            "BigInt",
        )?;
        declare(heap, ctor, "asIntN", 2, Method::AsIntN)?;
        declare(heap, ctor, "asUintN", 2, Method::AsUintN)?;
        declare(heap, proto, "toLocaleString", 0, Method::BigIntLocale)?;
    }
    declare(
        heap,
        proto,
        "toString",
        u8::from(kind == Method::Number),
        show,
    )?;
    declare(heap, proto, "valueOf", 0, read)?;
    if kind == Method::Number {
        declare(heap, proto, "toLocaleString", 0, Method::NumberLocale)?;
    }
    heap.publish_scalar(proto, ctor, text(name)?, METHOD)?;
    Ok(proto)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publish_only_complete_families_and_keep_intrinsic_roots() {
        let mut heap = Heap::new(1 << 18);
        install(&mut heap).unwrap();
        let n = Scalar::Number(42.);
        let b = Scalar::Boolean(true);
        let base = heap.used();
        let global = heap.realm().unwrap().bindings;
        let key = text("Number").unwrap();
        assert!(heap.own(global, &key).unwrap().is_none());
        let p = scalar_prototype(&mut heap, n).unwrap();
        assert!(heap.scalar_prototype(b).is_none());
        let used = heap.used();
        assert_eq!(heap.scalar_data(p).unwrap(), Some(Scalar::Number(0.)));
        assert!(heap.delete(global, &key).unwrap());
        heap.collect(&[]).unwrap();
        assert_eq!(scalar_prototype(&mut heap, n).unwrap(), p);
        assert!(heap.own(global, &key).unwrap().is_none());
        let mut small = Heap::new(base + (used - base) / 2);
        install(&mut small).unwrap();
        assert_eq!(scalar_prototype(&mut small, n), Err(StorageError::Limit));
        assert!(small.scalar_prototype(n).is_none());
        assert!(
            small
                .own(small.realm().unwrap().bindings, &key)
                .unwrap()
                .is_none()
        );
        small.collect(&[]).unwrap();
        assert_eq!(small.used(), base);
    }
}
