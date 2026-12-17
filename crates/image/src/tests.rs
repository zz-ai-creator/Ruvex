use super::*;
use alloc::{string::String, vec};
use ruvex_bytecode::{Fault, Op::*};

#[test]
fn handler_intervals_rebuilt_only_from_valid_words() {
    let p = Program::verify_literals(
        2,
        vec![
            Guard.branch(1, 2).unwrap(),
            True.abc(0, 0, 0),
            Throw.abc(0, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
        vec![],
    )
    .unwrap();
    let bytes = encode(&p).unwrap();
    let loaded = decode(&bytes).unwrap();
    assert_eq!(encode(&loaded).unwrap(), bytes);
    assert_eq!(loaded.handler(0), None);
    assert_eq!(loaded.handler(1), Some((3, 1)));
    assert_eq!(loaded.handler(2), Some((3, 1)));
    assert_eq!(loaded.handler(3), None);
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("Guard r1 -> 000003") && listing.contains("Throw r0"));
    let mut missing = bytes.clone();
    missing[9] ^= (HANDLERS >> 8) as u8;
    seal(&mut missing);
    assert_eq!(decode(&missing).unwrap_err(), Error::Features);
    for (pc, word, fault) in [
        (0, Guard.branch(1, 0).unwrap(), Fault::Target),
        (0, Guard.branch(1, 3).unwrap(), Fault::Target),
        (0, Guard.branch(2, 2).unwrap(), Fault::Register),
        (1, Guard.branch(0, 1).unwrap(), Fault::Target),
        (2, Throw.abc(1, 0, 0), Fault::Uninitialized),
        (3, Return.abc(0, 0, 0), Fault::Uninitialized),
    ] {
        let mut bad = bytes.clone();
        let start = HEADER + pc * 4;
        bad[start..start + 4].copy_from_slice(&word.to_le_bytes());
        seal(&mut bad);
        assert_eq!(
            decode(&bad).unwrap_err(),
            Error::Invalid(Invalid { pc, fault })
        );
    }
}

#[test]
fn linked_scripts_recheck_names_and_definite_assignment() {
    let p = Program::verify_literals(
        1,
        vec![
            BeginScript.indexed(0, 0),
            DeclareName.indexed(2, 0),
            True.abc(0, 0, 0),
            InitName.indexed(0, 0),
            BeginScript.indexed(0, 1),
            LoadName.indexed(0, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![vec![120]],
    )
    .unwrap();
    let bytes = encode(&p).unwrap();
    let linked = decode(&bytes).unwrap();
    assert_eq!(encode(&linked).unwrap(), bytes);
    let mut out = String::new();
    disassemble(&linked, &mut out).unwrap();
    assert!(out.contains("BeginScript script=1"));
    let mut missing = bytes.clone();
    missing[10] ^= (SCRIPT_NAMES >> 16) as u8;
    seal(&mut missing);
    assert_eq!(decode(&missing).unwrap_err(), Error::Features);
    for (pc, word, fault) in [
        (0, BeginScript.indexed(1, 0), Fault::Register),
        (1, DeclareName.indexed(3, 0), Fault::Reserved),
        (1, DeclareName.indexed(0, 1), Fault::Pool),
        (2, InitName.indexed(0, 0), Fault::Uninitialized),
        (5, ProbeName.indexed(0, 1), Fault::Pool),
    ] {
        let mut bad = bytes.clone();
        let start = HEADER + pc * 4;
        bad[start..start + 4].copy_from_slice(&word.to_le_bytes());
        seal(&mut bad);
        assert_eq!(
            decode(&bad).unwrap_err(),
            Error::Invalid(Invalid { pc, fault })
        );
    }
}

fn sample() -> Program {
    Program::verify_literals(
        256,
        vec![
            True.abc(0, 0, 0),
            IfFalse.branch(0, 2).unwrap(),
            Text.indexed(255, 0),
            Jump.branch(0, 1).unwrap(),
            Constant.indexed(255, 1),
            Return.abc(255, 0, 0),
        ],
        vec![-0.0, f64::from_bits(0xfff8000000000abc), f64::INFINITY],
        vec![vec![0xd800, 0, 0xdc01], vec![]],
    )
    .unwrap()
}
fn seal(buf: &mut [u8]) {
    let crc = checksum(buf);
    buf[CHECK..HEADER].copy_from_slice(&crc.to_le_bytes());
}
#[test]
fn byte_exact_reencoding_and_regenerated_maps() {
    let first = sample();
    let bytes = encode(&first).unwrap();
    let second = decode(&bytes).unwrap();
    assert_eq!(first.words(), second.words());
    assert_eq!(first.strings(), second.strings());
    assert_eq!(encode(&second).unwrap(), bytes);
    assert_eq!(second.numbers()[1].to_bits(), 0xfff8000000000abc);
    assert_eq!(second.numbers()[0].to_bits(), 1 << 63);
    for pc in 0..first.words().len() {
        for i in 0..first.slots() {
            assert_eq!(
                first.live_in(pc).unwrap().contains(i),
                second.live_in(pc).unwrap().contains(i)
            );
        }
    }
    let mut out = String::new();
    disassemble(&second, &mut out).unwrap();
    for expected in [
        "registers=256",
        "IfFalse r0 -> 000004",
        "Jump -> 000005",
        "Text r255, s0",
        "\\ud800\\u0000\\udc01",
        "Return r255",
    ] {
        assert!(out.contains(expected), "{out}");
    }
}
#[test]
fn every_cut_flip_and_trailing_byte_is_rejected() {
    let mut bytes = encode(&sample()).unwrap();
    for i in 0..bytes.len() {
        assert!(decode(&bytes[..i]).is_err());
        for bit in 0..8 {
            bytes[i] ^= 1 << bit;
            assert!(decode(&bytes).is_err());
            bytes[i] ^= 1 << bit;
        }
    }
    bytes.push(0);
    assert_eq!(decode(&bytes).unwrap_err(), Error::Layout);
}
#[test]
fn bounded_header_fields_even_with_valid_checksum() {
    for (offset, err) in [
        (0, Error::Magic),
        (4, Error::Version),
        (6, Error::ByteOrder),
        (7, Error::Layout),
        // The low feature byte is fully assigned. Setting all bits also
        // demands a nonempty integer table, which this image lacks.
        (8, Error::Layout),
        // Both low bytes are assigned. Byte 10 contains unassigned feature bits.
        (9, Error::Layout),
        (10, Error::Features),
        (13, Error::Limit),
        (14, Error::Layout),
        (19, Error::Limit),
        (23, Error::Limit),
        (27, Error::Limit),
        (31, Error::Limit),
        (32, Error::Features),
        (36, Error::Layout),
        (40, Error::Layout),
        (HEADER + 6 * 4 + 3 * 8 + 3, Error::Layout),
    ] {
        let mut buf = encode(&sample()).unwrap();
        buf[offset] = 255;
        seal(&mut buf);
        assert_eq!(decode(&buf).unwrap_err(), err, "offset {offset}");
    }
    assert_eq!(decode(&vec![0; MAX_BYTES + 1]).unwrap_err(), Error::Limit);
}
#[test]
fn checksum_never_authorizes_instructions() {
    for (pc, word, fault) in [
        (0, 255, Fault::Unknown),
        (0, False.abc(0, 1, 0), Fault::Reserved),
        (1, IfFalse.branch(0, -3).unwrap(), Fault::Target),
        (2, Text.indexed(255, 2), Fault::Pool),
        (2, Copy.abc(255, 1, 0), Fault::Uninitialized),
        (5, Empty.abc(0, 0, 0), Fault::Fallthrough),
    ] {
        let mut buf = encode(&sample()).unwrap();
        let i = HEADER + pc * 4;
        buf[i..i + 4].copy_from_slice(&word.to_le_bytes());
        seal(&mut buf);
        assert_eq!(
            decode(&buf).unwrap_err(),
            Error::Invalid(Invalid { pc, fault })
        );
    }
}
#[test]
fn largest_pool_indices_and_sizes() {
    let mut strings = vec![vec![]; MAX_CONSTANTS];
    strings[MAX_CONSTANTS - 1] = vec![0xffff; MAX_UNITS];
    let p = Program::verify_literals(
        1,
        vec![
            Constant.indexed(0, u16::MAX),
            Text.indexed(0, u16::MAX),
            Return.abc(0, 0, 0),
        ],
        vec![1.0; MAX_CONSTANTS],
        strings,
    )
    .unwrap();
    let q = decode(&encode(&p).unwrap()).unwrap();
    assert_eq!(q.text(u16::MAX).unwrap().len(), MAX_UNITS);
    assert_eq!(q.constant(u16::MAX), Some(1.0));
}

#[test]
fn integer_features_and_canonical_magnitudes() {
    let p = Program::verify_pools(
        1,
        vec![BigInt.indexed(0, 1), Return.abc(0, 0, 0)],
        vec![],
        vec![],
        vec![vec![], vec![42, 1]],
    )
    .unwrap();
    let bytes = encode(&p).unwrap();
    assert_eq!(bytes[8], 1);
    let q = decode(&bytes).unwrap();
    assert_eq!(q.integers(), p.integers());
    assert_eq!(encode(&q).unwrap(), bytes);
    let mut out = String::new();
    disassemble(&q, &mut out).unwrap();
    assert!(out.contains("BigInt r0, i1"));
    for (offset, val) in [(8, 0), (8, 2), (40, 0), (56, 255), (60, 255), (64 + 4, 0)] {
        let mut bad = bytes.clone();
        bad[offset] = val;
        seal(&mut bad);
        assert!(decode(&bad).is_err(), "{offset}");
    }
}

#[test]
fn typed_exits_check_tags_and_features_after_checksum() {
    use ruvex_bytecode::Exception;
    for e in [
        Exception::TypeError,
        Exception::RangeError,
        Exception::ReferenceError,
        Exception::SyntaxError,
    ] {
        let p = Program::verify(1, vec![e.raise()], vec![]).unwrap();
        let buf = encode(&p).unwrap();
        assert_eq!(buf[8], 4);
        let loaded = decode(&buf).unwrap();
        assert_eq!(loaded.at(0).unwrap().exception(), Some(e));
        let mut listing = alloc::string::String::new();
        disassemble(&loaded, &mut listing).unwrap();
        assert!(listing.contains(&alloc::format!("Raise {e:?}")));
        let mut corrupt = buf.clone();
        corrupt[8] = 0;
        seal(&mut corrupt);
        assert_eq!(decode(&corrupt).unwrap_err(), Error::Features);
        for byte in 1..4 {
            let mut other = buf.clone();
            other[HEADER + byte] = 0xff;
            seal(&mut other);
            assert!(matches!(
                decode(&other),
                Err(Error::Invalid(Invalid {
                    fault: Fault::Reserved,
                    ..
                }))
            ));
        }
    }
}
#[test]
fn property_read_requires_two_defined_registers_and_its_feature() {
    let mut words = vec![True.abc(0, 0, 0), Get.abc(0, 0, 1), Return.abc(0, 0, 0)];
    assert_eq!(
        Program::verify(2, words.clone(), vec![]).unwrap_err().fault,
        Fault::Uninitialized
    );
    assert_eq!(
        Program::verify(1, words.clone(), vec![]).unwrap_err().fault,
        Fault::Register
    );
    words.insert(1, False.abc(1, 0, 0));
    let p = Program::verify(2, words, vec![]).unwrap();
    let mut buf = encode(&p).unwrap();
    assert_eq!(buf[8], 8);
    let loaded = decode(&buf).unwrap();
    let live = loaded.live_in(2).unwrap();
    assert!(live.contains(0) && live.contains(1));
    let mut listing = alloc::string::String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("Get r0, r0, r1"));
    buf[8] = 0;
    seal(&mut buf);
    assert_eq!(decode(&buf).unwrap_err(), Error::Features);
}
#[test]
fn object_updates_and_spread_round_trip_with_exact_features() {
    let program = Program::verify(
        3,
        vec![
            NewObject.abc(0, 0, 0),
            True.abc(1, 0, 0),
            ToNumeric.abc(2, 1, 0),
            Increment.abc(2, 2, 0),
            Define.abc(0, 1, 2),
            NewObject.abc(2, 0, 0),
            Spread.abc(2, 0, 0),
            Return.abc(2, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    let bytes = encode(&program).unwrap();
    assert_eq!(bytes[8], 16 | 32 | 64);
    let loaded = decode(&bytes).unwrap();
    assert_eq!(encode(&loaded).unwrap(), bytes);
    let mut out = String::new();
    disassemble(&loaded, &mut out).unwrap();
    for s in ["Spread r2, r0", "Define r0, r1, r2", "Increment r2, r2"] {
        assert!(out.contains(s));
    }
    for bit in [8, 16, 32, 64, 128] {
        let mut corrupted = bytes.clone();
        corrupted[8] ^= bit;
        seal(&mut corrupted);
        assert_eq!(decode(&corrupted).unwrap_err(), Error::Features);
    }
}
#[test]
fn declared_features_match_the_word_stream() {
    let program = Program::verify(
        1,
        vec![True.abc(0, 0, 0), BitNot.abc(0, 0, 0), Return.abc(0, 0, 0)],
        vec![],
    )
    .unwrap();
    let mut buf = encode(&program).unwrap();
    assert_eq!(buf[8], 2);
    assert!(decode(&buf).is_ok());
    buf[8] = 0;
    seal(&mut buf);
    assert_eq!(decode(&buf).unwrap_err(), Error::Features);
}

#[test]
fn maximum_integer_table_and_malformed_lengths() {
    let mut ints = vec![vec![]; MAX_CONSTANTS];
    ints[MAX_CONSTANTS - 1] = vec![u32::MAX; MAX_LIMBS];
    let p = Program::verify_pools(
        1,
        vec![BigInt.indexed(0, u16::MAX), Return.abc(0, 0, 0)],
        vec![],
        vec![],
        ints,
    )
    .unwrap();
    let mut buf = encode(&p).unwrap();
    let q = decode(&buf).unwrap();
    assert_eq!(q.integer(u16::MAX).unwrap().len(), MAX_LIMBS);
    buf.extend_from_slice(&[0; 4]);
    let size = buf.len() as u32;
    buf[36..40].copy_from_slice(&size.to_le_bytes());
    seal(&mut buf);
    assert_eq!(decode(&buf).unwrap_err(), Error::Limit);
    buf[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    seal(&mut buf);
    assert_eq!(decode(&buf).unwrap_err(), Error::Limit);
}

#[test]
fn iteration_cells_require_a_checked_local_range_and_exact_flags() {
    let f = Function {
        slots: 2,
        cells: 256,
        ..Function::default()
    };
    let build = |w| {
        Program::verify_unit(
            2,
            vec![
                w,
                NextCells.abc(0, 255, 255),
                Empty.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![],
            vec![],
            vec![f],
        )
    };
    let p = build(FreshCells.abc(0, 0, 255)).unwrap();
    let mut buf = encode(&p).unwrap();
    assert_eq!(features(&p), FUNCTIONS | ITERATION_CELLS);
    assert_eq!(encode(&decode(&buf).unwrap()).unwrap(), buf);
    let mut listing = String::new();
    disassemble(&p, &mut listing).unwrap();
    assert!(listing.contains("FreshCells cells=0..=255"));
    assert!(listing.contains("NextCells cells=255..=255"));
    buf[9] ^= 128;
    seal(&mut buf);
    assert_eq!(decode(&buf).unwrap_err(), Error::Features);
    assert_eq!(
        build(NextCells.abc(1, 0, 1)).unwrap_err().fault,
        Fault::Reserved
    );
    assert_eq!(
        build(FreshCells.abc(0, 2, 1)).unwrap_err().fault,
        Fault::Register
    );
    assert_eq!(
        Program::verify(
            1,
            vec![
                NextCells.abc(0, 0, 0),
                Empty.abc(0, 0, 0),
                Return.abc(0, 0, 0)
            ],
            vec![]
        )
        .unwrap_err()
        .fault,
        Fault::Register
    );
}

#[test]
fn function_records_reject_cross_body_jumps_and_bad_entries() {
    let f = Function {
        slots: 2,
        ..Function::default()
    };
    let p = Program::verify_unit(
        2,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Call.abc(1, 0, 0),
            Return.abc(1, 0, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![f, Function { start: 4, ..f }],
    )
    .unwrap();
    let buf = encode(&p).unwrap();
    assert_eq!(buf[9], 1);
    let decoded = decode(&buf).unwrap();
    assert_eq!(decoded.functions(), p.functions());
    assert_eq!(encode(&decoded).unwrap(), buf);
    let mut text = String::new();
    disassemble(&decoded, &mut text).unwrap();
    assert!(text.contains("f1 @000004") && text.contains("Call r1, r0, argc=0"));
    for offset in [48, 52, 58, 64, 65, 66, 70, 72, 75, 76, 77, 78, 79] {
        let mut bad = buf.clone();
        bad[offset] = 255;
        seal(&mut bad);
        assert!(decode(&bad).is_err(), "offset {offset}");
    }
    for n in 0..buf.len() {
        assert!(decode(&buf[..n]).is_err());
    }
    let mut bad = buf.clone();
    bad[92..96].copy_from_slice(&Jump.branch(0, 0).unwrap().to_le_bytes());
    seal(&mut bad);
    assert!(matches!(
        decode(&bad),
        Err(Error::Invalid(Invalid {
            fault: Fault::Target,
            ..
        }))
    ));
}

#[test]
fn array_features_require_checked_operands_and_exact_flags() {
    let p = Program::verify(
        3,
        vec![
            NewArray.abc(0, 0, 0),
            Elide.abc(0, 0, 0),
            NewArray.abc(1, 0, 0),
            True.abc(2, 0, 0),
            Append.abc(1, 2, 0),
            Extend.abc(0, 1, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    let a = encode(&p).unwrap();
    assert_eq!(a[8..12], ARRAYS.to_le_bytes());
    let q = decode(&a).unwrap();
    assert_eq!(q.words(), p.words());
    assert_eq!(encode(&q).unwrap(), a);
    let mut out = String::new();
    disassemble(&q, &mut out).unwrap();
    assert!(out.contains("Extend r0, r1"));
    for bad in [
        NewArray.abc(0, 1, 0),
        Elide.abc(0, 0, 1),
        Append.abc(0, 3, 0),
        Extend.abc(1, 0, 1),
        Rest.abc(1, 0, 0),
        CallList.abc(0, 255, 2),
        ConstructList.abc(0, 1, 3),
    ] {
        let mut buf = a.clone();
        buf[HEADER..HEADER + 4].copy_from_slice(&bad.to_le_bytes());
        seal(&mut buf);
        assert!(decode(&buf).is_err());
    }
    let mut wrong = a.clone();
    wrong[9] = 0;
    seal(&mut wrong);
    assert!(matches!(decode(&wrong), Err(Error::Features)));
    for end in 0..a.len() {
        assert!(decode(&a[..end]).is_err())
    }
}

#[test]
fn global_names_are_checked_pool_indices_and_never_service_ids() {
    let p = Program::verify_literals(
        2,
        vec![
            LoadGlobal.indexed(0, 0),
            StoreGlobal.indexed(0, 1),
            TypeOf.abc(1, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
        vec![
            "Array".encode_utf16().collect(),
            "Object".encode_utf16().collect(),
        ],
    )
    .unwrap();
    assert!(p.live_in(1).unwrap().contains(0));
    let bytes = encode(&p).unwrap();
    assert_eq!(bytes[8..12], (GLOBALS | TYPEOF).to_le_bytes());
    let q = decode(&bytes).unwrap();
    assert_eq!(encode(&q).unwrap(), bytes);
    let mut dis = String::new();
    disassemble(&q, &mut dis).unwrap();
    assert!(dis.contains("StoreGlobal r0, s1"));
    for word in [
        LoadGlobal.indexed(0, 2),
        StoreGlobal.indexed(2, 1),
        TypeOf.abc(1, 0, 1),
    ] {
        let mut bad = bytes.clone();
        bad[HEADER..HEADER + 4].copy_from_slice(&word.to_le_bytes());
        seal(&mut bad);
        assert!(matches!(decode(&bad), Err(Error::Invalid(_))));
    }
    for flags in [GLOBALS, TYPEOF] {
        let mut bad = bytes.clone();
        bad[8..12].copy_from_slice(&flags.to_le_bytes());
        seal(&mut bad);
        assert!(matches!(decode(&bad), Err(Error::Features)));
    }
}

#[test]
fn closure_name_is_a_required_input_in_the_portable_image() {
    let f = Function {
        slots: 2,
        ..Function::default()
    };
    for op in [NamedClosure, GetterClosure, SetterClosure] {
        let p = Program::verify_unit(
            2,
            vec![
                Text.indexed(0, 0),
                op.indexed(0, 1),
                Return.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![vec![120]],
            vec![],
            vec![f, Function { start: 3, ..f }],
        )
        .unwrap();
        let bytes = encode(&p).unwrap();
        let loaded = decode(&bytes).unwrap();
        assert!(loaded.live_in(1).unwrap().contains(0));
        assert_eq!(encode(&loaded).unwrap(), bytes);
        let mut out = String::new();
        disassemble(&loaded, &mut out).unwrap();
        assert!(out.contains("r0, f1, name=r0"));
        let mut missing = bytes.clone();
        missing[10] ^= (CLOSURE_NAMES >> 16) as u8;
        seal(&mut missing);
        assert!(matches!(decode(&missing), Err(Error::Features)));
        let first = HEADER + 4 + 14 * 2;
        for (offset, word) in [(first, Text.indexed(1, 0)), (first + 4, op.indexed(0, 2))] {
            let mut bad = bytes.clone();
            bad[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
            seal(&mut bad);
            assert!(matches!(decode(&bad), Err(Error::Invalid(_))));
        }
    }
}

#[test]
fn enumeration_requires_feature_registers_and_canonical_operands() {
    let build = |a, b| {
        Program::verify_literals(
            2,
            vec![NewObject.abc(0, 0, 0), a, b, Return.abc(0, 0, 0)],
            vec![],
            vec![],
        )
    };
    let first = Enumerate.abc(1, 0, 0);
    let next = NextKey.abc(0, 1, 0);
    let p = build(first, next).unwrap();
    let bytes = encode(&p).unwrap();
    let loaded = decode(&bytes).unwrap();
    assert_eq!(encode(&loaded).unwrap(), bytes);
    assert!(loaded.live_in(1).unwrap().contains(0));
    assert!(loaded.live_in(2).unwrap().contains(1));
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("Enumerate r1, r0"));
    assert!(listing.contains("NextKey r0, r1"));
    let mut missing = bytes;
    missing[10] ^= (ENUMERATION >> 16) as u8;
    seal(&mut missing);
    assert!(matches!(decode(&missing), Err(Error::Features)));
    assert_eq!(
        build(Enumerate.abc(1, 0, 1), next).unwrap_err().fault,
        Fault::Reserved
    );
    assert_eq!(
        build(first, NextKey.abc(0, 2, 0)).unwrap_err().fault,
        Fault::Register
    );
}

#[test]
fn computed_reference_requires_both_sources_and_exact_features() {
    let build = |op| {
        Program::verify_literals(
            3,
            vec![
                NewObject.abc(0, 0, 0),
                True.abc(1, 0, 0),
                op,
                Return.abc(2, 0, 0),
            ],
            vec![],
            vec![],
        )
    };
    let p = build(ReferenceKey.abc(2, 1, 0)).unwrap();
    let bytes = encode(&p).unwrap();
    let loaded = decode(&bytes).unwrap();
    assert_eq!(encode(&loaded).unwrap(), bytes);
    let live = loaded.live_in(2).unwrap();
    assert!(live.contains(1) && live.contains(0) && !live.contains(2));
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("ReferenceKey r2, r1, r0"));
    for op in [
        ReferenceKey.abc(3, 1, 0),
        ReferenceKey.abc(2, 3, 0),
        ReferenceKey.abc(2, 1, 3),
    ] {
        assert_eq!(build(op).unwrap_err().fault, Fault::Register);
    }
    for op in [ReferenceKey.abc(2, 1, 0), Get.abc(2, 0, 1)] {
        let mut data = encode(&build(op).unwrap()).unwrap();
        data[10] ^= (REFERENCE_KEY >> 16) as u8;
        seal(&mut data);
        assert!(matches!(decode(&data), Err(Error::Features)));
    }
}
