//! File operations belong to the CLI. Guest code receives no I/O access.
use ruvex_engine::{Value, compile_script, execute_with_clock};

fn wall_clock() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

fn evaluate_script(source: &str, fuel: u64, bytes: usize) -> Result<Value, ruvex_engine::Error> {
    let program = compile_script(source).map_err(ruvex_engine::Error::Compile)?;
    execute_with_clock(&program, fuel, bytes, Some(wall_clock))
}
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io::{self, Read, Write},
    process::ExitCode,
};

const FUEL: u64 = 1_000_000;
const FRAME_BYTES: usize = 65536;
const SOURCE_BYTES: usize = 65536;
const USAGE: &str = "use a script, stdin, compile [--strip-source] input.js -o output.rvbc, run input.rvbc or disasm input.rvbc";

fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("input exceeds byte limit".into());
    }
    Ok(bytes)
}

fn file(path: &OsStr, limit: usize) -> Result<Vec<u8>, String> {
    read_limited(File::open(path).map_err(|e| e.to_string())?, limit)
}

fn compile(src: &OsStr, dest: &OsStr, strip: bool) -> Result<(), String> {
    let bytes = file(src, SOURCE_BYTES)?;
    let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let program = compile_script(source).map_err(|e| format!("{e:?}"))?;
    let program = if strip {
        program.without_function_text()
    } else {
        program
    };
    let image = ruvex_image::encode(&program).map_err(|e| format!("{e:?}"))?;
    // Do not overwrite a source or a prior output, including hard links.
    let mut out = File::create_new(dest).map_err(|e| format!("cannot create output ({e})"))?;
    out.write_all(&image)
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())
}

struct Listing(io::BufWriter<io::Stdout>);
impl std::fmt::Write for Listing {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write_all(s.as_bytes()).map_err(|_| std::fmt::Error)
    }
}

fn host() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).take(6).collect();
    let result = match args.as_slice() {
        [cmd, src, flag, dest] if cmd == "compile" && flag == "-o" => {
            return compile(src, dest, false);
        }
        [cmd, strip, src, flag, dest]
            if cmd == "compile" && strip == "--strip-source" && flag == "-o" =>
        {
            return compile(src, dest, true);
        }
        [cmd, path] if cmd == "run" || cmd == "disasm" => {
            let bytes = file(path, ruvex_image::MAX_BYTES)?;
            let program =
                ruvex_image::decode(&bytes).map_err(|e| format!("invalid RVBC ({e:?})"))?;
            if cmd == "disasm" {
                let mut out = Listing(io::BufWriter::new(io::stdout()));
                ruvex_image::disassemble(&program, &mut out).map_err(|e| e.to_string())?;
                return out.0.flush().map_err(|e| e.to_string());
            }
            execute_with_clock(&program, FUEL, FRAME_BYTES, Some(wall_clock))
        }
        [] => {
            let bytes = read_limited(io::stdin(), SOURCE_BYTES)?;
            evaluate_script(
                std::str::from_utf8(&bytes).map_err(|e| e.to_string())?,
                FUEL,
                FRAME_BYTES,
            )
        }
        [src] => evaluate_script(src.to_str().ok_or("expected UTF-8")?, FUEL, FRAME_BYTES),
        _ => return Err(USAGE.into()),
    };
    let value = result.map_err(|e| format!("{e:?}"))?;
    output(value).map_err(|e| e.to_string())
}

fn output(value: Value) -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    match value {
        Value::String(units) => {
            write!(out, "\"")?;
            for u in units {
                write!(out, "\\u{u:04x}")?;
            }
            writeln!(out, "\"")?;
        }
        Value::BigInt { negative, words } => {
            let digits = ruvex_engine::format_integer(negative, &words)
                .map_err(|e| io::Error::other(format!("{e:?}")))?;
            writeln!(out, "{digits}n")?;
        }
        Value::Symbol(_) => writeln!(out, "Symbol")?,
        Value::Undefined => writeln!(out, "undefined")?,
        Value::Null => writeln!(out, "null")?,
        Value::Boolean(b) => writeln!(out, "{b}")?,
        Value::Number(x) if x.is_infinite() => writeln!(
            out,
            "{}Infinity",
            if x.is_sign_negative() { "-" } else { "" }
        )?,
        Value::Number(x) => writeln!(out, "{x}")?,
    }
    out.flush()
}

fn main() -> ExitCode {
    match host() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            if e == USAGE {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
