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
