use ruvex_engine::{
    Error, Exception, Progress, Task, Value, compile_script, evaluate_script, format_integer,
};
use ruvex_heap::StorageError;

fn digits(src: &str) -> String {
    let Value::BigInt { negative, words } = evaluate_script(src, 100, 8192).unwrap() else {
        panic!("{src}")
    };
    format_integer(negative, &words).unwrap()
}

#[test]
fn literals_and_integer_coercions() {
    for (src, n) in [
        ("0x1_0000_0000_0000_0000n - 1n", "18446744073709551615"),
        ("-0b1010n * 0O77n", "-630"),
        ("7n / -3n", "-2"),
        ("-7n % -3n", "-1"),
        ("-0n", "0"),
        ("-1n / 10n", "0"),
        ("-2n % 2n", "0"),
        ("-(-18446744073709551616n)", "18446744073709551616"),
        ("1n ? 42n : 1n/0n", "42"),
        ("0n ? +42n : 32n", "32"),
        ("0xffff_ffffn*0xffff_ffffn", "18446744065119617025"),
    ] {
        assert_eq!(digits(src), n, "{src}");
    }
    for (src, result) in [
        ("9007199254740993n > 9007199254740992", true),
        ("9007199254740992 < 9007199254740993n", true),
        ("-9007199254740992 > -9007199254740993n", true),
        ("-42n >= '-042'", true),
        ("-42n <= '-0x30'", false),
        ("'3.0' >= 1n", false),
        ("1n < '3.0'", false),
        ("2n < '0x20'", true),
        ("0n >= ''", true),
        ("0n <= null", true),
        ("1n >= true", true),
        ("1n <= 0/0", false),
        ("1n < 1/0", true),
        ("1n === 1", false),
        ("-0n === 0n", true),
        ("!(-0n)", true),
        ("1n !== 0x01n", false),
        ("0x20000000000003 === 9007199254740996", true),
        ("0x20000000000001 === 9007199254740992", true),
        ("1_000 + .5e+1 === 1005", true),
    ] {
        assert_eq!(
            evaluate_script(src, 100, 8192).unwrap(),
            Value::Boolean(result),
            "{src}"
        );
    }
    let src = "'a' + (-0xffn) + ':' + (0x1_0000_0000n*0x1_0000_0000n)";
    assert_eq!(
        evaluate_script(src, 100, 8192).unwrap(),
        Value::String("a-255:18446744073709551616".encode_utf16().collect())
    );
}

#[test]
fn guest_exceptions_are_not_storage_failures() {
    for source in ["+0n", "1n+0", "2n-true", "'2'*2n", "1n/0", "null%2n"] {
        assert_eq!(
            evaluate_script(source, 32, 4096),
            Err(Error::Thrown(Exception::TypeError)),
            "{source}"
        );
    }
    for source in ["42n / 0n", "2n % -0n"] {
        let p = compile_script(source).unwrap();
        let mut t = Task::start(&p, 1024).unwrap();
        let mut fuel = 100;
        assert_eq!(t.resume(&mut fuel), Progress::Thrown(Exception::RangeError));
        let left = fuel;
        assert_eq!(t.resume(&mut fuel), Progress::Thrown(Exception::RangeError));
        assert_eq!(fuel, left);
        assert_eq!(t.collect().unwrap().live_entries, 0);
    }
}
#[test]
fn forced_collection_at_each_instruction_and_result() {
    let p = compile_script("(-9007199254740993n * 2n + 3n) / (1n + 1n)").unwrap();
    let mut t = Task::start(&p, 1024).unwrap();
    for step in 1..p.words().len() {
        assert_eq!(t.resume(&mut 1), Progress::Paused);
        assert_eq!(t.position(), step);
        t.collect().unwrap();
    }
    let result = Progress::Done(Value::BigInt {
        negative: true,
        words: &[0xffffffff, 0x1fffff],
    });
    assert_eq!(t.resume(&mut 1), result);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    assert_eq!(t.resume(&mut 0), result);
}
#[test]
fn retries_keep_one_logical_charge_and_work_exhaustion_is_terminal() {
    let p = compile_script("1n + 1n; 2n + 2n; 3n + 3n").unwrap();
    let mut trace = Task::with_limits(&p, 8192, 80).unwrap();
    trace.set_integer_work(3);
    assert_eq!(
        trace.resume(&mut 10),
        Progress::Done(Value::BigInt {
            negative: false,
            words: &[6]
        })
    );
    assert_eq!(trace.remaining_integer_work(), 0);
    assert!(trace.heap_stats().collections >= 2);
    let mut fail = Task::start(&p, 8192).unwrap();
    fail.set_integer_work(2);
    assert_eq!(fail.resume(&mut 10), Progress::Failed(StorageError::Work));
    fail.set_integer_work(50);
    assert_eq!(fail.resume(&mut 10), Progress::Failed(StorageError::Work));
    let mut cap = Task::with_limits(&p, 8192, 1).unwrap();
    assert_eq!(cap.resume(&mut 10), Progress::Failed(StorageError::Limit));
}

#[test]
fn bitwise_types_and_primitive_loose_equality() {
    for (expr, expected) in [
        ("1n << 100n", "1267650600228229401496703205376"),
        ("-7n >> 1n", "-4"),
        ("-7n << -1n", "-4"),
        ("~0n", "-1"),
        ("~(-1n)", "0"),
        ("-3n & 0xffn", "253"),
        ("3n ^ -9n", "-12"),
        ("1n | 6n & 2n", "3"),
        ("(1n << 127n) >> 10000n", "0"),
    ] {
        assert_eq!(digits(expr), expected, "{expr}");
    }
    for expr in ["1n >>> 0n", "1n | 0", "1 << 1n", "1n ^ false"] {
        assert_eq!(
            evaluate_script(expr, 32, 8192),
            Err(Error::Thrown(Exception::TypeError)),
            "{expr}"
        );
    }
    for (expr, n) in [
        ("-1>>>0", 4294967295.0),
        ("1 << 32", 1.0),
        ("1 + 3 << 2", 16.0),
        ("-2147483649.1 | 0", 2147483647.0),
        ("~(0 / 0)", -1.0),
        ("'42' & true", 0.0),
    ] {
        assert_eq!(
            evaluate_script(expr, 32, 8192),
            Ok(Value::Number(n)),
            "{expr}"
        );
    }
    for expr in [
        "2n == 2",
        "1n == true",
        "0n == ''",
        "1n != '1.0'",
        "0n != null",
        "0n != 0/0",
        "'0' == false",
        "false == 0n",
        "'10' != '010'",
        "null != false",
        "0x20000000000001n != 9007199254740992",
    ] {
        assert_eq!(
            evaluate_script(expr, 32, 8192),
            Ok(Value::Boolean(true)),
            "{expr}"
        );
    }
}
