//! Stateless test transport. The engine never receives an expected outcome,
//! test name, feature list, or assertion substitute.
use ruvex_compiler::Error;
use ruvex_engine::{
    MemoryNamespace, MemoryOperation, Progress, Task, compile_script, compile_scripts,
};
use ruvex_heap::StorageError;
use ruvex_syntax::ErrorKind;
use std::io::{self, BufReader, Read, Write};

const LIMIT: usize = 16 << 20;
const MAX_HARNESS: usize = 128;
const MODULE: u8 = 1;
const ASYNC: u8 = 2;
const HOST: u8 = 4;
const RAW: u8 = 8;

// This test host grants only operations implemented by the engine.
// Unsupported hooks must never satisfy a test by throwing a guest error.
const MEMORY: MemoryNamespace<'static> = MemoryNamespace {
    name: "$262",
    exports: &[
        ("gc", MemoryOperation::Collect),
        ("detachArrayBuffer", MemoryOperation::DetachArrayBuffer),
        ("AbstractModuleSource", MemoryOperation::Unavailable),
        ("global", MemoryOperation::Unavailable),
        ("createRealm", MemoryOperation::Unavailable),
        ("evalScript", MemoryOperation::Unavailable),
        ("IsHTMLDDA", MemoryOperation::Unavailable),
        ("agent", MemoryOperation::Unavailable),
    ],
};

fn number(input: &mut impl Read) -> io::Result<usize> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

fn text(input: &mut impl Read, bytes: &mut usize) -> io::Result<String> {
    let n = number(input)?;
    *bytes = bytes.checked_sub(n).ok_or(io::ErrorKind::InvalidData)?;
    let mut src = vec![0u8; n];
    input.read_exact(&mut src)?;
    String::from_utf8(src).map_err(|_| io::ErrorKind::InvalidData.into())
}

// Diagnostic reason codes stay on the test transport. Integrity failures
// must never look like fuel exhaustion or an expected guest exception.
fn storage(error: StorageError) -> &'static str {
    match error {
        StorageError::Limit => "limit-storage",
        StorageError::Allocation => "limit-allocation",
        StorageError::IdentitySpace => "limit-identity",
        StorageError::InvalidHandle | StorageError::Kind => "storage-error",
        StorageError::Work => "limit-work",
    }
}

const SLICE: u64 = 1_000_000;

#[derive(Default)]
struct Measurement {
    first_pc: usize,
    pauses: u8,
    max_sampled_depth: usize,
    used: u64,
}
#[cfg(test)]
fn execute(flags: u8, source: &str, harness: &[String]) -> (&'static str, usize) {
    execute_with(flags, source, harness, None)
}
fn execute_with(
    flags: u8,
    source: &str,
    harness: &[String],
    mut replay: Option<&mut Measurement>,
) -> (&'static str, usize) {
    if flags & MODULE != 0 {
        return ("unsupported-module", 0);
    }
    match compile_script(source) {
        Ok(_) => {}
        Err(Error::Syntax(err)) => {
            let kind = match err.kind {
                ErrorKind::InvalidToken | ErrorKind::InvalidBinding => "parse-SyntaxError",
                ErrorKind::Expected | ErrorKind::Trailing => "unsupported-syntax",
                ErrorKind::Limit => "limit-syntax",
                ErrorKind::Allocation => "limit-allocation",
            };
            return (kind, err.at as usize);
        }
        Err(Error::Unsupported(span)) => return ("unsupported-compile", span.start as usize),
        Err(Error::Allocation) => return ("limit-allocation", 0),
        Err(Error::Limit(span)) => return ("limit-compile", span.start as usize),
        Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
    };
    if flags & ASYNC != 0 {
        return ("unsupported-async", 0);
    }
    if flags & HOST != 0 {
        return ("unsupported-host", 0);
    }
    // The source parse above has no helper context. Accepted helpers run
    // in order in one new task. A helper failure cannot satisfy a test.
    // Raw mode omits all helpers but still has host-defined names.
    let program = {
        let mut parts = Vec::with_capacity(harness.len() + 1);
        for (index, script) in harness.iter().enumerate() {
            match compile_script(script) {
                Ok(_) => {}
                Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
                Err(Error::Allocation) => return ("limit-allocation", index),
                Err(Error::Limit(_)) => return ("limit-helper", index),
                Err(Error::Syntax(err))
                    if matches!(err.kind, ErrorKind::Allocation | ErrorKind::Limit) =>
                {
                    return ("limit-helper", index);
                }
                Err(_) => return ("unsupported-harness", index),
            }
            parts.push(script.as_str());
        }
        parts.push(source);
        match compile_scripts(&parts) {
            Ok(program) => program,
            Err(Error::Allocation) => return ("limit-allocation", 0),
            Err(Error::Limit(span)) => return ("limit-link", span.start as usize),
            Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
            Err(_) => return ("unsupported-realm", 0),
        }
    };
    let mut task = match Task::with_memory(&program, 1 << 20, 8 << 20, &MEMORY) {
        Ok(task) => task,
        Err(e) => return (storage(e), 0),
    };
    task.reserve_script_globals(&["print"]);
    let result = loop {
        let mut fuel = SLICE;
        let outcome = task.resume(&mut fuel);
        if let Some(stats) = replay.as_deref_mut() {
            stats.used += SLICE - fuel;
            if matches!(outcome, Progress::Paused) && stats.pauses < 7 {
                if stats.pauses == 0 {
                    stats.first_pc = task.position();
                }
                stats.max_sampled_depth = stats.max_sampled_depth.max(task.call_depth());
                stats.pauses += 1;
                continue;
            }
        }
        break match outcome {
            Progress::Failed(e) => (storage(e), task.position()),
            Progress::Thrown(ruvex_engine::Exception::TypeError) => {
                ("runtime-TypeError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::ReferenceError) => {
                ("runtime-ReferenceError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::SyntaxError) => {
                ("runtime-SyntaxError", task.position())
            }
            Progress::Thrown(ruvex_engine::Exception::RangeError) => {
                ("runtime-RangeError", task.position())
            }
            Progress::RaisedObject => {
                let status = if task.uncaught_has_prototype(&b"Test262Error".map(u16::from)) {
                    "runtime-Test262Error"
                } else {
                    "runtime-Thrown"
                };
                (status, task.position())
            }
            Progress::Raised(_) => ("runtime-Thrown", task.position()),
            Progress::Unsupported(ruvex_engine::Feature::HostBinding) => {
                ("unsupported-host", task.position())
            }
            Progress::Unsupported(_) => ("unsupported-runtime", task.position()),
            Progress::Paused => ("limit-fuel", task.position()),
            Progress::Object | Progress::Done(_) => ("normal", task.position()),
        };
    };
    if usize::from(task.script_index()) < harness.len() {
        return match result.0 {
            "unsupported-runtime" => (
                "unsupported-helper-runtime",
                usize::from(task.script_index()),
            ),
            "storage-error" | "unsupported-host" => result,
            reason if reason.starts_with("limit-") => result,
            _ => ("harness-error", usize::from(task.script_index())),
        };
    }
    result
}

#[cfg(test)]
fn serve(input: impl Read, output: impl Write) -> io::Result<()> {
    drive(input, output, false)
}
fn drive(mut input: impl Read, mut output: impl Write, replay: bool) -> io::Result<()> {
    let mut head = [0u8; 1];
    while input.read(&mut head)? != 0 {
        let flags = head[0];
        let count = number(&mut input)?;
        if flags & !(MODULE | ASYNC | HOST | RAW) != 0
            || count > MAX_HARNESS
            || flags & RAW != 0 && count != 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = LIMIT;
        let source = text(&mut input, &mut bytes)?;
        let mut harness = Vec::with_capacity(count);
        for _ in 0..count {
            harness.push(text(&mut input, &mut bytes)?);
        }
        let mut stats = Measurement::default();
        let (status, offset) = execute_with(flags, &source, &harness, replay.then_some(&mut stats));
        if replay {
            writeln!(
                output,
                "{status} {offset} {} {} {} {}",
                stats.first_pc, stats.pauses, stats.max_sampled_depth, stats.used
            )?;
        } else {
            writeln!(output, "{status} {offset}")?;
        }
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let replay = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(a), None) if a == "--resume" => true,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    drive(
        BufReader::new(io::stdin().lock()),
        io::stdout().lock(),
        replay,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outcome_is_not_based_on_expectation() {
        assert_eq!(execute(RAW, "; {} /* ok */", &[]).0, "normal");
        assert_eq!(execute(RAW, "1 + 2", &[]).0, "normal");
        assert_eq!(execute(RAW, "0; let x = 1", &[]).0, "normal");
        assert_eq!(execute(RAW, "0; let [x] = y", &[]).0, "unsupported-syntax");
        assert_eq!(execute(0, "$262", &["let aux=1".into()]).0, "normal");
        assert_eq!(
            execute(0, "let print=0;print", &["let aux=1".into()]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "x; let x", &[]).0, "runtime-ReferenceError");
        assert_eq!(execute(RAW, "x; let x; var x", &[]).0, "parse-SyntaxError");
        assert_eq!(execute(RAW, "let NaN", &[]).0, "runtime-SyntaxError");
        assert_eq!(execute(RAW, "/*", &[]).0, "parse-SyntaxError");
        assert_eq!(execute(RAW, "null.length", &[]).0, "runtime-TypeError");
        assert_eq!(execute(RAW, "'x'.toString()", &[]).0, "normal");
        assert_eq!(execute(RAW, "'x'.trim()", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "'x'.normalize()", &[]).0,
            "unsupported-runtime"
        );
        assert_eq!(execute(RAW, "f(1)", &[]).0, "runtime-ReferenceError");
        assert_eq!(
            execute(RAW, "function f(a){return a} f(1)", &[]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "Object.keys({})", &[]).0, "normal");
        assert_eq!(execute(MODULE | RAW, "#!\n", &[]).0, "unsupported-module");
        assert_eq!(execute(0, "1", &["true".to_owned()]).0, "normal");
        assert_eq!(
            execute(0, "fn()", &["function fn() {}".to_owned()]).0,
            "normal"
        );
        assert_eq!(
            execute(0, "1", &["function fn() { throw 1; }".to_owned()]).0,
            "normal"
        );
        assert_eq!(execute(RAW, "throw 'x'", &[]).0, "runtime-Thrown");
        assert_eq!(execute(RAW, "try{throw 1}catch(e){e}", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "throw new RangeError()", &[]).0,
            "runtime-RangeError"
        );
        assert_eq!(
            execute(0, "1", &["let [first]=[1]".to_owned()]).0,
            "unsupported-harness"
        );
        assert_eq!(execute(ASYNC, "2", &[]).0, "unsupported-async");
    }

    #[test]
    fn portable_image_contains_no_grant() {
        use ruvex_engine::{Feature, Value};
        let bytes = ruvex_image::encode(
            &compile_scripts(&[
                "let b = new ArrayBuffer(1);",
                "$262.detachArrayBuffer(b);$262.gc();b.detached&&42",
            ])
            .unwrap(),
        )
        .unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        let detach_only = MemoryNamespace {
            name: "$262",
            exports: &[
                ("detachArrayBuffer", MemoryOperation::DetachArrayBuffer),
                ("gc", MemoryOperation::Unavailable),
            ],
        };
        let mut denied = Task::start(&program, 1 << 18).unwrap();
        let mut partial = Task::with_memory(&program, 1 << 18, 1 << 20, &detach_only).unwrap();
        let mut granted = Task::with_memory(&program, 1 << 18, 1 << 20, &MEMORY).unwrap();
        assert_eq!(
            granted.resume(&mut 1000),
            Progress::Done(Value::Number(42.))
        );
        assert_eq!(
            denied.resume(&mut 1000),
            Progress::Thrown(ruvex_engine::Exception::ReferenceError)
        );
        assert_eq!(
            partial.resume(&mut 1000),
            Progress::Unsupported(Feature::HostBinding)
        );
        assert_eq!(partial.heap_stats().collections, 0);
        assert_eq!(granted.heap_stats().collections, 1);
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
    }

    #[test]
    fn memory_hooks_are_real_and_bounded() {
        let detach = "let b=new ArrayBuffer(4);let a=new Uint8Array(b);$262.detachArrayBuffer(b);$262.gc();if(a.length!==0||!b.detached)throw 0";
        assert_eq!(execute(RAW, detach, &[]).0, "normal");
        assert_eq!(
            execute(
                0,
                "f(new ArrayBuffer(8))",
                &[
                    "function f(b){$262.detachArrayBuffer(b);$262.gc();if(!b.detached)throw 0}"
                        .into()
                ]
            )
            .0,
            "normal"
        );
        assert_eq!(
            execute(0, "$262.detachArrayBuffer({})", &[]).0,
            "runtime-TypeError"
        );
        assert_eq!(
            execute(0, "try{$262.createRealm()}catch(e){}", &[]).0,
            "unsupported-host"
        );
        assert_eq!(execute(HOST, "$262.gc()", &[]).0, "unsupported-host");
    }

    #[test]
    fn helper_execution_is_required_and_isolated() {
        assert_eq!(
            execute(0, "try{$262.global}catch(e){}", &[]).0,
            "unsupported-host"
        );
        assert_eq!(execute(0, "let $262=42;$262", &[]).0, "normal");
        let functions = ["let start=40; function test(){return start+2}".to_owned()];
        assert_eq!(execute(0, "if(test()!==42)throw 0", &functions).0, "normal");
        assert_eq!(execute(0, "test()", &[]).0, "runtime-ReferenceError");
        assert_eq!(
            execute(0, "throw new TypeError()", &["null.x".to_owned()]),
            ("harness-error", 0)
        );
        assert_eq!(
            execute(0, "throw 1", &["Object.entries({})".to_owned()]).0,
            "unsupported-helper-runtime"
        );
        assert_eq!(
            execute(0, "f()", &["function f(){throw 1}".to_owned()]).0,
            "runtime-Thrown"
        );
    }

    #[test]
    fn thrown_guest_objects_need_the_actual_helper_prototype() {
        let helper = ["function Test262Error(){}".to_owned()];
        assert_eq!(
            execute(0, "throw new Test262Error()", &helper).0,
            "runtime-Test262Error"
        );
        assert_eq!(
            execute(
                0,
                "throw {name:'Test262Error',constructor:Test262Error}",
                &helper
            )
            .0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw {get constructor(){throw 0}}", &helper).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 'Test262Error'", &helper).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(
                0,
                "1",
                &["function Test262Error(){}throw new Test262Error()".into()]
            )
            .0,
            "harness-error"
        );
    }
    #[test]
    fn charge_new_slices_only_for_a_replay() {
        // Keep this synthetic slicing test beyond one budget even with
        // direct input registers. The suite and its budget are unchanged.
        let source = "'use strict';function f(n){if(!n)return 42;return f(n-1)}f(300000)";
        let primary = execute(RAW, source, &[]);
        assert_eq!(primary.0, "limit-fuel");
        let mut stats = Measurement::default();
        let again = execute_with(RAW, source, &[], Some(&mut stats));
        assert_eq!(again.0, "normal");
        assert_eq!(stats.first_pc, primary.1);
        assert_eq!(stats.max_sampled_depth, 1);
        assert!(stats.used > SLICE && stats.used <= SLICE * 8);
    }
    #[test]
    fn storage_faults_are_never_budget_outcomes() {
        assert_eq!(storage(StorageError::InvalidHandle), "storage-error");
        assert_eq!(storage(StorageError::Kind), "storage-error");
        assert_eq!(storage(StorageError::Work), "limit-work");
        assert_eq!(execute(RAW, &" ".repeat(1 << 20), &[]).0, "limit-syntax");
    }
    #[test]
    fn frames_preserve_lines_and_fail_closed() {
        let mut stream = vec![];
        for source in ["#!\r1", "//foo\n#!", "2"] {
            stream.push(RAW);
            stream.extend(0u32.to_le_bytes());
            stream.extend((source.len() as u32).to_le_bytes());
            stream.extend(source.as_bytes());
        }
        let mut output = vec![];
        serve(stream.as_slice(), &mut output).unwrap();
        // Both raw Scripts now enter the shared-name table before user code.
        assert_eq!(output, b"normal 3\nparse-SyntaxError 6\nnormal 3\n");
        stream.pop();
        assert_eq!(
            serve(stream.as_slice(), io::sink()).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let mut oversized = vec![RAW, 0, 0, 0, 0];
        oversized.extend(u32::MAX.to_le_bytes());
        assert_eq!(
            serve(oversized.as_slice(), io::sink()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
