use ruvex_regexp::{Error, Pattern};
fn check(
    body: &str,
    flags: &str,
    text: &str,
    start: usize,
    expected: Option<core::ops::Range<usize>>,
) {
    let p = Pattern::compile(body, flags).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    let input = text.encode_utf16().collect::<Vec<_>>();
    assert_eq!(
        p.find(&input, start, &mut 10000).unwrap(),
        expected,
        "{body} {text}"
    );
}
#[test]
fn priorities() {
    for body in ["(?:|a)?", "(?:|a)+", "(?:a*?)?"] {
        check(body, "", "a", 0, Some(0..1));
    }
    check("(?:a*?)*", "", "aaaa", 1, Some(1..4));
    check("a|ab", "", "xab", 0, Some(1..2));
    check("ab|a", "", "xab", 0, Some(1..3));
    check("ab|a", "", "xac", 0, Some(1..2));
    check("(?:|a)*", "", "aa", 0, Some(0..2));
    check("(?:a|ab)+c", "", "abac", 0, Some(0..4));
    check("a.*?b", "", "aabb", 0, Some(0..3));
    check("a.*b", "", "aabb", 0, Some(0..4));
    check("(?:a?)*b", "", "aab", 0, Some(0..3));
    check("(ab)?b", "", "abb", 0, Some(0..3));
    check("(?:a|)", "", "", 0, Some(0..0));
}
#[test]
fn positions() {
    check(".", "u", "🚀", 0, Some(0..2));
    check(".", "", "🚀", 0, Some(0..1));
    check("🚀+", "", "🚀🚀", 0, Some(0..2));
    check("🚀+", "u", "🚀🚀", 0, Some(0..4));
    check("a", "y", "ba", 0, None);
    check("a", "y", "ba", 1, Some(1..2));
    check("^.$", "m", "ab\u{2028}c", 0, Some(3..4));
    check(".", "s", "\n", 0, Some(0..1));
    check(r"\b[a-z]+\d\B", "u", "!xy3a", 0, Some(1..4));
    check(r"[^\s]+", "", "\u{feff}abc", 0, Some(1..4));
    check(r"\uD800", "", "x", 0, None);
    assert_eq!(
        Pattern::compile(r"\uD800", "u")
            .unwrap()
            .find(&[0xd800], 0, &mut 20)
            .unwrap(),
        Some(0..1)
    );
}
#[test]
fn bounds() {
    let p = Pattern::compile("(a|aa)*b", "").unwrap();
    let input = vec![97; 8192];
    assert_eq!(p.find(&input, 0, &mut 10), Err(Error::Budget));
    assert_eq!(p.find(&input, 0, &mut 200000), Ok(None));
    assert_eq!(
        Pattern::compile("[abcdefgh]", "")
            .unwrap()
            .find(&[104], 0, &mut 5),
        Err(Error::Budget)
    );
    assert!(matches!(
        Pattern::compile(&"(".repeat(4096), ""),
        Err(Error::Limit)
    ));
    assert!(matches!(
        Pattern::compile("a{3,2}", ""),
        Err(Error::Invalid)
    ));
}

#[test]
fn capture_budget_is_atomic() {
    let p = Pattern::compile("((a)|(b))+", "d").unwrap();
    let mut scratch = ruvex_regexp::Scratch::default();
    let mut groups = Vec::new();
    let mut fuel = 500;
    let input = [97, 98];
    assert_eq!(
        p.find_captures(&input, 0, &mut fuel, &mut scratch, &mut groups),
        Ok(Some(0..2))
    );
    assert_eq!(groups, [Some(1..2), None, Some(1..2)]);
    for mut budget in 0..500 - fuel {
        assert_eq!(
            p.find_captures(&input, 0, &mut budget, &mut scratch, &mut groups),
            Err(Error::Budget)
        );
        assert!(groups.is_empty());
    }
    assert_eq!(
        p.find_captures(&[97], 0, &mut 500, &mut scratch, &mut groups),
        Ok(Some(0..1))
    );
    assert_eq!(groups, [Some(0..1), Some(0..1), None]);
    assert_eq!(
        p.find_captures(&[], 0, &mut 500, &mut scratch, &mut groups),
        Ok(None)
    );
    assert!(groups.is_empty());
}

#[test]
fn bounded_capture_history() {
    let p = Pattern::compile("(a)*", "").unwrap();
    let input = vec![97; 70000];
    let mut groups = Vec::new();
    let mut scratch = ruvex_regexp::Scratch::default();
    assert_eq!(
        p.find_captures(&input, 0, &mut 5_000_000, &mut scratch, &mut groups),
        Err(Error::Limit)
    );
    assert!(groups.is_empty());
    // Boolean search never stores a capture log.
    assert_eq!(
        p.find_with_scratch(&input, 0, &mut 5_000_000, &mut scratch),
        Ok(Some(0..input.len()))
    );
}

#[test]
fn names_follow_capture_numbers_and_alternative_scopes() {
    let p = Pattern::compile(r"(x)(?:(?<\u0061>a)|(?<b>b)(?<a>c))", "u").unwrap();
    assert_eq!(
        p.names().collect::<Vec<_>>(),
        [(2, "a"), (3, "b"), (4, "a")]
    );
    for source in [
        r"(?<1>x)",
        r"(?<>)",
        r"(?<a>x)(?<\u0061>y)",
        r"(?<x>(?<x>a)|b)",
        r"(?:(?<x>a)|b)(?<x>c)",
        r"(?<\uD801\uDC00>a)(?<𐐀>b)",
    ] {
        assert!(
            matches!(Pattern::compile(source, "u"), Err(Error::Invalid)),
            "{source}"
        );
    }
    for source in [r"(?<=a)b", r"(?<!x)y"] {
        assert!(Pattern::compile(source, "u").is_ok(), "{source}");
    }
}

#[test]
fn dependent_search_restores_values_and_stops_at_budget() {
    use ruvex_regexp::Scratch;
    let pat = Pattern::compile(r"^(a|aa)+\1b$", "u").unwrap();
    let mut scratch = Scratch::default();
    let mut groups = Vec::new();
    let text = vec![97; 40];
    assert_eq!(
        pat.find_captures(&text, 0, &mut 2000, &mut scratch, &mut groups),
        Err(Error::Budget)
    );
    assert!(groups.is_empty());
    let input = [97, 97, 98];
    assert_eq!(
        pat.find_captures(&input, 0, &mut 1000, &mut scratch, &mut groups),
        Ok(Some(0..3))
    );
    assert_eq!(groups, [Some(0..1)]);
    assert!(matches!(
        Pattern::compile(r"\2(a)", "u"),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        Pattern::compile(r"\k<z>(?<x>.)", "u"),
        Err(Error::Invalid)
    ));
    check(r"\2(a)", "", "\x02a", 0, Some(0..2));
}

#[test]
fn non_unicode_escape_resolution() {
    check(r"\1(a)", "", "a", 0, Some(0..1));
    check(r"\1[(]", "", "\x01(", 0, Some(0..2));
    check(r"\1\(", "", "\x01(", 0, Some(0..2));
    check(r"\k<x>", "", "k<x>", 0, Some(0..4));
    check(r"\k<x>(?<x>a)", "", "a", 0, Some(0..1));
    check(r"\400", "", " 0", 0, Some(0..2));
    check(r"\377", "", "\u{ff}", 0, Some(0..1));
    check(r"[\c_]", "", "\x1f", 0, Some(0..1));
    check(r"\8\9\X", "", "89X", 0, Some(0..3));
    check(r"\c", "", r"\c", 0, Some(0..2));
}

#[test]
fn counted_bounds_and_budget() {
    check("^a{2,4}?a", "", "aaaaa", 0, Some(0..3));
    check("a{2,}", "", "baaaa", 0, Some(1..5));
    check("a{0}b", "", "b", 0, Some(0..1));
    check("a{1,x}", "", "a{1,x}", 0, Some(0..6));
    for src in ["a{1,x}", "(?=a){2}", "(?<=a){0}", "{1}", "a{1}{2}"] {
        assert!(
            matches!(Pattern::compile(src, "u"), Err(Error::Invalid)),
            "{src}"
        );
    }
    let p = Pattern::compile("(?:){1000000000}", "").unwrap();
    assert_eq!(p.find(&[], 0, &mut 500), Err(Error::Budget));
}

#[test]
fn nested_groups_use_bounded_frames() {
    let source = format!("{}ab{}", "(".repeat(512), ")".repeat(512));
    let p = Pattern::compile(&source, "").unwrap();
    let mut groups = Vec::new();
    assert_eq!(
        p.find_captures(
            &[97, 98],
            0,
            &mut 500000,
            &mut Default::default(),
            &mut groups
        ),
        Ok(Some(0..2))
    );
    assert_eq!(groups, vec![Some(0..2); 512]);
    assert!(matches!(
        Pattern::compile(&"(".repeat(512), ""),
        Err(Error::Invalid)
    ));
}

#[test]
fn set_operations_are_bounded() {
    for s in [
        "[a-z&&b]",
        "[a--b&&c]",
        "[a&&]",
        "[--b]",
        "[a&&&b]",
        "[a&&b-c]",
        "[a&&bc]",
        "[()]",
        "[a!!b]",
    ] {
        assert!(
            matches!(Pattern::compile(s, "v"), Err(Error::Invalid)),
            "{s}"
        );
    }
    let src = format!("{}a{}", "[".repeat(97), "]".repeat(97));
    assert!(matches!(Pattern::compile(&src, "v"), Err(Error::Limit)));
    let p = Pattern::compile("[[a-z]--[abc]]", "v").unwrap();
    assert_eq!(p.find(&[100], 0, &mut 5), Err(Error::Budget));
}

#[test]
fn scoped_modifiers() {
    check("(?i-:a(?-i:b)c)d", "", "AbCd", 0, Some(0..4));
    check("(?i:a(?-i:b)c)d", "", "ABCD", 0, None);
    check("(?-i:a)b", "i", "aB", 0, Some(0..2));
    check(r"(a)(?i:\1)", "", "aA", 0, Some(0..2));
    check(r"(?i:(a))\1", "", "Aa", 0, None);
    check(r"(?i:[a-z])+Z", "", "ABZ", 0, Some(0..3));
    check(r"(?i:[a-z])+Z", "", "ABz", 0, None);
    check(r"(?i:[[a-z]&&[b]])", "v", "B", 0, Some(0..1));
    check("(?ms:^a.b$)", "", "x\na\nb\ny", 0, Some(2..5));
    check("(?<=a(?i:b))c", "", "aBc", 0, Some(2..3));
    check("(?s:.)|a.", "", "a\n", 0, Some(0..1));
    for bad in ["(?-:)", "(?i-i:)", "(?s--i:)", "(?mm:)", "(?g:a)", "(?i)"] {
        assert!(
            matches!(Pattern::compile(bad, ""), Err(Error::Invalid)),
            "{bad}"
        );
    }
}

#[test]
fn finite_sets_preserve_order_and_backtracking() {
    check(r"[\q{a|abc|ab|}]", "v", "abc", 0, Some(0..3));
    check(r"[\q{ab|abc}]c$", "v", "abc", 0, Some(0..3));
    check(r"[\q{|abc}]x", "v", "x", 0, Some(0..1));
    check(r"[\q{a|ab|c}&&\q{ab|c}]", "v", "aab", 0, Some(1..3));
    check(r"[\q{ab|bc}--\q{AB}]", "iv", "ABBC", 0, Some(2..4));
    check(r"[\q{k|ab}&&\q{K|AB}]", "iv", "K", 0, Some(0..1));
    check(r"(?<=[\q{ab|cd}])z", "v", "abz", 0, Some(2..3));
    check(r"[^\q{ab}&&a]", "v", "x", 0, Some(0..1));
    assert!(matches!(
        Pattern::compile(r"[^\q{ab}]", "v"),
        Err(Error::Invalid)
    ));
}
#[test]
fn emoji_sequences_are_single_class_elements() {
    check(
        r"^\p{Emoji_Keycap_Sequence}$",
        "v",
        "1\u{fe0f}\u{20e3}",
        0,
        Some(0..3),
    );
    check(
        r"[\p{RGI_Emoji_Flag_Sequence}--\q{🇯🇵}]",
        "v",
        "🇯🇵 🇫🇷",
        0,
        Some(5..9),
    );
    check(r"[\p{Basic_Emoji}&&\p{ASCII}]", "v", "A", 0, None);
    check(r"\p{RGI_Emoji}", "v", "👩‍🚀", 0, Some(0..5));
}

#[test]
fn legacy_surrogate_class_ranges() {
    for body in ["[🐸]", r"[\🐸]", "[🐸-\\uDFFF]", "[A-🐸]"] {
        check(body, "", "🐸", 0, Some(0..1));
        check(body, "", "🐸", 1, Some(1..2));
    }
    check("[^🐸]", "", "🐸x", 0, Some(2..3));
    check("[🐸]", "u", "🐸", 0, Some(0..2));
    check("[🐸]", "v", "🐸", 0, Some(0..2));
    check(r"\🐸+", "", "🐸🐸", 0, Some(0..2));
    assert!(Pattern::compile("[🐸-🐸]", "").is_err());
    assert!(Pattern::compile(r"[\🐸]", "u").is_err());
}
