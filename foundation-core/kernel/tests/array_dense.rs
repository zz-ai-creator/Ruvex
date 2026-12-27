use Scalar::{Bool, Null, Number, Undefined};
use core::num::NonZeroU64;
use ruvex_kernel::{
    array::{Array, Limits},
    identity::{Domain, Error, with_domain},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};

const WORD: u32 = usize::BITS;

fn dense_and_sparse<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let limits = Limits {
        dense: WORD + 3,
        sparse: 2,
        escapes: 0,
    };
    let mut a = Array::<L>::new(d, limits).unwrap();
    for i in 0..WORD {
        assert_eq!(a.push(Number(f64::from(i))), Ok(i + 1));
    }
    a.delete(0).unwrap();
    a.delete(WORD - 1).unwrap();
    a.set(WORD + 1, Null).unwrap();
    assert_eq!(a.sparse_len(), 1);
    // The adjacent write grows the dense range and promotes an existing sparse
    // entry. Neither of the holes in the original range should be filled.
    a.set(WORD, Bool(false)).unwrap();
    assert_eq!((a.dense_len(), a.sparse_len()), ((WORD + 3) as usize, 0));
    assert_eq!(a.populated(), WORD as usize);
    assert_eq!(a.get(0), Ok(None));
    assert_eq!(a.get(WORD - 1), Ok(None));
    assert_eq!(a.get(WORD + 1), Ok(Some(Null)));
    for i in 1..WORD - 1 {
        assert_eq!(a.get(i), Ok(Some(Number(f64::from(i)))));
    }
    a.set(WORD - 1, Undefined).unwrap();
    a.set(0, Undefined).unwrap();
    assert_eq!(a.get(0), Ok(Some(Undefined)));
    assert_eq!(a.populated(), a.len() as usize);
    for i in WORD + 2..WORD + 5 {
        assert_eq!(a.push(Number(f64::from(i))), Ok(i + 1));
    }
    assert_eq!(a.sparse_len(), 2);
    assert_eq!(a.push(Undefined), Err(Error::Limit));
    assert_eq!(a.len(), WORD + 5);
    a.set(WORD + 4, Bool(true)).unwrap();
    assert_eq!(a.populated(), a.len() as usize);
    assert_eq!(a.get(WORD + 4), Ok(Some(Bool(true))));

    // Reuse the same dense capacity after truncation and extension.
    a.set_len(WORD - 2).unwrap();
    a.set_len(WORD + 1).unwrap();
    assert_eq!(a.push(Undefined), Ok(WORD + 2));
    assert_eq!(a.get(WORD + 1), Ok(Some(Undefined)));
    for i in (WORD - 2..=WORD).rev() {
        assert_eq!(a.has(i), Ok(false));
        a.set(i, Null).unwrap();
        a.set(i, Bool(true)).unwrap();
    }
    assert_eq!(a.populated(), a.len() as usize);
    for i in WORD - 2..=WORD {
        assert_eq!(a.get(i), Ok(Some(Bool(true))));
    }
}

#[test]
fn dense_prefix_survives_holes_promotion_and_refill() {
    with_domain(NonZeroU64::MIN, |d| {
        dense_and_sparse::<Wide>(d);
        dense_and_sparse::<Packed>(d);
        dense_and_sparse::<Mixed>(d);
    });
}

fn rejected<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let limits = Limits {
        dense: WORD + 3,
        sparse: 1,
        escapes: 1,
    };
    let mut a = Array::<L>::new(d, limits).unwrap();
    let payload = 0xffff_0000_0000_0123;
    let other = Number(f64::from_bits(payload + 1));
    a.push(Number(f64::from_bits(payload))).unwrap();
    for _ in 1..WORD {
        a.push(Null).unwrap();
    }
    assert_eq!(a.set(1, other), Err(Error::Limit));
    assert_eq!(a.get(1), Ok(Some(Null)));
    assert_eq!(a.push(other), Err(Error::Limit));
    assert_eq!(
        (a.dense_len(), a.populated()),
        (WORD as usize, WORD as usize)
    );
    assert_eq!(a.len(), WORD);
    assert_eq!(a.get(WORD), Ok(None));
    // A failed growth may have reserved words. Remove a live value
    // and then successfully grow into the reserve.
    assert_eq!(a.delete(1), Ok(true));
    assert_eq!(a.has(1), Ok(false));
    assert_eq!(a.get(WORD - 1), Ok(Some(Null)));
    assert_eq!(a.push(Undefined), Ok(WORD + 1));
    assert_eq!(a.push(other), Err(Error::Limit));
    assert_eq!(a.len(), WORD + 1);
    assert_eq!(a.has(WORD + 1), Ok(false));
    let Some(Number(x)) = a.get(0).unwrap() else {
        panic!("lost numeric root");
    };
    assert_eq!(x.to_bits(), payload);
    a.delete(0).unwrap();
    assert_eq!(a.push(other), Ok(WORD + 2));
    assert_eq!(a.escapes(), 1);
}

#[test]
fn failed_dense_writes_preserve_the_prefix_and_escaped_values() {
    with_domain(NonZeroU64::MIN, |d| {
        rejected::<Packed>(d);
        rejected::<Mixed>(d);
    });
}

#[test]
fn sparse_append_at_the_last_index_checks_the_length_boundary() {
    with_domain(NonZeroU64::MIN, |d| {
        let limits = Limits {
            dense: 1,
            sparse: 2,
            escapes: 0,
        };
        let mut a = Array::<Wide>::new(d, limits).unwrap();
        a.push(Bool(true)).unwrap();
        a.set_len(u32::MAX - 2).unwrap();
        assert_eq!(a.push(Undefined), Ok(u32::MAX - 1));
        assert_eq!(a.push(Null), Ok(u32::MAX));
        assert_eq!(a.push(Bool(false)), Err(Error::Limit));
        assert_eq!(a.set(u32::MAX, Bool(false)), Err(Error::Invalid));
        assert_eq!(a.get(u32::MAX), Err(Error::Invalid));
        assert_eq!(a.get(u32::MAX - 1), Ok(Some(Null)));
        assert_eq!(a.get(u32::MAX - 2), Ok(Some(Undefined)));
        assert_eq!(a.get(0), Ok(Some(Bool(true))));
        assert_eq!(a.populated(), 3);
    });
}
