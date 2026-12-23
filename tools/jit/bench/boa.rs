use std::{fs, time::Instant};
unsafe extern "C" {
    fn clock_gettime(id: i32, t: *mut [i64; 2]) -> i32;
}
fn cpu() -> i64 {
    let mut t = [0; 2];
    assert_eq!(unsafe { clock_gettime(2, &mut t) }, 0);
    t[0] * 1000000000 + t[1]
}
fn mem(key: &str) -> u64 {
    fs::read_to_string("/proc/self/smaps_rollup")
        .unwrap()
        .lines()
        .find(|l| l.starts_with(key))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}
fn main() {
    let file = std::env::args().nth(1).unwrap();
    let src = fs::read_to_string(&file).unwrap();
    let v8 = file.contains("kernels");
    let (warm, n) = (5, 15);

    let mut run = {
        use boa_engine::{
            Context, JsValue, Source, js_string, optimizer::OptimizerOptions, script::Script,
        };
        let mut c = Context::default();
        c.set_optimizer_options(OptimizerOptions::empty());
        c.eval(Source::from_bytes("var console={log:function(){}};"))
            .unwrap();
        let s = Script::parse(Source::from_bytes(&src), None, &mut c).unwrap();
        s.codeblock(&mut c).unwrap();
        s.evaluate(&mut c).unwrap();
        let f = c
            .global_object()
            .get(js_string!("main"), &mut c)
            .unwrap()
            .as_callable()
            .unwrap()
            .clone();
        move || {
            let v = f.call(&JsValue::undefined(), &[], &mut c).unwrap();
            std::hint::black_box(v)
        }
    };
    for _ in 0..warm {
        let _ = run();
    }
    println!("base {} {}", mem("Rss:"), mem("Private_Dirty:"));
    for _ in 0..n {
        let c = cpu();
        let start = Instant::now();
        let v = run();
        let ns = start.elapsed().as_nanos();
        let used = cpu() - c;
        let rss = mem("Rss:");
        let dirty = mem("Private_Dirty:");

        let out = if let Some(x) = v.as_number() {
            x.to_string()
        } else if let Some(x) = v.as_string() {
            format!("s{}", x.len())
        } else if v.is_undefined() {
            "u".into()
        } else {
            panic!("unexpected")
        };
        println!("{ns} {used} {rss} {dirty} {out}");
    }
    if v8 {
        let _ = run();
    }
}
