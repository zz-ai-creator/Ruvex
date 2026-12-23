#![cfg(all(
    feature = "jit",
    any(
        all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64"),
            target_endian = "little"
        ),
        all(target_os = "windows", target_arch = "x86_64")
    )
))]
use ruvex_engine::{Progress, Task, Value, compile_script};
use ruvex_jit::{Config, install};

fn enable(t: &mut Task<'_>) {
    assert!(install(
        t,
        Config {
            threshold: 1,
            ..Default::default()
        }
    ));
}

#[test]
fn every_cut_and_restart() {
    let p =
        compile_script("function f(n){let x=0;for(let i=0;i<n;i++)x+=i;return x} f(65)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    for cut in 0..600 {
        let (mut x, mut y) = (cut, cut);
        let paused = matches!(a.resume(&mut x), Progress::Paused);
        assert_eq!(paused, matches!(b.resume(&mut y), Progress::Paused));
        assert_eq!((x, a.position()), (y, b.position()));
        if paused {
            a.collect().unwrap();
            b.collect().unwrap();
        }
        let (mut x, mut y) = (10000, 10000);
        assert_eq!(a.resume(&mut x), Progress::Done(Value::Number(2080.)));
        assert_eq!(b.resume(&mut y), Progress::Done(Value::Number(2080.)));
        assert_eq!(x, y);
        a.restart().unwrap();
        b.restart().unwrap();
    }
    assert_eq!(b.jit_stats().compiled, 1);
    assert!(b.jit_stats().fuel_exits > 0);
}

#[test]
fn caps_and_interruption() {
    let p = compile_script("let i=0;while(i>=0){i++}").unwrap();
    for cap in [0, 1, 4096] {
        let mut t = Task::start(&p, 65536).unwrap();
        install(
            &mut t,
            Config {
                threshold: 1,
                cache_bytes: cap,
                ..Default::default()
            },
        );
        let mut fuel = 100_000;
        let mut checks = 0;
        assert!(
            t.resume_interruptible(&mut fuel, 1000.try_into().unwrap(), || {
                checks += 1;
                checks == 5
            })
            .is_break()
        );
        assert_eq!(fuel, 96000);
        assert!(t.jit_stats().code_bytes <= cap);
        t.disable_jit();
        assert_eq!(t.resume(&mut 500), Progress::Paused);
    }
}

#[test]
fn guarded_types_and_cells() {
    for source in [
        "function f(a){for(let i=0;i<10;i++) a+=1;return a}f(1);f('s')",
        "let n=100; function f(){let i=0;while(i<n)i++;return i} f();n=17;f()",
        "function f(n){let x=-0;for(let i=0;i<n;i++)x*=2;return 1/x} f(23)",
        "function f(n){let x=1;for(let i=0;i<n;i++)x/=0;return x}f(15)",
        "function f(n){let x=0;for(let i=0;i<n;i++)x/=0;return x!==x}f(15)",
        "function f(n){let x=1;do{x=x*2;n--}while(n>0);return x}f(10)",
        "function f(){let x=0;for(let i=0;i<5;i++)x+=({valueOf(){return 2}});return x}f()",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        let (mut x, mut y) = (10000, 10000);
        let expected = a.resume(&mut x);
        assert!(matches!(expected, Progress::Done(_)));
        assert_eq!(expected, b.resume(&mut y), "{source}");
        assert_eq!(x, y);
    }
}

#[test]
fn seeded_differential() {
    let p=compile_script("globalThis.seed=((globalThis.seed||42)*1664525+1013904223)>>>0;function f(n,x){for(let i=0;i<n;i++)x=x*1.125-i;return x}f(3+seed%80,seed-2147483648)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let mut rng = 1847u64;
    for i in 0..100_000 {
        loop {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let mut x = (rng >> 32) % 600 + 1;
            let mut y = x;
            let result = a.resume(&mut x);
            assert_eq!(result, b.resume(&mut y), "seed case {i}");
            let done = matches!(result, Progress::Done(_));
            assert!(done || matches!(result, Progress::Paused));
            assert_eq!((x, a.position()), (y, b.position()));
            if done {
                break;
            }
        }
        a.restart().unwrap();
        b.restart().unwrap();
    }
    assert!(b.jit_stats().iterations > 1_000_000);
}

#[test]
fn warmed_loop_checks_every_entry_and_refuses_new_sites_when_frozen() {
    let p = compile_script(
        "
        function f(x){for(let i=0;i<20;i++)x+=1;return x}
        function g(x){for(let i=0;i<30;i++)x*=2;return x}
        if(!globalThis.warm){globalThis.warm=true;f(1)}else{
            f('s')==='s'+'1'.repeat(20) && g(1)===1073741824
        }
    ",
    )
    .unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Number(21.)));
    let before = t.jit_stats();
    assert_eq!(before.compiled, 1);
    assert!(before.entries > 0);
    t.freeze_jit();
    t.restart().unwrap();
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Boolean(true)));
    let after = t.jit_stats();
    assert_eq!(before.compiled, after.compiled);
    assert_eq!(before.entries, after.entries);
    assert!(after.guard_misses > 0);
}

#[test]
fn loop_carried_float_results_preserve_sign_and_nan() {
    for (op, expected) in [("x*2", -0.), ("x/2", -0.), ("x/0", f64::NAN), ("x-1", -20.)] {
        let p = compile_script(&format!(
            "function f(x){{for(let i=0;i<20;i++)x={op};return x}}f(-0)"
        ))
        .unwrap();
        let mut t = Task::start(&p, 65536).unwrap();
        enable(&mut t);
        let Progress::Done(Value::Number(number)) = t.resume(&mut 5000) else {
            panic!("expected number")
        };
        if expected.is_nan() {
            assert!(number.is_nan())
        } else {
            assert_eq!(number.to_bits(), expected.to_bits())
        }
        assert!(t.jit_stats().iterations > 0);
    }
}

#[test]
fn extended_regions_preserve_fuel_and_dispatch() {
    for source in [
        "function f(x){return (x+2)*x-1}function g(n){let s=0;for(let i=0;i<n;i++)s+=f(i);return s}let a=g(18);f=x=>x+3;a+g(18)",
        "function g(n){let s=0;for(let i=0;i<n;i++){if(i<9)s+=i;else s-=i}return s}g(18)",
        "function g(x){for(let i=0;i<18;i++)x=((~x<<35)^i)|(x>>>-5);return x}g(1e100)+g(-4294967297.3)+g(Infinity)+g(NaN)",
        "function g(a,n){let s=0;for(let i=0;i<n;i++)s+=a[i];return s}let a=new Float64Array(67);a[66]=7;g(a,67)===7 && g(a,68)!==0",
        "function g(a,n){let s=0;for(let i=0;i<n;i++)s+=a.x;return s}let p={x:2},a=Object.create(p),r=g(a,18);a.x=3;r+=g(a,18);delete a.x;let n=0;Object.defineProperty(p,'x',{get(){return ++n}});r+g(a,18)+n",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        for cut in 0..420 {
            let (mut x, mut y) = (cut, cut);
            let result = a.resume(&mut x);
            assert_eq!(result, b.resume(&mut y), "{source} at {cut}");
            let paused = matches!(result, Progress::Paused);
            assert_eq!((a.position(), x), (b.position(), y), "{source} at {cut}");
            if paused {
                let (mut x, mut y) = (10000, 10000);
                let expected = a.resume(&mut x);
                assert!(
                    matches!(expected, Progress::Done(_)),
                    "{source}: {expected:?}"
                );
                assert_eq!(expected, b.resume(&mut y), "{source} at {cut}");
                assert_eq!(x, y, "{source} at {cut}");
            }
            a.restart().unwrap();
            b.restart().unwrap();
        }
        assert!(b.jit_stats().iterations > 0, "{source}");
    }
}

#[test]
fn native_fuel_counts_only_executed_words() {
    let p = compile_script(
        "function g(n){let s=0;for(let i=0;i<n;i++){if(i<4)s+=i;else s-=i}return s}g(10)",
    )
    .unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Number(-33.)));
    let stats = t.jit_stats();
    assert_eq!(stats.iterations, 9);
    // The interpreter takes the first iteration. The true arm executes
    // the unconditional jump, the false arm skips it.
    assert_eq!(stats.native_fuel, 3 * 8 + 6 * 7);
    assert_eq!(stats.deopts, 0);
}

#[test]
fn forward_joins_keep_numeric_values_and_exact_fuel() {
    for source in [
        "function g(n){let s=0;for(let i=0;i<n;i++){if(i<8)s+=i;else s-=i;if(i>=6)s+=i;else s*=i}return s}g(19)",
        "function g(n){let s=0;for(let i=0;i<n;i++){if(i<8)s+=i;else if(i>11)s-=i;else s*=i}return s}g(19)",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        for cut in 0..350 {
            let (mut x, mut y) = (cut, cut);
            let expected = a.resume(&mut x);
            let paused = matches!(expected, Progress::Paused);
            assert_eq!(expected, b.resume(&mut y), "{cut} {source}");
            assert_eq!((x, a.position()), (y, b.position()), "{cut} {source}");
            if paused {
                let (mut x, mut y) = (5000, 5000);
                assert_eq!(a.resume(&mut x), b.resume(&mut y));
                assert_eq!(x, y);
            }
            a.restart().unwrap();
            b.restart().unwrap();
        }
        assert!(b.jit_stats().iterations > 0, "{source}");
    }
}

#[test]
fn compiled_closures_recheck_the_owner_and_commit_once() {
    for source in [
        "function make(x){return function(y){x+=y;return x}}let a=make(3),b=make(21),s=0;for(let i=0;i<50;i++)s+=a(2)+b(3);s",
        "function make(x){return function(y){return x+=y}}let a=make(3),b=make(21),s=0;for(let i=0;i<50;i++)s+=a(2)+b(3);s",
        "function make(x){return function(y){return function(){return x+y}}}let a=make(2)(3),b=make(10)(8),s=0;for(let i=0;i<50;i++)s+=a()+b();s",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        for fuel in [37, 51, 73, 10000] {
            loop {
                let (mut x, mut y) = (fuel, fuel);
                let expected = a.resume(&mut x);
                let paused = matches!(expected, Progress::Paused);
                assert_eq!(expected, b.resume(&mut y), "{source}");
                assert_eq!((a.position(), x), (b.position(), y));
                if !paused {
                    break;
                }
                a.collect().unwrap();
                b.collect().unwrap();
            }
            a.restart().unwrap();
            b.restart().unwrap();
        }
        assert!(b.jit_stats().leaf_calls > 0, "{source}");
    }
}

#[test]
fn zero_argument_inlining_keeps_closures_distinct() {
    for source in [
        "function make(x){return function(y){return function(){return x+y}}}let f=make(3)(7);function main(){let s=0;for(let i=0;i<100;i++)s+=f();return s}let a=main();f=make(8)(9);a+main()",
        "function f(){}function main(){for(let i=0;i<100;i++)f()}main()",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        for cut in (0..1500).step_by(7) {
            let (mut x, mut y) = (cut, cut);
            let expected = a.resume(&mut x);
            let paused = matches!(expected, Progress::Paused);
            assert_eq!(expected, b.resume(&mut y), "{source} {cut}");
            assert_eq!((x, a.position()), (y, b.position()), "{source} {cut}");
            if paused {
                let (mut x, mut y) = (10000, 10000);
                assert_eq!(a.resume(&mut x), b.resume(&mut y));
                assert_eq!(x, y);
            }
            a.restart().unwrap();
            b.restart().unwrap();
        }
        assert!(b.jit_stats().iterations > 0, "{source}");
    }
}

#[test]
fn osr_restores_the_header_before_an_out_of_range_read() {
    let p=compile_script("function g(a,n){let s=0;for(let i=0;i<n;i++)s+=a[i];return s}Number.isNaN(g(new Uint8Array(13),23))").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    b.set_jit_poll_iterations(4.try_into().unwrap());
    for cut in 0..220 {
        let (mut x, mut y) = (cut, cut);
        let expected = a.resume(&mut x);
        let paused = matches!(expected, Progress::Paused);
        assert_eq!(expected, b.resume(&mut y));
        assert_eq!((a.position(), x), (b.position(), y));
        if paused {
            a.collect().unwrap();
            b.collect().unwrap();
            let (mut x, mut y) = (10000, 10000);
            assert_eq!(a.resume(&mut x), Progress::Done(Value::Boolean(true)));
            assert_eq!(b.resume(&mut y), Progress::Done(Value::Boolean(true)));
            assert_eq!(x, y);
        }
        a.restart().unwrap();
        b.restart().unwrap();
    }
    assert!(b.jit_stats().deopts > 0);
    assert!(b.jit_stats().safepoints > b.jit_stats().deopts);
}

#[test]
fn polymorphic_stores_and_methods_recheck_descriptors() {
    let p=compile_script("function f(o){o.x=9;return o.m()+o.x}let p={m(){return 1}},a=Object.create(p),b={y:0,x:2,m(){return 2}},c={q:2,r:3,x:1,m(){return 3}};a.x=1;let ok=f(a)+f(b)+f(c)===33;p.m=function(){return 10};delete a.x;Object.defineProperty(p,'x',{get(){return 4},set(v){this.z=v}});ok && f(a)===14 && a.z===9").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Boolean(true)));
}

#[test]
fn integer_feedback_exits_on_overflow_and_negative_zero() {
    let p=compile_script("let f=function(x,y){return (x+1)*y};f(1,2)===4 && f(2147483647,2)===4294967296 && Object.is(f(-1,-3),-0) && f(1.5,4)===10").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Boolean(true)));
    let s = t.jit_stats();
    assert_eq!(s.integer_calls, 1);
    assert_eq!(s.deopts, 2);
    assert!(s.guard_misses > 0);
}

#[test]
fn bounded_reductions_handle_dense_and_float_tails() {
    let p=compile_script("function g(a,n){let s=0;for(let i=0;i<n;i++)s+=a[i];return s}let a=new Float64Array(133),b=[];for(let i=0;i<133;i++){a[i]=i;b.push(i)}g(a,133)===8778 && g(b,133)===8778").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(t.resume(&mut 100000), Progress::Done(Value::Boolean(true)));
    assert!(t.jit_stats().direct_windows > 0);
    assert!(t.jit_stats().dense_windows > 0);
}

#[test]
fn packed_lanes_preserve_dependencies() {
    for source in [
        "function f(n){let a=0,b=1;for(let i=0;i<n;i++){a-=i;b-=i}return a*3-b}f(200)",
        "function f(n){let a=0,b=1;for(let i=0;i<n;i++){a+=i;b+=i}return a+b}f(200)",
        "function f(n){let a=0,b=1;for(let i=0;i<n;i++){a+=i;b+=a}return a+b}f(200)",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        let (mut x, mut y) = (10000, 10000);
        assert_eq!(a.resume(&mut x), b.resume(&mut y));
        assert_eq!(x, y);
        assert!(b.jit_stats().iterations > 0);
    }
}

#[test]
fn freeze_drains_the_optimizer_before_timing() {
    let p =
        compile_script("function g(n){let s=0;for(let i=0;i<n;i++)s+=i;return s}g(12000)").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(
        t.resume(&mut 100000),
        Progress::Done(Value::Number(71994000.))
    );
    t.freeze_jit();
    let s = t.jit_stats();
    assert_eq!(s.promotions, 1);
    for _ in 0..3 {
        t.restart().unwrap();
        assert_eq!(
            t.resume(&mut 100000),
            Progress::Done(Value::Number(71994000.))
        );
        let after = t.jit_stats();
        assert_eq!(after.compile_ns, s.compile_ns);
        assert_eq!(after.promotions, s.promotions);
        assert_eq!(after.code_bytes, s.code_bytes);
    }
}

#[test]
fn multiple_return_paths_refund_skipped_words() {
    let p = compile_script(
        "let f=function(x){if(x>5)return x+3;if(x<0)return x*x;return x-1};f(8)+f(-4)+f(2)",
    )
    .unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    for cut in 0..100 {
        let (mut x, mut y) = (cut, cut);
        let expected = a.resume(&mut x);
        let paused = matches!(expected, Progress::Paused);
        assert_eq!(expected, b.resume(&mut y), "{cut}");
        assert_eq!((x, a.position()), (y, b.position()));
        if paused {
            let (mut x, mut y) = (1000, 1000);
            assert_eq!(a.resume(&mut x), b.resume(&mut y));
            assert_eq!(x, y);
        }
        a.restart().unwrap();
        b.restart().unwrap();
    }
    assert!(b.jit_stats().leaf_calls > 100);
}

#[test]
fn native_child_uses_private_window_and_exact_budget() {
    let p=compile_script("let f=function(x){return ((x+1)*x-3)*2+x+4};function g(n){let s=0;for(let i=0;i<n;i++)s+=f(i);return s}g(70)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    for cut in (0..1450).step_by(11) {
        let (mut x, mut y) = (cut, cut);
        let expected = a.resume(&mut x);
        let paused = matches!(expected, Progress::Paused);
        assert_eq!(expected, b.resume(&mut y));
        assert_eq!((x, a.position()), (y, b.position()));
        if paused {
            let (mut x, mut y) = (10000, 10000);
            assert_eq!(a.resume(&mut x), b.resume(&mut y));
            assert_eq!(x, y);
        }
        a.restart().unwrap();
        b.restart().unwrap();
    }
    assert!(b.jit_stats().linked_calls > 0);
}

#[test]
fn method_target_is_guarded_after_shadowing() {
    let p=compile_script("let proto={m:function(x){return x+2}};let o=Object.create(proto);function g(o,n){let s=0;for(let i=0;i<n;i++)s+=o.m(i);return s}let a=g(o,70);o.m=function(x){return x*3};let b=g(o,70);let k=0;let c=g({get m(){k++;return proto.m}},70);a+b+c+k").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (100000, 100000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().method_calls > 0);
}

#[test]
fn captured_counted_loop_preserves_sliced_budget() {
    for bound in ["75", "74.5", "2147483648"] {
        let p = compile_script(&format!(
            "let n={bound};function f(){{let i=n-74;while(i<n)i++;return i}}f()"
        ))
        .unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        for _ in 0..32 {
            let (mut x, mut y) = (37, 37);
            let v = a.resume(&mut x);
            let paused = matches!(v, Progress::Paused);
            assert_eq!(v, b.resume(&mut y));
            assert_eq!((x, a.position()), (y, b.position()));
            if !paused {
                break;
            }
        }
        assert!(b.jit_stats().iterations > 0);
    }
}

#[test]
fn numeric_property_leaf_rechecks_arguments_and_accessors() {
    let p=compile_script("function add(o){return o.x+o.y}let k=0;let a={x:2,y:3};let b=Object.create(a);let s=add(a)+add(b);b.x=8;s+=add(b);s+=add({get x(){k++;return 5},y:6});s+k").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().leaf_calls >= 2);
}

#[test]
fn signed_bitwise_leaf_preserves_js_shift_counts() {
    let p=compile_script("function f(x,y){return ((~x ^ (x<<y)) | (x>>y)) & 65535}f(-2147483648,33)+f(23,-3)+f(1.5,1)+f(4294967295,0)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert_eq!(b.jit_stats().integer_calls, 2);
}

#[test]
fn function_backedges_refund_dynamic_fuel() {
    let p = compile_script(
        "function f(n){let s=0;for(let i=0;i<n;i++){if(i<3)s+=i;else s-=i}for(let j=0;j<n;j++)s+=j;return s}f(100)",
    )
    .unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().cfg_calls > 0);
}

#[test]
fn four_argument_inline_and_linked_calls() {
    for expr in [
        "x*y+z-w",
        "((x+y)*z-w+x)*2+y+z+w",
        "((x+y)*z-w+x)*2+y+z+w+x+y+z+w+x+y+z+w+x+y+z+w",
    ] {
        let p=compile_script(&format!("let f=function(x,y,z,w){{return {expr}}};function g(n){{let s=0;for(let i=0;i<n;i++)s+=f(i,n,i,n);return s}}g(60)")).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        let (mut x, mut y) = (10000, 10000);
        assert_eq!(a.resume(&mut x), b.resume(&mut y));
        assert_eq!(x, y);
        assert!(b.jit_stats().iterations > 0);
        assert_eq!(b.jit_stats().linked_calls > 0, expr.len() > 30);
    }
}

#[test]
fn repeated_exits_widen_before_freeze() {
    let p = compile_script("let f=function(x){return (x+1)*3};f(1)+f(0.5)+f(0.25)+f(0.1)+f(0.2)")
        .unwrap();
    for frozen in [false, true] {
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        if frozen {
            b.freeze_jit()
        }
        let (mut x, mut y) = (10000, 10000);
        assert_eq!(a.resume(&mut x), b.resume(&mut y));
        assert_eq!(x, y);
        assert_eq!(b.jit_stats().widenings, u64::from(!frozen));
    }
}

#[test]
fn polymorphic_leaf_rechecks_offsets_and_shadowing() {
    let p=compile_script("let f=function(o){return o.x+o.y};let a={x:1,y:2},b={y:4,z:5,x:3},c=Object.create(a);let n=f(a)+f(b)+f(c)+f(a)+f(b)+f(c);c.x=7;let k=0;Object.defineProperty(b,'x',{get(){k++;return 10}});n+f(c)+f(b)+k").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().leaf_calls >= 4, "{:?}", b.jit_stats());
}

#[test]
fn bounded_integer_and_constant_chains() {
    let p=compile_script("let g=function(x){return (x&255)+100};function f(n){let s=0;for(let i=0;i<n;i++){let x=3,y=4;s+=x*y}return s}g(-1)+g(15)+g(21)+f(40)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().integer_calls > 0);
}

#[test]
fn only_immediately_called_closed_functions_are_virtual() {
    let p =
        compile_script("function f(n){let s=0;for(let i=0;i<n;i++)s+=((x)=>x+1)(i);return s}f(80)")
            .unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (10000, 10000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().virtual_calls > 0);
}

#[test]
fn full_window_keeps_strict_addition_order() {
    let p=compile_script("function g(a,n){let s=0;for(let i=0;i<n;i++)s+=a[i];return s}let a=new Float64Array(198);for(let i=0;i<198;i++)a[i]=i%3===0?1e20:i%3===1?1:-1e20;g(a,198)").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (100000, 100000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().direct_windows > 0);
}

#[test]
fn string_units_and_native_target_guards() {
    let p=compile_script("let f=function(s){return s.length+1};let op=Math.abs;function g(n){let a=0;for(let i=-20;i<n;i++)a+=op(i);return a}let t=g(70);op=function(x){return x+1};t+g(70)+f('😀')+f('xx')+f('a')").unwrap();
    let mut a = Task::start(&p, 65536).unwrap();
    let mut b = Task::start(&p, 65536).unwrap();
    enable(&mut b);
    let (mut x, mut y) = (100000, 100000);
    assert_eq!(a.resume(&mut x), b.resume(&mut y));
    assert_eq!(x, y);
    assert!(b.jit_stats().builtin_calls > 0);
    assert!(b.jit_stats().string_lengths > 0);
}

#[test]
fn biased_path_preserves_the_rare_successor() {
    let p = compile_script(
        "let f=function(x){if(x<0)x=-x;return x+1};let s=0;for(let i=0;i<1500;i++)s+=f(i);s+f(-2)",
    )
    .unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    enable(&mut t);
    assert_eq!(
        t.resume(&mut 100000),
        Progress::Done(Value::Number(1125753.))
    );
    t.freeze_jit();
    let compiled = t.jit_stats().compiled;
    t.restart().unwrap();
    assert_eq!(
        t.resume(&mut 100000),
        Progress::Done(Value::Number(1125753.))
    );
    assert_eq!(compiled, t.jit_stats().compiled);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn bounded_cache_reuses_an_inactive_page() {
    let calls = "b(2);".repeat(40);
    let p=compile_script(&format!("let a=function(x){{return x*x+1}},b=function(x){{return x*x+2}},c=function(x){{return x*x+3}};a(1);a(1);a(1);{calls}c(2);c(2);c(2)")).unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    assert!(install(
        &mut t,
        Config {
            threshold: 2,
            cache_bytes: 8192,
            ..Default::default()
        }
    ));
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Number(7.)));
    assert!(t.jit_stats().code_bytes <= 8192);
    assert!(t.jit_stats().evictions > 0, "{:?}", t.jit_stats());
}

#[test]
fn fresh_capture_projection_preserves_cuts() {
    let p = compile_script("function main(){let s=0;for(let i=0;i<30;i++){const x=i;const y=i*2;const f=(z)=>x+y+z;s+=f(i+1)}return s}main()").unwrap();
    for flags in ["", "parent", "closure"] {
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        assert!(b.set_jit_disabled(flags.parse().unwrap()));
        for cut in 0..150 {
            let (mut x, mut y) = (cut, cut);
            assert_eq!(a.resume(&mut x), b.resume(&mut y));
            assert_eq!((x, a.position()), (y, b.position()));
            let (mut x, mut y) = (10000, 10000);
            assert_eq!(a.resume(&mut x), b.resume(&mut y));
            assert_eq!(x, y);
            a.restart().unwrap();
            b.restart().unwrap();
        }
        assert_eq!(b.jit_stats().parent_calls > 0, flags.is_empty());
        assert!(!b.set_jit_disabled(Default::default()));
    }
}

#[test]
fn exact_reductions_and_nested_counters_preserve_fuel() {
    for source in [
        "const n=11;function main(){for(let i=0;i<n;i++){for(let j=0;j<n;j++){}}}main()",
        "let n=6.25;function main(){for(let i=0;i<n;i++){for(let j=0;j<n;j++){}}}main()",
        "function f(n){let a=0,b=1;for(let i=0;i<n;i++){a+=i;b+=i}return a*3-b}f(83)",
        "function f(n){let a=0.5,b=1;for(let i=0;i<n;i++){a+=i;b+=i}return a*3-b}f(83)",
        "function f(n){let a=9007199254740992,b=1;for(let i=0;i<n;i++){a+=i;b+=i}return a*3-b}f(83)",
        "function f(n){let a=0;for(let i=0;i<n;i++){let x=3,y=4;a+=x*y}return a}f(77)",
        "let mix=function(x){return ((x&255)+100)*2};function f(){let a=0;for(let i=0;i<40;i++)a+=mix(i+1);return a}f()",
        "let mix=function(x){return ((255&x)+100)*2};function f(){let a=0;for(let i=0;i<40;i++)a+=mix(i-1);return a}f()",
        "function make(x,y){return function(z){x+=z;return y}}let f=make(2,5),s=0;for(let i=0;i<20;i++)s+=f(i);s",
    ] {
        let p = compile_script(source).unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        b.set_jit_poll_iterations(core::num::NonZeroU32::new(37).unwrap());
        for cut in (0..850).step_by(7) {
            let (mut x, mut y) = (cut, cut);
            let result = a.resume(&mut x);
            let paused = matches!(result, Progress::Paused);
            assert_eq!(result, b.resume(&mut y), "{source} {cut}");
            assert_eq!((x, a.position()), (y, b.position()), "{source} {cut}");
            if paused {
                let (mut x, mut y) = (10000, 10000);
                assert_eq!(a.resume(&mut x), b.resume(&mut y), "{source} {cut}");
                assert_eq!(x, y, "{source} {cut}");
            }
            a.restart().unwrap();
            b.restart().unwrap();
        }
    }
}

#[test]
fn low_mask_preserves_to_int32() {
    for x in [
        "-123.75",
        "-4294967297",
        "4294967299.5",
        "4611686018427387904",
        "1e100",
        "-1e100",
        "NaN",
        "Infinity",
        "-Infinity",
    ] {
        let p = compile_script(&format!(
            "function f(x,n){{let s=0;for(let i=0;i<n;i++)s+=x&1023;return s}}f({x},80)"
        ))
        .unwrap();
        let mut a = Task::start(&p, 65536).unwrap();
        let mut b = Task::start(&p, 65536).unwrap();
        enable(&mut b);
        let (mut left, mut right) = (10000, 10000);
        assert_eq!(a.resume(&mut left), b.resume(&mut right), "{x}");
        assert_eq!(left, right);
        assert!(b.jit_stats().iterations > 0);
    }
}

// Compare the observable state on both sides of every sampled cut, including
// stops between a captured write and a read, and a collection before resume.
fn compare_cuts(source: &str, policy: &str, step: u64) -> ruvex_jit::Stats {
    let p = compile_script(source).unwrap();
    let mut a = Task::start(&p, 1 << 20).unwrap();
    let mut b = Task::start(&p, 1 << 20).unwrap();
    enable(&mut b);
    assert!(b.set_jit_disabled(policy.parse().unwrap()));
    b.set_jit_poll_iterations(17.try_into().unwrap());
    for cut in (0..1300).step_by(step as usize) {
        let (mut x, mut y) = (cut, cut);
        let expected = a.resume(&mut x);
        let paused = matches!(expected, Progress::Paused);
        assert_eq!(expected, b.resume(&mut y), "{source} cut {cut}");
        assert_eq!((x, a.position()), (y, b.position()), "{source} cut {cut}");
        if paused {
            a.collect().unwrap();
            b.collect().unwrap();
            let (mut x, mut y) = (100000, 100000);
            assert_eq!(a.resume(&mut x), b.resume(&mut y), "{source} cut {cut}");
            assert_eq!(x, y, "{source} cut {cut}");
        }
        a.restart().unwrap();
        b.restart().unwrap();
    }
    b.jit_stats()
}

#[test]
fn closure_chains_guard_aliases_and_fuel() {
    let make =
        "function make(x){return {add:(n)=>{x+=n;return x},sub:(n)=>{x-=n;return x},get:()=>x}}";
    for init in ["make(400)", "a", "make(3)"] {
        let src = format!(
            "{make} const a=make(3),b={init},c=make(-5),n=30; function main(){{let s=0;for(let i=0;i<n;i++){{s+=a.add(1);s+=b.sub(2);s+=c.get()}}return s}}main()+a.get()+b.get()"
        );
        let stats = compare_cuts(&src, "", 11);
        if init == "make(400)" {
            assert!(stats.method_calls > 0);
        }
        if init == "a" {
            assert_eq!(stats.method_calls, 0);
        }
    }
    let src = "const n=50;function f(){let s=0;for(let i=0;i<n;i++){const x=i;const y=i*3;const g=z=>x+y+z;s+=g(i-1)}return s}f()";
    assert!(compare_cuts(src, "", 13).virtual_calls > 0);
    assert_eq!(compare_cuts(src, "p22", 23).virtual_calls, 0);
    let src = "function make(x){return function(y){x+=y;return x}}let f=make(1);function main(){let s=0;for(let i=0;i<35;i++)s+=f(i);return s}main()+f(0)";
    assert!(compare_cuts(src, "", 7).iterations > 0);
}

#[test]
fn side_exits_numeric_branches_and_versions() {
    let src = "function f(n){let s=0;for(let i=0;i<n;i++){if(i>24)break;s+=i}return s}f(60)";
    assert!(compare_cuts(src, "", 3).deopts > 0);
    for source in [
        "function f(n){let s=0;for(let i=0;i<n;i++){if(i&1)s+=i;else s-=i}return s}f(45)",
        "function f(n){let s=0;for(let i=0;i<n;i++){if(i&1)s+=i;else s-=i;if(i>3)s+=1}return s}f(45)",
        "function f(n){let s=0;for(let i=0;i<n;i++){if(i/0)s+=i;else s-=i}return s}f(45)",
        "function f(){let x=-19;for(let i=-30;i<61;i++)x^=i;return x}f()",
        "let f=function(x){return (x+1)*3};f(1)+f(0.5)+f(0.25)+f(0.1)+f(0.2)+f(5)+f(2147483647)",
        "let f=function(x,y){return x+y};function main(){let s=0;for(let i=0;i<40;i++)s+=f(i-1,i*3);return s}main()",
        "let f=function(o){return o.a+o.b};let o={a:1,b:2};function sum(){let s=0;for(let i=0;i<40;i++)s+=f(o);return s}let x=sum();o={a:3,b:7};x+sum()",
        "let f=Math.sign;function sum(){let s=0;for(let i=-10;i<10;i++)s+=f(i);return s}let x=sum();f=Math.trunc;x+sum()",
    ] {
        compare_cuts(source, "+p31,+p32", 13);
    }
}

#[test]
fn wide_views_and_multiple_vector_pairs() {
    for kind in [
        "Float64",
        "Float32",
        "Int32",
        "Uint32",
        "Uint8",
        "Uint8Clamped",
        "Int8",
        "Uint16",
        "Int16",
    ] {
        let source = format!(
            "function f(a,n){{let s=0;for(let i=0;i<n;i++)s+=a[i];return s}}let a=new {kind}Array(2200).subarray(7);for(let i=0;i<a.length;i++)a[i]=i%3===0?1e20:i%3===1?1:-1e20;f(a,2157)"
        );
        let p = compile_script(&source).unwrap();
        let mut a = Task::start(&p, 1 << 20).unwrap();
        let mut b = Task::start(&p, 1 << 20).unwrap();
        enable(&mut b);
        let (mut x, mut y) = (500000, 500000);
        assert_eq!(a.resume(&mut x), b.resume(&mut y));
        assert_eq!(x, y);
        let s = b.jit_stats();
        assert!(s.direct_windows + s.converted_windows > 0);
    }
    for src in [
        include_str!("../bench/probes/groups.js"),
        include_str!("../bench/probes/linked.js"),
        include_str!("../bench/probes/cse.js"),
    ] {
        let short = src
            .replace("150000", "50")
            .replace("100000", "50")
            .replace("20000", "50");
        compare_cuts(&format!("{short};main()"), "", 23);
    }
}

#[test]
fn periodic_fields_revalidate_and_resume() {
    for period in [1, 3, 4, 7, 20, 31, 32] {
        let source = format!(
            "(function(){{let n=78;function get(o){{return o.x+o.y}} let arr=[];for(let i=0;i<{period};i++)arr.push({{x:i,y:2*i}});function f(){{let s=0;for(let i=0;i<n;i++)s+=get(arr[i%{period}]);return s}}let a=f();arr[0].x=0.25;return a+f()}})()"
        );
        let s = compare_cuts(&source, "+p48,+p56", 43);
        assert!(s.iterations > 0);
    }
    let src = "(function(){let n=64;function read(o){return o.x+o.y}function f(){let s=0;let a=[{x:1,y:2},{y:5,x:2},{x:3,y:2}];for(let i=0;i<n;i++)s+=read(a[i%3]);return s}return f()})()";
    assert!(compare_cuts(src, "+p48", 17).iterations > 0);
    let getter = "(function(){let n=40,c=0;function read(o){return o.x+o.y}let arr=[{get x(){return ++c},y:1},{x:2,y:1}];function f(){let s=0;for(let i=0;i<n;i++)s+=read(arr[i%2]);return s}return f()+c})()";
    compare_cuts(getter, "+p48", 37);
}

#[test]
fn numeric_specializations_preserve_pauses_and_fuel() {
    for source in [
        "function f(){let o={x:1};for(let i=0;i<73;i++)o.x+=i;return o.x}f()",
        "function f(){let o=Object.freeze({x:1});for(let i=0;i<73;i++)o.x+=i;return o.x}f()",
        "function f(){let x=0;for(let i=0;i<70;i++){if(i>53)break;if(i===30)break;x+=i}return x}f()",
        "function f(){let s='a😀',n=0;for(let i=0;i<80;i++)n+=s.length;return n}f()",
        "(function(){const m=12,n=7; function f(){for(let i=0;i<m;i++){for(let j=0;j<n;j++){}}}return f()})()",
        "(function(){const n=71; function f(){let s=0;for(let i=0;i<n;i++){const x=i;const y=i-2;const c=z=>x*y-z;s+=c(i+1)}return s}return f()})()",
        "let foo=function(a,b,c,d,e,f){return a+b+c+d+e+f};function g(n){let s=0;for(let i=0;i<n;i++)s+=foo(i,n,i,n,i,n);return s}g(60)",
        "function f(n,a,b){let s=0;for(let i=0;i<n;i++)s+=a*b+i;return s}f(40,1.25,0.5)",
        "function f(){let x=0;for(let i=-9;i<78;i++)x^=i;return x}f()",
    ] {
        compare_cuts(source, "+p39,+p40,+p44,+p45,+p46,+p49,+p50,+p52,+p56", 19);
    }
}

#[test]
fn phase_switches_do_not_alias_high_bits() {
    let flags: ruvex_vm::jit::Disabled = "p20,p52,p56,+p31,+p53,+p80,p79".parse().unwrap();
    assert!(flags.enabled(80) && !flags.enabled(79));
    assert!(!flags.enabled(20) && !flags.enabled(52) && !flags.enabled(56));
    assert!(flags.enabled(31) && flags.enabled(53) && flags.enabled(24));
    assert!("p81".parse::<ruvex_vm::jit::Disabled>().is_err());
}

#[test]
fn experimental_tiers_preserve_warm_results() {
    for (program, flags) in [
        (
            "function main(){let s=0;for(let i=0;i<12000;i++)s+=i;return s}",
            "+p54",
        ),
        (include_str!("../bench/probes/versions.js"), "+p31,+p53"),
        (include_str!("../bench/probes/cse.js"), "+p36,+p42"),
        (include_str!("../bench/probes/trunc.js"), "+p38"),
        (include_str!("../bench/probes/array.js"), "+p47"),
    ] {
        let p = compile_script(&format!("(function(){{{program}\nreturn main()}})()")).unwrap();
        let mut a = Task::start(&p, 1 << 20).unwrap();
        let mut b = Task::start(&p, 1 << 20).unwrap();
        enable(&mut b);
        assert!(b.set_jit_disabled(flags.parse().unwrap()));
        for pass in 0..2 {
            if pass > 0 {
                a.restart().unwrap();
                b.restart().unwrap();
            }
            let (mut x, mut y) = (10_000_000, 10_000_000);
            let expected = a.resume(&mut x);
            assert!(matches!(expected, Progress::Done(_)));
            assert_eq!(expected, b.resume(&mut y), "{flags}");
            assert_eq!(x, y);
            b.freeze_jit();
            let s = b.jit_stats();
            assert!(s.native_fuel > 0, "{flags}");
            if flags == "+p54" {
                assert_eq!(s.promotions, 1);
            }
        }
    }
}

#[test]
fn property_snapshots_and_double_stores_preserve_partial_execution() {
    for src in [
        "const a={v:1.5},n=53;function f(){let s=0;for(let i=0;i<n;i++)s+=a.v;return s}let x=f();a.v=-2; x+f()",
        "let c=0;const a={get v(){return ++c}},n=45;function f(){let s=0;for(let i=0;i<n;i++)s+=a.v;return s}f()+c",
        "const a='😀x',n=39;function f(){let s=0;for(let i=0;i<n;i++)s+=a.length;return s}f()",
        "function f(o){for(let i=0;i<65;i++){o.x+=i;o.y-=i}return o.y-o.x}f({x:1.1,y:-7})",
        "function f(o){for(let i=0;i<65;i++){o.x+=i;o.x-=i}return o.x}f({x:1.1})",
        "function f(o){for(let i=0;i<65;i++){o.x+=i;o.y-=i}return o.y-o.x}f(Object.defineProperty({x:2},'y',{value:20}))",
        "let a={v:10};let n=50;function f(){let s=0;for(let i=0;i<n;i++)s+=a.v;return s}let x=f();a=Object.create({v:10});x+f()",
    ] {
        compare_cuts(src, "", 17);
    }
}
#[test]
fn guarded_region_edges_preserve_positions() {
    let links = compare_cuts(
        "function f(){let i=0,j=0,x=0;do{x+=i;i++}while(i<25);do{x-=j;j++}while(j<31);return x}f()",
        "+p78",
        7,
    );
    assert!(links.region_links > 0);
    let exits = compare_cuts(
        "function f(){let x=0;for(let i=0;i<100;i++){if(i>23)break;x+=i}return x}f()",
        "+p79,+p68,+p39",
        7,
    );
    assert!(exits.precise_exits > 0);
    for src in [
        "const n=52;function f(){let x=0;for(let i=-8;i<n;i++)x^=i;return x}f()",
        "const n=52.3;function f(){let x=0;for(let i=-8;i<n;i++)x|=i;return x}f()",
        "const n=40;function f(){let s=0;for(let i=0;i<n;i++){const x=i;const g=z=>x*z;s+=g(i+1)}return s}f()",
        "let f=function(x,y){return x*y+5};function g(){let s=0;for(let i=0;i<55;i++)s+=f(i,4);return s}g()",
    ] {
        compare_cuts(src, "+p65,+p67,+p80", 11);
    }
}
#[test]
fn frozen_pages_and_typed_reads_are_independent() {
    for src in [
        include_str!("../bench/probes/views.js"),
        include_str!("../bench/probes/narrow.js"),
        include_str!("../bench/probes/rare.js"),
        include_str!("../bench/probes/versions.js"),
        include_str!("../bench/probes/one-capture.js"),
        include_str!("../bench/probes/two-fields.js"),
        include_str!("../bench/probes/adjacent.js"),
    ] {
        let p = compile_script(&format!("(function(){{{src}\nreturn main()}})()")).unwrap();
        let mut a = Task::start(&p, 1 << 20).unwrap();
        let mut b = Task::start(&p, 1 << 20).unwrap();
        enable(&mut b);
        assert!(
            b.set_jit_disabled(
                "+p31,+p53,+p60,+p65,+p67,+p68,+p75,+p76,+p77,+p78,+p79,+p80"
                    .parse()
                    .unwrap()
            )
        );
        for pass in 0..3 {
            if pass != 0 {
                a.restart().unwrap();
                b.restart().unwrap();
            }
            let (mut x, mut y) = (10_000_000, 10_000_000);
            let expected = a.resume(&mut x);
            assert!(matches!(expected, Progress::Done(_)));
            assert_eq!(expected, b.resume(&mut y));
            assert_eq!(x, y);
            b.freeze_jit();
            let s = b.jit_stats();
            assert!(s.packed_saved <= s.code_bytes);
            if src.contains("Array(") {
                assert!(s.direct_windows > 0);
                assert_eq!(s.converted_windows, 0);
            }
        }
    }
}

#[test]
fn new_phase_defaults_match_selected_policy() {
    let flags = ruvex_vm::jit::Disabled::default();
    for phase in 57..=80 {
        assert_eq!(
            flags.enabled(phase),
            matches!(phase, 57 | 65 | 69..=74 | 80)
        );
        assert!(
            format!("+p{phase}")
                .parse::<ruvex_vm::jit::Disabled>()
                .unwrap()
                .enabled(phase)
        );
        assert!(
            !format!("p{phase}")
                .parse::<ruvex_vm::jit::Disabled>()
                .unwrap()
                .enabled(phase)
        );
    }
}
