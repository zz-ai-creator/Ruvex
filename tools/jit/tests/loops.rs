#![cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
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
