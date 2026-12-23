#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn utc_dates() {
    for s in [
        "new Date(42).valueOf()",
        "new Date('1970-01-01T00:00:00.042Z').getTime()",
        "new Date(1970,0,1,0,0,0,42).getUTCMilliseconds()",
        "Date.UTC(1970,0,1,0,0,0,42)",
        "Date.parse('1970-01-01T01:00:00.042+01:00')",
        "new Date(-1).toISOString()==='1969-12-31T23:59:59.999Z'&&42",
        "new Date(8640000000000000).toISOString()==='+275760-09-13T00:00:00.000Z'&&42",
        "let d=new Date(0);d.setUTCMilliseconds(42);d.getTime()",
        "let d=new Date(0);d.setUTCSeconds(0,42)",
        "let d=new Date(NaN);d.setFullYear(1970);d.setTime(42)",
        "let d=new Date(42);new Date(d).getTime()",
        "let d=new Date({[Symbol.toPrimitive](hint){return hint==='default'?42:1}});d.getTime()",
        "class D extends Date{}let d=new D(42);d instanceof D&&d.getTime()",
        "let d=new Date(0);d.setUTCHours({valueOf(){d.setTime(9999);return 0}},0,0,42)",
        "try{new Date(NaN).toISOString()}catch(e){e instanceof RangeError&&42}",
        "let d=Object.freeze(new Date(0));d.setTime(42)",
        "let d=new Date(0);Date.parse(d+'')===0&&42",
        "let d=new Date(42);d[Symbol.toPrimitive]('number')",
        "new Date(NaN).toJSON()===null&&42",
        "let d=new Date(NaN);d.setUTCSeconds({valueOf(){d.setTime(42);return 1}});d.getTime()",
        "Date.parse(new Date(0).toUTCString())===0&&42",
    ] {
        stepped::check(s)
    }
}

#[test]
fn clock_is_task_local() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let p = compile_script("Date.now()+new Date().getTime()").unwrap();
    assert!(matches!(
        ruvex_engine::execute(&p, 10000, 1 << 18),
        Err(ruvex_engine::Error::Unsupported(_))
    ));
    for n in [21, 0] {
        let mut t = Task::start(&p, 1 << 18).unwrap();
        t.set_wall_clock(Some(if n == 21 { || 21 } else { || 0 }));
        assert_eq!(
            t.resume(&mut 10000),
            Progress::Done(Value::Number(f64::from(2 * n)))
        );
    }
}

#[test]
fn invalid_date_setters_still_convert_later_arguments_in_order() {
    for source in [
        "for(let m of ['setSeconds','setUTCSeconds','setMinutes','setUTCMinutes','setHours','setUTCHours','setMonth','setUTCMonth','setFullYear','setUTCFullYear']){let n=0;let x={valueOf(){n++;return 1}};let d=new Date(NaN);if(!Number.isNaN(d[m](NaN,x))||n!==1)throw 1}42",
        "let d=new Date(NaN),log='';try{d.setUTCFullYear({valueOf(){log+='y';return NaN}},{valueOf(){log+='m';d.setTime(42);return 0}},{valueOf(){log+='d';throw 1}})}catch(e){if(e!==1)throw e}log==='ymd'&&d.getTime()",
    ] {
        stepped::check(source);
    }
}

#[test]
fn invalid_date_still_coerces_optional_setter_arguments_in_order() {
    for method in ["Seconds", "Minutes", "Hours", "Month", "FullYear"] {
        for prefix in ["set", "setUTC"] {
            stepped::check(&format!(
                r#"
                let d = new Date(NaN), trace = 0;
                let first = {{valueOf() {{trace = 4; return NaN}}}};
                let last = {{valueOf() {{trace = trace * 10 + 2; throw 7}}}};
                try {{d.{prefix}{method}(first, last); throw 1}}
                catch (error) {{if (error !== 7) throw error}}
                Number.isNaN(d.getTime()) && trace
                "#
            ));
        }
    }
}

#[test]
fn legacy_year_conversion_preserves_the_original_timestamp_and_alias_identity() {
    for src in [
        "let d=new Date(0);d.setYear(42);d.getYear()",
        "let d=new Date(NaN);d.setYear(42);d.getFullYear()-1900",
        "let d=new Date(0);d.setFullYear(42);d.getFullYear()",
        "let d=new Date(0);d.setYear(99.9);d.getFullYear()===1999&&42",
        "let d=new Date(0);d.setYear(100);d.getFullYear()===100&&42",
        "let d=new Date(0);d.setYear(NaN);Number.isNaN(d.getYear())&&42",
        "let d=new Date(42);d.setYear({valueOf(){d.setTime(0);return 1970}});d.getTime()",
        "let d=new Date(42);try{d.setYear(Symbol())}catch(e){if(!(e instanceof TypeError))throw e};d.getTime()",
        "let p=Date.prototype;p.toGMTString===p.toUTCString&&p.toGMTString.name==='toUTCString'&&42",
        "let t=new Date(0);t.toUTCString=()=>1;t.toGMTString()===Date.prototype.toUTCString.call(t)&&42",
        "let n=42;try{Date.prototype.setYear.call({},{valueOf(){n=0}})}catch(e){if(!(e instanceof TypeError))throw e};n",
        "let d=new Date(0);d.setYear(275761);Number.isNaN(d.getTime())&&42",
    ] {
        stepped::check(src);
    }
}

#[test]
fn legacy_date_widths_are_limited_to_space_separated_input() {
    for src in [
        "Date.parse('1997-3-8 1:1:1.01')===Date.parse('1997-03-08T01:01:01.010')&&42",
        "Date.parse('+001997-3-08 1:1-07')===Date.parse('1997-03-08T01:01-07:00')&&42",
        "Number.isNaN(Date.parse('1997-3-8T11:19:20'))&&42",
        "Number.isNaN(Date.parse('1997-03-08T1:01:01'))&&42",
        "Number.isNaN(Date.parse('1997-03-08T01:01-07'))&&42",
        "Number.isNaN(Date.parse('1997-03-08 1:1-24'))&&42",
        "Number.isNaN(Date.parse('1997-03-08 1:1-07:'))&&42",
    ] {
        stepped::check(src);
    }
}
