#![cfg(all(
    feature = "baseline",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use ruvex_engine::{Progress, Task, compile_script};
use ruvex_jit::{Config, install};
#[test]
fn baseline_uses_private_slots_and_falls_back() {
    let p=compile_script("let f=function(o){return (o.x+o.y)*o.x-o.y/o.x};let a={x:2,y:4};let s=f(a)+f(a)+f(a);let k=0;let b={get x(){k++;return 3},y:4};s+f(b)+k").unwrap();
    let mut plain = Task::start(&p, 65536).unwrap();
    let mut native = Task::start(&p, 65536).unwrap();
    assert!(install(
        &mut native,
        Config {
            threshold: 1,
            ..Config::default()
        }
    ));
    for n in [100, 10000, 20000] {
        let (mut x, mut y) = (n, n);
        let a = plain.resume(&mut x);
        let done = matches!(a, Progress::Done(_));
        assert_eq!(a, native.resume(&mut y));
        assert_eq!((x, plain.position()), (y, native.position()));
        if done {
            break;
        }
    }
    assert!(native.jit_stats().leaf_calls > 0);
    assert!(native.jit_stats().guard_misses > 0);
}
