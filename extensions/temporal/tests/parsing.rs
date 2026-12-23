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
                task.enable_temporal(&Temporal).unwrap();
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
