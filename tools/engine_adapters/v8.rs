mod common;
fn main() {
    v8::V8::initialize_platform(v8::new_default_platform(1, false).make_shared());
    v8::V8::initialize();
    common::serve(execute);
}
fn execute(src: String, v: f64) {
    let mut iso = v8::Isolate::new(Default::default());
    v8::scope!(let scope,&mut iso);
    let ctx = v8::Context::new(scope, Default::default());
    let s = &mut v8::ContextScope::new(scope, ctx);
    let t = std::time::Instant::now();
    let code = v8::String::new(s, &src).unwrap();
    let p = v8::Script::compile(s, code, None).unwrap();
    common::measure(t, v, || {
        v8::scope!(let inner,s);
        let result = p.run(inner).unwrap();
        assert!(result.is_number());
        result.number_value(inner).unwrap()
    });
}
