use ruvex_identity::Error;
use ruvex_storage::projection::Projection;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[test]
fn unequal_rows_preserve_order_and_budgets() {
    let mut p = Projection::<i32>::new(5, 5).unwrap();
    let bytes = p.retained_bytes();
    for _ in 0..2 {
        p.append(core::iter::empty()).unwrap();
    }
    assert_eq!(p.retained_bytes(), bytes);
    let mut empty = 0;
    p.for_each_row(|r| {
        assert!(r.is_empty());
        empty += 1;
    });
    assert_eq!(empty, 2);
    p.append([Ok(5), Ok(7)].into_iter()).unwrap();
    assert!(p.retained_bytes() >= bytes + 5 * size_of::<usize>());
    assert_eq!(p.append((0..4).map(Ok)), Err(Error::Limit));
    p.append(core::iter::empty()).unwrap();
    p.append((0..3).map(Ok)).unwrap();
    assert_eq!(p.append(core::iter::empty()), Err(Error::Limit));
    let mut visited = Vec::new();
    p.for_each_row(|r| visited.push(r.to_vec()));
    assert_eq!(visited, [vec![], vec![], vec![5, 7], vec![], vec![0, 1, 2]]);
    assert_eq!(p.rows().map(<[i32]>::to_vec).collect::<Vec<_>>(), visited);
}

#[test]
fn failed_rows_do_not_publish_or_consume_capacity() {
    let mut p = Projection::new(2, 4).unwrap();
    p.append([Ok(1), Ok(2)].into_iter()).unwrap();
    assert_eq!(
        p.append([Ok(3), Err(Error::Invalid)].into_iter()),
        Err(Error::Invalid)
    );
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = p.append((0..2).map(|i| {
            assert_eq!(i, 0);
            Ok(i)
        }));
    }));
    assert!(panic.is_err());
    p.append([Ok(3), Ok(4)].into_iter()).unwrap();
    let mut flat = Vec::new();
    p.for_each_row(|r| flat.extend_from_slice(r));
    assert_eq!(flat, [1, 2, 3, 4]);
}

struct WrongLength(std::ops::Range<i32>);
impl Iterator for WrongLength {
    type Item = Result<i32, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(Ok)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (2, Some(2))
    }
}
impl ExactSizeIterator for WrongLength {}

#[test]
fn invalid_size_hints_do_not_exceed_limits() {
    let mut p = Projection::new(1, 2).unwrap();
    for n in [1, 3] {
        assert_eq!(p.append(WrongLength(0..n)), Err(Error::Invalid));
        assert_eq!(p.rows().len(), 0);
    }
    p.append((1..3).map(Ok)).unwrap();
    assert_eq!(p.rows().next().unwrap(), [1, 2]);
}

#[test]
fn uniform_rows_match_append_order_including_partial_batches() {
    for width in 0..=16 {
        for count in 0..=17 {
            let mut p = Projection::new(count, width * count).unwrap();
            for i in 0..count {
                p.append((i * width..(i + 1) * width).map(Ok)).unwrap();
            }
            let mut visited = 0;
            p.for_each_row(|row| {
                let start = visited * width;
                assert!(row.iter().copied().eq(start..start + width));
                visited += 1;
            });
            assert_eq!(visited, count);
        }
    }
}
