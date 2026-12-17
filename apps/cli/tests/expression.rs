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
