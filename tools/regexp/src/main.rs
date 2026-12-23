//! Compare first-match spans, with encoding conversion outside the search timer.
use ruvex_regexp::{Pattern, Scratch};
use std::{hint::black_box, ops::Range, time::Instant};

struct Case {
    name: &'static str,
    pattern: &'static str,
    input: String,
    expected: Option<Range<usize>>,
    js_only: bool,
}

mod holdout;

fn cases() -> Vec<Case> {
    let n = 4096;
    vec![
        Case {
            name: "literal",
            pattern: "needle",
            input: "x".repeat(n) + "needle",
            expected: Some(n..n + 6),
            js_only: false,
        },
        Case {
            name: "absent",
            pattern: "xyz",
            input: "ab".repeat(n),
            expected: None,
            js_only: false,
        },
        Case {
            name: "digits",
            pattern: "[0-9]+",
            input: "a".repeat(n) + "123456",
            expected: Some(n..n + 6),
            js_only: false,
        },
        Case {
            name: "identifier",
            pattern: "^[A-Za-z_][A-Za-z_0-9]*$",
            input: "a_12".repeat(n / 4),
            expected: Some(0..n),
            js_only: false,
        },
        Case {
            name: "han",
            pattern: r"^\p{Script=Han}+$",
            input: "山水".repeat(n / 2),
            expected: Some(0..n),
            js_only: false,
        },
        Case {
            name: "astral",
            pattern: "😀+",
            input: "界".repeat(n) + "😀😀",
            expected: Some(n..n + 4),
            js_only: false,
        },
        Case {
            name: "branches",
            pattern: "(?:cat|dog|bird)[0-9]+",
            input: "abc".repeat(512) + "dog42",
            expected: Some(1536..1541),
            js_only: false,
        },
        Case {
            name: "shared-prefix",
            pattern: "(?:http|https|host)://",
            input: "x".repeat(n) + "https://",
            expected: Some(n..n + 8),
            js_only: false,
        },
        Case {
            name: "short-alternatives",
            pattern: "red|green|blue",
            input: "blue".into(),
            expected: Some(0..4),
            js_only: false,
        },
        Case {
            name: "short-miss",
            pattern: "red|green|blue",
            input: "xxxxxxxxxxxxxxx".into(),
            expected: None,
            js_only: false,
        },
        Case {
            name: "short-late",
            pattern: "red|green|blue",
            input: "xxxxxxxgreen".into(),
            expected: Some(7..12),
            js_only: false,
        },
        Case {
            name: "near-misses",
            pattern: "compile|function|return",
            input: "compily".repeat(256) + "return",
            expected: Some(1792..1798),
            js_only: false,
        },
        Case {
            name: "captures",
            pattern: "([a-z]+):([0-9]+)",
            input: " ".repeat(n) + "abc:123",
            expected: Some(n..n + 7),
            js_only: false,
        },
        Case {
            name: "backref",
            pattern: r"([a-z]+):\1",
            input: " ".repeat(n) + "abc:abc",
            expected: Some(n..n + 7),
            js_only: true,
        },
        Case {
            name: "lookahead",
            pattern: "(?=foo)foo",
            input: "x".repeat(n) + "foo",
            expected: Some(n..n + 3),
            js_only: true,
        },
        Case {
            name: "lookbehind-retry",
            pattern: "(?<=tag:)X",
            input: "xx:.".repeat(512) + "tag:X",
            expected: Some(2052..2053),
            js_only: true,
        },
        Case {
            name: "lookbehind-astral",
            pattern: "(?<=😀)x",
            input: "界".repeat(n) + "😀x",
            expected: Some(n + 2..n + 3),
            js_only: true,
        },
        Case {
            name: "lookbehind",
            pattern: "(?<=key=)[0-9]+",
            input: " ".repeat(n) + "key=123",
            expected: Some(n + 4..n + 7),
            js_only: true,
        },
    ]
}
fn batch<T>(n: usize, mut f: impl FnMut() -> T) -> u128 {
    let t = Instant::now();
    for _ in 0..n {
        black_box(f());
    }
    t.elapsed().as_nanos()
}

fn sample<P, T: PartialEq + std::fmt::Debug>(
    case: &Case,
    round: usize,
    name: &str,
    compile: impl Fn() -> P,
    mut find: impl FnMut(&P) -> T,
    expected: T,
) {
    let start = Instant::now();
    let p = compile();
    let compile_ns = start.elapsed().as_nanos();
    let start = Instant::now();
    let first = find(&p);
    let first_ns = start.elapsed().as_nanos();
    assert_eq!(first, expected, "{} {name}", case.name);
    let repeats = 32;
    let warm = batch(repeats, || find(black_box(&p)));
    assert_eq!(find(&p), expected);
    if round != 0 {
        println!(
            "{},{round},{name},{compile_ns},{first_ns},{warm},{repeats}",
            case.name
        );
    }
}

// All capture fixtures are ASCII, so both index units agree.
fn capture_cases() {
    for (name, pattern, input, expected) in [
        (
            "groups-late",
            r"([a-z]+):([0-9]+)",
            " ".repeat(4096) + "abc:123",
            [Some(4096..4103), Some(4096..4099), Some(4100..4103)],
        ),
        (
            "groups-short",
            r"(x)?(y*)",
            "x".into(),
            [Some(0..1), Some(0..1), Some(1..1)],
        ),
        (
            "groups-optional",
            r"(x)?(y+)",
            "yyy".into(),
            [Some(0..3), None, Some(0..3)],
        ),
        (
            "groups-class",
            r"([a-z])+([0-9])",
            "!!".to_owned() + &"z".repeat(128) + "4",
            [Some(2..131), Some(129..130), Some(130..131)],
        ),
        (
            "groups-repeat-miss",
            r"(x)+(y)",
            "xxx!".repeat(64) + "xy",
            [Some(256..258), Some(256..257), Some(257..258)],
        ),
        (
            "groups-repeat",
            r"(a)+(b)",
            "a".repeat(256) + "b",
            [Some(0..257), Some(255..256), Some(256..257)],
        ),
    ] {
        let c = Case {
            name,
            pattern,
            input,
            expected: expected[0].clone(),
            js_only: false,
        };
        let text: Vec<_> = c.input.encode_utf16().collect();
        for round in 0..=18 {
            for slot in 0..3 {
                match (round + slot) % 3 {
                    0 => {
                        let mut scratch = Scratch::default();
                        let mut groups = Vec::new();
                        sample(
                            &c,
                            round,
                            "ruvex",
                            || Pattern::compile(black_box(pattern), "u").unwrap(),
                            |p| {
                                let full = p
                                    .find_captures(
                                        black_box(&text),
                                        0,
                                        &mut 10_000_000,
                                        &mut scratch,
                                        &mut groups,
                                    )
                                    .unwrap();
                                [full, groups[0].clone(), groups[1].clone()]
                            },
                            expected.clone(),
                        );
                    }
                    1 => sample(
                        &c,
                        round,
                        "regress",
                        || regress::Regex::with_flags(black_box(pattern), "u").unwrap(),
                        |p| {
                            let m = p.find_from_utf16(black_box(&text), 0).next().unwrap();
                            std::array::from_fn(|i| m.group(i))
                        },
                        expected.clone(),
                    ),
                    _ => sample(
                        &c,
                        round,
                        "regex",
                        || regex::Regex::new(black_box(pattern)).unwrap(),
                        |p| {
                            let m = p.captures(black_box(&c.input)).unwrap();
                            std::array::from_fn(|i| m.get(i).map(|v| v.range()))
                        },
                        expected.clone(),
                    ),
                }
            }
        }
    }
}

fn main() {
    println!("case,round,engine,compile_ns,first_ns,batch_ns,count");
    let mut args = std::env::args().skip(1);
    let cases = match (args.next().as_deref(), args.next()) {
        (None, None) => {
            capture_cases();
            cases()
        }
        (Some("--holdout"), None) => holdout::cases(),
        _ => panic!("expected no arguments or --holdout"),
    };
    for c in cases {
        let text: Vec<u16> = c.input.encode_utf16().collect();
        let bytes = c.expected.as_ref().map(|r| {
            let idx = |i| String::from_utf16(&text[..i]).unwrap().len();
            idx(r.start)..idx(r.end)
        });
        let count = if c.js_only { 2 } else { 3 };
        for round in 0..=18 {
            for slot in 0..count {
                match (round + slot) % count {
                    0 => {
                        let mut scratch = Scratch::default();
                        sample(
                            &c,
                            round,
                            "ruvex",
                            || Pattern::compile(black_box(c.pattern), "u").unwrap(),
                            |p| {
                                p.find_with_scratch(
                                    black_box(&text),
                                    0,
                                    &mut 10_000_000,
                                    &mut scratch,
                                )
                                .unwrap()
                            },
                            c.expected.clone(),
                        )
                    }
                    1 => sample(
                        &c,
                        round,
                        "regress",
                        || regress::Regex::with_flags(black_box(c.pattern), "u").unwrap(),
                        |p| {
                            p.find_from_utf16(black_box(&text), 0)
                                .next()
                                .map(|m| m.range())
                        },
                        c.expected.clone(),
                    ),
                    _ => sample(
                        &c,
                        round,
                        "regex",
                        || regex::Regex::new(black_box(c.pattern)).unwrap(),
                        |p| p.find(black_box(&c.input)).map(|m| m.range()),
                        bytes.clone(),
                    ),
                }
            }
            let elapsed = batch(32, || String::from_utf16(black_box(&text)).unwrap());
            if round != 0 {
                println!("{},{round},utf16-to-utf8,,,{elapsed},32", c.name);
            }
        }
    }
}
