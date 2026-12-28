use ruvex_typed::{Buffer, Endian, Kind, Region, Snapshot};
#[test]
fn reusable_overlap_matches_a_fresh_copy_and_refuses_excess() {
    let mut x = Buffer::new(128, 128).unwrap();
    let mut y = Buffer::new(128, 128).unwrap();
    let mut snapshot = Snapshot::new(64);
    for n in [64, 13, 3, 32, 64] {
        for (i, b) in x.as_bytes_mut().iter_mut().enumerate() {
            *b = (i + n) as u8
        }
        y.as_bytes_mut().copy_from_slice(x.as_bytes());
        let src = Region::new(Kind::Uint8, Endian::Little, 0, n);
        let dst = Region::new(Kind::Uint16, Endian::Big, 0, n);
        let original = x.as_bytes().to_vec();
        assert!(
            x.copy_with_snapshot(dst, src, &mut Snapshot::new(n - 1))
                .is_err()
        );
        assert_eq!(x.as_bytes(), original);
        x.copy_with_snapshot(dst, src, &mut snapshot).unwrap();
        y.copy(dst, src, n).unwrap();
        assert_eq!(x.as_bytes(), y.as_bytes());
        assert_eq!(snapshot.retained_bytes(), 64);
    }
}
