//! Small embedding entry. The register limit accounts for payload bytes only.
#![no_std]
pub use ruvex_bytecode::Program;
pub use ruvex_compiler::ModuleLimits as CompileLimits;
pub use ruvex_compiler::{
    DynamicError, ModuleError, ModuleLimits, ModuleSource, compile, compile_module_bundle,
    compile_module_scripts, compile_modules, compile_script, compile_script_bundle,
    compile_script_utf16, compile_script_utf16_with_large_functions,
    compile_script_with_large_functions, compile_script_with_limit, compile_scripts,
    compile_scripts_with_large_functions, compile_scripts_with_limit,
};
pub use ruvex_heap::{ReusePolicy, ReuseStats, Traffic};
extern crate alloc;
use alloc::vec::Vec;
pub use ruvex_value::Value;
mod library;
pub use library::Task;
#[cfg(all(
    feature = "host-memory",
    target_has_atomic = "64",
    target_has_atomic = "ptr"
))]
pub use ruvex_heap::SharedBlock;
pub use ruvex_vm::ResultSnapshot;
#[cfg(all(
    feature = "host-memory",
    target_has_atomic = "64",
    target_has_atomic = "ptr"
))]
pub use ruvex_vm::memory::AgentHost;
#[cfg(feature = "host-memory")]
pub use ruvex_vm::memory::{MemoryNamespace, MemoryOperation};
pub use ruvex_vm::{
    AsyncHostFunction, DataModule, Exception, ExportValue, Feature, HostArgument, HostArguments,
    HostFunction, HostRequest, HostReturn, HostValue, Progress, ResourceModule, format_integer,
};
#[cfg(feature = "temporal-provider")]
pub use ruvex_vm::{
    CalendarFields, DateDifference, DateFields, IsoDateTime, TemporalProvider, YearMonthFields,
};
#[cfg(feature = "intl")]
pub use ruvex_vm::{Collation, DecimalFormat, LocaleProvider, RegionPreferences};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Compile(ruvex_compiler::Error),
    Storage(ruvex_heap::StorageError),
    Exhausted,
    Unsupported(Feature),
    Thrown(Exception),
    Uncaught,
}

fn owned(view: ruvex_value::View<'_>) -> Result<Value, Error> {
    if let Value::String(units) = view {
        let mut output = Vec::new();
        output
            .try_reserve_exact(units.len())
            .map_err(|_| Error::Storage(ruvex_heap::StorageError::Allocation))?;
        output.extend_from_slice(units);
        return Ok(Value::String(output));
    }
    if let Value::BigInt { negative, words } = view {
        let mut output = Vec::new();
        output
            .try_reserve_exact(words.len())
            .map_err(|_| Error::Storage(ruvex_heap::StorageError::Allocation))?;
        output.extend_from_slice(words);
        return Ok(Value::BigInt {
            negative,
            words: output,
        });
    }
    Ok(view.map_payloads(|_| unreachable!(), |_| unreachable!()))
}

pub fn initial_global(name: &str) -> Option<Value> {
    ruvex_intrinsics::GLOBAL_CONSTANTS
        .into_iter()
        .find(|(key, _)| *key == name)
        .map(|(_, v)| v)
}

/// Run a verified program independently of its source.
pub fn execute(
    program: &ruvex_bytecode::Program,
    fuel: u64,
    frame_bytes: usize,
) -> Result<Value, Error> {
    execute_with_clock(program, fuel, frame_bytes, None)
}

/// Execute with an optional host clock returning milliseconds since the Unix epoch.
pub fn execute_with_clock(
    program: &ruvex_bytecode::Program,
    fuel: u64,
    frame_bytes: usize,
    clock: Option<fn() -> i64>,
) -> Result<Value, Error> {
    if let Some(result) = ruvex_vm::try_execute_scalar(program, fuel, frame_bytes) {
        return owned(result);
    }
    execute_configured(program, fuel, frame_bytes, |task| {
        task.set_wall_clock(clock);
        Ok(())
    })
}

/// Execute once after installing host services on a fresh task.
/// Configuration runs even for a scalar program. An error prevents execution.
#[inline(never)]
pub fn execute_configured<'p>(
    program: &'p Program,
    mut fuel: u64,
    frame_bytes: usize,
    configure: impl FnOnce(&mut Task<'p>) -> Result<(), Error>,
) -> Result<Value, Error> {
    let mut task = Task::start(program, frame_bytes).map_err(Error::Storage)?;
    configure(&mut task)?;
    match task.resume(&mut fuel) {
        Progress::Done(v) => owned(v),
        Progress::Object => Err(Error::Unsupported(Feature::ObjectTransfer)),
        Progress::Failed(e) => Err(Error::Storage(e)),
        Progress::Paused => Err(Error::Exhausted),
        Progress::Unsupported(f) => Err(Error::Unsupported(f)),
        Progress::Thrown(e) => Err(Error::Thrown(e)),
        Progress::Raised(_) | Progress::RaisedObject => Err(Error::Uncaught),
    }
}

/// Evaluate Script statements in a single register frame.
pub fn evaluate_script(source: &str, fuel: u64, frame_bytes: usize) -> Result<Value, Error> {
    execute(
        &compile_script(source).map_err(Error::Compile)?,
        fuel,
        frame_bytes,
    )
}

/// One-shot expression evaluation. Use compile and Task to resume a paused program.
pub fn evaluate(source: &str, fuel: u64, frame_bytes: usize) -> Result<Value, Error> {
    execute(&compile(source).map_err(Error::Compile)?, fuel, frame_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;
    #[test]
    fn strings_observe_code_units_and_primitive_conversions() {
        for (src, expected) in [
            (r#"'\uD83D' + '\uDE42' === '🙂'"#, true),
            ("'🌲' < '\\ue000'", true),
            ("'10' < '2'", true),
            ("'10' < 2", false),
            ("'0b101' * '2' === 10", true),
            ("'-0x10' <= 1", false),
            ("1 / +'-0' === -1/0", true),
            ("!'\\0'", false),
            ("!''", true),
            ("('abc' + 2) === 'abc2'", true),
            ("'' + (0/0) === 'NaN'", true),
            ("'a' + (1/0) === 'aInfinity'", true),
            ("'' + -0 === '0'", true),
            ("'0' !== 0", true),
            ("0/0 >= '0'", false),
            ("(true ? '3' : '4') + null + false === '3nullfalse'", true),
        ] {
            assert_eq!(evaluate(src, 100, 1024), Ok(Boolean(expected)), "{src}");
        }
        let out = evaluate_script(r#"'use strict'; '\uDC00' + 'A'"#, 100, 1024).unwrap();
        assert_eq!(out, String(alloc::vec![0xdc00, 65]));
    }
    #[test]
    fn string_recovery_and_storage_failures() {
        let program = compile(r#"'A' + '\uD800' + 'B'"#).unwrap();
        let len = program.words().len() as u64;
        let expected = Progress::Done(String(&[65, 0xd800, 66]));
        for split in 0..=len {
            let mut task = Task::with_limits(&program, 512, 256).unwrap();
            let mut first = split;
            assert_eq!(task.resume(&mut first) == Progress::Paused, split < len);
            let mut last = len - split;
            assert_eq!(task.resume(&mut last), expected);
            let before = task.dynamic_text_bytes();
            assert_eq!(
                before,
                ruvex_heap::text_charge(2).unwrap() + ruvex_heap::text_charge(3).unwrap()
            );
            assert_eq!(task.resume(&mut last), expected);
            assert_eq!(task.dynamic_text_bytes(), before);
        }
        let mut small = Task::with_limits(&program, 512, 0).unwrap();
        let mut fuel = len;
        let failure = Progress::Failed(ruvex_heap::StorageError::Limit);
        assert_eq!(small.resume(&mut fuel), failure);
        let saved = fuel;
        assert_eq!(small.resume(&mut fuel), failure);
        assert_eq!(fuel, saved);
        assert_eq!(small.dynamic_text_bytes(), 0);
        let literal = compile("'ABC'").unwrap();
        let mut t = Task::with_limits(&literal, 512, 0).unwrap();
        let mut two = 2;
        assert_eq!(t.resume(&mut two), Progress::Done(String(&[65, 66, 67])));
        assert_eq!(t.dynamic_text_bytes(), 0);
    }
    #[test]
    fn ordinary_compiled_script_reuses_overwritten_strings() {
        let mut src = "('X' + 'Y');".repeat(2500);
        src.push_str("'A'+'B'");
        let p = compile_script(&src).unwrap();
        assert_eq!(p.slots(), 2);
        let mut cap = Task::with_limits(&p, 1024, 512).unwrap();
        let mut budget = p.words().len() as u64;
        assert_eq!(cap.resume(&mut budget), Progress::Done(String(&[65, 66])));
        assert_eq!(
            cap.reused_text_buffers(),
            if cfg!(feature = "disable-text-buffer-reuse") {
                0
            } else {
                2500
            }
        );
        assert_eq!(cap.heap_stats().collections, 0);
        assert_eq!(cap.heap_stats().live_entries, 1);
        assert_eq!(budget, 0);
        let mut reference = Task::with_limits(&p, 1024, 512).unwrap();
        reference.set_text_reuse(false);
        let mut budget = p.words().len() as u64;
        assert_eq!(
            reference.resume(&mut budget),
            Progress::Done(String(&[65, 66]))
        );
        assert!(reference.heap_stats().collections > 0);
        assert_eq!(budget, 0);
    }
    #[test]
    fn script_completion_and_budget() {
        for s in ["", ";{};", "// nothing", "#! ignored\n/* also */"] {
            assert_eq!(evaluate_script(s, 2, 128), Ok(Undefined));
        }
        assert_eq!(evaluate_script("1; { 3; {} } ; ", 3, 128), Ok(Number(3.0)));
        // Two dead completions disappear. Only the last load and return remain.
        assert_eq!(compile_script("1; 3; 5").unwrap().words().len(), 2);
        assert_eq!(evaluate_script("1; 3; 5", 1, 128), Err(Error::Exhausted));
        assert_eq!(evaluate_script("1; 3; 5", 2, 128), Ok(Number(5.0)));
        assert_eq!(evaluate_script("1;\n2\n+4*3", 100, 128), Ok(Number(14.0)));
        assert!(matches!(
            evaluate_script("2; 'oops", 0, 0),
            Err(Error::Compile(_))
        ));
    }
    #[test]
    fn primitive_expressions() {
        for (src, value) in [
            ("false ? 9 : 3 + 4*2", Number(11.0)),
            ("1 + (false ? 9 : 0 ? 2 : 3) * 4", Number(13.0)),
            ("+true === 1", Boolean(true)),
            ("null === 0", Boolean(false)),
            ("0/0 === 0/0", Boolean(false)),
            ("-0", Number(-0.0)),
            ("1/-0", Number(f64::NEG_INFINITY)),
            ("2e2%3 === 2 ? !null : false;", Boolean(true)),
            ("0 / 0", Number(f64::NAN)),
        ] {
            assert!(evaluate(src, 100, 1024).unwrap().same_value(value), "{src}");
        }
        assert_eq!(initial_global("undefined"), Some(Undefined));
        assert_eq!(initial_global("absent"), None);
    }
    #[test]
    fn charge_only_executed_words() {
        let src = "false ? 1+2+3 : 9";
        // The false test folds to one jump. The untaken arm is unpaid.
        assert_eq!(evaluate(src, 2, 128), Err(Error::Exhausted));
        assert_eq!(evaluate(src, 3, 128), Ok(Number(9.0)));
        assert!(matches!(evaluate(src, 100, 1), Err(Error::Storage(_))));
        assert!(matches!(evaluate("1 +", 100, 128), Err(Error::Compile(_))));
        let p = compile(src).unwrap();
        let mut t = Task::start(&p, 128).unwrap();
        let mut budget = 2;
        assert_eq!(t.resume(&mut budget), Progress::Paused);
        budget += 2;
        assert_eq!(t.resume(&mut budget), Progress::Done(Number(9.0)));
        assert_eq!(budget, 1);
    }
}
