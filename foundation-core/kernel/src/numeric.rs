//! Scalar queries and arithmetic without coercion. The caller decides how
//! to handle a missing numeric operand.
use crate::value::Scalar;

#[inline]
pub fn nullish(value: Scalar<'_>) -> bool {
    matches!(value, Scalar::Null | Scalar::Undefined)
}

#[inline]
pub fn number(value: Scalar<'_>) -> Option<f64> {
    match value {
        Scalar::Number(n) => Some(n),
        _ => None,
    }
}

/// Add two numbers with IEEE 754 binary64 semantics. A type miss leaves
/// both operands available for the caller's conversion or error path.
#[inline]
pub fn add(left: Scalar<'_>, right: Scalar<'_>) -> Option<f64> {
    add_projected(number(left), number(right))
}

/// Operands have already been projected from their owning cells. A type
/// miss remains observable without constructing a temporary tagged value.
#[inline]
pub fn add_projected(left: Option<f64>, right: Option<f64>) -> Option<f64> {
    Some(left? + right?)
}

/// Left-to-right binary64 sum skipping nonnumbers. Preserve negative zero
/// and leave even a signaling NaN untouched on a miss.
#[inline]
pub fn sum_projected(initial: f64, values: impl IntoIterator<Item = Option<f64>>) -> f64 {
    values
        .into_iter()
        .fold(initial, |acc, v| v.map_or(acc, |x| acc + x))
}

/// Visit each index once, skipping nonnumbers without reordering additions.
#[inline]
pub fn sum_indexed(
    initial: f64,
    range: core::ops::Range<usize>,
    mut read: impl FnMut(usize) -> Option<f64>,
) -> f64 {
    // A bounded inner loop lets the compiler overlap independent reads
    // while keeping a single floating-point dependency chain.
    const BLOCK: usize = 32;
    let mut acc = initial;
    let mut i = range.start;
    while range.end.saturating_sub(i) >= BLOCK {
        for j in 0..BLOCK {
            acc = read(i + j).map_or(acc, |x| acc + x);
        }
        i += BLOCK;
    }
    for j in i..range.end {
        acc = read(j).map_or(acc, |x| acc + x);
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::with_domain;
    use Scalar::*;
    use core::num::NonZeroU64;

    #[test]
    fn indexed_order_and_tail() {
        for n in [0, 1, 31, 32, 33, 63, 64, 65, 127] {
            let range = usize::MAX - n..usize::MAX;
            let mut next = range.start;
            let read = |i: usize| [Some(1e100), Some(-1e100), None, Some(1.)][i & 3];
            let actual = sum_indexed(-0., range.clone(), |i| {
                assert_eq!(i, next);
                next += 1;
                read(i)
            });
            assert_eq!(next, usize::MAX);
            assert_eq!(
                actual.to_bits(),
                sum_projected(-0., range.map(read)).to_bits()
            );
        }
        let end = 3;
        assert_eq!(sum_indexed(1., 4..end, |_| unreachable!()), 1.);
        for bits in [0x8000000000000000, 0x7ff0000000000001, 0xfff8000000001234] {
            assert_eq!(
                sum_indexed(f64::from_bits(bits), 0..65, |_| None).to_bits(),
                bits
            );
        }
    }

    #[test]
    fn projections_preserve_misses_and_signed_zero() {
        assert_eq!(add_projected(None, Some(1.)), None);
        assert_eq!(add_projected(Some(1.), None), None);
        assert_eq!(add_projected(None, None), None);
        assert_eq!(
            add_projected(Some(-0.), Some(-0.)).unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert!(
            add_projected(Some(f64::INFINITY), Some(f64::NEG_INFINITY))
                .unwrap()
                .is_nan()
        );
    }

    #[test]
    fn ordered_projection_skips_without_adding_zero() {
        for bits in [0x8000000000000000, 0x7ff0000000000001, 0xfff8000000001234] {
            assert_eq!(
                sum_projected(f64::from_bits(bits), [None, None]).to_bits(),
                bits
            );
        }
        assert_eq!(sum_projected(1e100, [None, Some(-1e100), Some(1.)]), 1.);
        assert!(sum_projected(f64::INFINITY, [Some(f64::NEG_INFINITY)]).is_nan());
    }

    #[test]
    fn missing_numbers_are_never_coerced() {
        with_domain(NonZeroU64::MIN, |domain| {
            let mut heap = domain.heap(1).unwrap();
            let id = heap.insert(1).unwrap();
            for value in [
                Undefined,
                Null,
                Bool(true),
                Bool(false),
                Object(id),
                String(id),
                Symbol(id),
                BigInt {
                    negative: false,
                    words: id,
                },
            ] {
                assert_eq!(nullish(value), value == Null || value == Undefined);
                assert_eq!(number(value), None);
                assert_eq!(add(value, Number(1.0)), None);
                assert_eq!(add(Number(1.0), value), None);
            }
        });
    }

    #[test]
    fn numbers_keep_binary64_semantics() {
        let sum = |a, b| add(Number(a), Number(b)).unwrap();
        assert_eq!(sum(1.25, -2.5), -1.25);
        assert_eq!(sum(-0.0, -0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sum(-0.0, 0.0).to_bits(), 0);
        assert_eq!(sum(f64::MAX, f64::MAX), f64::INFINITY);
        assert!(sum(f64::INFINITY, f64::NEG_INFINITY).is_nan());
        let payload = f64::from_bits(0xfffa_0000_0000_0042);
        assert!(!nullish(Number(payload)));
        assert_eq!(
            number(Number(payload)).unwrap().to_bits(),
            payload.to_bits()
        );
        assert!(sum(payload, 0.0).is_nan());
    }
}
