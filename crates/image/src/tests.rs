use super::*;
use alloc::{string::String, vec};
use ruvex_bytecode::{Fault, Op::*};

#[test]
fn generator_continuations_require_one_entry_and_a_separate_prologue() {
    let root = Function {
        slots: 2,
        ..Function::default()
    };
    let generator = Function {
        start: 2,
        generator: true,
        ..root
    };
    let words = [
        Closure.indexed(0, 1),
        Return.abc(0, 0, 0),
        Empty.abc(1, 0, 0),
        GeneratorStart.abc(0, 0, 0),
        Yield.abc(1, 0, 0),
        ResumeKind.abc(0, 0, 0),
        Return.abc(1, 0, 0),
    ];
    let build = |code: &[u32], entry, inner| {
        Program::verify_unit(2, code.to_vec(), vec![], vec![], vec![], vec![entry, inner])
    };
    let asynchronous = Function {
        asynchronous: true,
        generator: false,
        ..generator
    };
    let code = build(&words, root, asynchronous).unwrap();
    let image = encode(&code).unwrap();
    let restored = decode(&image).unwrap();
    assert_eq!(restored.functions(), code.functions());
    assert_eq!(encode(&restored).unwrap(), image);
    let mut text = String::new();
    disassemble(&restored, &mut text).unwrap();
    assert!(text.contains("async=true"));
    let both = Function {
        generator: true,
        ..asynchronous
    };
    let image = encode(&build(&words, root, both).unwrap()).unwrap();
    assert_eq!(decode(&image).unwrap().functions()[1], both);
    assert!(
        build(
            &words,
            root,
            Function {
                constructible: true,
                ..asynchronous
            }
        )
        .is_err()
    );
    let mut delegated = words;
    delegated[4] = YieldResult.abc(1, 0, 0);
    assert!(build(&delegated, root, asynchronous).is_err());
    let good = build(&words, root, generator).unwrap();
    let mut bytes = encode(&good).unwrap();
    let loaded = decode(&bytes).unwrap();
    assert_eq!(loaded.functions(), good.functions());
    assert_eq!(encode(&loaded).unwrap(), bytes);
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    for name in ["GeneratorStart", "Yield", "ResumeKind"] {
        assert!(listing.contains(name));
    }
    bytes[11] ^= (GENERATORS >> 24) as u8;
    seal(&mut bytes);
    assert_eq!(decode(&bytes).unwrap_err(), Error::Features);
    assert!(
        build(
            &words,
            Function {
                generator: true,
                ..root
            },
            generator
        )
        .is_err()
    );
    assert!(
        build(
            &words,
            root,
            Function {
                constructible: true,
                ..generator
            }
        )
        .is_err()
    );
    assert!(
        build(
            &words,
            root,
            Function {
                generator: false,
                ..generator
            }
        )
        .is_err()
    );
    for (pc, replacement) in [
        (3, Empty.abc(1, 0, 0)),
        (4, GeneratorStart.abc(0, 0, 0)),
        (2, Yield.abc(0, 0, 0)),
        (2, YieldResult.abc(0, 0, 0)),
        (2, ResumeKind.abc(0, 0, 0)),
        (2, Return.abc(0, 0, 0)),
        (3, GeneratorStart.abc(1, 0, 0)),
        (4, Yield.abc(1, 1, 0)),
        (4, YieldResult.abc(1, 0, 1)),
        (5, ResumeKind.abc(0, 1, 0)),
        (2, Jump.branch(0, 1).unwrap()),
        (4, Jump.branch(0, -2).unwrap()),
        (4, Arguments.abc(1, 0, 0)),
        (4, Rest.abc(1, 0, 0)),
    ] {
        let mut bad = words;
        bad[pc] = replacement;
        assert!(
            build(&bad, root, generator).is_err(),
            "pc {pc}, word {replacement}"
        );
    }
}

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
            BeginScript.indexed(1, 1),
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
    assert!(out.contains("BeginScript script=1 strict=true"));
    let mut missing = bytes.clone();
    missing[10] ^= (SCRIPT_NAMES >> 16) as u8;
    seal(&mut missing);
    assert_eq!(decode(&missing).unwrap_err(), Error::Features);
    let mut function = bytes.clone();
    function[HEADER + 4..HEADER + 8].copy_from_slice(&DeclareName.indexed(4, 0).to_le_bytes());
    seal(&mut function);
    assert_eq!(
        decode(&function).unwrap().words()[1],
        DeclareName.indexed(4, 0)
    );
    for (pc, word, fault) in [
        (0, BeginScript.indexed(2, 0), Fault::Reserved),
        (1, DeclareName.indexed(6, 0), Fault::Reserved),
        (1, DeclareName.indexed(0x86, 0), Fault::Reserved),
        (1, DeclareName.indexed(0, 1), Fault::Pool),
        (2, InitName.indexed(0, 0), Fault::Uninitialized),
        (5, ProbeName.indexed(0, 1), Fault::Pool),
        (5, MissingName.indexed(0, 1), Fault::Pool),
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
            MissingGlobal.indexed(1, 1),
            ProbeGlobal.indexed(0, 0),
            StrictStoreGlobal.indexed(0, 1),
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
        StrictStoreGlobal.indexed(0, 1),
        MissingGlobal.indexed(1, 2),
        ProbeGlobal.indexed(2, 1),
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

#[test]
fn iterator_operands_and_feature_bits_survive_roundtrip() {
    let build = |a, b| Program::verify_literals(2, vec![a, b, Return.abc(0, 0, 0)], vec![], vec![]);
    let key = IteratorKey.abc(0, 0, 0);
    let require = RequireObject.abc(0, 0, 0);
    for op in [IteratorKey, RequireObject] {
        assert_eq!(
            build(key, op.abc(2, 0, 0)).unwrap_err().fault,
            Fault::Register
        );
        assert_eq!(
            build(key, op.abc(0, 1, 0)).unwrap_err().fault,
            Fault::Reserved
        );
        assert_eq!(
            build(key, op.abc(0, 0, 1)).unwrap_err().fault,
            Fault::Reserved
        );
    }
    assert_eq!(build(require, key).unwrap_err().fault, Fault::Uninitialized);
    for a in [key, NewObject.abc(0, 0, 0)] {
        let p = build(a, require).unwrap();
        let mut bytes = encode(&p).unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(encode(&decoded).unwrap(), bytes);
        let mut listing = String::new();
        disassemble(&decoded, &mut listing).unwrap();
        assert_eq!(listing.contains("IteratorKey r0"), a == key);
        assert!(listing.contains("RequireObject r0"));
        bytes[10] ^= (ITERATION >> 16) as u8;
        seal(&mut bytes);
        assert!(matches!(decode(&bytes), Err(Error::Features)));
    }
}

#[test]
fn excluded_key_register_and_feature_are_required() {
    let build = |last, excluded| {
        Program::verify_literals(
            3,
            vec![
                NewObject.abc(0, 0, 0),
                NewObject.abc(1, 0, 0),
                last,
                SpreadExcept.abc(0, 1, excluded),
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![],
        )
    };
    assert_eq!(
        build(NewObject.abc(0, 0, 0), 2).unwrap_err().fault,
        Fault::Uninitialized
    );
    assert_eq!(
        build(NewObject.abc(2, 0, 0), 3).unwrap_err().fault,
        Fault::Register
    );
    let program = build(NewObject.abc(2, 0, 0), 2).unwrap();
    let mut bytes = encode(&program).unwrap();
    let restored = decode(&bytes).unwrap();
    assert_eq!(encode(&restored).unwrap(), bytes);
    let mut listing = String::new();
    disassemble(&restored, &mut listing).unwrap();
    assert!(listing.contains("SpreadExcept r0, r1, r2"));
    bytes[10] ^= (EXCLUSIONS >> 16) as u8;
    seal(&mut bytes);
    assert!(matches!(decode(&bytes), Err(Error::Features)));
}

#[test]
fn pattern_parameter_flags_and_unmapped_arguments() {
    let script = Function {
        slots: 1,
        ..Function::default()
    };
    let callee = Function {
        start: 2,
        slots: 3,
        parameters: 1,
        length: 1,
        cells: 1,
        parameter_patterns: true,
        ..Function::default()
    };
    let build = |f: Function, operation| {
        Program::verify_unit(
            3,
            vec![
                Closure.indexed(0, 1),
                Return.abc(0, 0, 0),
                Arguments.abc(1, 0, 0),
                operation,
                Return.abc(1, 0, 0),
            ],
            vec![],
            vec![],
            vec![],
            vec![script, f],
        )
    };
    assert_eq!(
        build(callee, MapArgument.abc(1, 0, 0)).unwrap_err().fault,
        Fault::Reserved
    );
    let p = build(callee, Empty.abc(2, 0, 0)).unwrap();
    let buf = encode(&p).unwrap();
    let decoded = decode(&buf).unwrap();
    assert_eq!(decoded.functions(), p.functions());
    assert_eq!(encode(&decoded).unwrap(), buf);
    assert!(!decoded.functions()[1].allows_mapping());
    let mut listing = String::new();
    disassemble(&decoded, &mut listing).unwrap();
    assert!(listing.contains("parameter_patterns=true"));
    // Deleting a required capability, forging flags and attaching a pattern
    // to the script record must all fail even with a correct checksum.
    for (offset, mask) in [
        (10, (PARAMETER_PATTERNS >> 16) as u8),
        (79, 2),
        (79, 4),
        (65, 2),
    ] {
        let mut bad = buf.clone();
        bad[offset] ^= mask;
        seal(&mut bad);
        assert!(decode(&bad).is_err(), "offset {offset}, mask {mask}");
    }
}

#[test]
fn array_guard_and_index_read_have_checked_immediates() {
    use ruvex_bytecode::MAX_ARRAY_PREFIX;
    let build = |op: ruvex_bytecode::Op, a, b, c| {
        Program::verify_literals(
            2,
            vec![NewArray.abc(0, 0, 0), op.abc(a, b, c), Return.abc(1, 0, 0)],
            vec![],
            vec![],
        )
    };
    for (op, c, flag, operand) in [
        (ArrayPrefix, MAX_ARRAY_PREFIX, ARRAY_PREFIX, "count=16"),
        (GetIndex, u8::MAX, INDEX_READ, "index=255"),
    ] {
        assert_eq!(build(op, 2, 0, c).unwrap_err().fault, Fault::Register);
        assert_eq!(build(op, 1, 2, c).unwrap_err().fault, Fault::Register);
        assert_eq!(build(op, 1, 1, c).unwrap_err().fault, Fault::Uninitialized);
        let mut bytes = encode(&build(op, 1, 0, c).unwrap()).unwrap();
        let image = decode(&bytes).unwrap();
        assert_eq!(encode(&image).unwrap(), bytes);
        assert!(image.live_in(1).unwrap().contains(0));
        assert!(!image.live_in(1).unwrap().contains(1));
        let mut listing = String::new();
        disassemble(&image, &mut listing).unwrap();
        assert!(listing.contains(operand));
        let offset = 8 + flag.trailing_zeros() as usize / 8;
        bytes[offset] ^= (flag >> (8 * (offset - 8))) as u8;
        seal(&mut bytes);
        assert!(matches!(decode(&bytes), Err(Error::Features)));
    }
    for count in [0, MAX_ARRAY_PREFIX + 1, u8::MAX] {
        assert_eq!(
            build(ArrayPrefix, 1, 0, count).unwrap_err().fault,
            Fault::Reserved
        );
        let mut bytes = encode(&build(ArrayPrefix, 1, 0, 1).unwrap()).unwrap();
        bytes[HEADER + 7] = count;
        seal(&mut bytes);
        assert!(decode(&bytes).is_err());
    }
}

#[test]
fn literal_read_validates_text_pool_and_registers_independently() {
    let build = |a, b, c| {
        Program::verify_literals(
            2,
            vec![
                NewObject.abc(0, 0, 0),
                GetLiteral.abc(a, b, c),
                Return.abc(1, 0, 0),
            ],
            vec![],
            vec![vec![0x41]; 255],
        )
    };
    assert_eq!(build(1, 0, 255).unwrap_err().fault, Fault::Pool);
    assert_eq!(build(1, 1, 254).unwrap_err().fault, Fault::Uninitialized);
    assert_eq!(build(1, 2, 254).unwrap_err().fault, Fault::Register);
    let mut bytes = encode(&build(1, 0, 254).unwrap()).unwrap();
    let p = decode(&bytes).unwrap();
    let mut listing = String::new();
    disassemble(&p, &mut listing).unwrap();
    assert!(listing.contains("GetLiteral r1, r0, s254"));
    bytes[11] ^= (LITERAL_READ >> 24) as u8;
    seal(&mut bytes);
    assert!(matches!(decode(&bytes), Err(Error::Features)));
}

#[test]
fn class_constructor_records_and_member_registers_are_checked() {
    let build = |op: ruvex_bytecode::Op, source: u8| {
        Program::verify_unit(
            3,
            vec![
                Closure.indexed(0, 1),
                Text.indexed(1, 0),
                Copy.abc(2, 0, 0),
                op.abc(0, 1, source),
                Return.abc(0, 0, 0),
                Return.abc(1, 0, 0),
            ],
            vec![],
            vec![vec![97]],
            vec![],
            vec![
                Function {
                    slots: 3,
                    ..Function::default()
                },
                Function {
                    start: 5,
                    slots: 2,
                    strict: true,
                    constructible: true,
                    class_constructor: true,
                    ..Function::default()
                },
            ],
        )
    };
    for op in [ClassMethod, ClassGetter, ClassSetter] {
        let unit = build(op, 2).unwrap();
        let raw = encode(&unit).unwrap();
        let loaded = decode(&raw).unwrap();
        assert_eq!(loaded.functions(), unit.functions());
        assert_eq!(encode(&loaded).unwrap(), raw);
        assert_eq!(build(op, 3).unwrap_err().fault, Fault::Register);
        let mut listing = String::new();
        disassemble(&loaded, &mut listing).unwrap();
        assert!(listing.contains("class_constructor=true"));
        assert!(listing.contains("r0, r1, r2"));
        for (offset, flag) in [(11, 4), (77, 1), (79, 1), (79, 8), (65, 4)] {
            let mut forged = raw.clone();
            forged[offset] ^= flag;
            seal(&mut forged);
            assert!(decode(&forged).is_err(), "{offset} {flag}");
        }
    }
}

#[test]
fn heritage_requires_verified_construction_and_capture_metadata() {
    let build = |instruction, cells, derived| {
        Program::verify_unit(
            4,
            vec![
                Closure.indexed(0, 1),
                Null.abc(1, 0, 0),
                Null.abc(2, 0, 0),
                CheckHeritage.abc(1, 0, 0),
                Inherit.abc(0, 1, 2),
                Return.abc(0, 0, 0),
                instruction,
                LoadCell.abc(1, 0, 1),
                SuperCall.abc(2, 0, 2),
                BindThis.abc(2, 0, 0),
                NewTarget.abc(3, 0, 0),
                Return.abc(2, 0, 0),
            ],
            vec![],
            vec![],
            vec![],
            vec![
                Function {
                    slots: 4,
                    ..Function::default()
                },
                Function {
                    start: 6,
                    slots: 4,
                    parameters: 2,
                    cells,
                    strict: true,
                    constructible: true,
                    class_constructor: true,
                    derived,
                    ..Function::default()
                },
            ],
        )
    };
    let first = SuperBase.abc(0, 0, 0);
    let unit = build(first, 3, true).unwrap();
    let raw = encode(&unit).unwrap();
    let loaded = decode(&raw).unwrap();
    assert_eq!(loaded.functions(), unit.functions());
    assert_eq!(encode(&loaded).unwrap(), raw);
    let mut text = String::new();
    disassemble(&loaded, &mut text).unwrap();
    assert!(text.contains("derived=true") && text.contains("SuperCall r2, r0, argc=2"));
    for (offset, flag) in [(11, 8), (79, 8), (79, 4), (79, 16)] {
        let mut invalid = raw.clone();
        invalid[offset] ^= flag;
        seal(&mut invalid);
        assert!(decode(&invalid).is_err());
    }
    for (word, expected) in [
        (BindThis.abc(0, 1, 0), Fault::Target),
        (SuperBase.abc(0, 0, 1), Fault::Reserved),
        (Inherit.abc(0, 1, 4), Fault::Register),
        (SuperList.abc(0, 3, 0), Fault::Register),
        (SuperCall.abc(0, 1, 2), Fault::Register),
        (NewTarget.abc(0, 1, 0), Fault::Reserved),
        (CheckHeritage.abc(0, 0, 1), Fault::Reserved),
    ] {
        assert_eq!(build(word, 3, true).unwrap_err().fault, expected);
    }
    assert_eq!(build(first, 2, true).unwrap_err().fault, Fault::Layout);
    assert_eq!(build(first, 3, false).unwrap_err().fault, Fault::Target);
}

#[test]
fn super_reference_pairs_require_two_live_registers() {
    let build = |word| {
        Program::verify_literals(
            4,
            vec![
                NewObject.abc(0, 0, 0),
                NewObject.abc(1, 0, 0),
                NewObject.abc(2, 0, 0),
                Empty.abc(3, 0, 0),
                word,
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![],
        )
    };
    for word in [
        HomePrototype.abc(1, 0, 0),
        GetSuper.abc(0, 1, 3),
        SetSuper.abc(1, 3, 0),
        StrictSetSuper.abc(1, 3, 0),
    ] {
        let unit = build(word).unwrap();
        let raw = encode(&unit).unwrap();
        let loaded = decode(&raw).unwrap();
        assert_eq!(encode(&loaded).unwrap(), raw);
        let mut listing = String::new();
        disassemble(&loaded, &mut listing).unwrap();
        let live = loaded.live_in(4).unwrap();
        assert!(live.contains(1));
        if word != HomePrototype.abc(1, 0, 0) {
            assert!(listing.contains("base=r1, this=r2, key=r3"));
            assert!(live.contains(2) && live.contains(3));
            assert_eq!(live.contains(0), word != GetSuper.abc(0, 1, 3));
        }
        let mut altered = raw;
        altered[11] ^= 16;
        seal(&mut altered);
        assert!(matches!(decode(&altered), Err(Error::Features)));
    }
    assert_eq!(
        build(HomePrototype.abc(1, 0, 1)).unwrap_err().fault,
        Fault::Reserved
    );
    for word in [
        GetSuper.abc(0, 3, 2),
        GetSuper.abc(0, 1, 4),
        SetSuper.abc(3, 1, 2),
        StrictSetSuper.abc(1, 4, 2),
        StrictSetSuper.abc(1, 2, 4),
    ] {
        assert_eq!(build(word).unwrap_err().fault, Fault::Register);
    }
    for word in [
        GetSuper.abc(0, 255, 2),
        SetSuper.abc(255, 0, 1),
        StrictSetSuper.abc(255, 3, 2),
    ] {
        assert!(
            ruvex_bytecode::Decoded::decode(word)
                .unwrap()
                .register_effects()
                .is_none()
        );
    }
}

#[test]
fn private_operations_require_declared_features_and_live_inputs() {
    let build = |word| {
        Program::verify_literals(
            3,
            vec![
                NewObject.abc(0, 0, 0),
                PrivateName.abc(1, 0, 0),
                Empty.abc(2, 0, 0),
                word,
                Return.abc(2, 0, 0),
            ],
            vec![],
            vec![],
        )
    };
    for op in [
        PrivateField,
        PrivateMethod,
        PrivateGetter,
        PrivateSetter,
        PrivateSet,
        PrivateGet,
        PrivateHas,
    ] {
        let read = matches!(op, PrivateGet | PrivateHas);
        let word = match op {
            PrivateGet => op.abc(2, 0, 1),
            PrivateHas => op.abc(2, 1, 0),
            _ => op.abc(0, 1, 2),
        };
        let mut bytes = encode(&build(word).unwrap()).unwrap();
        let loaded = decode(&bytes).unwrap();
        assert_eq!(encode(&loaded).unwrap(), bytes);
        let live = loaded.live_in(3).unwrap();
        assert!(live.contains(0) && live.contains(1));
        assert_eq!(live.contains(2), !read);
        let mut listing = String::new();
        disassemble(&loaded, &mut listing).unwrap();
        assert!(listing.contains("receiver=r0, key=r1") || listing.contains("key=r1, receiver=r0"));
        bytes[11] ^= 32;
        seal(&mut bytes);
        assert!(matches!(decode(&bytes), Err(Error::Features)));
        for bad in [op.abc(3, 1, 2), op.abc(0, 3, 2), op.abc(0, 1, 3)] {
            assert_eq!(build(bad).unwrap_err().fault, Fault::Register);
        }
    }
    assert_eq!(
        build(PrivateName.abc(0, 0, 1)).unwrap_err().fault,
        Fault::Reserved
    );
}

#[test]
fn template_objects_and_conversions_validate_before_dispatch() {
    let build = |table, load, convert| {
        Program::verify_literals(
            2,
            vec![load, convert, Return.abc(1, 0, 0)],
            vec![],
            vec![vec![0xd800], vec![], table],
        )
    };
    let site = TemplateObject.indexed(0, 2);
    let text = ToText.abc(1, 0, 0);
    let pair = vec![0, 0, 0, 1];
    let p = build(pair.clone(), site, text).unwrap();
    let mut data = encode(&p).unwrap();
    let loaded = decode(&data).unwrap();
    assert_eq!(encode(&loaded).unwrap(), data);
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("TemplateObject r0, s2"));
    assert!(listing.contains("ToText r1, r0"));
    data[11] ^= (TEMPLATES >> 24) as u8;
    seal(&mut data);
    assert_eq!(decode(&data).unwrap_err(), Error::Features);
    for bad in [vec![], vec![0], vec![2, 0], vec![0, 3], vec![65535, 1]] {
        assert_eq!(build(bad, site, text).unwrap_err().fault, Fault::Pool);
    }
    for bad in [TemplateObject.indexed(2, 2), TemplateObject.indexed(0, 3)] {
        assert!(build(pair.clone(), bad, text).is_err());
    }
    for bad in [
        ToText.abc(2, 0, 0),
        ToText.abc(1, 2, 0),
        ToText.abc(1, 0, 1),
    ] {
        assert!(build(pair.clone(), site, bad).is_err());
    }
}

#[test]
fn isolated_source_units_round_trip_and_validate() {
    let entry = Function {
        slots: 2,
        ..Function::default()
    };
    let body = Function { start: 2, ..entry };
    let program = Program::verify_unit(
        2,
        vec![
            Closure.indexed(0, 1),
            Return.abc(0, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![entry, body],
    )
    .unwrap();
    let bare = encode(&program).unwrap();
    let text = String::from(r"x=>'\ud800\udfff\ud800'");
    let len = text.len() as u32;
    let program = program
        .with_function_text(FunctionText {
            text,
            ranges: vec![(0, 0), (0, len)],
        })
        .unwrap()
        .with_synthetic_offsets(vec![4, 10])
        .unwrap();
    let image = encode(&program).unwrap();
    let loaded = decode(&image).unwrap();
    assert_eq!(encode(&loaded).unwrap(), image);
    let expected = "x=>'"
        .encode_utf16()
        .chain([0xd800, 0xdfff])
        .chain(r"\ud800'".encode_utf16());
    assert!(loaded.function_units(1).unwrap().eq(expected));
    assert_eq!(encode(&loaded.without_function_text()).unwrap(), bare);
    for (offset, value) in [
        (20, 0u32),
        (20, u32::MAX),
        (24, 0),
        (24, u32::MAX),
        (28, 4),
        (28, 5),
        (12, 6),
        (16, 12),
    ] {
        let mut bad = image.clone();
        let i = bare.len() + offset;
        bad[i..i + 4].copy_from_slice(&value.to_le_bytes());
        seal(&mut bad);
        assert!(matches!(
            decode(&bad),
            Err(Error::Layout | Error::Invalid(_))
        ));
    }
}

#[test]
fn source_metadata_is_bounded_even_with_a_valid_checksum() {
    let entry = Function {
        slots: 2,
        ..Function::default()
    };
    let body = Function { start: 2, ..entry };
    let program = Program::verify_unit(
        2,
        vec![
            Closure.indexed(0, 1),
            Return.abc(0, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![entry, body],
    )
    .unwrap();
    let bare = encode(&program).unwrap();
    let text = String::from("x=>/*λ*/x");
    let len = text.len();
    let program = program
        .with_function_text(FunctionText {
            text,
            ranges: vec![(0, 0), (0, len as u32)],
        })
        .unwrap();
    let bytes = encode(&program).unwrap();
    let offset = bare.len();
    assert_eq!(bytes.len(), offset + 20 + len);
    for n in [
        ruvex_bytecode::MAX_FUNCTION_BYTES + 1,
        ruvex_bytecode::MAX_LARGE_FUNCTION_BYTES,
    ] {
        let large = decode(&bare)
            .unwrap()
            .with_large_function_text(FunctionText {
                text: "x".repeat(n),
                ranges: vec![(0, 0), (0, n as u32)],
            })
            .unwrap();
        let mut image = encode(&large).unwrap();
        assert_eq!(&image[offset..offset + 4], b"LTXT");
        let loaded = decode(&image).unwrap();
        assert_eq!(loaded.function_source(1), large.function_source(1));
        assert_eq!(encode(&loaded).unwrap(), image);
        image[offset..offset + 4].copy_from_slice(b"FTXT");
        seal(&mut image);
        assert!(decode(&image).is_err());
    }
    let mut noncanonical = bytes.clone();
    noncanonical[offset..offset + 4].copy_from_slice(b"LTXT");
    seal(&mut noncanonical);
    assert!(decode(&noncanonical).is_err());
    let n = ruvex_bytecode::MAX_LARGE_FUNCTION_BYTES + 1;
    assert!(
        decode(&bare)
            .unwrap()
            .with_large_function_text(FunctionText {
                text: "x".repeat(n),
                ranges: vec![(0, 0), (0, n as u32)],
            })
            .is_err()
    );
    let result = decode(&bytes).unwrap();
    assert_eq!(result.function_source(1), Some("x=>/*λ*/x"));
    assert_eq!(encode(&result).unwrap(), bytes);
    assert_eq!(encode(&result.without_function_text()).unwrap(), bare);
    for end in offset..bytes.len() {
        assert!(decode(&bytes[..end]).is_err());
    }
    for (at, value) in [
        (32, 0),
        (offset, 0),
        (offset + 8, 1),
        (offset + 12, 6),
        (offset + 16, 6),
        (offset + 16, 99),
        (offset + 16, 0),
        (offset + 20, 255),
    ] {
        let mut bad = bytes.clone();
        bad[at] = value;
        seal(&mut bad);
        assert!(decode(&bad).is_err(), "offset {at}");
    }
    for n in [MAX_METADATA + 1, 4 + 16 + MAX_SOURCE_BYTES + 1] {
        let mut bad = bytes.clone();
        bad[32..36].copy_from_slice(&(n as u32).to_le_bytes());
        seal(&mut bad);
        assert_eq!(decode(&bad).unwrap_err(), Error::Limit);
    }
    assert!(
        program
            .with_function_text(FunctionText {
                text: "x".repeat(ruvex_bytecode::MAX_FUNCTION_BYTES + 1),
                ranges: vec![(0, 0), (0, ruvex_bytecode::MAX_FUNCTION_BYTES as u32 + 1)]
            })
            .is_err()
    );
}

#[test]
fn regexp_instructions_recheck_literal_pool_and_destination() {
    let build = |dst, index, src: &str| {
        Program::verify_literals(
            1,
            vec![RegExpLiteral.indexed(dst, index), Return.abc(0, 0, 0)],
            vec![],
            vec![src.encode_utf16().collect()],
        )
    };
    let p = build(0, 0, "/a+/gy").unwrap();
    let bytes = encode(&p).unwrap();
    let loaded = decode(&bytes).unwrap();
    assert_eq!(encode(&loaded).unwrap(), bytes);
    let mut listing = String::new();
    disassemble(&loaded, &mut listing).unwrap();
    assert!(listing.contains("RegExpLiteral r0, s0"));
    assert_eq!(build(1, 0, "/a/").unwrap_err().fault, Fault::Register);
    assert_eq!(build(0, 1, "/a/").unwrap_err().fault, Fault::Pool);
    for src in ["", "a", "//", "/a", "a/b/"] {
        assert_eq!(build(0, 0, src).unwrap_err().fault, Fault::Pool);
    }
}

#[test]
fn evaluation_sites_round_trip() {
    let p = Program::verify_literals(
        3,
        vec![
            Empty.abc(0, 0, 0),
            Empty.abc(1, 0, 0),
            NewArray.abc(2, 0, 0),
            EvalCall.abc(0, 0, 1),
            EvalList.abc(0, 0, 2),
            StrictEvalCall.abc(0, 0, 1),
            StrictEvalList.abc(0, 0, 2),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![],
    )
    .unwrap();
    let bytes = encode(&p).unwrap();
    let q = decode(&bytes).unwrap();
    assert_eq!(q.words(), p.words());
    let mut out = String::new();
    disassemble(&q, &mut out).unwrap();
    assert!(out.contains("EvalCall r0, r0, argc=1"));
    assert!(out.contains("EvalList r0, r0, args=r2"));
    assert!(out.contains("StrictEvalCall r0, r0, argc=1"));
    assert!(out.contains("StrictEvalList r0, r0, args=r2"));
    for bad in [
        EvalCall.abc(0, 0, 2),
        EvalList.abc(0, 0, 3),
        StrictEvalCall.abc(0, 0, 2),
        StrictEvalList.abc(0, 0, 3),
    ] {
        let mut invalid = bytes.clone();
        invalid[HEADER + 12..HEADER + 16].copy_from_slice(&bad.to_le_bytes());
        seal(&mut invalid);
        assert!(decode(&invalid).is_err());
    }
}

#[test]
fn scope_metadata_is_verified_before_execution() {
    let words = vec![
        Empty.abc(0, 0, 0),
        Empty.abc(1, 0, 0),
        EvalScope.indexed(0, 0),
        EvalCall.abc(0, 0, 0),
        Return.abc(0, 0, 0),
    ];
    let check = |units| Program::verify_literals(2, words.clone(), vec![], vec![units]);
    let valid = check(vec![83]).unwrap();
    let bytes = encode(&valid).unwrap();
    assert_eq!(decode(&bytes).unwrap().words(), words);
    for bad in [
        vec![],
        vec![0],
        vec![83, 0],
        vec![76, 0, 0, 77, 120, 0],
        vec![83, 1, 0, 67, 120, 0],
    ] {
        assert!(check(bad).is_err());
    }
}

#[test]
fn scope_probe_requires_a_live_receiver_and_checked_branch() {
    let verify = |r, source, offset| {
        Program::verify_literals(
            2,
            vec![
                Empty.abc(source, 0, 0),
                ProbeScope.indexed(r, 0),
                IfTrue.branch(0, offset).unwrap(),
                Null.abc(0, 0, 0),
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![vec![120]],
        )
    };
    let p = verify(0, 1, 1).unwrap();
    let q = decode(&encode(&p).unwrap()).unwrap();
    assert_eq!(p.words(), q.words());
    assert!(q.live_in(1).unwrap().contains(1));
    assert!(verify(1, 1, 1).is_err());
    assert!(verify(0, 0, 1).is_err());
    assert!(verify(0, 1, 9).is_err());
}

#[test]
fn object_scope_round_trip() {
    let words = vec![
        Empty.abc(0, 0, 0),
        BoxScope.abc(0, 0, 0),
        ObjectFlag.abc(1, 0, 0),
        UnscopablesKey.abc(1, 0, 0),
        EvalScope.indexed(0, 0),
        EvalCall.abc(0, 0, 0),
        Return.abc(0, 0, 0),
    ];
    let verify = |name: &str| {
        let mut units = vec![76, 0, 0, 87];
        units.extend(name.encode_utf16());
        units.push(0);
        Program::verify_unit(
            2,
            words.clone(),
            vec![],
            vec![units],
            vec![],
            vec![Function {
                slots: 2,
                cells: 1,
                ..Function::default()
            }],
        )
    };
    let p = verify("[[With]]").unwrap();
    let q = decode(&encode(&p).unwrap()).unwrap();
    assert_eq!(q.words(), words);
    let mut out = String::new();
    disassemble(&q, &mut out).unwrap();
    for op in ["BoxScope", "ObjectFlag", "UnscopablesKey"] {
        assert!(out.contains(op));
    }
    assert!(verify("bad").is_err());
}

#[test]
fn variable_directory_operands_round_trip() {
    let root = Function {
        slots: 2,
        cells: 1,
        ..Function::default()
    };
    let words = vec![
        Closure.indexed(0, 1),
        Return.abc(0, 0, 0),
        OpenVars.abc(0, 0, 0),
        ScopedLoad.indexed(0, 0),
        ScopedStore.indexed(0, 0),
        ScopedResolve.indexed(0, 0),
        ScopedPut.indexed(0, 0),
        ScopedDelete.indexed(0, 0),
        DeleteName.indexed(1, 1),
        Return.abc(0, 0, 0),
    ];
    let verify = |record| {
        Program::verify_unit(
            2,
            words.clone(),
            vec![],
            vec![record, vec![120]],
            vec![],
            vec![root, Function { start: 2, ..root }],
        )
    };
    let probe = |mode| {
        let mut probe_words = words.clone();
        probe_words[3] = ShadowsScope.indexed(0, 0);
        Program::verify_unit(
            2,
            probe_words,
            vec![],
            vec![vec![1, 0, mode, 120], vec![120]],
            vec![],
            vec![root, Function { start: 2, ..root }],
        )
    };
    let scoped = probe(0).unwrap();
    assert_eq!(
        decode(&encode(&scoped).unwrap()).unwrap().words(),
        scoped.words()
    );
    assert!(probe(1).is_err());
    let formal = verify(vec![0, 0, 3, 120]).unwrap();
    assert_eq!(decode(&encode(&formal).unwrap()).unwrap().words(), words);
    let p = verify(vec![1, 0, 0, 120]).unwrap();
    let bytes = encode(&p).unwrap();
    let q = decode(&bytes).unwrap();
    assert_eq!(q.words(), words);
    let mut out = String::new();
    disassemble(&q, &mut out).unwrap();
    for op in [
        "OpenVars",
        "ScopedLoad",
        "ScopedStore",
        "ScopedResolve",
        "ScopedPut",
        "ScopedDelete",
        "DeleteName",
    ] {
        assert!(out.contains(op));
    }
    for bad in [
        vec![],
        vec![1, 0, 0],
        vec![2, 0, 0, 120],
        vec![1, 1, 0, 120],
        vec![1, 0, 4, 120],
    ] {
        assert!(verify(bad).is_err());
    }
}

#[test]
fn direct_result_facts_are_recomputed_on_load() {
    let root = Function {
        slots: 2,
        ..Function::default()
    };
    let inner = Function {
        start: 2,
        slots: 5,
        parameters: 2,
        length: 2,
        ..root
    };
    for result in [2, 4] {
        let program = Program::verify_unit(
            5,
            vec![
                Closure.indexed(0, 1),
                Return.abc(0, 0, 0),
                Plus.abc(4, 2, 3),
                Return.abc(result, 0, 0),
            ],
            vec![],
            vec![],
            vec![],
            vec![root, inner],
        )
        .unwrap();
        let bytes = encode(&program).unwrap();
        let loaded = decode(&bytes).unwrap();
        assert!(!loaded.direct_result(0));
        assert_eq!(loaded.direct_result(1), result == 4);
        assert_eq!(loaded.direct_result(1), program.direct_result(1));
        assert_eq!(encode(&loaded).unwrap(), bytes);
    }
}

#[test]
fn object_capacity_is_bounded_and_not_a_register() {
    for hint in 0..=3 {
        let p = Program::verify(
            1,
            vec![NewObject.abc(0, hint, 0), Return.abc(0, 0, 0)],
            vec![],
        )
        .unwrap();
        let bytes = encode(&p).unwrap();
        let restored = decode(&bytes).unwrap();
        assert_eq!(restored.words(), p.words());
        assert_eq!(encode(&restored).unwrap(), bytes);
        let mut listing = String::new();
        disassemble(&restored, &mut listing).unwrap();
        assert!(listing.contains(&alloc::format!("NewObject r0, capacity={hint}")));
        for word in [
            NewObject.abc(0, 4, 0),
            NewObject.abc(0, 255, 0),
            NewObject.abc(0, hint, 1),
        ] {
            let mut invalid = bytes.clone();
            invalid[HEADER..HEADER + 4].copy_from_slice(&word.to_le_bytes());
            seal(&mut invalid);
            assert_eq!(
                decode(&invalid).unwrap_err(),
                Error::Invalid(Invalid {
                    pc: 0,
                    fault: Fault::Reserved
                })
            );
        }
    }
}

#[test]
fn loose_reference_pair_is_live_and_checked() {
    let verify = |slots, init, idx| {
        Program::verify_literals(
            slots,
            vec![
                ResolveLoose.indexed(0, 0),
                init,
                PutLoose.indexed(0, idx),
                Return.abc(0, 0, 0),
            ],
            vec![],
            vec![vec![120]],
        )
    };
    let p = verify(2, True.abc(1, 0, 0), 0).unwrap();
    let bytes = encode(&p).unwrap();
    let linked = decode(&bytes).unwrap();
    assert_eq!(linked.words(), p.words());
    assert_eq!(
        verify(1, True.abc(0, 0, 0), 0).unwrap_err().fault,
        Fault::Register
    );
    assert_eq!(
        verify(2, True.abc(0, 0, 0), 0).unwrap_err().fault,
        Fault::Uninitialized
    );
    assert_eq!(
        verify(2, True.abc(1, 0, 0), 1).unwrap_err().fault,
        Fault::Pool
    );
}

#[test]
fn nullish_operand_round_trip_and_validation() {
    let verify = |word| {
        Program::verify(
            2,
            vec![Null.abc(0, 0, 0), word, Return.abc(1, 0, 0)],
            vec![],
        )
    };
    let program = verify(IsNullish.abc(1, 0, 0)).unwrap();
    let restored = decode(&encode(&program).unwrap()).unwrap();
    assert_eq!(program.words(), restored.words());
    let mut text = String::new();
    disassemble(&restored, &mut text).unwrap();
    assert!(text.contains("IsNullish"));
    for (word, fault) in [
        (IsNullish.abc(1, 2, 0), Fault::Register),
        (IsNullish.abc(2, 0, 0), Fault::Register),
        (IsNullish.abc(1, 0, 1), Fault::Reserved),
        (IsNullish.abc(1, 1, 0), Fault::Uninitialized),
    ] {
        assert_eq!(verify(word).unwrap_err().fault, fault);
    }
}

#[test]
fn image_crc_matches_bitwise_reference_at_all_tail_lengths() {
    let data: Vec<_> = (0..2048).map(|i| (i * 73 + i / 7) as u8).collect();
    for n in (HEADER..HEADER + 80).chain(2040..=2048) {
        let mut x = u32::MAX;
        for b in data[..CHECK].iter().chain(&data[HEADER..n]) {
            x ^= u32::from(*b);
            for _ in 0..8 {
                x = (x >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(x & 1));
            }
        }
        assert_eq!(checksum(&data[..n]), !x);
    }
}
