use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn locale_brand_is_shared_but_prototypes_are_realm_local() {
    let script = br#"
        const other = $262.createRealm().global;
        const Foreign = other.Intl.Locale;
        const target = new other.Function();
        target.prototype = null;
        const value = Reflect.construct(Intl.Locale, ['de'], target);
        if (Object.getPrototypeOf(value) !== Foreign.prototype) throw 1;
        if (Foreign.prototype === Intl.Locale.prototype) throw 2;
        if (Foreign.prototype.toString.call(value) !== 'de') throw 3;
        if (Intl.Locale.prototype.toString.call(new Foreign('fr')) !== 'fr') throw 4;
        let rejected = false;
        try { Intl.Locale.prototype.toString.call(Object.create(Foreign.prototype)); }
        catch (error) { rejected = error instanceof TypeError; }
        if (!rejected) throw 5;
    "#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_ruvex-icu4x-conformance"))
        .arg("--standard-source")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(&[0; 5]).unwrap();
    input
        .write_all(&(script.len() as u32).to_le_bytes())
        .unwrap();
    input.write_all(script).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        std::str::from_utf8(&output.stdout)
            .unwrap()
            .split_whitespace()
            .next(),
        Some("normal")
    );
}
