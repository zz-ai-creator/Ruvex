//! Fixed independent inputs. Positions are supplied by construction.
use super::Case;

fn hit(
    name: &'static str,
    pattern: &'static str,
    mut prefix: String,
    token: &str,
    suffix: &str,
) -> Case {
    let start = prefix.encode_utf16().count();
    let end = start + token.encode_utf16().count();
    prefix.push_str(token);
    prefix.push_str(suffix);
    Case {
        name,
        pattern,
        input: prefix,
        expected: Some(start..end),
        js_only: false,
    }
}
fn miss(name: &'static str, pattern: &'static str, input: String) -> Case {
    Case {
        name,
        pattern,
        input,
        expected: None,
        js_only: false,
    }
}
pub(super) fn cases() -> Vec<Case> {
    vec![
        hit(
            "log-level",
            r"\[(?:WARN|ERROR)\]",
            "[INFO] tick=42\n".repeat(64),
            "[ERROR]",
            " timeout",
        ),
        hit(
            "path-extension",
            r"\.(?:png|jpe?g|webp)$",
            "assets/sky.v3/final".into(),
            ".jpeg",
            "",
        ),
        hit(
            "timestamp",
            r"[0-9]{4}-[0-9]{2}-[0-9]{2}",
            "build 17 at ".into(),
            "2026-04-18",
            " 16:04",
        ),
        hit(
            "decimal",
            r"-?[0-9]+(?:\.[0-9]+)?",
            "speed=".into(),
            "-12.375",
            "px",
        ),
        hit(
            "mixed-script",
            r"\p{Script=Han}+",
            "Δx 🎶 café ".repeat(48),
            "林间",
            " 42",
        ),
        hit(
            "json-field",
            r#""id"\s*:\s*[0-9]+"#,
            "{\"paid\":true, ".into(),
            "\"id\": 245",
            "}",
        ),
        hit(
            "line-ending",
            r"\r\n|\n|\r",
            "instructions".repeat(15),
            "\r\n",
            "footer",
        ),
        hit(
            "url-scheme",
            r"https?://[a-z.]+",
            "link ".repeat(27),
            "https://example.org",
            "/index",
        ),
        hit(
            "non-ascii-literal",
            "étoile",
            "🌠 Étoile ☄ ".repeat(48),
            "étoile",
            "!",
        ),
        hit(
            "quoted",
            r#""[^"\r\n]*""#,
            "title = ".into(),
            "\"north 🌍\"",
            ";",
        ),
        hit(
            "overlap",
            "abracadabra|abra|bra",
            "zz".into(),
            "abra",
            "cadabrX",
        ),
        hit(
            "capture-fields",
            r"([a-z]+)=([0-9]+)",
            "what? ".repeat(40),
            "item=892",
            ";",
        ),
        miss("invalid-color", r"^#[A-Fa-f0-9]{6}$", "#2F4CZZ".into()),
        miss("prefix-collision", "warning:", "warninX warn? ".repeat(64)),
        miss(
            "incomplete-number",
            r"^[0-9]+(?:\.[0-9]+)?$",
            "8342".repeat(80) + ".",
        ),
        miss("absent-tag", r"</[a-z]+>", "<span>hello".repeat(48)),
    ]
}
