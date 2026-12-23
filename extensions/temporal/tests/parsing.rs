use ruvex_temporal::{
    Temporal,
    engine::{Progress, Task, Value, compile_script},
};

#[test]
fn shared_program_independent_tasks() {
    for source in [
        "Temporal.PlainTime.from('0230').minute===30 && 42",
        "let n=0;try{Temporal.Instant.from('2000-02-29T00:00Z[Invalid/09]')}catch(e){if(e instanceof RangeError)n=42}n",
        "Temporal.Instant.from('1969-12-31T23:59:59.999999999Z').epochNanoseconds===-1n && 42",
        "Temporal.PlainDate.from('2024-02-29').day===29 && 42",
        "Temporal.PlainTime.from('01:02:03.004005042').nanosecond",
        "Temporal.PlainDateTime.from('2024-02-29T12:42:00').minute",
        "let n=0;try{Temporal.PlainDate.from('2023-02-29')}catch(e){if(e instanceof RangeError)n=42}n",
    ] {
        let program = compile_script(source).unwrap();
        for external in [false, true] {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            if external {
                assert!(!task.has_temporal_provider());
                task.enable_temporal(&Temporal).unwrap();
                assert!(task.has_temporal_provider());
                assert!(!task.has_locale_provider());
                assert!(task.enable_temporal(&Temporal).is_err());
            }
            let mut done = false;
            for _ in 0..10000 {
                match task.resume(&mut 1) {
                    Progress::Paused => task.collect().unwrap(),
                    Progress::Done(Value::Number(42.)) => {
                        done = true;
                        break;
                    }
                    other => panic!("{source} external={external}: {other:?}"),
                };
            }
            assert!(done);
            assert!(task.enable_temporal(&Temporal).is_err());
        }
    }
}

struct Reject;

impl ruvex_temporal::engine::TemporalProvider for Reject {
    fn instant_ns(&self, _: &[u16]) -> Option<i128> {
        None
    }
    fn date(&self, _: &[u16]) -> Option<(i32, u8, u8)> {
        Some((2023, 2, 29))
    }
    fn time(&self, _: &[u16]) -> Option<[i64; 6]> {
        Some([24, 0, 0, 0, 0, 0])
    }
    fn date_time(&self, _: &[u16]) -> Option<((i32, u8, u8), [i64; 6])> {
        Some(((2020, 1, 1), [0, 0, 0, 0, 0, 1000]))
    }
}

#[test]
fn invalid_provider_results_do_not_retry_the_builtin_parser() {
    let program = compile_script(
        r#"
 let errors=0;
 for(const [name,input] of [["Instant","1970-01-01T00:00Z"],["PlainDate","2020-01-01"],
 ["PlainTime","00:00"],["PlainDateTime","2020-01-01T00:00"]]){
 try {Temporal[name].from(input)} catch(e){if(e instanceof RangeError)errors++}
 }
 errors
 "#,
    )
    .unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    task.enable_temporal(&Reject).unwrap();
    assert!(matches!(
        task.resume(&mut 100000),
        Progress::Done(Value::Number(4.))
    ));
}

#[test]
fn annotated_plain_dates_keep_iso_identity_and_calendar_fields() {
    for source in [
        "let d=Temporal.PlainDate.from({calendar:'buddhist',year:2567,month:2,day:29}); d.toString({calendarName:'never'})==='2024-02-29' && 42",
        "let d=Temporal.PlainDate.from('2020-01-02');d.withCalendar('T12:00[u-ca=persian]').calendarId==='persian' && 42",
        "let d=Temporal.PlainDate.from('2024-07-02[u-ca=islamicc]');d.calendarId==='islamic-civil'&&d.equals({calendar:'islamicc',year:1445,month:12,day:25})&&42",
        "let d=Temporal.PlainDate.from({calendar:'japanese',era:'reiwa',eraYear:2,month:1,day:2}); d.toString({calendarName:'never'})==='2020-01-02' && 42",
        "let d=Temporal.PlainDate.from('2024-03-01[u-ca=hebrew]');let n=d.add({months:1}); n.monthCode==='M06' && n.subtract({months:1}).equals(d) && 42",
        "let a=Temporal.PlainDate.from('2024-03-01[u-ca=hebrew]'),b=a.add({months:2});a.until(b,{largestUnit:'month'}).months===2 && a.since(b,{largestUnit:'month'}).months===-2 && 42",
        "let a=new Temporal.PlainDate(2025,1,1,'buddhist'),b=a.add({days:9});a.since(b,{smallestUnit:'week',roundingMode:'floor'}).weeks===-2 && 42",
        "let a=new Temporal.PlainDate(2024,1,1,'gregory'),n=0;try{a.until(a.withCalendar('iso8601'),{get largestUnit(){n++;}})}catch(e){if(e instanceof RangeError && n===0)n=42}n",
        "let d=Temporal.PlainDate.from('2024-03-01[u-ca=hebrew]');let n=d.with({monthCode:'M06'});n.day===d.day && n.monthCode==='M06' && d.monthCode==='M05L' && 42",
        "new Temporal.PlainDate(2000,1,1,'ETHIOPIC-AMETE-ALEM').calendarId==='ethioaa' && 42",
        "let d=Temporal.PlainDateTime.from('2024-03-01T23:00[u-ca=hebrew]');let n=d.add({months:1,hours:2});n.monthCode==='M06' && n.hour===1 && d.until(n,{largestUnit:'month'}).months===1 && 42",
        "let d=Temporal.PlainDateTime.from({calendar:'buddhist',year:2567,month:2,day:29,hour:11,minute:25});d.with({year:2568}).toString()==='2025-02-28T11:25:00[u-ca=buddhist]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'japanese');let t=d.toPlainDateTime('23:59:59.9');t.toPlainDate().equals(d) && t.toString({calendarName:'critical',smallestUnit:'second',roundingMode:'ceil'})==='2024-03-01T00:00:00[!u-ca=japanese]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'buddhist');let n=0;try{d.with({year:2568},{overflow:'reject'})}catch(e){if(e instanceof RangeError)n=42}n",
        "new Temporal.PlainDate(2000,1,1,'ETHIOPIC-AMETE-ALEM').calendarId==='ethioaa' && 42",
        "let d=Temporal.PlainDateTime.from('2024-03-01T23:00[u-ca=hebrew]');let n=d.add({months:1,hours:2});n.monthCode==='M06' && n.hour===1 && d.until(n,{largestUnit:'month'}).months===1 && 42",
        "let d=Temporal.PlainDateTime.from({calendar:'buddhist',year:2567,month:2,day:29,hour:11,minute:25});d.with({year:2568}).toString()==='2025-02-28T11:25:00[u-ca=buddhist]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'japanese');let t=d.toPlainDateTime('23:59:59.9');t.toPlainDate().equals(d) && t.toString({calendarName:'critical',smallestUnit:'second',roundingMode:'ceil'})==='2024-03-01T00:00:00[!u-ca=japanese]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'gregory');let log=[];let n=d.with(new Proxy({day:1},{get(o,k){log.push(k);return o[k]}}));n.day===1 && log.join(',')==='calendar,timeZone,day,era,eraYear,month,monthCode,year' && 42",
        "new Temporal.PlainDate(2000,1,1,'ETHIOPIC-AMETE-ALEM').calendarId==='ethioaa' && 42",
        "let d=Temporal.PlainDateTime.from('2024-03-01T23:00[u-ca=hebrew]');let n=d.add({months:1,hours:2});n.monthCode==='M06' && n.hour===1 && d.until(n,{largestUnit:'month'}).months===1 && 42",
        "let d=Temporal.PlainDateTime.from({calendar:'buddhist',year:2567,month:2,day:29,hour:11,minute:25});d.with({year:2568}).toString()==='2025-02-28T11:25:00[u-ca=buddhist]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'japanese');let t=d.toPlainDateTime('23:59:59.9');t.toPlainDate().equals(d) && t.toString({calendarName:'critical',smallestUnit:'second',roundingMode:'ceil'})==='2024-03-01T00:00:00[!u-ca=japanese]' && 42",
        "let z=Temporal.ZonedDateTime.from('1970-01-01T00:00Z[UTC][u-ca=buddhist]');z.year===2513 && z.equals(Temporal.ZonedDateTime.from(z.toString())) && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'buddhist');d.toPlainYearMonth().toPlainDate({day:29}).equals(d) && d.toPlainMonthDay().toPlainDate({year:2567}).equals(d) && 42",
        "let d=new Temporal.PlainMonthDay(5,2,'gregory');let log=[];let t=d.toPlainDate(new Proxy({era:'ce',eraYear:2024},{get(o,k){log.push(k);return o[k]}}));t.year===2024 && log.join(',')==='era,eraYear,year' && 42",
        "let d=new Temporal.PlainMonthDay(5,2,'gregory');let n=0;try{d.toPlainDate({era:'ce',eraYear:Infinity})}catch(e){if(e instanceof RangeError)n++}try{d.with({month:12})}catch(e){if(e instanceof TypeError)n++}n===2 && 42",
        "let ym=new Temporal.PlainYearMonth(2000,4,'gregory').with({year:-271821});ym.year===-271821 && ym.month===4 && ym.eraYear===271822 && ym.toString()==='-271821-04-01[u-ca=gregory]' && 42",
        "let ym=new Temporal.PlainYearMonth(2024,2,'buddhist');ym.year===2567 && ym.daysInMonth===29 && ym.toString()==='2024-02-01[u-ca=buddhist]' && ym.equals(Temporal.PlainYearMonth.from(ym)) && 42",
        "let ym=Temporal.PlainYearMonth.from({year:2567,month:2,calendar:'buddhist'});let next=ym.add({months:1});next.month===3 && next.subtract({months:1}).equals(ym) && ym.until(next).months===1 && ym.with({month:4}).month===4 && 42",
        "let md=Temporal.PlainMonthDay.from({calendar:'buddhist',monthCode:'M02',day:29});md.calendarId==='buddhist' && md.day===29 && md.with({day:20}).day===20 && 42",
        "let z=Temporal.ZonedDateTime.from({calendar:'buddhist',year:2567,month:2,day:29,timeZone:'UTC'});let end=z.add({years:1});let opts={largestUnit:'years'}; z.year===2567 && z.with({year:2568}).day===28 && z.until(end,opts).toString()===z.toPlainDateTime().until(end.toPlainDateTime(),opts).toString() && 42",
        "let z=new Temporal.ZonedDateTime(0n,'UTC','buddhist');z.until(z.add({years:1}),{largestUnit:'years'}).years===1 && 42",
        "let z=new Temporal.ZonedDateTime(0n,'UTC','hebrew');let next=z.add({months:1});next.toPlainDate().equals(z.toPlainDate().add({months:1})) && next.month!==z.month && 42",
        "let z=new Temporal.ZonedDateTime(0n,'UTC','buddhist');z.year===2513 && z.withTimeZone('-01:00').year===2512 && z.toPlainDate().calendarId==='buddhist' && !z.equals(z.withCalendar('iso8601')) && z.toString()==='1970-01-01T00:00:00+00:00[UTC][u-ca=buddhist]' && 42",
        "let d=new Temporal.PlainDate(2024,2,29,'buddhist'); d.year===2567 && d.daysInMonth===29 && d.monthCode==='M02' && d.calendarId==='buddhist' && 42",
        "let d=Temporal.PlainDate.from('2019-05-01[u-ca=japanese]');d.era==='reiwa' && d.eraYear===1 && d.toJSON()==='2019-05-01[u-ca=japanese]' && 42",
        "let d=Temporal.PlainDate.from('2024-02-10');let c=d.withCalendar('chinese'); c.month===1 && c.day===1 && !d.equals(c) && Temporal.PlainDate.compare(d,c)===0 && c.withCalendar('iso8601').equals(d) && 42",
        "let d=Temporal.PlainDate.from('2024-03-01[u-ca=hebrew]'); d.monthCode==='M05L' && d.monthsInYear===13 && d.inLeapYear && 42",
    ] {
        let program = compile_script(source).unwrap();
        for fuel in [1, 10000] {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            task.enable_temporal(&Temporal).unwrap();
            let mut done = false;
            for _ in 0..10000 {
                match task.resume(&mut { fuel }) {
                    Progress::Paused => {
                        task.collect().unwrap();
                    }
                    Progress::Done(Value::Number(42.0)) => {
                        done = true;
                        break;
                    }
                    other => panic!("{source}: {other:?}"),
                }
            }
            assert!(done);
        }
    }
}
