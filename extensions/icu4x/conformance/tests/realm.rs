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
    run(script);
}

#[cfg(feature = "temporal-provider")]
#[test]
fn foreign_dates_keep_calendar_data_and_prototypes() {
    run(br#"
        const other = $262.createRealm().global;
        const date = new other.Temporal.PlainDate(2024, 2, 29, 'buddhist');
        if (date.year !== 2567) throw 1;
        const local = Temporal.PlainDate.from(date);
        if (Object.getPrototypeOf(local) !== Temporal.PlainDate.prototype) throw 2;
        if (!local.equals(date) || local.calendarId !== 'buddhist') throw 3;
        if (other.Intl.supportedValuesOf('calendar').indexOf(local.calendarId) < 0) throw 4;
    "#);
}

#[cfg(feature = "temporal-provider")]
#[test]
fn non_iso_dates_keep_their_calendar_when_zoned() {
    run(br#"
        const date = new Temporal.PlainDate(2024, 2, 29, 'buddhist');
        const midnight = date.toZonedDateTime('UTC');
        const noon = date.toZonedDateTime({timeZone:'UTC', plainTime:'12:00'});
        if (midnight.year !== 2567 || midnight.hour !== 0) throw 1;
        if (noon.calendarId !== 'buddhist' || noon.hour !== 12) throw 2;
        if (!noon.toPlainDate().equals(date)) throw 3;
    "#);
}

fn run(script: &[u8]) {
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

#[test]
fn segment_views_share_brands_across_realms() {
    run(br#"
        const other = $262.createRealm().global;
        const local = new Intl.Segmenter().segment("abc");
        const foreign = new other.Intl.Segmenter().segment("xyz");
        if (local.containing.call(foreign,1).segment !== "y") throw 1;
        const a = local[Symbol.iterator](), b = foreign[Symbol.iterator]();
        if (a.next.call(b).value.segment !== "x") throw 2;
        if (b.next.call(a).value.segment !== "a") throw 3;
    "#);
}
