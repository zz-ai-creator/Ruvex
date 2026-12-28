mod common;
use rquickjs_sys::*;
fn main() {
    common::serve(execute);
}
fn execute(s: String, v: f64) {
    let src = std::ffi::CString::new(s).unwrap();
    // SAFETY: one thread owns the runtime. Keep the source and context
    // alive through all evaluations. Each run consumes a duplicate.
    unsafe {
        let rt = JS_NewRuntime();
        assert!(!rt.is_null());
        let ctx = JS_NewContext(rt);
        assert!(!ctx.is_null());
        let t = std::time::Instant::now();
        let p = JS_Eval(
            ctx,
            src.as_ptr(),
            src.as_bytes().len() as _,
            c"case.js".as_ptr(),
            JS_EVAL_FLAG_COMPILE_ONLY as _,
        );
        assert!(!JS_IsException(p));
        common::measure(t, v, || {
            let a = JS_EvalFunction(ctx, JS_DupValue(ctx, p));
            let mut x = 0.;
            assert!(JS_IsNumber(a) && JS_ToFloat64(ctx, &mut x, a) == 0);
            JS_FreeValue(ctx, a);
            x
        });
        JS_FreeValue(ctx, p);
        JS_FreeContext(ctx);
        JS_FreeRuntime(rt);
    }
}
