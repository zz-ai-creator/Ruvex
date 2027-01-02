#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn now_requires_a_host_clock() {
    use ruvex_engine::{Error, Feature, evaluate_script};
    assert_eq!(
        evaluate_script("Temporal.Now.instant()", 10000, 1 << 18),
        Err(Error::Unsupported(Feature::HostBinding))
    );
    assert_eq!(
        evaluate_script(
            "Temporal.Now.plainDateISO('America/New_York')",
            10000,
            1 << 18
        ),
        Err(Error::Thrown(ruvex_engine::Exception::RangeError))
    );
}

#[test]
fn now_projects_host_time() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    stepped::check("Temporal.Now.timeZoneId()==='UTC'&&42");
    stepped::check("try{Temporal.Now.plainDateISO(1)}catch(e){e instanceof TypeError&&42}");
    for src in [
        "Temporal.Now.instant(1).epochMilliseconds",
        "Temporal.Now.plainDateISO('-01:00').year===1969&&42",
        "Temporal.Now.plainTimeISO('+05:30').minute===30&&42",
        "Temporal.Now.plainDateTimeISO().millisecond",
        "Temporal.Now.zonedDateTimeISO('+01:00').hour===1&&42",
    ] {
        let p = compile_script(src).unwrap();
        let mut task = Task::start(&p, 1 << 18).unwrap();
        task.set_wall_clock(Some(|| 42));
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(Value::Number(42.)),
            "{src}"
        );
    }
}

#[test]
fn epoch_conversions() {
    for src in [
        "new Temporal.Instant(-1500n).round('microseconds').epochNanoseconds===-1000n&&42",
        "new Temporal.Instant(-2500n).round({smallestUnit:'microsecond',roundingMode:'halfEven'}).epochNanoseconds===-2000n&&42",
        "let n='';let r=new Temporal.Instant(41n).round({get roundingIncrement(){n+='i';return {valueOf(){n+='v';return 2}}},get roundingMode(){n+='m';return 'ceil'},get smallestUnit(){n+='u';return 'nanosecond'}});n==='ivmu'&&r.epochNanoseconds===42n&&42",
        "new Date(42).toTemporalInstant().epochMilliseconds",
        "new Temporal.Instant(-1n).epochMilliseconds===-1&&42",
        "new Temporal.Instant(8640000000000000000000n).epochNanoseconds===8640000000000000000000n&&42",
        "new Temporal.Instant(-8640000000000000000000n).epochNanoseconds===-8640000000000000000000n&&42",
        "Temporal.Instant.fromEpochMilliseconds(42).epochNanoseconds===42000000n&&42",
        "Temporal.Instant.fromEpochNanoseconds('42').epochNanoseconds===42n&&42",
        "Temporal.Instant.from('1970-01-01T01:00:00.000000042+01:00').epochNanoseconds===42n&&42",
        "new Temporal.Instant(0n).toJSON()==='1970-01-01T00:00:00Z'&&42",
        "new Temporal.Instant(42n).equals('1970-01-01T00:00:00.000000042Z')&&42",
        "let I=Temporal.Instant;I.compare(new I(1n),new I(2n))===-1&&42",
        "let I=Temporal.Instant;Temporal.Instant=null;new Date(42).toTemporalInstant() instanceof I&&42",
        "class T extends Temporal.Instant{}let x=new T(42n);x instanceof T&&x.epochNanoseconds===42n&&42",
        "try{new Temporal.Instant(8640000000000000000001n)}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(1)}catch(e){e instanceof TypeError&&42}",
        "try{new Date(NaN).toTemporalInstant()}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.Instant(1n)}catch(e){e instanceof TypeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn formatting_options() {
    stepped::check(
        "new Temporal.Instant(0n).toString({timeZone:'2021-08-19T17:30-07:00[+01:46]'})==='1970-01-01T01:46:00+01:46'&&42",
    );
    stepped::check(
        "try{new Temporal.Instant(0n).toString({timeZone:'2021-08-19T17:30-07:00:00'})}catch(e){e instanceof RangeError&&42}",
    );
    for s in [
        "new Temporal.Instant(-1n).toString({fractionalSecondDigits:3})==='1969-12-31T23:59:59.999Z'&&42",
        "new Temporal.Instant(-1n).toString({smallestUnit:'minute',roundingMode:'ceil',timeZone:'-01:30'})==='1969-12-31T22:30-01:30'&&42",
        "let s='';let t=new Temporal.Instant(42n);let r=t.toString({get fractionalSecondDigits(){s+='f';return {toString(){s+='c';return 'auto'}}},get roundingMode(){s+='r'},get smallestUnit(){s+='s';return 'microseconds'},get timeZone(){s+='t';return 'UTC'}});s==='fcrst'&&r==='1970-01-01T00:00:00.000000+00:00'&&42",
        "try{new Temporal.Instant(42n).toString({timeZone:'+25'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(s)
    }
}

#[test]
fn duration_arithmetic() {
    for s in [
        "new Temporal.Instant(-1n).add('PT0.000000043S').epochNanoseconds===42n&&42",
        "new Temporal.Instant(3600000000042n).subtract('PT1H').epochNanoseconds===42n&&42",
        "let s='';let x=new Temporal.Instant(0n).add({get milliseconds(){s+='a';return {valueOf(){s+='b';return 42}}},get seconds(){s+='c'}});s==='abc'&&x.epochMilliseconds",
        "try{new Temporal.Instant(0n).add({})}catch(e){e instanceof TypeError&&42}",
        "try{new Temporal.Instant(0n).add({seconds:1,milliseconds:-1})}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(0n).add('P1D')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(8640000000000000000000n).subtract({nanoseconds:-1})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(s)
    }
}

#[test]
fn duration_slots() {
    stepped::check(
        "let d=new Temporal.Instant(0n).until(new Temporal.Instant(18446744073709551616n),{largestUnit:'microseconds'});d.toString()==='PT18446744073.709552616S'&&Temporal.Duration.compare(d.add({microseconds:1}),d)===0&&42",
    );
    stepped::check(
        "let n=0;let d=Temporal.Duration.compare('PT1S',{get seconds(){n++;return 1}},{get relativeTo(){n++;}});d===0&&n===2&&42",
    );
    stepped::check("Temporal.Duration.from('PT1H2M').with({minutes:42}).minutes");
    stepped::check("Temporal.Duration.from('P2D').subtract({hours:6}).hours===18&&42");
    for src in [
        "let d=Temporal.Duration.from('-PT42.000000001S');d.abs().seconds",
        "let d=new Temporal.Duration(0,0,0,0,0,0,42);Object.freeze(d);d.seconds",
        "let a=new Temporal.Instant(0n),b=new Temporal.Instant(42000001n);a.until(b).milliseconds",
        "let a=new Temporal.Instant(0n),b=new Temporal.Instant(42000001n);a.since(b).negated().milliseconds",
        "let a=new Temporal.Instant(0n),b=new Temporal.Instant(41500000n);a.until(b,{smallestUnit:'millisecond',roundingMode:'halfEven'}).milliseconds",
        "let d=Temporal.Duration.from('PT0.042S');Object.defineProperty(d,'seconds',{get(){throw 1}});new Temporal.Instant(0n).add(d).epochMilliseconds",
        "new Temporal.Duration().toString()==='PT0S'&&42",
        "let d=Temporal.Duration.from('P1Y2M3W4DT5H6M7.123456789S');d.toJSON()==='P1Y2M3W4DT5H6M7.123456789S'&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn duration_measurement() {
    stepped::check(
        "Temporal.Duration.from('-PT1.9999S').toString({fractionalSecondDigits:3})==='-PT1.999S'&&42",
    );
    stepped::check(
        "Temporal.Duration.from('P1DT23H59M59.9S').toString({smallestUnit:'second',roundingMode:'halfExpand'})==='P2DT0S'&&42",
    );
    stepped::check(
        "Temporal.Duration.from('PT1S').toString({get fractionalSecondDigits(){return 2},get timeZone(){throw 1}})==='PT1.00S'&&42",
    );
    for s in [
        "Temporal.Duration.from('P1DT18H').total('hours')",
        "Temporal.Duration.from('PT41.5S').round('second').seconds",
        "Temporal.Duration.from('-PT42.5S').round({smallestUnit:'seconds',roundingMode:'halfEven'}).abs().seconds",
        "Temporal.Duration.from('P41DT13H').round({smallestUnit:'day',roundingIncrement:2}).days",
        "let s='';let x=Temporal.Duration.from('PT42S').total({get relativeTo(){s+='r'},get unit(){s+='u';return {toString(){s+='t';return 'seconds'}}}});s==='rut'&&x",
        "try{Temporal.Duration.from('PT42S').round({smallestUnit:'minute',roundingIncrement:7})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(s)
    }
}

#[test]
fn civil_dates_and_resumable_options() {
    for src in [
        "let d=new Temporal.PlainDate(2021,1,1);d.yearOfWeek===2020&&d.weekOfYear===53&&42",
        "let d=Temporal.PlainDate.from('2024-02-29');d.add({years:1}).day===28&&42",
        "let d=Temporal.PlainDate.from('2024-01-31');try{d.add('P1M',{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
        "let n=0;let d=new Temporal.PlainDate(2024,3,31);let r=d.subtract({get months(){n++;return 1}},{get overflow(){n++;return {toString(){n++;return 'constrain'}}}});r.day===29&&n===3&&42",
        "let d=Temporal.PlainDate.from('-000001-12-31');d.toString({calendarName:'critical'})==='-000001-12-31[!u-ca=iso8601]'&&42",
        "let d=new Temporal.PlainDate(2024,1,1);d.until('2027-07-01',{largestUnit:'month'}).months",
    ] {
        stepped::check(src)
    }
}

#[test]
fn iso_date_field_conversion() {
    stepped::check(
        "try{Temporal.PlainDate.from({day:1,monthCode:{toString(){return 5}},year:2025})}catch(e){e instanceof TypeError&&42}",
    );
    stepped::check(
        "try{Temporal.PlainDate.from({day:1,monthCode:'L99M',year:Symbol()})}catch(e){e instanceof RangeError&&42}",
    );
    for src in [
        "let d=Temporal.PlainDate.from({monthCode:'M02',year:2024,day:31}); d.day===29&&42",
        "let n='';let d=Temporal.PlainDate.from({get day(){n+='d';return {valueOf(){n+='v';return 31}}},get month(){n+='m';return 4},get year(){n+='y';return 2025}},{get overflow(){n+='o';return 'constrain'}});n==='dvmyo'&&d.day===30&&42",
        "let n=0;let x={get year(){return 2000+n++},month:1,day:1};Temporal.PlainDate.compare(x,x)===-1&&n===2&&42",
        "try{Temporal.PlainDate.from({year:2021,month:2,day:29},{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainDate.from({year:2024,monthCode:'M04',month:3,day:7})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn partial_iso_date_fields() {
    stepped::check(
        "let d=new Temporal.PlainDate(2024,1,1);let n=0;let r=d.until({get year(){n++;return 2024},month:2,day:12},{get largestUnit(){n++;return 'day'}});n===2&&r.days===42&&42",
    );
    for src in [
        "let d=new Temporal.PlainDate(2024,2,29);let r=d.with({year:2025});d.day===29&&r.day===28&&r.year===2025&&42",
        "let d=new Temporal.PlainDate(2024,1,31);d.with({monthCode:'M02'}).day===29&&42",
        "let d=new Temporal.PlainDate(2024,2,29);try{d.with({year:2025},{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
        "let d=new Temporal.PlainDate(2024,1,1);let n='';let r=d.with({get calendar(){n+='c'},get timeZone(){n+='t'},get month(){n+='m';return 2}},{get overflow(){n+='o';return 'reject'}});r.month===2&&n==='ctmo'&&42",
        "let d=new Temporal.PlainDate(2024,1,1);try{d.with({},{get overflow(){throw 0}})}catch(e){e instanceof TypeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn relative_date_rounding() {
    for src in [
        "let d=new Temporal.PlainDate(2023,2,1);let o={smallestUnit:'month',roundingMode:'halfEven'};d.until('2023-02-15',o).months===0&&d.until('2023-02-16',o).months===1&&42",
        "let d=new Temporal.PlainDate(2024,1,1);let o={smallestUnit:'week',roundingMode:'floor'};d.since('2024-01-09',o).weeks===-2&&d.until('2024-01-09',o).weeks===1&&42",
        "let d=new Temporal.PlainDate(2024,1,1);let n='';let r=d.until('2024-02-11',{get largestUnit(){n+='l';return 'day'},get roundingIncrement(){n+='i';return 2},get roundingMode(){n+='r';return 'ceil'},get smallestUnit(){n+='s';return 'day'}});n==='lirs'&&r.days",
        "let d=new Temporal.PlainDate(2024,1,1);try{d.until(d,{roundingIncrement:1000000001})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn calendar_identifiers() {
    for src in [
        "let d=new Temporal.PlainDate(2025,1,2,'Iso8601');let r=d.withCalendar('2016-12-31T23:59:60[u-ca=ISO8601]');r!==d&&r.equals(d)&&42",
        "let d=new Temporal.PlainDate(2025,1,2);Object.defineProperty(d,'calendar',{get(){throw 1}});d.withCalendar(d).day===2&&42",
        "let d=Temporal.PlainDate.from({calendar:'02-29',year:2024,month:1,day:1});d.withCalendar('T15:23:30').calendarId==='iso8601'&&42",
        "let d=new Temporal.PlainDate(2025,1,2);try{d.withCalendar('1997-12-04[u-ca=unknown]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.PlainDate(2025,1,2,'\\u0130SO8601')}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn time_only() {
    for src in [
        "new Temporal.PlainTime(23,59,59,999,999,999).add('PT0.000000043S').nanosecond",
        "new Temporal.PlainTime().subtract('PT1S').toString()==='23:59:59'&&42",
        "Temporal.PlainTime.from('2025-01-01T12:42:00+02:00').minute",
        "Temporal.PlainTime.from('12:00').until('12:42').minutes",
        "new Temporal.PlainTime({valueOf(){return 2}},42).minute",
        "try{Temporal.PlainTime.from('0102')}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn clock_options_and_conversion() {
    for src in [
        "let n='';let t=Temporal.PlainTime.from({get hour(){n+='h';return 1},get microsecond(){n+='u';return 32},get minute(){n+='m';return {valueOf(){n+='v';return 42}}}},{get overflow(){n+='o';return 'reject'}});n==='humvo'&&t.minute",
        "let t=new Temporal.PlainTime(3,42);t.with({second:61}).second===59&&t.second===0&&t.minute",
        "let t=new Temporal.PlainTime(23,59,59,999);t.round('second').hour===0&&t.toString({smallestUnit:'minute',roundingMode:'ceil'})==='00:00'&&42",
        "let t=new Temporal.PlainTime(1,2,3,4);t.toString({get fractionalSecondDigits(){return 6},get timeZone(){throw 1}})==='01:02:03.004000'&&42",
        "let n=0;let t={get minute(){return n++}};Temporal.PlainTime.compare(t,t)===-1&&n===2&&42",
        "try{Temporal.PlainTime.from({minute:60},{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn civil_clock() {
    stepped::check(
        "let n=0;let d=new Temporal.PlainDateTime(2024,2,29);let r=Temporal.PlainDate.from(d,{get overflow(){n++;return 'reject'}});n===1&&r.day===29&&42",
    );
    for src in [
        "new Temporal.PlainDateTime(2024,2,29,1,42).minute",
        "let d=new Temporal.PlainDate(2024,2,29);let t=d.toPlainDateTime('12:34:56.123456789');t.toPlainDate().equals(d)&&t.toPlainTime().nanosecond===789&&42",
        "let t=Temporal.PlainDateTime.from('2024-02-29T01:42');Temporal.PlainTime.from(t).minute",
        "let t=Temporal.PlainDateTime.from('-271821-04-19T00:00:00.000000001');t.nanosecond===1&&42",
        "try{new Temporal.PlainDateTime(-271821,4,19)}catch(e){e instanceof RangeError&&42}",
        "let t=new Temporal.PlainDateTime(2024,2,29);t.withPlainTime({minute:42}).minute",
    ] {
        stepped::check(src)
    }
}

#[test]
fn civil_arithmetic() {
    for src in [
        "let t=new Temporal.PlainDateTime(2024,3,1);t.subtract('PT0.000000001S').toString()==='2024-02-29T23:59:59.999999999'&&42",
        "let t=new Temporal.PlainDateTime(2024,1,31,23);t.add('P1MT2H').equals('2024-03-01T01:00')&&42",
        "let t=new Temporal.PlainDateTime(2023,12,31,23,59,59,999);t.round('second').equals('2024-01-01')&&42",
        "let t=new Temporal.PlainDateTime(2024,2,29,12);t.round({smallestUnit:'day',roundingMode:'halfEven'}).day===29&&42",
        "let n=0;let t=new Temporal.PlainDateTime(2024,2,29);try{t.add({get years(){n++;return 1}},{get overflow(){n++;return 'reject'}})}catch(e){e instanceof RangeError&&n===2&&42}",
        "try{Temporal.PlainDateTime.from('+275760-09-13T23:59:59.999999999').add('PT0.000000001S')}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn civil_fields() {
    for src in [
        "let d=Temporal.PlainDateTime.from({year:2024,monthCode:'M02',day:31,hour:25,minute:42});d.day===29&&d.hour===23&&d.minute",
        "let d=new Temporal.PlainDateTime(2024,1,31,12,42);let r=d.with({month:2,second:3});r.day===29&&r.hour===12&&r.second===3&&r.minute",
        "let n='';let d=Temporal.PlainDateTime.from({get year(){n+='y';return 2025},get month(){n+='m';return 1},get day(){n+='d';return 1},get hour(){n+='h';return {valueOf(){n+='v';return 1}}},get minute(){n+='i';return 42}},{get overflow(){n+='o';return 'reject'}});n==='dhvimyo'&&d.minute",
        "let n=0;let v={year:2024,month:1,day:1,get second(){return n++}};Temporal.PlainDateTime.compare(v,v)===-1&&n===2&&42",
        "try{new Temporal.PlainDateTime(2024,1,1).with({minute:60},{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn civil_differences() {
    stepped::check(
        "let a=Temporal.PlainDateTime.from('-271821-04-19T00:00:00.000000001');let b=Temporal.PlainDateTime.from('+275760-09-13T23:59:59.999999999');let o={smallestUnit:'hour',roundingMode:'expand'};a.until(b,o).days===200000002&&a.since(b,o).days===-200000002&&42",
    );
    for src in [
        "let t=new Temporal.PlainDateTime(2024,2,29,23,59,59,999,999,958);t.until('2024-03-01').nanoseconds",
        "let t=new Temporal.PlainDateTime(2024,3,1);t.since('2024-02-29T23:18').minutes",
        "let t=new Temporal.PlainDateTime(2024,1,1);t.until('2024-01-02T18:00',{largestUnit:'hour'}).hours",
        "let t=new Temporal.PlainDateTime(2024,2,1);t.until('2024-02-15T12:00',{smallestUnit:'month',roundingMode:'halfExpand'}).months===1&&42",
        "let t=new Temporal.PlainDateTime(2024,1,1);let x=t.since('2024-01-02T23:59',{smallestUnit:'hour',roundingMode:'floor'});x.days===-2&&x.hours===0&&42",
        "let n=0;let t=new Temporal.PlainDateTime(2024,1,1);let x=t.until({get year(){n++;return 2024},month:1,day:1,minute:42},{get smallestUnit(){n++;return 'minute'}});n===2&&x.minutes",
    ] {
        stepped::check(src)
    }
}

#[test]
fn civil_formatting() {
    for src in [
        "let t=new Temporal.PlainDateTime(2024,2,29,23,59,59,999);t.toString({smallestUnit:'minute',roundingMode:'ceil',calendarName:'critical'})==='2024-03-01T00:00[!u-ca=iso8601]'&&42",
        "let t=new Temporal.PlainDateTime(2023,12,31,23,59,59,999);t.toString({fractionalSecondDigits:2,roundingMode:'halfExpand'})==='2024-01-01T00:00:00.00'&&42",
        "let n='';let t=new Temporal.PlainDateTime(2024,1,1);let v=t.toString({get calendarName(){n+='c';return {toString(){n+='a';return 'always'}}},get fractionalSecondDigits(){n+='f';return 3},get roundingMode(){n+='r';return 'floor'},get smallestUnit(){n+='s'},get timeZone(){throw 1}});n==='cafrs'&&v==='2024-01-01T00:00:00.000[u-ca=iso8601]'&&42",
        "try{Temporal.PlainDateTime.from('+275760-09-13T23:59:59.999999999').toString({smallestUnit:'second',roundingMode:'ceil'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zoned_fixed_offset() {
    stepped::check(
        "try{new Temporal.ZonedDateTime(8640000000000000000000n,'UTC').hoursInDay}catch(e){e instanceof RangeError&&42}",
    );
    stepped::check(
        "try{new Temporal.ZonedDateTime(0n,'1997-12-04T12:34[+01:00]')}catch(e){e instanceof RangeError&&42}",
    );
    for src in [
        "new Temporal.ZonedDateTime(42n,'UTC').nanosecond",
        "let t=new Temporal.ZonedDateTime(-1n,'-04:30');t.toString()==='1969-12-31T19:29:59.999999999-04:30[-04:30]'&&t.epochMilliseconds===-1&&42",
        "let d=Temporal.PlainDateTime.from('2024-01-01T00:42');let z=d.toZonedDateTime('+05:30');z.withTimeZone('UTC').day===31&&z.toPlainDateTime().equals(d)&&z.minute",
        "let t=new Temporal.Instant(42n);let z=t.toZonedDateTimeISO('+0000');z.timeZoneId==='+00:00'&&z.toInstant().equals(t)&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zoned_input_and_shift() {
    stepped::check(
        "let s='-271821-04-19T23:00-01:00[-01:00]';let z=Temporal.ZonedDateTime.from(s,{offset:'use'});try{Temporal.ZonedDateTime.from(s,{offset:'prefer'})}catch(e){e instanceof RangeError&&z.epochNanoseconds===-8640000000000000000000n&&42}",
    );
    for src in [
        "let z=Temporal.ZonedDateTime.from('1970-01-01T00:00:00.000000042Z[+02:00]');z.hour===2&&z.nanosecond",
        "let z=Temporal.ZonedDateTime.from('1970-01-01T02:42+02:00[UTC]',{offset:'use'});z.hour===0&&z.minute",
        "let n='';let z=Temporal.ZonedDateTime.from('2000-01-01T12:42+02:00[UTC]',{get disambiguation(){n+='d'},get offset(){n+='o';return 'ignore'},get overflow(){n+='v'}});n==='dov'&&z.hour===12&&z.minute",
        "try{Temporal.ZonedDateTime.from('1970-01-01T02:42+02:00[UTC]')}catch(e){e instanceof RangeError&&42}",
        "let z=Temporal.ZonedDateTime.from('2024-01-31[UTC]').add('P1M');z.day===29&&z.withPlainTime('12:42').minute",
        "let a=Temporal.ZonedDateTime.from('1970-01-01[UTC]');let b=a.withTimeZone('+00');!a.equals(b)&&Temporal.ZonedDateTime.compare(a,b)===0&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zoned_intervals() {
    stepped::check(
        "let z=new Temporal.ZonedDateTime(8640000000000000000000n,'UTC');try{z.round('day')}catch(e){e instanceof RangeError&&42}",
    );
    stepped::check(
        "let z=new Temporal.ZonedDateTime(0n,'UTC');try{z.until(new Temporal.ZonedDateTime(5n,'UTC'),{smallestUnit:'days',roundingIncrement:100000001})}catch(e){e instanceof RangeError&&42}",
    );
    for src in [
        "let a=Temporal.ZonedDateTime.from('2024-01-01T12:00[+03:00]');a.until('2024-01-01T05:42[-04:00]').minutes",
        "let t=new Temporal.ZonedDateTime(0n,'UTC');t.until(t.add('P1DT18H')).hours",
        "let t=new Temporal.ZonedDateTime(0n,'UTC');try{t.since(t.withTimeZone('+00:00'),{largestUnit:'day'})}catch(e){e instanceof RangeError&&42}",
        "let a=Temporal.ZonedDateTime.from('2024-01-31T23:59:59.999[+05:45]');let b=a.round('hour');b.day===1&&b.month===2&&b.hour===0&&b.timeZoneId==='+05:45'&&42",
        "let a=Temporal.ZonedDateTime.from('2024-03-01T00:00[-05:00]');let n=0;let b=a.since('2024-02-29T23:18[-05:00]',{get largestUnit(){n++;return 'day'}});n===1&&b.minutes",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zoned_formatting() {
    for src in [
        "let z=Temporal.ZonedDateTime.from('2024-02-29T23:59:59.999[+05:45]');z.toString({timeZoneName:'critical',calendarName:'always',smallestUnit:'minute',roundingMode:'ceil'})==='2024-03-01T00:00+05:45[!+05:45][u-ca=iso8601]'&&42",
        "let z=new Temporal.ZonedDateTime(-1n,'UTC');z.toString({timeZoneName:'never',offset:'never',fractionalSecondDigits:3})==='1969-12-31T23:59:59.999'&&42",
        "let n='';let z=new Temporal.ZonedDateTime(0n,'UTC');let s=z.toString({get calendarName(){n+='c'},get fractionalSecondDigits(){n+='f';return 3},get offset(){n+='o';return {toString(){n+='s';return 'never'}}},get roundingMode(){n+='r'},get smallestUnit(){n+='u'},get timeZoneName(){n+='z'}});n==='cfosruz'&&s==='1970-01-01T00:00:00.000[UTC]'&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zoned_fields() {
    for src in [
        "let d=Temporal.ZonedDateTime.from({year:2024,month:2,day:31,timeZone:'+02:00',minute:42});d.day===29&&d.minute",
        "let d=new Temporal.ZonedDateTime(0n,'UTC');try{d.with({offset:0},{offset:'ignore'})}catch(e){e instanceof TypeError&&42}",
        "let d=new Temporal.ZonedDateTime(0n,'UTC');try{d.with({offset:'00:00'})}catch(e){e instanceof RangeError&&42}",
        "let n='';let d=Temporal.ZonedDateTime.from({year:2024,month:1,day:1,get offset(){n+='o';return {toString(){n+='s';return '+01:00'}}},get timeZone(){n+='t';return 'UTC'},minute:42},{get offset(){n+='p';return 'use'}});n==='ostp'&&d.hour===23&&d.minute",
        "let n=0;let f={year:2024,month:1,day:1,get timeZone(){n++;return 'UTC'}};Temporal.ZonedDateTime.compare(f,f)===0&&n===2&&42",
        "let d=new Temporal.ZonedDateTime(0n,'UTC');let r=d.with({minute:42,offset:'+01:00'});r.hour===0&&r.minute",
    ] {
        stepped::check(src)
    }
}

#[test]
fn zone_conversion_and_transition() {
    stepped::check(
        "try{new Temporal.ZonedDateTime(0n,'UTC').getTimeZoneTransition()}catch(e){e instanceof TypeError&&42}",
    );
    for src in [
        "let d=new Temporal.PlainDate(2024,2,29);let n='';let z=d.toZonedDateTime({get timeZone(){n+='z';return '+05:45'},get plainTime(){n+='t';return {get minute(){n+='m';return 42}}}});n==='ztm'&&z.minute",
        "let d=new Temporal.PlainDateTime(2024,2,29,23,42);d.toZonedDateTime('UTC',{disambiguation:'reject'}).minute",
        "let z=new Temporal.ZonedDateTime(0n,'-03:30');let n=0;z.getTimeZoneTransition({get direction(){n++;return {toString(){n++;return 'previous'}}}})===null&&n===2&&42",
        "try{new Temporal.ZonedDateTime(0n,'UTC').getTimeZoneTransition({})}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.ZonedDateTime(0n,'UTC').getTimeZoneTransition('invalid')}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn anchored_durations() {
    for src in [
        "Temporal.Duration.compare('P1M','P29D',{relativeTo:'2024-02-01'})===0&&42",
        "Temporal.Duration.from('P1M11D').total({unit:'days',relativeTo:'2024-01-01'})",
        "Temporal.Duration.from('P6DT20H').round({relativeTo:'2024-01-01',largestUnit:'week',smallestUnit:'day'}).weeks===1&&42",
        "Temporal.Duration.from('P3DT12H').round({relativeTo:'1970-01-01',smallestUnit:'hour',roundingIncrement:8,roundingMode:'halfEven'}).hours===8&&42",
        "try{Temporal.Duration.compare('PT5M','PT0S',{relativeTo:'-271821-04-19T00:00-23:59[-23:59]'})}catch(e){e instanceof RangeError&&42}",
        "let d=new Temporal.Duration();d.total({unit:'days',relativeTo:'-271821-04-19'})===0&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn relative_fields() {
    for src in [
        "let n='';let v=Temporal.Duration.from('P1M13D').total({get relativeTo(){n+='r';return {get year(){n+='y';return 2024},get month(){n+='m';return 2},get day(){n+='d';return 1}}},get unit(){n+='u';return 'day'}});n==='rdmyu'&&v",
        "let n=0;let v=Temporal.Duration.compare('P1M','P29D',{get relativeTo(){n++;return {get day(){n++;return {valueOf(){n++;return 1}}},month:2,year:2024,timeZone:'UTC'}}});v===0&&n===3&&42",
        "let d=Temporal.Duration.from('P1M13D').round({largestUnit:'day',relativeTo:{year:2024,monthCode:'M02',day:1,get timeZone(){return '+05:30'}}});d.days",
        "try{Temporal.Duration.from('P1M').total({unit:'day',relativeTo:{year:2024,month:1,day:1,timeZone:'UTC',offset:'+01:00'}})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn partial_calendar_dates() {
    for src in [
        "let m=Temporal.PlainMonthDay.from('--02-29');m.toPlainDate({year:2023}).day===28&&m.toPlainDate({year:2024}).day===29&&42",
        "let y=Temporal.PlainYearMonth.from('-000001-02');y.toString()==='-000001-02'&&y.toPlainDate({day:31}).day===28&&42",
        "let d=new Temporal.PlainDate(2024,2,29);d.toPlainYearMonth().daysInMonth===29&&d.toPlainMonthDay().day===29&&42",
        "let d=new Temporal.PlainYearMonth(2024,2,'iso8601',17);d.toString({calendarName:'always'})==='2024-02-17[u-ca=iso8601]'&&42",
        "try{new Temporal.PlainDate(2023,1,1).with(new Temporal.PlainMonthDay(1,2))}catch(e){e instanceof TypeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn partial_fields() {
    for src in [
        "let m=Temporal.PlainMonthDay.from({year:1000000000000004,month:2,day:29});m.day===29&&m.with({year:2023}).day===28&&42",
        "let m=Temporal.PlainMonthDay.from({year:1e30,monthCode:'M02',day:29});m.day===(1e30%4===0&&(1e30%100!==0||1e30%400===0)?29:28)&&42",
        "let n='';let m=Temporal.PlainYearMonth.from({get month(){n+='m';return 1},get day(){throw 1},get year(){n+='y';return 2024}});n==='my'&&m.with({monthCode:'M02'}).daysInMonth===29&&42",
        "let n=0;let x={month:1,get year(){return 2023+n++}};Temporal.PlainYearMonth.compare(x,x)===-1&&n===2&&42",
        "try{new Temporal.PlainMonthDay(2,29).with({year:2023},{overflow:'reject'})}catch(e){e instanceof RangeError&&42}",
        "Temporal.PlainYearMonth.from({year:-271821,month:4}).month===4&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn reduced_dates_require_iso_calendar() {
    for src in [
        "try{Temporal.PlainYearMonth.from('2022-09[u-ca=hebrew]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainMonthDay.from('--09-15[u-ca=gregory]')}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn year_month_arithmetic() {
    for src in [
        "let t=new Temporal.PlainYearMonth(-271821,4);try{t.add('P1M')}catch(e){e instanceof RangeError&&t.until(t).months===0&&42}",
        "let t=new Temporal.PlainYearMonth(1970,1);try{t.until('1971-01',{roundingIncrement:100000000})}catch(e){e instanceof RangeError&&42}",
        "let t=new Temporal.PlainYearMonth(2024,1);t.subtract('P1M').toString()==='2023-12'&&42",
        "let t=new Temporal.PlainYearMonth(0,1);t.subtract('P13M').toString()==='-000002-12'&&42",
        "let t=new Temporal.PlainYearMonth(2024,1);t.until('2027-07',{largestUnit:'months'}).months",
        "let t=new Temporal.PlainYearMonth(2022,1);t.until('2023-12',{smallestUnit:'months',roundingIncrement:3,roundingMode:'expand'}).years===2&&42",
        "let t=new Temporal.PlainYearMonth(2024,1);try{t.add('PT1S')}catch(e){e instanceof RangeError&&42}",
        "let t=Temporal.PlainYearMonth.from('+275760-09');t.subtract('P1M').month===8&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn fixed_zone_names_preserve_identity_and_use_posix_signs() {
    for src in [
        "let z=new Temporal.ZonedDateTime(0n,'eTC/gMt-14');z.timeZoneId==='Etc/GMT-14'&&z.hour===14&&z.offset==='+14:00'&&42",
        "let z=new Temporal.ZonedDateTime(0n,'Etc/GMT+12');z.day===31&&z.hour===12&&z.offset==='-12:00'&&z.getTimeZoneTransition('next')===null&&42",
        "let z=new Temporal.ZonedDateTime(0n,'Etc/Zulu');z.equals(z.withTimeZone('UTC'))&&!z.equals(z.withTimeZone('+00:00'))&&z.timeZoneId==='Etc/Zulu'&&42",
        "let z=Temporal.ZonedDateTime.from('1970-01-01T01:00+01:00[Etc/GMT-1]');z.epochNanoseconds===0n&&z.add({days:1}).toString()==='1970-01-02T01:00:00+01:00[Etc/GMT-1]'&&42",
        "new Temporal.Instant(0n).toString({timeZone:'Etc/GMT+9'})==='1969-12-31T15:00:00-09:00'&&42",
        "let n=0;for(let t of ['Etc/GMT+13','Etc/GMT-15','Etc/GMT-01','Etc/GMT+00','GMT+1']){try{new Temporal.ZonedDateTime(0n,t)}catch(e){if(e instanceof RangeError)n++}}n===5&&42",
    ] {
        stepped::check(src);
    }
}

#[test]
fn zoned_calendar_annotations_require_a_known_identifier() {
    for src in [
        "try{Temporal.ZonedDateTime.from('1970-01-01[UTC][u-ca=unknown]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.ZonedDateTime.from('1970-01-01T00:00Z[UTC][!u-ca=islamic-rgsa]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.ZonedDateTime.compare('1970-01-01[UTC]','1970-01-01[UTC][u-ca=invalid]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.ZonedDateTime(0n,'UTC').equals('1970-01-01[UTC][u-ca=unknown][u-ca=iso8601]')}catch(e){e instanceof RangeError&&42}",
        "Temporal.ZonedDateTime.from('1970-01-01[UTC][u-ca=ISO8601][u-ca=unknown]').calendarId==='iso8601'&&42",
        "Temporal.ZonedDateTime.from('1970-01-01[UTC][!u-ca=ISO8601]').epochNanoseconds===0n&&42",
        "try{Temporal.ZonedDateTime.from({calendar:'unknown',year:1970,month:1,day:1,timeZone:'UTC'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src);
    }
}

#[test]
fn standalone_temporal_locale_options_preserve_order_and_validate_styles() {
    for src in [
        "let d=new Temporal.PlainDate(2011,12,30);d.toLocaleString('en',{timeZone:'Pacific/Apia'})==='2011-12-30'&&42",
        "try{new Temporal.PlainTime().toLocaleString('en',{timeZone:'Bad//Name'})}catch(e){e instanceof RangeError&&42}",
        "new Temporal.Instant(0n).toLocaleString('en',{timeZone:'Etc/GMT+1'})==='1969-12-31T23:00:00-01:00'&&42",
        "let d=new Temporal.PlainDate(2020,1,2);d.toLocaleString('en',{dateStyle:'short'})==='2020-01-02'&&42",
        "let t=new Temporal.PlainTime();try{t.toLocaleString('en',{dateStyle:'long',timeStyle:'short'})}catch(e){e instanceof TypeError&&42}",
        "try{new Temporal.PlainDate(2020,1,2).toLocaleString('en',{timeStyle:'short'})}catch(e){e instanceof TypeError&&42}",
        "let log='';let z=new Temporal.ZonedDateTime(0n,'UTC');try{z.toLocaleString('en',{get timeZone(){log+='z';return {toString(){log+='x'}}},get day(){log+='d'}})}catch(e){e instanceof TypeError&&log==='z'&&42}",
        "let log='';let t=new Temporal.Instant(0n);try{t.toLocaleString({get length(){log+='l';return 1},get 0(){log+='a';return 'en'}},{get year(){log+='y';return {toString(){log+='s';return 'numeric'}}},get dateStyle(){log+='d';return 'full'},get timeStyle(){log+='t'}})}catch(e){e instanceof TypeError&&log==='laysdt'&&42}",
        "let t=new Temporal.PlainDateTime(2020,1,2);try{t.toLocaleString('en',{month:'long',dateStyle:'short',timeStyle:'bad'})}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(0n).toLocaleString(['en','bad_locale'],{get hour(){throw 1}})}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainTime.prototype.toLocaleString.call({},'bad_locale')}catch(e){e instanceof TypeError&&42}",
        "let t=new Temporal.PlainTime(1);let n=0;t.toLocaleString('en',{fractionalSecondDigits:{valueOf(){n++;return 2}},timeStyle:undefined});n===1&&42",
        "try{new Temporal.Instant(0n).toLocaleString('en',{timeZone:'Etc/GMT+13'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src);
    }
}

#[test]
fn standalone_temporal_hour_cycles() {
    for src in [
        "let t=new Temporal.PlainTime();t.toLocaleString('en',{hourCycle:'h11'})==='0:00:00 AM'&&t.toLocaleString('en',{hourCycle:'h12'})==='12:00:00 AM'&&42",
        "let t=new Temporal.PlainTime(12,3,4);t.toLocaleString('en',{hourCycle:'h11'})==='0:03:04 PM'&&t.toLocaleString('en',{hour12:true})==='12:03:04 PM'&&42",
        "let t=new Temporal.PlainTime(13,4,5,120);t.toLocaleString('en',{hourCycle:'h12',hour:'2-digit'})==='01:04:05.12 PM'&&42",
        "let t=new Temporal.PlainTime(8,5,6,120);t.toLocaleString('en',{hourCycle:'h23',fractionalSecondDigits:3})==='08:05:06.120'&&42",
        "let t=new Temporal.PlainTime(0,15);t.toLocaleString('en',{hourCycle:'h24'})==='24:15:00'&&t.toLocaleString('en',{hourCycle:'h23'})==='00:15:00'&&42",
        "let t=new Temporal.PlainDateTime(2020,2,29,0,5);t.toLocaleString('en',{hourCycle:'h24'})==='2020-02-29 24:05:00'&&t.toString()==='2020-02-29T00:05:00'&&42",
        "let z=new Temporal.ZonedDateTime(0n,'Etc/GMT+1');z.toLocaleString('en',{hour12:true})==='1969-12-31 11:00:00 PM -01:00[Etc/GMT+1]'&&42",
        "new Temporal.Instant(0n).toLocaleString('en',{hourCycle:'h12',timeZone:'-01:30'})==='1969-12-31 10:30:00 PM -01:30'&&42",
        "let log='';let t=new Temporal.PlainTime();t.toLocaleString('en',{get hour12(){log+='a';return false},get hourCycle(){log+='b';return 'h12'}})==='00:00:00'&&log==='ab'&&42",
        "try{new Temporal.PlainTime().toLocaleString('en',{hour12:true,hourCycle:'bad'})}catch(e){e instanceof RangeError&&42}",
    ] {
        stepped::check(src);
    }
}

#[test]
fn zone_identifiers_are_distinct_from_iso_zone_designators() {
    for src in [
        "try{new Temporal.ZonedDateTime(0n,'+002020-01-01T00:00Z')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.ZonedDateTime(0n,'-000001-01-01T00:00+01:00')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(0n).toLocaleString('en',{timeZone:'+002020-01-01T00:00Z'})}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(0n).toZonedDateTimeISO('1970-01-01T00:00[Z]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(0n).toString({timeZone:'1970-01-01T00:00Z[!z]'})}catch(e){e instanceof RangeError&&42}",
        "let t=new Temporal.Instant(0n);t.toZonedDateTimeISO('+002020-01-01T00:00Z').timeZoneId==='UTC'&&42",
        "let t=new Temporal.Instant(0n);t.toZonedDateTimeISO('1970-01-01T00:00z[u-ca=iso8601]').timeZoneId==='UTC'&&42",
        "let t=new Temporal.Instant(0n);t.toZonedDateTimeISO('1970-01-01T00:00Z[+01:30]').offset==='+01:30'&&42",
    ] {
        stepped::check(src);
    }
}

#[test]
fn calendar_arguments_require_bare_identifiers() {
    for src in [
        "try{new Temporal.PlainDate(2020,1,1,'2020-01-01[u-ca=gregory]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.PlainDateTime(2020,1,1,0,0,0,0,0,0,'[!u-ca=JAPANESE]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.ZonedDateTime(0n,'UTC','[u-ca=gregory]')}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.PlainMonthDay(2,29,'02-29[u-ca=hebrew]')}catch(e){e instanceof RangeError&&42}",
        "let n=0;try{new Temporal.PlainYearMonth(2020,2,'2020-02[u-ca=chinese]',{valueOf(){n++;return 1}})}catch(e){e instanceof RangeError&&n===0&&42}",
        "try{Temporal.PlainDate.from('gregory')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainDate.from('2021-02-29[u-ca=gregory]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainDateTime.from('bad[u-ca=hebrew]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainMonthDay.from('2020-01-01[u-ca=gregory')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.PlainYearMonth.from('2020-01-01[u-ca=gregory][!u-ca=iso8601]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.Duration.compare('P1M','P1D',{relativeTo:'bad[u-ca=gregory]'})}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.ZonedDateTime.from('bad[UTC][u-ca=gregory]')}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.ZonedDateTime.from('1970-01-01[UTC][u-ca=gregory')}catch(e){e instanceof RangeError&&42}",
        "new Temporal.PlainDate(2020,1,1,'IsO8601').calendarId==='iso8601'&&42",
        "try{new Temporal.PlainMonthDay(2,29,{toString(){throw 1}})}catch(e){e instanceof TypeError&&42}",
    ] {
        stepped::check(src);
    }
    use ruvex_engine::{Error, Feature, evaluate_script};
    for src in [
        "new Temporal.PlainDate(2020,1,1,'gregory')",
        "Temporal.PlainDate.from('2020-01-01[u-ca=gregory]')",
        "Temporal.PlainDateTime.from('2020-01-01T10:00[u-ca=hebrew]')",
        "Temporal.ZonedDateTime.from('1970-01-01[UTC][u-ca=gregory]')",
    ] {
        assert_eq!(
            evaluate_script(src, 20_000, 1 << 18),
            Err(Error::Unsupported(Feature::Temporal))
        );
    }
}
