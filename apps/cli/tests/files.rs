//! Real CLI processes share files only. Guest execution does not read source.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn call(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ruvex"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn compile_remove_source_and_execute() {
    let temp = std::env::temp_dir().join(format!(
        "ruvex-image-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&temp).unwrap();
    let src = temp.join("main.js");
    let dest = temp.join("main.rvbc");
    let script = "let n=0;while(n<300000)n++;n";
    fs::write(&src, script).unwrap();
    assert!(
        call(&temp, &["compile", "main.js", "-o", "main.rvbc"])
            .status
            .success()
    );
    fs::remove_file(&src).unwrap();
    for args in [&[script][..], &["run", "main.rvbc"]] {
        let exhausted = call(&temp, args);
        assert_eq!(exhausted.status.code(), Some(1));
        assert_eq!(
            String::from_utf8_lossy(&exhausted.stderr).trim(),
            "Exhausted"
        );
        let extended = call(&temp, &[&["--fuel", "10000000"][..], args].concat());
        assert!(extended.status.success(), "{extended:?}");
        assert_eq!(String::from_utf8_lossy(&extended.stdout).trim(), "300000");
    }
    fs::remove_file(&dest).unwrap();
    for (source, expected) in [
        ("6 * 7", "42"),
        (
            "(function(a=eval('var x=42'),get=()=>x){eval('var x=2');return get()})()",
            "42",
        ),
        ("let a=[1,,42];let b=[...a];!(1 in a)&&(1 in b)&&b[2]", "42"),
        ("function f(a,...r){return a+r.length}f(...[40,1,2])", "42"),
        ("let a=[];a[4294967294]=1;a.length=42;a.length", "42"),
        ("function f(a){return ()=>++a}f(41)()", "42"),
        ("function f(a){arguments[0]=42;return a}f(0)", "42"),
        ("let a={get x(){return 42}};({...a}).x", "42"),
        ("function C(a=42){this.x=a}let o=new C();o.x", "42"),
        ("let a={x:40n};let b={...a}; b.x++; ++b.x", "42n"),
        ("let a={__proto__:{x:42},x:0};delete a.x; a.x", "42"),
        ("let x=21; { const y=x; x=y*2; } x; var z=4", "42"),
        ("const x=21n; false ? (x=3n) : x*2n", "42n"),
        (
            "-123456789012345678901234567890n / 100n",
            "-1234567890123456789012345678n",
        ),
        (
            "(1n << 128n) / 0x10000000000000000n",
            "18446744073709551616n",
        ),
        ("false ? 1 : 5 + 3", "8"),
        ("true ? 'X' + '\\uD800' : 'Y'", "\"\\u0058\\ud800\""),
    ] {
        let direct = call(&temp, &[source]);
        assert!(direct.status.success());
        assert_eq!(String::from_utf8_lossy(&direct.stdout).trim(), expected);
        fs::write(&src, source).unwrap();
        assert!(
            !call(&temp, &["compile", "main.js", "-o", "main.js"])
                .status
                .success()
        );
        assert_eq!(fs::read_to_string(&src).unwrap(), source);
        let made = call(&temp, &["compile", "main.js", "-o", "main.rvbc"]);
        assert!(made.status.success(), "{made:?}");
        fs::remove_file(&src).unwrap();
        let run = call(&temp, &["run", "main.rvbc"]);
        assert!(run.status.success(), "{run:?}");
        assert_eq!(run.stdout, direct.stdout);
        let listing = call(&temp, &["disasm", "main.rvbc"]);
        assert!(listing.status.success());
        assert!(String::from_utf8_lossy(&listing.stdout).contains("Return"));
        let mut bytes = fs::read(&dest).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&dest, &bytes).unwrap();
        for command in ["run", "disasm"] {
            let bad = call(&temp, &[command, "main.rvbc"]);
            assert!(!bad.status.success());
            assert!(bad.stdout.is_empty());
            assert!(String::from_utf8_lossy(&bad.stderr).contains("Checksum"));
        }
        fs::remove_file(&dest).unwrap();
    }
    for (s, kind) in [
        ("let x=x", "ReferenceError"),
        ("const x=1;x=2", "TypeError"),
        ("let Infinity", "SyntaxError"),
    ] {
        fs::write(&src, s).unwrap();
        assert!(
            call(&temp, &["compile", "main.js", "-o", "main.rvbc"])
                .status
                .success()
        );
        fs::remove_file(&src).unwrap();
        let run = call(&temp, &["run", "main.rvbc"]);
        assert!(!run.status.success());
        assert_eq!(
            String::from_utf8_lossy(&run.stderr).trim(),
            format!("Thrown({kind})")
        );
        let listing = call(&temp, &["disasm", "main.rvbc"]);
        assert!(String::from_utf8_lossy(&listing.stdout).contains(&format!("Raise {kind}")));
        fs::remove_file(&dest).unwrap();
    }
    // Drop the complete linked program before an independent process
    // loads its pools, loop state, declarations and callable records.
    let image = {
        let p = ruvex_engine::compile_scripts(&[
            "let f=[];for(let i=0;i<3;i++)f[i]=()=>i;",
            "function compute(){return f[0]()+f[2]()+base}",
            "const base=40;compute()",
        ])
        .unwrap();
        ruvex_image::encode(&p).unwrap()
    };
    fs::write(&dest, image).unwrap();
    let result = call(&temp, &["run", "main.rvbc"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "42");
    let listing = call(&temp, &["disasm", "main.rvbc"]);
    for needle in [
        "BeginScript script=2",
        "DeclareName",
        "NextCells",
        "LoadName",
    ] {
        assert!(
            String::from_utf8_lossy(&listing.stdout).contains(needle),
            "{needle}"
        );
    }
    fs::remove_file(&dest).unwrap();
    fs::write(&src, "(".repeat(65537)).unwrap();
    assert!(
        !call(&temp, &["compile", "main.js", "-o", "main.rvbc"])
            .status
            .success()
    );
    assert!(!dest.exists());
    fs::remove_file(&src).unwrap();
    fs::remove_dir(temp).unwrap();
}

#[test]
fn optional_source_survives_without_a_file_and_can_be_stripped() {
    let temp = std::env::temp_dir().join(format!("ruvex-text-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let source = temp.join("input.js");
    fs::write(&source,"/*outside*/function f(){/*inside*/return 41}f() + (String(f).indexOf('[native code]')<0?1:0)").unwrap();
    assert!(
        call(&temp, &["compile", "input.js", "-o", "normal.rvbc"])
            .status
            .success()
    );
    assert!(
        call(
            &temp,
            &[
                "compile",
                "--strip-source",
                "input.js",
                "-o",
                "stripped.rvbc"
            ]
        )
        .status
        .success()
    );
    assert!(
        !call(
            &temp,
            &[
                "compile",
                "--strip-source",
                "input.js",
                "-o",
                "bad.rvbc",
                "extra"
            ]
        )
        .status
        .success()
    );
    fs::remove_file(&source).unwrap();
    for (name, expected, retained) in [("normal.rvbc", "42", true), ("stripped.rvbc", "41", false)]
    {
        let bytes = fs::read(temp.join(name)).unwrap();
        assert_eq!(bytes.windows(6).any(|w| w == b"inside"), retained);
        assert!(!bytes.windows(7).any(|w| w == b"outside"));
        let result = call(&temp, &["run", name]);
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
        fs::remove_file(temp.join(name)).unwrap();
    }
    fs::remove_dir(temp).unwrap();
}

#[test]
fn utf16_sources_require_complete_units_and_explicit_byte_order() {
    let temp = std::env::temp_dir().join(format!("ruvex-source-units-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let src = temp.join("units.js");
    let image = temp.join("units.rvbc");
    let args = ["compile", "units.js", "-o", "units.rvbc"];
    for bytes in [
        &[255, 254, 54][..],
        &[254, 255, 0],
        &[0xff],
        &[0xed, 0xa0, 0x80],
    ] {
        fs::write(&src, bytes).unwrap();
        assert!(!call(&temp, &args).status.success());
        assert!(!image.exists());
    }
    let mut previous = None;
    for encode in [u16::to_le_bytes, u16::to_be_bytes] {
        let input = "\u{feff}function f(){/*"
            .encode_utf16()
            .chain([0xd800])
            .chain("*/return 42} f.toString().includes('\\uD800')?f():0".encode_utf16())
            .flat_map(encode)
            .collect::<Vec<_>>();
        fs::write(&src, input).unwrap();
        assert!(call(&temp, &args).status.success());
        fs::remove_file(&src).unwrap();
        let bytes = fs::read(&image).unwrap();
        if let Some(other) = previous.replace(bytes.clone()) {
            assert_eq!(other, bytes);
        }
        let result = call(&temp, &["run", "units.rvbc"]);
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "42");
        fs::remove_file(&image).unwrap();
    }
    fs::remove_dir(temp).unwrap();
}

#[test]
fn standard_sources_are_portable_and_embedded_limits_are_explicit() {
    let temp = std::env::temp_dir().join(format!("ruvex-large-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let src = temp.join("input.js");
    let image = temp.join("main.rvbc");
    let args = ["compile", "--large-source", "input.js", "-o", "main.rvbc"];
    let script = format!("function f(){{/*{}*/return 42}}f()", "a".repeat(300000));
    let mut previous = None;
    for bytes in [
        script.as_bytes().to_vec(),
        std::iter::once(0xfeff)
            .chain(script.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect(),
        std::iter::once(0xfeff)
            .chain(script.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect(),
    ] {
        fs::write(&src, bytes).unwrap();
        assert!(
            !call(
                &temp,
                &["compile", "--embedded", "input.js", "-o", "main.rvbc"]
            )
            .status
            .success()
        );
        let made = call(&temp, &["compile", "input.js", "-o", "main.rvbc"]);
        assert!(made.status.success(), "{made:?}");
        fs::remove_file(&src).unwrap();
        let current = fs::read(&image).unwrap();
        if let Some(other) = previous.replace(current.clone()) {
            assert_eq!(other, current);
        }
        let run = call(&temp, &["run", "main.rvbc"]);
        assert!(run.status.success(), "{run:?}");
        assert_eq!(String::from_utf8(run.stdout).unwrap().trim(), "42");
        fs::remove_file(&image).unwrap();
    }
    fs::write(&src, " ".repeat((16 << 20) + 1)).unwrap();
    assert!(!call(&temp, &args).status.success());
    assert!(!image.exists());
    fs::write(&src, " ".repeat(262142) + "42").unwrap();
    for bad in ["--large-source", "--unknown"] {
        assert!(
            !call(
                &temp,
                &[
                    "compile",
                    bad,
                    "--large-source",
                    "input.js",
                    "-o",
                    "main.rvbc"
                ]
            )
            .status
            .success()
        );
    }
    assert!(
        call(
            &temp,
            &[
                "compile",
                "--strip-source",
                "--large-source",
                "input.js",
                "-o",
                "main.rvbc"
            ]
        )
        .status
        .success()
    );
    fs::remove_file(src).unwrap();
    fs::remove_file(image).unwrap();
    fs::remove_dir(temp).unwrap();
}
