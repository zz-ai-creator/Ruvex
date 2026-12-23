use std::process::Command;
#[test]
fn expression_host() {
    for (source, expected) in [
        ("1+3*4", "13"),
        ("-0", "-0"),
        ("0/0", "NaN"),
        ("1/-0", "-Infinity"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_ruvex"))
            .arg(source)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    }
    let rejected = Command::new(env!("CARGO_BIN_EXE_ruvex"))
        .arg("3+")
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
}

#[test]
fn explicit_fuel_is_bounded_and_execution_only() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ruvex"))
            .args(args)
            .output()
            .unwrap()
    };
    for bad in ["", "0", "-1", "+1", "18446744073709551616"] {
        assert_eq!(run(&["--fuel", bad, "42"]).status.code(), Some(2));
    }
    assert_eq!(run(&["--fuel"]).status.code(), Some(2));
    assert_eq!(
        run(&["--fuel", "2", "disasm", "missing"]).status.code(),
        Some(2)
    );
    let paused = run(&["--fuel", "100", "while(true){}"]);
    assert_eq!(String::from_utf8_lossy(&paused.stderr).trim(), "Exhausted");
}

#[test]
fn stdin_obeys_explicit_fuel() {
    use std::{io::Write, process::Stdio};
    for (fuel, code) in [("1", 1), ("1000", 0)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ruvex"))
            .args(["--fuel", fuel])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"let a=0;while(a<42)a++;a")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        if code == 0 {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "42");
        } else {
            assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "Exhausted");
        }
    }
}

#[test]
fn version_uses_the_build_counter_only_when_supplied_at_compile_time() {
    let mut expected = format!("ruvex {}", env!("CARGO_PKG_VERSION"));
    if let Some(number) = option_env!("GITHUB_RUN_NUMBER") {
        expected.push('.');
        expected.push_str(number);
    }
    for flag in ["--version", "-V"] {
        let result = Command::new(env!("CARGO_BIN_EXE_ruvex"))
            .env("GITHUB_RUN_NUMBER", "999999")
            .arg(flag)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    }
}

#[test]
fn report_external_providers() {
    let result = Command::new(env!("CARGO_BIN_EXE_ruvex"))
        .arg("--providers")
        .output()
        .unwrap();
    assert!(result.status.success());
    let (intl, temporal) = (false, false);
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!(r#"{{"intl":{intl},"temporal":{temporal}}}"#)
    );
}
