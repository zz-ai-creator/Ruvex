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
fn compact_bounds_preserve_fixed_zero_and_tracking() {
    let mut b = Block::new(8, Some(32), 32).unwrap();
    let fixed = View::new(&b, 8, Some(0), Width::Four).unwrap();
    let tracking = View::new(&b, 8, None, Width::Four).unwrap();
    assert_ne!(fixed.bounds(), tracking.bounds());
    let odd = View::new(&b, 1, Some(4), Width::Byte).unwrap();
    assert_eq!(odd.bounds().view(Width::Two), Err(Error::Misaligned));
    let short = View::new(&b, 0, Some(2), Width::Byte).unwrap();
    assert_eq!(short.bounds().view(Width::Four), Err(Error::Misaligned));
    for len in [7, 8, 11, 12, 31, 32] {
        b.resize(len, 64).unwrap();
        for v in [fixed, tracking] {
            let restored = v.bounds().view(v.width()).unwrap();
            assert_eq!(restored, v);
            assert_eq!(restored.range(&b), v.range(&b));
        }
    }
    assert_eq!(fixed.count(&b), Ok(0));
    assert_eq!(tracking.count(&b), Ok(6));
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

#[test]
fn shared_block_grows_without_detach_or_transfer() {
    let mut b = Block::new_shared(2, Some(6), 8).unwrap();
    b.bytes_mut().unwrap()[0] = 42;
    assert!(b.resize(1, 8).is_err());
    assert!(b.transfer(2, true, 8).is_err());
    b.detach();
    assert!(b.grow(1, 8).is_err());
    assert!(b.grow(7, 8).is_err());
    assert!(b.grow(6, 3).is_err());
    assert_eq!(b.bytes().unwrap(), &[42, 0]);
    b.grow(6, 8).unwrap();
    assert_eq!(b.bytes().unwrap(), &[42, 0, 0, 0, 0, 0]);
    assert!(Block::new_shared(2, None, 8).unwrap().grow(2, 8).is_err());
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn queue_order_survives_slot_reuse_cancellation_and_timeout() {
    let b = SharedBlock::new(16, None, 4096).unwrap();
    let first = b.subscribe(0, Width::Four, 0).unwrap().unwrap();
    let second = b.subscribe(0, Width::Eight, 0).unwrap().unwrap();
    drop(first);
    let last = b.subscribe(0, Width::Eight, 0).unwrap().unwrap();
    assert_eq!(b.notify(0, 1), 1);
    assert_eq!(second.poll(true), Some(true));
    assert_eq!(last.poll(false), None);
    assert_eq!(last.poll(true), Some(false));
    assert_eq!(b.notify(0, 1), 0);
    assert_eq!(last.poll(false), Some(false));
    b.write(0, &[1]).unwrap();
    assert!(b.subscribe(0, Width::Four, 0).unwrap().is_none());
    let mut tickets = alloc::vec::Vec::new();
    drop(second);
    drop(last);
    for _ in 0..32 {
        tickets.push(b.subscribe(8, Width::Four, 0).unwrap().unwrap());
    }
    assert!(matches!(b.subscribe(8, Width::Four, 0), Err(Error::Limit)));
    drop(tickets);
    assert_eq!(b.notify(8, usize::MAX), 0);
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn export_failure_preserves_views_and_success_uses_shared_growth() {
    let mut b = Block::new_shared(4, Some(2048), 4096).unwrap();
    b.write_at(0, &[42]).unwrap();
    let view = View::new(&b, 0, None, Width::Four).unwrap();
    assert!(matches!(b.export(128), Err(Error::Limit)));
    assert_eq!(view.read_bits(&b, 0), Ok(42));
    let handle = b.export(4096).unwrap();
    let mut peer = Block::import(handle);
    peer.grow(12, 4096).unwrap();
    assert_eq!(view.count(&b), Ok(3));
    assert_eq!(view.read_bits(&b, 2), Ok(0));
    assert_eq!(peer.update(0, Width::Four, Update::Add(1)), Ok(42));
    assert_eq!(view.read_bits(&b, 0), Ok(43));
}

#[test]
fn sealing_preserves_allocation_and_blocks_mutation() {
    let mut b = Block::from_bytes(alloc::vec![3, 2, 1], 3).unwrap();
    let original = b.bytes().unwrap().as_ptr();
    b.seal().unwrap();
    assert!(b.immutable());
    assert_eq!(b.bytes().unwrap().as_ptr(), original);
    assert_eq!(b.bytes_mut(), Err(Error::Fixed));
    assert_eq!(b.write_at(0, &[9]), Err(Error::Fixed));
    for op in [Update::Add(1), Update::CompareExchange(7, 8)] {
        assert_eq!(b.update(0, Width::Byte, op), Err(Error::Fixed));
    }
    assert!(matches!(b.transfer(2, true, 3), Err(Error::Fixed)));
    b.detach();
    assert_eq!(b.bytes().unwrap(), &[3, 2, 1]);
}

#[test]
fn only_attached_fixed_private_blocks_can_be_sealed() {
    let mut b = Block::new(0, None, 0).unwrap();
    b.detach();
    assert_eq!(b.seal(), Err(Error::Detached));
    assert_eq!(
        Block::new_shared(0, None, 0).unwrap().seal(),
        Err(Error::Fixed)
    );
    assert_eq!(Block::new(0, Some(0), 0).unwrap().seal(), Err(Error::Fixed));
}
