use super::*;

#[test]
fn fixed_and_resizable_constructors_enforce_bounds_before_allocating() {
    let mut fixed = Block::new(7, None, 7).unwrap();
    assert_eq!(fixed.bytes(), Ok([0; 7].as_slice()));
    assert_eq!(fixed.resize(7, 16), Err(Error::Fixed));
    assert_eq!(fixed.max_byte_length(), 7);
    assert_eq!(Block::new(8, Some(7), 0).unwrap_err(), Error::OutOfBounds);
    assert_eq!(Block::new(9, None, 8).unwrap_err(), Error::Limit);
    if usize::BITS > 53 {
        assert_eq!(
            Block::new(0, Some(usize::MAX), 16).unwrap_err(),
            Error::OutOfBounds
        );
    }
    let r = Block::new(0, Some(65536), 0).unwrap();
    assert!(r.resizable());
    assert_eq!(r.reserved(), 0);
    assert!(!r.detached());
}

#[test]
fn grow_shrink_restore_and_detach() {
    let mut b = Block::new(9, Some(16), 32).unwrap();
    let bytes = View::new(&b, 0, None, Width::Byte).unwrap();
    let words = View::new(&b, 4, None, Width::Four).unwrap();
    let fixed = View::new(&b, 4, Some(1), Width::Four).unwrap();
    let empty = View::new(&b, 4, Some(0), Width::Byte).unwrap();
    assert!(words.tracks_length());
    assert!(!fixed.tracks_length());
    assert_eq!(words.count(&b), Ok(1));
    fixed.write(&mut b, 0, &[1, 2, 3, 4]).unwrap();
    assert_eq!(bytes.read(&b, 5), Ok([2].as_slice()));
    b.resize(6, 32).unwrap();
    assert_eq!(words.count(&b), Ok(0));
    assert_eq!(fixed.count(&b), Err(Error::OutOfBounds));
    b.resize(12, 32).unwrap();
    assert_eq!(words.count(&b), Ok(2));
    assert_eq!(fixed.read(&b, 0), Ok([1, 2, 0, 0].as_slice()));
    b.resize(4, 32).unwrap();
    assert_eq!(empty.range(&b), Ok(4..4));
    assert_eq!(words.range(&b), Ok(4..4));
    b.resize(3, 32).unwrap();
    assert_eq!(empty.range(&b), Err(Error::OutOfBounds));
    assert_eq!(words.range(&b), Err(Error::OutOfBounds));
    b.resize(0, 0).unwrap();
    assert_eq!(bytes.range(&b), Ok(0..0));
    assert_eq!(b.reserved(), 0);
    b.detach();
    assert!(b.detached());
    assert!(b.resizable());
    assert_eq!(b.max_byte_length(), 0);
    assert_eq!(b.bytes(), Err(Error::Detached));
    assert_eq!(bytes.range(&b), Err(Error::Detached));
    assert_eq!(b.resize(1, 32), Err(Error::Detached));
    assert_eq!(b.transfer(0, false, 0).unwrap_err(), Error::Detached);
}

#[test]
fn transfer_failure_preserves_source_and_success_moves_ownership() {
    let mut a = Block::new(4, Some(8), 32).unwrap();
    a.bytes_mut().unwrap().copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(a.transfer(9, false, 32).unwrap_err(), Error::OutOfBounds);
    assert_eq!(a.transfer(7, false, 10).unwrap_err(), Error::Limit);
    assert_eq!(a.bytes().unwrap(), [1, 2, 3, 4]);
    let mut b = a.transfer(6, false, 32).unwrap();
    assert!(a.detached());
    assert_eq!(a.reserved(), 0);
    assert_eq!(b.max_byte_length(), 8);
    assert_eq!(b.bytes().unwrap(), [1, 2, 3, 4, 0, 0]);
    let mut c = b.transfer(9, true, 32).unwrap();
    assert!(b.detached());
    assert!(!c.resizable());
    assert_eq!(c.max_byte_length(), 9);
    assert_eq!(c.bytes().unwrap(), [1, 2, 3, 4, 0, 0, 0, 0, 0]);
    let d = c.transfer(2, false, 32).unwrap();
    assert!(!d.resizable());
    assert_eq!(d.bytes().unwrap(), [1, 2]);
}

#[test]
fn alignment_overflow_and_failed_writes() {
    let mut b = Block::new(7, None, 16).unwrap();
    assert_eq!(
        View::new(&b, 1, Some(0), Width::Two),
        Err(Error::Misaligned)
    );
    assert_eq!(View::new(&b, 2, None, Width::Two), Err(Error::Misaligned));
    assert_eq!(View::new(&b, 8, None, Width::Byte), Err(Error::OutOfBounds));
    assert_eq!(
        View::new(&b, 0, Some(usize::MAX), Width::Eight),
        Err(Error::OutOfBounds)
    );
    let v = View::new(&b, 2, Some(2), Width::Two).unwrap();
    assert_eq!(v.read(&b, usize::MAX), Err(Error::OutOfBounds));
    assert_eq!(v.write(&mut b, 0, &[1]), Err(Error::OutOfBounds));
    assert_eq!(v.write(&mut b, 2, &[1, 2]), Err(Error::OutOfBounds));
    assert_eq!(b.bytes().unwrap(), [0; 7]);
}

#[test]
fn lengths_round_down_for_all_tracking_views() {
    for width in [Width::Byte, Width::Two, Width::Four, Width::Eight] {
        let mut b = Block::new(32, Some(32), 80).unwrap();
        let step = width as usize;
        for start in (0..=32).step_by(step) {
            let t = View::new(&b, start, None, width).unwrap();
            let f = View::new(&b, start, Some((32 - start) / step), width).unwrap();
            for size in 0..=32 {
                b.resize(size, 80).unwrap();
                assert_eq!(
                    t.count(&b),
                    size.checked_sub(start)
                        .map(|n| n / step)
                        .ok_or(Error::OutOfBounds)
                );
                assert_eq!(f.range(&b).is_ok(), size == 32);
                for i in 0..=32 / step {
                    assert_eq!(t.read(&b, i).is_ok(), start + (i + 1) * step <= size);
                }
            }
        }
    }
}
