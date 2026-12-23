#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn synchronous_resources() {
    for src in [
        "let s=new DisposableStack();s instanceof DisposableStack&&!s.disposed&&s.dispose===s[Symbol.dispose]&&42",
        "let s=new DisposableStack(),n=0;s.defer(()=>n+=2);s.adopt(4,x=>n=x*10);s.dispose();s.dispose();s.disposed&&n",
        "let s=new DisposableStack(),n=0;let a={x:42,[Symbol.dispose](){n=this.x}};s.use(a);a[Symbol.dispose]=null;s.dispose();n",
        "let s=new DisposableStack(),n=0;s.defer(()=>{s.dispose();if(s.disposed)n++});s.dispose();n+41",
        "let s=new DisposableStack(),n=0;s.defer(()=>n=42);let t=s.move();s.dispose();if(n!==0)throw 1;t.dispose();n",
        "let s=new DisposableStack(),n=0;s.defer(()=>{throw 40});s.defer(()=>{throw 2});try{s.dispose()}catch(e){if(e instanceof SuppressedError)n=e.error+e.suppressed}n",
        "let s=new DisposableStack(),n=0;s.dispose();try{s.use(null)}catch(e){if(e instanceof ReferenceError)n=42}n",
        "let s=new DisposableStack(),n=0;s.defer(()=>{n++});s.defer(()=>{throw undefined});try{s.dispose()}catch(e){if(e===undefined)n+=41}n",
        "class S extends DisposableStack{};let s=new S();s instanceof S&&s.move() instanceof DisposableStack&&42",
        "let s=new DisposableStack(),n=0;Object.freeze(s);s.use({get [Symbol.dispose](){n++;return ()=>n+=41}});s.dispose();n",
    ] {
        stepped::check(src)
    }
}

#[test]
fn resource_completion_and_contextual_identifiers() {
    stepped::check("42; {using a=null, b=undefined;}");
    stepped::check("var using,of=[[1],[2],[42]],n=0;for(using of of[0,1,2])n+=using;n");
    stepped::check("let using={};using[0]=42;using[0]");
    stepped::check("let using='a'; using in {a:1} && 42");
}

#[test]
fn empty_async_resources_share_one_pending_wait() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script(
        "let s=new AsyncDisposableStack();for(let i=0;i<5000;i++){if(s.use(null)!==null||s.use(undefined)!==undefined)throw 1}let t=s.move();t.disposeAsync();s.disposed&&t.disposed&&42"
    ).unwrap();
    let mut task = Task::with_limits(&program, 1 << 18, 256 << 10).unwrap();
    assert_eq!(
        task.resume(&mut 2_000_000),
        Progress::Done(Value::Number(42.))
    );
}
