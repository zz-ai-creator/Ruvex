//! File operations belong to the CLI. Guest code receives no I/O access.
use crate::execute_with_clock;
use ruvex_engine::{Value, compile_script};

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
const SOURCE_BYTES: usize = ruvex_engine::CompileLimits::standard().source_bytes();
const USAGE: &str = "use --providers, --version, [--fuel N] with a script, stdin or run input.rvbc, or use compile [--embedded | --large-source] [--strip-source] input.js -o output.rvbc or disasm input.rvbc";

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

fn source_program(bytes: &[u8], limit: usize) -> Result<ruvex_engine::Program, String> {
    let (payload, decode) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, u16::from_le_bytes as fn([u8; 2]) -> u16),
        [0xfe, 0xff, rest @ ..] => (rest, u16::from_be_bytes as fn([u8; 2]) -> u16),
        _ => {
            let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            return ruvex_engine::compile_script_with_large_functions(source, limit)
                .map_err(|e| format!("{e:?}"));
        }
    };
    if payload.len() & 1 != 0 {
        return Err("truncated UTF-16 code unit".into());
    }
    let units: Vec<_> = payload
        .chunks_exact(2)
        .map(|v| decode([v[0], v[1]]))
        .collect();
    ruvex_engine::compile_script_utf16_with_large_functions(&units, limit)
        .map_err(|e| format!("{e:?}"))
}

fn compile(src: &OsStr, dest: &OsStr, strip: bool, limit: usize) -> Result<(), String> {
    let bytes = file(src, limit)?;
    let program = source_program(&bytes, limit)?;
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
    let args: Vec<_> = env::args_os().skip(1).take(7).collect();
    if matches!(args.as_slice(), [flag] if flag == "--providers") {
        let (intl, temporal) = crate::PROVIDERS;
        println!(r#"{{"intl":{intl},"temporal":{temporal}}}"#);
        return Ok(());
    }
    if matches!(args.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        let version = env!("CARGO_PKG_VERSION");
        match option_env!("GITHUB_RUN_NUMBER") {
            Some(n)
                if n.bytes().all(|b| b.is_ascii_digit())
                    && !n.is_empty()
                    && !n.starts_with('0') =>
            {
                println!("ruvex {version}.{n}");
            }
            Some(_) => return Err("expected a positive GitHub run number".into()),
            None => println!("ruvex {version}"),
        }
        return Ok(());
    }
    let (fuel, command) = match args.as_slice() {
        [flag, amount, rest @ ..] if flag == "--fuel" => {
            if !matches!(rest, [] | [_]) && !matches!(rest, [cmd, _] if cmd == "run") {
                return Err(USAGE.into());
            }
            let fuel = amount
                .to_str()
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| *n != 0)
                .ok_or(USAGE)?;
            (fuel, rest)
        }
        [flag] if flag == "--fuel" => return Err(USAGE.into()),
        args => (FUEL, args),
    };
    let result = match command {
        [cmd, flags @ .., src, flag, dest] if cmd == "compile" && flag == "-o" => {
            let mut profile = None;
            let mut strip = false;
            for option in flags {
                if option == "--large-source" && profile.is_none() {
                    profile = Some(SOURCE_BYTES);
                } else if option == "--embedded" && profile.is_none() {
                    profile = Some(ruvex_engine::CompileLimits::embedded().source_bytes());
                } else if option == "--strip-source" && !strip {
                    strip = true;
                } else {
                    return Err(USAGE.into());
                }
            }
            return compile(src, dest, strip, profile.unwrap_or(SOURCE_BYTES));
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
            execute_with_clock(&program, fuel, FRAME_BYTES, Some(wall_clock))
        }
        [] => {
            let bytes = read_limited(io::stdin(), SOURCE_BYTES)?;
            execute_with_clock(
                &source_program(&bytes, SOURCE_BYTES)?,
                fuel,
                FRAME_BYTES,
                Some(wall_clock),
            )
        }
        [src] => evaluate_script(src.to_str().ok_or("expected UTF-8")?, fuel, FRAME_BYTES),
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

pub(crate) fn main() -> ExitCode {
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
