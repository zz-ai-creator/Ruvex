mod common;
use boa_engine::{Context, Script, Source};
fn main() {
    let (text, expected) = common::input();
    let mut ctx = Context::default();
    let t = std::time::Instant::now();
    let script = Script::parse(Source::from_bytes(&text), None, &mut ctx).unwrap();
    script.codeblock(&mut ctx).unwrap();
    common::measure(t, expected, || {
        script.evaluate(&mut ctx).unwrap().as_number().unwrap()
    });
}
