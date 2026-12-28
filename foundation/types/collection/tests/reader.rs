use core::num::NonZeroU64;
use ruvex_collection::{Limits, Map, Primitives};
use ruvex_identity::{Error, with_domain};
use ruvex_value::{Mixed, Scalar};

#[test]
fn reader_respects_same_value_zero_and_validates_references() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut m = Map::<Mixed>::new(
            d,
            Limits {
                entries: 8,
                escapes: 0,
            },
        )
        .unwrap();
        let mut refs = d.heap(1).unwrap();
        let obj = Scalar::Object(refs.insert(()).unwrap());
        let nan = Scalar::Number(f64::NAN);
        let zero = Scalar::Number(0.0);
        m.set(&Primitives, nan, Scalar::Undefined).unwrap();
        m.set(&Primitives, zero, Scalar::Null).unwrap();
        {
            let mut r = m.reader();
            assert_eq!(
                r.read(&Primitives, nan),
                Ok((Some(Scalar::Undefined), false))
            );
            assert_eq!(
                r.read(&Primitives, Scalar::Number(-f64::NAN)),
                Ok((Some(Scalar::Undefined), true))
            );
            assert_eq!(r.read(&Primitives, obj), Err(Error::Invalid));
            assert_eq!(r.read(&Primitives, Scalar::Bool(false)), Ok((None, false)));
            assert_eq!(r.read(&Primitives, zero), Ok((Some(Scalar::Null), false)));
            assert_eq!(
                r.read(&Primitives, Scalar::Number(-0.0)),
                Ok((Some(Scalar::Null), true))
            );
            r.clear();
            assert!(!r.read(&Primitives, zero).unwrap().1);
        }
        m.delete(&Primitives, zero).unwrap();
        m.set(&Primitives, Scalar::Null, Scalar::Bool(false))
            .unwrap();
        assert_eq!(m.reader().read(&Primitives, zero), Ok((None, false)));
    });
}
