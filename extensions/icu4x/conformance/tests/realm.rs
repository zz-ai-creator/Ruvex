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

#[cfg(feature = "temporal-provider")]
#[test]
fn named_zone_differences_use_the_receivers_calendar() {
    run(br#"
        for (const id of ["hebrew", "chinese", "islamic-civil"]) {
            for (const zone of ["Etc/GMT-1", "Europe/Vienna", "America/Vancouver"]) {
                const a = Temporal.ZonedDateTime.from("2024-03-05T12:00[" + zone + "][u-ca=" + id + "]");
                const b = a.add({months: 1});
                const opts = {largestUnit: "month"};
                if (a.until(b, opts).toString() !== "P1M") throw 1;
                if (a.since(b, opts).toString() !== "-P1M") throw 2;
                if (a.until(b.add({hours: 3}), opts).toString() !== "P1MT3H") throw 3;
                if (a.until(b, {smallestUnit:"month"}).toString() !== "P1M") throw 4;
                if (Temporal.Duration.from({months:1}).round({
                    smallestUnit:"month", relativeTo:a
                }).toString() !== "P1M") throw 5;
            }
        }
    "#);
}

#[cfg(feature = "temporal-provider")]
#[test]
fn zoned_rounding_respects_leap_months_and_dst() {
    run(br#"
        const opts = {largestUnit:"year", smallestUnit:"month", roundingMode:"ceil"};
        for (const zone of ["UTC", "+01:00", "America/Vancouver"]) {
            const a = Temporal.ZonedDateTime.from("2023-09-16T12:00[" + zone + "][u-ca=hebrew]");
            const round = n => a.until(a.add({months:n}).subtract({hours:1}), opts).toString();
            if (round(12) !== "P12M" || round(13) !== "P1Y") throw 1;
            const span = Temporal.Duration.from({months:240});
            if (span.total({unit:"months", relativeTo:a}) !== 240) throw 2;
            if (span.negated().total({unit:"months", relativeTo:a}) !== -240) throw 3;
        }
        const a = Temporal.ZonedDateTime.from("2024-03-09T12:00[America/Vancouver][u-ca=hebrew]");
        const b = a.add({days:1});
        if (a.until(b, {largestUnit:"month"}).toString() !== "P1D") throw 4;
        if (a.until(b).toString() !== "PT23H") throw 5;
    "#);
}

#[cfg(feature = "temporal-provider")]
#[test]
fn plain_duration_uses_the_relative_calendar() {
    run(br#"
        const a = new Temporal.PlainDate(2023, 9, 16, "hebrew");
        const year = Temporal.Duration.from({years:1});
        const days = Temporal.Duration.from({days:383});
        for (const relativeTo of [a, a.toPlainDateTime({hour:18}), a.toString(),
            {calendar:"hebrew", year:5784, month:1, day:1}]) {
            if (year.total({unit:"days", relativeTo}) !== 383) throw 1;
            if (days.total({unit:"months", relativeTo}) !== 13) throw 2;
            if (Temporal.Duration.compare(year, days, {relativeTo}) !== 0) throw 3;
            if (days.round({largestUnit:"year", relativeTo}).toString() !== "P1Y") throw 4;
            const half = Temporal.Duration.from({days:15});
            if (half.total({unit:"month", relativeTo}) !== 0.5) throw 5;
            const back = Temporal.Duration.from({days:-29});
            if (back.total({unit:"month", relativeTo}) !== -1) throw 6;
        }
    "#);
}
