use std::io::Write;
use std::process::{Command, Stdio};

const CLI: &str = env!("CARGO_BIN_EXE_ruvex");

fn expect_answer(output: std::process::Output) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");
}

#[test]
fn providers_apply_to_script_stdin_and_stripped_image() {
    let mut script = String::from("Temporal.PlainTime.from('10:42').minute === 42");
    if cfg!(feature = "intl") {
        script.push_str(" && [...new Intl.Segmenter('de').segment('ab')].length === 2");
    } else {
        script.push_str(" && typeof Intl === 'undefined'");
    }
    if cfg!(feature = "temporal") {
        script.push_str(" && Temporal.PlainDate.from({calendar:'buddhist',year:2567,month:2,day:29}).toString({calendarName:'never'}) === '2024-02-29'");
    }
    if cfg!(all(feature = "intl", feature = "temporal")) {
        script.push_str(" && new Intl.DateTimeFormat('en',{year:'numeric'}).format(Temporal.PlainDate.from('2024-01-01')) === '2024'");
    }
    script.push_str(" && 42");
    expect_answer(Command::new(CLI).arg(&script).output().unwrap());
    let mut child = Command::new(CLI)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    expect_answer(child.wait_with_output().unwrap());

    let dir = std::env::temp_dir().join(format!("ruvex-providers-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let js = dir.join("program.js");
    let image = dir.join("program.rvbc");
    std::fs::write(&js, &script).unwrap();
    assert!(
        Command::new(CLI)
            .args(["compile", "--strip-source"])
            .arg(&js)
            .arg("-o")
            .arg(&image)
            .status()
            .unwrap()
            .success()
    );
    std::fs::remove_file(js).unwrap();
    expect_answer(Command::new(CLI).arg("run").arg(&image).output().unwrap());
    assert!(
        !Command::new(CLI)
            .args(["--fuel", "1", "run"])
            .arg(&image)
            .output()
            .unwrap()
            .status
            .success()
    );
    std::fs::remove_file(image).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn report_external_providers() {
    let result = Command::new(env!("CARGO_BIN_EXE_ruvex"))
        .arg("--providers")
        .output()
        .unwrap();
    assert!(result.status.success());
    let (intl, temporal) = (cfg!(feature = "intl"), cfg!(feature = "temporal"));
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!(r#"{{"intl":{intl},"temporal":{temporal}}}"#)
    );
}

#[test]
fn provider_state_belongs_to_the_task() {
    use ruvex_engine::{Progress, Task, compile_script};
    let program = compile_script("42").unwrap();
    let mut active = Task::start(&program, 1 << 18).unwrap();
    let other = Task::start(&program, 1 << 18).unwrap();
    assert!(!active.has_locale_provider() && !active.has_temporal_provider());
    #[cfg(feature = "temporal")]
    active.enable_temporal(&ruvex_temporal::Temporal).unwrap();
    #[cfg(feature = "intl")]
    active.enable_intl(&ruvex_icu4x::Icu4x).unwrap();
    assert!(matches!(active.resume(&mut 10000), Progress::Done(_)));
    assert_eq!(active.has_locale_provider(), cfg!(feature = "intl"));
    assert_eq!(active.has_temporal_provider(), cfg!(feature = "temporal"));
    assert!(!other.has_locale_provider() && !other.has_temporal_provider());
}
