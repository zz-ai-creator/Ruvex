//! Lazy globals share the realm's ordinary, replaceable binding table.
use super::*;
use ruvex_heap::{Namespace, Scalar};

pub fn install_global(heap: &mut Heap, key: &[u16]) -> Result<(), StorageError> {
    let bindings = heap.realm().ok_or(StorageError::Kind)?.bindings;
    if heap.own(bindings, key)?.is_some() {
        return Ok(());
    }
    if key == b"Math".map(u16::from) {
        let math = heap.namespace(Namespace::Math)?;
        for (name, value) in [
            ("E", core::f64::consts::E),
            ("LN10", core::f64::consts::LN_10),
            ("LN2", core::f64::consts::LN_2),
            ("LOG10E", core::f64::consts::LOG10_E),
            ("LOG2E", core::f64::consts::LOG2_E),
            ("PI", core::f64::consts::PI),
            ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
            ("SQRT2", core::f64::consts::SQRT_2),
        ] {
            put(heap, math, name, Value::Number(value), FIXED)?;
        }
        use Method::*;
        for (name, arity, method) in [
            ("abs", 1, Abs),
            ("acos", 1, Acos),
            ("acosh", 1, Acosh),
            ("asin", 1, Asin),
            ("asinh", 1, Asinh),
            ("atan", 1, Atan),
            ("atanh", 1, Atanh),
            ("atan2", 2, Atan2),
            ("cbrt", 1, Cbrt),
            ("ceil", 1, Ceil),
            ("clz32", 1, Clz32),
            ("cos", 1, Cos),
            ("cosh", 1, Cosh),
            ("exp", 1, Exp),
            ("expm1", 1, Expm1),
            ("floor", 1, Floor),
            ("fround", 1, Fround),
            ("f16round", 1, F16round),
            ("hypot", 2, Hypot),
            ("imul", 2, Imul),
            ("log", 1, Log),
            ("log1p", 1, Log1p),
            ("log10", 1, Log10),
            ("log2", 1, Log2),
            ("max", 2, Max),
            ("min", 2, Min),
            ("pow", 2, Pow),
            ("random", 0, Random),
            ("round", 1, Round),
            ("sign", 1, Sign),
            ("sin", 1, Sin),
            ("sinh", 1, Sinh),
            ("sqrt", 1, Sqrt),
            ("sumPrecise", 1, SumPrecise),
            ("tan", 1, Tan),
            ("tanh", 1, Tanh),
            ("trunc", 1, Trunc),
        ] {
            declare(heap, math, name, arity, method)?;
        }
        symbols::tag(
            heap,
            heap.realm().ok_or(StorageError::Kind)?.registry,
            math,
            "Math",
        )?;
        // Publish only after the entire namespace is ready.
        put(heap, bindings, "Math", Value::Object(math), METHOD)?;
    } else if key == b"Uint8Array".map(u16::from) {
        let (ctor, _) = binary_constructor(heap, Method::Uint8Array)?;
        put(heap, bindings, "Uint8Array", Value::Object(ctor), METHOD)?;
    } else if key == b"ArrayBuffer".map(u16::from) || key == b"DataView".map(u16::from) {
        let (name, method) = if key == b"ArrayBuffer".map(u16::from) {
            ("ArrayBuffer", Method::ArrayBuffer)
        } else {
            ("DataView", Method::DataView)
        };
        let (ctor, _) = binary_constructor(heap, method)?;
        put(heap, bindings, name, Value::Object(ctor), METHOD)?;
    } else if key == b"Iterator".map(u16::from) {
        symbols::install_family(heap)?;
        let (ctor, _) = symbols::iterator_family(heap)?;
        put(heap, bindings, "Iterator", Value::Object(ctor), METHOD)?;
    } else if key == b"Symbol".map(u16::from) {
        symbols::install_family(heap)?;
    } else if key == b"Number".map(u16::from) {
        scalar_prototype(heap, Scalar::Number(0.))?;
    } else if key == b"BigInt".map(u16::from) {
        scalar_prototype(heap, Scalar::BIGINT_ZERO)?;
    } else if key == b"Boolean".map(u16::from) {
        scalar_prototype(heap, Scalar::Boolean(false))?;
    } else if key == b"isNaN".map(u16::from) {
        function(heap, bindings, "isNaN", 1, Method::GlobalNaN)?;
    } else if key == b"isFinite".map(u16::from) {
        function(heap, bindings, "isFinite", 1, Method::GlobalFinite)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_once_and_never_expose_partial_namespaces() {
        let mut heap = Heap::new(1 << 18);
        install(&mut heap).unwrap();
        let global = heap.realm().unwrap().bindings;
        let key = text("Math").unwrap();
        let base = heap.used();
        assert!(heap.own(global, &key).unwrap().is_none());
        install_global(&mut heap, &key).unwrap();
        let total = heap.used();
        heap.collect(&[]).unwrap();
        let Value::Object(math) = heap.own(global, &key).unwrap().unwrap().value else {
            panic!()
        };
        assert_eq!(heap.namespace_kind(math), Ok(Some(Namespace::Math)));
        assert_eq!(
            heap.own(math, &text("PI").unwrap())
                .unwrap()
                .unwrap()
                .attributes,
            FIXED
        );
        install_global(&mut heap, &key).unwrap();
        assert_eq!(heap.used(), total);
        let mut small = Heap::new(base + (total - base) / 2);
        install(&mut small).unwrap();
        assert_eq!(install_global(&mut small, &key), Err(StorageError::Limit));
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
