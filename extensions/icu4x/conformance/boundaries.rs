#[path = "../src/breaks.rs"]
mod breaks;
fn main() {
    let root =
        std::path::PathBuf::from(std::env::args_os().nth(1).expect("UCD auxiliary directory"));
    let mut failures = 0;
    for name in ["Grapheme", "Word", "Sentence"] {
        let mut n = 0;
        let mut bad = 0;
        for raw in std::fs::read_to_string(root.join(format!("{name}BreakTest.txt")))
            .unwrap()
            .lines()
        {
            let mut chars = Vec::new();
            let mut expected = Vec::new();
            for s in raw.split('#').next().unwrap().split_whitespace() {
                match s {
                    "÷" => expected.push(chars.len()),
                    "×" => {}
                    _ => chars.extend_from_slice(
                        char::from_u32(u32::from_str_radix(s, 16).unwrap())
                            .unwrap()
                            .encode_utf16(&mut [0; 2]),
                    ),
                }
            }
            if chars.is_empty() {
                continue;
            }
            let mut i = 0;
            let mut real = vec![0];
            while i < chars.len() {
                let (count, _) =
                    breaks::next(&chars[i..], &name.to_lowercase(), &mut 100000).unwrap();
                assert!(count > 0);
                i += count;
                real.push(i);
            }
            n += 1;
            if real != expected {
                bad += 1;
                if bad <= 4 {
                    println!("{} {:?}", raw.split('#').next().unwrap(), real)
                }
            }
        }
        assert!(n > 0);
        failures += bad;
        println!("{name} {bad}/{n} failed");
    }
    assert_eq!(failures, 0);
}
