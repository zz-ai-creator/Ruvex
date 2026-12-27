use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, with_domain};
use ruvex_value::{Column, Layout, Mixed, NumberOp, Packed, Scalar, Wide};

struct Subtract;
impl NumberOp for Subtract {
    fn apply(self, x: f64, y: f64) -> f64 {
        x - y
    }
}

fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut c = Column::<L>::new(d, 0, 2, 1).unwrap();
    let n = Scalar::Number;
    c.set_register(0, n(47.0)).unwrap();
    c.set_register(1, n(5.0)).unwrap();
    c.binary(1, Subtract, 0, 1).unwrap();
    assert_eq!(c.register(1), Ok(n(42.0)));
    assert_eq!(c.binary(1, Subtract, 0, 2), Err(Error::Invalid));
    assert_eq!(c.register(1), Ok(n(42.0)));
    assert_eq!(c.push_reserved(n(0.0)), Err(Error::Limit));
    assert!(c.is_empty());
}

#[test]
fn external_operation_can_replace_arithmetic_without_an_operator_dependency() {
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Packed>(d);
        check::<Mixed>(d);
    });
}
