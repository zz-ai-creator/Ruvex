use ruvex_text::{Flat, Limits, View};

#[test]
fn code_unit_indices_include_the_second_half_of_a_pair() {
    let view = View::Utf16(&[0xd800, 0xdc00, 0xd83d, 0xde00, 0xdbff, 0xdfff]);
    let expected = [0x10000, 0xdc00, 0x1f600, 0xde00, 0x10ffff, 0xdfff];
    for (index, point) in expected.into_iter().enumerate() {
        assert_eq!(view.code_point_at(index), Some(point));
    }
    assert_eq!(view.slice(2..3).unwrap().code_point_at(0), Some(0xd83d));
    assert_eq!(view.slice(3..4).unwrap().code_point_at(0), Some(0xde00));
    assert_eq!(view.code_point_at(view.len()), None);
    assert_eq!(view.code_point_at(usize::MAX), None);
}

#[test]
fn lone_surrogates_are_preserved_without_replacement() {
    let units = [0xdc00, 0xd800, 0xdbff, 0xe000, 0xffff, 0xdfff, 0xd800];
    let text = Flat::from_utf16(
        &units,
        Limits {
            max_len: units.len(),
            payload_bytes: 0,
        },
    )
    .unwrap();
    for (index, unit) in units.into_iter().enumerate() {
        assert_eq!(text.view().code_point_at(index), Some(u32::from(unit)));
    }
    assert_eq!(View::Utf16(&[]).code_point_at(0), None);
}

#[test]
fn latin1_storage_and_utf16_views_agree_at_every_byte() {
    let units: Vec<u16> = (0..=255).collect();
    let text = Flat::from_utf16(
        &units,
        Limits {
            max_len: units.len(),
            payload_bytes: units.len(),
        },
    )
    .unwrap();
    assert!(text.is_latin1());
    for index in 0..units.len() {
        assert_eq!(text.view().code_point_at(index), Some(index as u32));
        assert_eq!(View::Utf16(&units).code_point_at(index), Some(index as u32));
    }
    assert_eq!(text.view().code_point_at(usize::MAX), None);
    assert_eq!(View::Latin1(&[]).code_point_at(0), None);
}
