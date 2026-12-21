//! Stateless test transport. The engine never receives an expected outcome,
//! inventory metadata, feature list, or assertion substitute. Module identities
//! are required to resolve cycles.
use ruvex_compiler::{Error, ModuleError, ModuleSource, compile_modules};
use ruvex_engine::{
    MemoryNamespace, MemoryOperation, Progress, Task, compile_script, compile_scripts,
};
use ruvex_heap::StorageError;
use ruvex_syntax::ErrorKind;
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: usize = 16 << 20;
const MAX_HARNESS: usize = 128;
const MODULE: u8 = 1;
const ASYNC: u8 = 2;
const HOST: u8 = 4;
const RAW: u8 = 8;
const GRAPH: u8 = 16;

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
        StorageError::UninitializedBinding => "storage-error",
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
    execute_with(flags, source, harness, &[], None)
}
fn execute_with(
    flags: u8,
    source: &str,
    harness: &[String],
    files: &[(String, String)],
    mut replay: Option<&mut Measurement>,
) -> (&'static str, usize) {
    let module = flags & MODULE != 0;
    let entry = files.first().map_or("", |(k, _)| k.as_str());
    let mut graph = Vec::new();
    if module {
        graph.push(ModuleSource {
            specifier: entry,
            source,
        });
        graph.extend(files.iter().skip(1).map(|(key, body)| ModuleSource {
            specifier: key,
            source: body,
        }));
    }
    let compiled = if module {
        match compile_modules(&graph, entry) {
            Ok(p) => Ok(p),
            Err(ModuleError::Compile(e)) => Err(e),
            Err(ModuleError::DependencySyntax(e)) => {
                let reason = match e.kind {
                    ErrorKind::InvalidToken | ErrorKind::InvalidBinding => "resolution-SyntaxError",
                    ErrorKind::Expected | ErrorKind::Trailing => "unsupported-syntax",
                    ErrorKind::Limit => "limit-syntax",
                    ErrorKind::Allocation => "limit-allocation",
                };
                return (reason, e.at as usize);
            }
            Err(ModuleError::Limit) => return ("limit-link", 0),
            Err(ModuleError::AmbiguousExport | ModuleError::MissingExport) => {
                return ("resolution-SyntaxError", 0);
            }
            Err(_) => return ("unsupported-module", 0),
        }
    } else {
        compile_script(source)
    };
    match compiled {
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
    let asynchronous = flags & ASYNC != 0;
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
        if asynchronous {
            parts.push("var print = $262.emitText;");
        }
        let compiled = if module {
            let compiled = ruvex_compiler::compile_module_bundle(&parts, &graph, entry);
            match compiled {
                Ok(p) => Ok(p),
                Err(ModuleError::Compile(e)) => Err(e),
                Err(ModuleError::Limit) => return ("limit-link", 0),
                Err(ModuleError::AmbiguousExport | ModuleError::MissingExport) => {
                    return ("resolution-SyntaxError", 0);
                }
                Err(_) => return ("unsupported-module", 0),
            }
        } else {
            parts.push(source);
            compile_scripts(&parts)
        };
        match compiled {
            Ok(program) => program,
            Err(Error::Allocation) => return ("limit-allocation", 0),
            Err(Error::Limit(span)) => return ("limit-link", span.start as usize),
            Err(Error::Invalid(err)) => return ("invalid-bytecode", err.pc),
            Err(_) => return ("unsupported-realm", 0),
        }
    };
    let completions = AtomicUsize::new(0);
    let observer = |line: &[u16]| {
        if line
            .iter()
            .copied()
            .eq("Test262:AsyncTestComplete".encode_utf16())
        {
            completions.fetch_add(1, Ordering::Relaxed);
        } else if line.starts_with(&b"Test262:AsyncTestFailure:".map(u16::from)) {
            completions.fetch_or(1usize << (usize::BITS - 1), Ordering::Relaxed);
        }
    };
    let mut exports = MEMORY.exports.to_vec();
    if asynchronous {
        exports.push(("emitText", MemoryOperation::EmitText));
    }
    let namespace = MemoryNamespace {
        name: MEMORY.name,
        exports: &exports,
    };
    let mut task = match Task::with_memory(&program, 1 << 20, 8 << 20, &namespace) {
        Ok(task) => task,
        Err(e) => return (storage(e), 0),
    };
    task.set_wall_clock(Some(|| {
        use std::time::{SystemTime, UNIX_EPOCH};
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(e) => -(e.duration().as_millis() as i64),
        }
    }));
    // The static graph grants no dynamic import capabilities.
    if let Err(e) = task.configure_imports(None) {
        return (storage(e), 0);
    }
    if asynchronous {
        task.set_text_sink(&observer);
    } else {
        task.reserve_script_globals(&["print"]);
    }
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
    if usize::from(task.script_index()) < harness.len() + usize::from(asynchronous) {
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
    if asynchronous && result.0 == "normal" && completions.load(Ordering::Relaxed) != 1 {
        return ("runtime-AsyncIncomplete", result.1);
    }
    result
}

#[cfg(test)]
fn serve(input: impl Read, output: impl Write) -> io::Result<()> {
    drive(input, output, false)
}
fn read_graph(input: &mut impl Read, bytes: &mut usize) -> io::Result<Vec<(String, String)>> {
    let count = number(input)?;
    if count > 255 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut table = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let key = text(input, bytes)?;
        let Some(name) = key.strip_prefix("./") else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if name.is_empty() || name.contains(['/', '\\']) || table.iter().any(|(k, _)| k == &key) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let value = if i == 0 {
            String::new()
        } else {
            text(input, bytes)?
        };
        table.push((key, value));
    }
    Ok(table)
}
fn drive(mut input: impl Read, mut output: impl Write, replay: bool) -> io::Result<()> {
    let mut head = [0u8; 1];
    while input.read(&mut head)? != 0 {
        let flags = head[0];
        let count = number(&mut input)?;
        if flags & !(MODULE | ASYNC | HOST | RAW | GRAPH) != 0
            || flags & GRAPH != 0 && flags & MODULE == 0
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
        let files = if flags & GRAPH != 0 {
            read_graph(&mut input, &mut bytes)?
        } else {
            Vec::new()
        };
        let mut stats = Measurement::default();
        let (status, offset) = execute_with(
            flags,
            &source,
            &harness,
            &files,
            replay.then_some(&mut stats),
        );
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
    fn module_failures_preserve_phase() {
        let files = [
            ("./main".to_owned(), String::new()),
            ("./dep".to_owned(), "break;".to_owned()),
        ];
        for (src, reason) in [
            ("export default const x=1", "parse-SyntaxError"),
            ("import './dep'", "resolution-SyntaxError"),
            ("import './missing'", "unsupported-module"),
            ("import './main'", "normal"),
        ] {
            assert_eq!(execute_with(MODULE, src, &[], &files, None).0, reason);
        }
    }

    #[test]
    fn async_completion_requires_exactly_one_success_after_draining_jobs() {
        let scripts=[r#"function done(){print("Test262:AsyncTestComplete")} function fail(){print("Test262:AsyncTestFailure:error")}"#.to_owned()];
        for src in [
            "async function f(){return 42}f().then(v=>v===42?done():fail(),fail)",
            "let n=0;async function f(){n=40;let v=await 2;return n+v}f().then(v=>v===42?done():fail(),fail);if(n!==40)fail()",
            "async function f(){try{await Promise.reject(42)}catch(e){return e}}f().then(v=>v===42?done():fail(),fail)",
            "async function f(){throw 42}f().then(fail,e=>e===42?done():fail())",
            "let f=async x=>await x;f(42).then(v=>v===42?done():fail(),fail)",
            "let o={x:40,async f(a){return this.x+await a}};o.f(2).then(v=>v===42?done():fail(),fail)",
            "let r=Promise.withResolvers();Promise.all([r.promise,2]).then(v=>v[0]===40&&v[1]===2?done():fail(),fail);r.resolve(40)",
            "Promise.any([]).then(fail,e=>e instanceof AggregateError&&e.errors.length===0?done():fail())",
            "Promise.race([Promise.resolve(42),0]).then(v=>v===42?done():fail(),fail)",
            "Promise.allSettled([42,Promise.reject(1)]).then(v=>v[0].value===42&&v[1].reason===1?done():fail(),fail)",
            "Promise.resolve(42).finally(()=>Promise.resolve(0)).then(v=>v===42?done():fail(),fail)",
            "Promise.reject(42).finally(()=>{}).catch(v=>v===42?done():fail())",
            "Promise.resolve(0).finally(()=>{throw 42}).catch(v=>v===42?done():fail())",
            "Promise.try((a,b)=>a+b,40,2).then(v=>v===42?done():fail(),fail)",
            "let n=0;Promise.resolve(40).then(x=>x+n).then(x=>x===42?done():fail());n=2;",
            "let s='';Promise.resolve().then(()=>s+='a').then(()=>s==='ab'?done():fail());Promise.resolve().then(()=>s+='b')",
            "Promise.resolve().then(()=>{throw 42}).catch(x=>x===42?done():fail())",
            "Promise.resolve({then(y,n){y(42);n(1);throw 2}}).then(x=>x===42?done():fail(),fail)",
            "Promise.reject(42).then().catch(x=>x===42?done():fail())",
            "Promise.resolve(41).then(x=>Promise.resolve(x+1)).then(x=>x===42?done():fail())",
            "let p=Promise.resolve().then(()=>p);p.catch(e=>e instanceof TypeError?done():fail())",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
        for src in [
            "done();done()",
            "fail()",
            "done();Promise.resolve().then(fail)",
            "Promise.resolve().then(()=>{})",
        ] {
            assert_ne!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }
    #[test]
    fn outcome_is_not_based_on_expectation() {
        assert_eq!(execute(RAW, "; {} /* ok */", &[]).0, "normal");
        assert_eq!(execute(RAW, "1 + 2", &[]).0, "normal");
        assert_eq!(execute(RAW, "0; let x = 1", &[]).0, "normal");
        assert_eq!(
            execute(RAW, "0; let [x] = y", &[]).0,
            "runtime-ReferenceError"
        );
        assert_eq!(execute(RAW, "0; let [x] = [42]", &[]).0, "normal");
        assert_eq!(execute(RAW, "function* f(){} f().next()", &[]).0, "normal");
        assert_eq!(execute(RAW, "async function* f(){}", &[]).0, "normal");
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
        assert_eq!(execute(MODULE | RAW, "#!\n", &[]).0, "normal");
        assert_eq!(
            execute(MODULE | RAW, "import 'unavailable'", &[]).0,
            "unsupported-module"
        );
        assert_eq!(
            execute(
                MODULE,
                "export const n = shared+2; if(n!==42)throw 0",
                &["var shared=40;".to_owned()]
            )
            .0,
            "normal"
        );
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
            execute(0, "if(first!==1)throw 1", &["let [first]=[1]".to_owned()]).0,
            "normal"
        );
        assert_eq!(
            execute(
                0,
                "if(answer!==42)throw 1",
                &["var answer;with({n:42})answer=n".to_owned()]
            )
            .0,
            "normal"
        );
        assert_eq!(
            execute(0, "1", &["let = ;".to_owned()]).0,
            "unsupported-harness"
        );
        assert_eq!(execute(ASYNC, "2", &[]).0, "runtime-AsyncIncomplete");
    }

    #[test]
    fn async_generator_queue() {
        let scripts = [r#"function done(){print("Test262:AsyncTestComplete")}
            function fail(){print("Test262:AsyncTestFailure:incorrect")}
            function check(v){v===42?done():fail()}"#
            .to_owned()];
        for src in [
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({get return(){throw 42}}).then(fail,check)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({return(){return Promise.reject(42)}}).then(fail,check)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({return(){return Promise.resolve(42)}}).then(x=>x===undefined?done():fail(),fail)",
            "async function* g(){}let f=g()[Symbol.asyncDispose];f.call({}).then(x=>x===undefined?done():fail(),fail)",
            "let n=0;async function* g(){try{yield 1}finally{n=await 42}}let a=g();a.next();a[Symbol.asyncDispose]().then(()=>check(n),fail)",
            "let p=Promise.resolve(42);async function* g(){yield*{[Symbol.asyncIterator](){return this},next(){return {value:p}}}}g().next().then(r=>r.value===p?done():fail(),fail)",
            "let a,b;async function* g(){b=a.next();yield 1;yield 42}a=g();a.next().then(()=>b.then(r=>check(r.value),fail),fail)",
            "async function* g(){try{yield 1}finally{yield 2}}let a=g();a.next();let b=a.return(42);a.next().then(r=>check(r.done?r.value:0),fail)",
            "async function* g(){throw 0}let a=g();a.return(Promise.resolve(42)).then(r=>check(r.done?r.value:0),fail)",
            "async function* g(){yield 1}let a=g();let err=Promise.reject(42);a.next();a.return(err).then(fail,check)",
            "class C{async *f(){yield this.x}}let c=new C;c.x=42;c.f().next().then(r=>check(r.value),fail)",
            "let order='';async function* g(){yield*{[Symbol.asyncIterator](){return this},next(){return {}},get return(){order+='r'}}}let a=g();a.next();a.return({get then(){order+='t'}}).then(()=>order==='trt'?done():fail(),fail)",
            "async function* g(){yield* [Promise.resolve(40),2]}async function f(){let n=0;for await(const x of g())n+=x;return n}f().then(check,fail)",
            "async function* g(){yield 41;return 1}async function* h(){return yield* g()}let a=h();Promise.all([a.next(),a.next()]).then(r=>check(r[0].value+r[1].value),fail)",
            "async function* g(){yield 42}g().next().then(x=>check(x.value),fail)",
            "async function* g(){yield Promise.resolve(20);return await 22}let it=g();Promise.all([it.next(),it.next(),it.next()]).then(a=>check(!a[0].done&&a[1].done&&a[2].done?a[0].value+a[1].value:0),fail)",
            "async function* g(){try{yield await 1}catch(e){yield e}finally{await 0}}let it=g();it.next();it.throw(42).then(x=>check(x.value),fail)",
            "async function* g(){yield await 1;yield 0}let it=g();it.next();it.return(Promise.resolve(42)).then(x=>check(x.done?x.value:0),fail)",
            "async function* g(){try{yield Promise.reject(42)}catch(e){yield e}}g().next().then(x=>check(x.value),fail)",
            "let o={async *g(){yield 40;yield 2}};async function f(){let n=0;for await(const v of o.g())n+=v;return n}f().then(check,fail)",
            "async function* g(){yield 0}g().next.call({}).then(fail,e=>e instanceof TypeError?done():fail())",
            "async function* g(){throw 42}let a=g();a.next().catch(check);a.next().then(x=>{if(!x.done)fail()})",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }
    #[test]
    fn async_function_call_and_suspension_semantics() {
        let scripts = [r#"function done(){print("Test262:AsyncTestComplete")}
            function fail(){print("Test262:AsyncTestFailure:incorrect")}
            function check(v){v===42?done():fail()}"#
            .to_owned()];
        for src in [
            "let log='';async function f(){for await(const x of [Promise.resolve(1)])log+='L';log+='E'}Promise.resolve().then(()=>log+='1').then(()=>log+='2').then(()=>log+='3').then(()=>log+='4').then(()=>log==='12L34E'?done():fail());f()",
            "async function f(){let async;for await(async of [42])return async}f().then(check,fail)",
            "async function f(){let p=Promise.resolve(1);Object.defineProperty(p,'constructor',{get(){throw 42}});for await(const x of [p])fail()}f().then(fail,check)",
            "async function f(){let n=0;for await(const v of [Promise.resolve(40),2])n+=v;return n}f().then(check,fail)",
            "let p=Promise.resolve(5);async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return Promise.resolve({value:p})}}}})return x===p?42:0}f().then(check,fail)",
            "let n=1;async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return {value:1}},return(){return Promise.resolve().then(()=>{n=42;return {}})}}}})break;return n}f().then(check,fail)",
            "async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return {}},return(){return Promise.reject(0)}}}})throw 42}f().then(fail,check)",
            "async function f(){for await(let x of {[Symbol.iterator](){return {next(){return {}},return(){return {value:Promise.reject(42)}}}}})break}f().then(fail,check)",
            "async function f(x){return await x}let s='';let p=f(1);p.then(x=>s+=x);Promise.resolve().then(()=>s+='a').then(()=>s==='a1'?done():fail())",
            "async function f(){let p=Promise.resolve(42);p.then=()=>fail();return await p}f().then(check,fail)",
            "let f=async x=>x+1;f.bind(null,41)().then(check,fail)",
            "async function f(){return 42}try{new f();fail()}catch(e){e instanceof TypeError?done():fail()}",
            "async function f(){try{return 0}finally{return await 42}}f().then(check,fail)",
            "async function f(){return {then(r){r(42)}}}f().then(check,fail)",
            "async function f(){let n=0;for(let i=0;i<42;i++)n+=await 1;return n}f().then(check,fail)",
            "let x=2;async function f(){let x=40;return (async y=>x+await y)(2)}f().then(check,fail)",
            "class A{m(){return 40}}class B extends A{async m(){return super.m()+await 2}}new B().m().then(check,fail)",
            "let f=async function rec(x){if(x===0)return 40;return 1+await rec(x-1)};f(2).then(check,fail)",
            "let x=Promise.resolve(42);async function f(){return x}let y=f();if(x===y)fail();y.then(check,fail)",
            "async function f(a=1){return (await a)+arguments.length}f(41).then(check,fail)",
            "let x=0;async function f(){try{throw 42}finally{x=await 1}}f().then(fail,e=>e===42&&x===1?done():fail())",
            "let f=async x=>{try{return await x}catch(e){return e}};f({get then(){throw 42}}).then(check,fail)",
            "async function f(){await 0;await 1;return 42}Promise.all([f(),f(),f()]).then(a=>check(a[1]),fail)",
        ] {
            assert_eq!(execute(ASYNC, src, &scripts).0, "normal", "{src}");
        }
    }

    #[test]
    fn deferred_bundle_runs_from_image_without_sources() {
        let image = {
            let graph = [
                ModuleSource {
                    specifier: "entry",
                    source: "let ns=await import('extra'); if(ns.answer()!==42||ns.value!==7)throw 1;",
                },
                ModuleSource {
                    specifier: "extra",
                    source: "import {n} from 'source';export * from 'shared';export function answer(){return n}",
                },
                ModuleSource {
                    specifier: "source",
                    source: "export const n=await 42",
                },
                ModuleSource {
                    specifier: "shared",
                    source: "export const value=7",
                },
                ModuleSource {
                    specifier: "other",
                    source: "throw 1",
                },
            ];
            let program = ruvex_compiler::compile_module_bundle(&[], &graph, "entry").unwrap();
            ruvex_image::encode(&program).unwrap()
        };
        let program = ruvex_image::decode(&image).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), image);
        for _ in 0..2 {
            let mut task = Task::start(&program, 1 << 20).unwrap();
            task.configure_imports(None).unwrap();
            assert_eq!(
                task.resume(&mut 100000),
                Progress::Done(ruvex_engine::Value::Undefined)
            );
        }
    }

    #[test]
    fn lexical_resource_image() {
        let bytes = {
            let input = [ModuleSource {
                specifier: "main",
                source: "let n=0;{using a={[Symbol.dispose](){n+=2}};await using b={async [Symbol.asyncDispose](){await 0;n=40}}}if(n!==42)throw 1",
            }];
            ruvex_image::encode(&compile_modules(&input, "main").unwrap()).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        for _ in 0..2 {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            assert_eq!(
                task.resume(&mut 10000),
                Progress::Done(ruvex_engine::Value::Undefined)
            );
        }
    }

    #[test]
    fn linked_module_image_needs_no_source_or_loader() {
        let bytes = {
            let graph = [
                ModuleSource {
                    specifier: "entry",
                    source: "import * as lib from 'lib';lib.inc();if(await import('lib')!==lib||lib.n!==42||lib.meta===import.meta)throw 1;",
                },
                ModuleSource {
                    specifier: "lib",
                    source: "export let n=await 41;export function inc(){n++}export const meta=import.meta;",
                },
            ];
            ruvex_image::encode(&compile_modules(&graph, "entry").unwrap()).unwrap()
        };
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(ruvex_engine::Value::Undefined)
        );
    }

    #[test]
    fn async_image_resumes_without_source_and_keeps_job_order() {
        use ruvex_engine::Value;
        let bytes=ruvex_image::encode(&compile_scripts(&[
            "async function* letters(){yield* [Promise.resolve('e')]}async function f(){out.emit('a');try{await Promise.reject('b')}catch(e){out.emit(e)}finally{await 0;out.emit('d')}for await(const x of letters())return x}",
            "f().then(out.emit);Promise.resolve().then(()=>out.emit('c'));42",
        ]).unwrap()).unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for slice in [1, 7, 1024] {
            let trace = std::sync::Mutex::new(Vec::new());
            let sink = |text: &[u16]| trace.lock().unwrap().extend_from_slice(text);
            let mut t = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
            t.set_text_sink(&sink);
            for _ in 0..2000 {
                let mut fuel = slice;
                if t.resume(&mut fuel) != Progress::Paused {
                    break;
                }
                t.collect().unwrap();
            }
            assert_eq!(t.resume(&mut 0), Progress::Done(Value::Number(42.)));
            assert_eq!(*trace.lock().unwrap(), b"abcde".map(u16::from));
        }
    }
    #[test]
    fn portable_import_uses_only_the_current_task_map() {
        use ruvex_engine::{DataModule, ExportValue, Value};
        let source = "import('config').then(m=>out.emit(m.name),e=>out.emit(e instanceof TypeError?'missing':'bad'));42";
        let bytes = ruvex_image::encode(&compile_scripts(&[source]).unwrap()).unwrap();
        let program = ruvex_image::decode(&bytes).unwrap();
        assert_eq!(ruvex_image::encode(&program).unwrap(), bytes);
        let mut listing = String::new();
        ruvex_image::disassemble(&program, &mut listing).unwrap();
        assert!(listing.contains("ImportFunction"));
        let ns = MemoryNamespace {
            name: "out",
            exports: &[("emit", MemoryOperation::EmitText)],
        };
        for expected in ["first", "missing", "second"] {
            let entries = [("name", ExportValue::Text(expected))];
            let modules = [DataModule {
                specifier: "config",
                exports: &entries,
            }];
            let trace = std::sync::Mutex::new(Vec::new());
            let sink = |u: &[u16]| trace.lock().unwrap().extend_from_slice(u);
            let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
            task.set_text_sink(&sink);
            if expected != "missing" {
                task.configure_imports(Some(&modules)).unwrap();
            }
            assert_eq!(task.resume(&mut 5000), Progress::Done(Value::Number(42.)));
            assert_eq!(
                String::from_utf16(&trace.lock().unwrap()).unwrap(),
                expected
            );
            assert!(task.configure_imports(Some(&modules)).is_err());
        }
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
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 1", &["Function('return 1')".to_owned()]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(0, "throw 1", &["eval('1')".to_owned()]).0,
            "runtime-Thrown"
        );
        assert_eq!(
            execute(
                0,
                "throw 1",
                &["function local(){return eval('var n=1;n')}local()".to_owned()]
            )
            .0,
            "runtime-Thrown"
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
        let again = execute_with(RAW, source, &[], &[], Some(&mut stats));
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
    fn static_graph_is_bounded_and_packet_local() {
        fn field(buf: &mut Vec<u8>, s: &str) {
            buf.extend((s.len() as u32).to_le_bytes());
            buf.extend(s.as_bytes());
        }
        let mut frame = vec![MODULE | GRAPH, 0, 0, 0, 0];
        field(&mut frame, "import {x} from './lib';if(x!==42)throw 1;");
        let prefix = frame.clone();
        frame.extend(1u32.to_le_bytes());
        field(&mut frame, "./main");
        let table = frame.clone();
        field(&mut frame, "./lib");
        field(&mut frame, "export const x=42");
        frame.extend(prefix);
        frame.extend(0u32.to_le_bytes());
        field(&mut frame, "./main");
        let mut output = Vec::new();
        serve(frame.as_slice(), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("normal ") && text.ends_with("unsupported-module 0\n"));
        for key in ["./main", "../lib", "./dir/lib", "./"] {
            let mut invalid = table.clone();
            field(&mut invalid, key);
            field(&mut invalid, "");
            assert_eq!(
                serve(invalid.as_slice(), io::sink()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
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
