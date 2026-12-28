use core::num::NonZeroU64;
use ruvex_array::{Array, Limits};
use ruvex_identity::{Error, with_domain};
use ruvex_value::{Mixed, Scalar};
#[test]
fn sparse_reader_checks_index_and_cell_and_forgets_on_reborrow() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut a = Array::<Mixed>::new(
            d,
            Limits {
                dense: 4,
                sparse: 8,
                escapes: 1,
            },
        )
        .unwrap();
        a.set(0, Scalar::Undefined).unwrap();
        let bits = 0xffff_0000_0000_0001;
        a.set(8000, Scalar::Number(f64::from_bits(bits))).unwrap();
        {
            let mut r = a.reader();
            assert!(!r.read(8000).unwrap().1);
            assert_eq!(r.read(0), Ok((Some(Scalar::Undefined), false)));
            assert_eq!(r.read(1), Ok((None, false)));
            assert_eq!(r.read(9000), Ok((None, false)));
            assert_eq!(r.read(u32::MAX), Err(Error::Invalid));
            let (Some(Scalar::Number(n)), true) = r.read(8000).unwrap() else {
                panic!()
            };
            assert_eq!(n.to_bits(), bits);
            r.clear();
            assert!(!r.read(8000).unwrap().1);
        }
        a.delete(8000).unwrap();
        a.set(500, Scalar::Null).unwrap();
        let mut r = a.reader();
        assert_eq!(r.read(8000), Ok((None, false)));
        assert_eq!(r.read(500), Ok((Some(Scalar::Null), false)));
    });
}
