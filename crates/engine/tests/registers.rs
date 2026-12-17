use ruvex_bytecode::Op;
use ruvex_engine::{Progress, Task, Value, compile_script};

fn check(source: &str) {
    let p = compile_script(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    for slice in [1, 4096] {
        let mut t = Task::start(&p, 1 << 16).unwrap();
        for _ in 0..4096 {
            assert_eq!(t.resume(&mut 0), Progress::Paused);
            match t.resume(&mut { slice }) {
                Progress::Paused => {
                    t.collect().unwrap();
                }
                Progress::Done(Value::Number(42.0)) => break,
                other => panic!("{source}: {other:?}"),
            }
        }
        assert_eq!(
            t.resume(&mut 0),
            Progress::Done(Value::Number(42.)),
            "{source}"
        );
    }
}

#[test]
fn formal_slots_and_escaping_cells() {
    for source in [
        "function f(a,b){return a+b}f(10,32)",
        "function f(a,a){return a}f(1,42)",
        "function f(a,a){return a===undefined?42:0}f(1)",
        "function f(a,a){return ()=>a}f(11,42)()",
        "function f(a,a){arguments[0]=0;arguments[1]+=1;return a}f(3,41)",
        "function f(a,a){a=2;return arguments[0]+a}f(40)",
        "function f(a,b=(a+=2)){return ()=>a+b}f(19)()",
        "function f(a,b=a+2){return a+b}f(20)",
        "function f(a,...r){return r[1]+a}f(41,0,1)",
        "function f(x){var x;{let x=1;x++}return x}f(42)",
        "function f(x){function x(){return 42}return x()}f(0)",
        "function f(x){'use strict';x++;return arguments[0]+x+1}f(20)",
        "function f(a){var x=()=>a; a={v:42}; return x}f({})().v",
        "function f(n,x){'use strict';return n?f(n-1,{v:x.v+1}):x.v}f(12,{v:30})",
    ] {
        check(source)
    }
}

#[test]
fn computations_keep_old_operands_and_completion_order() {
    for source in [
        "let a=2;a+(a=40)",
        "let a=21;a+a++",
        "let a=21;let b={v:1};b.v+(b={v:41}).v",
        "let a={v:42};a[(a={v:0},'v')]",
        "let x=41; x+(x++,1)",
        "function f(a,b){return a*(b-1)+b} f(40,2)",
        "function f(a){try{return a}finally{a=0}} f(42)",
        "function f(x){let o={get k(){x=0;return 2}};return x+o.k}f(40)",
        "function f(x){if(x)42} f(true)===undefined?42:0",
        "let z=0;false&&z++;true||z++;z+42",
        "var n=0;while(n<42){n++;if(n%2===0)continue}n",
        "var x=0;switch(1){case 0:x=8;break;case 1:x=40;default:x+=2}x",
        "42;if(false) 1;else 42",
        "let n=0;try{if(true){throw 41}}catch(e){n=e}finally{n++}n",
    ] {
        check(source)
    }
}

#[test]
fn binary_formals_do_not_need_a_copy_or_initialization() {
    let p = compile_script("function f(a,b){return a+b}f(40,2)").unwrap();
    let entry = p.functions()[1];
    assert_eq!(entry.slots, 5);
    let ins = p.at(entry.start as usize).unwrap();
    assert_eq!((ins.op, ins.a, ins.b, ins.c), (Op::Plus, 4, 2, 3));
    assert_eq!(p.at(entry.start as usize + 1).unwrap().op, Op::Return);
}

#[test]
fn discard_only_the_unused_numeric_result() {
    for source in [
        "function f(x){x++;return x}f('41')",
        "function f(x){--x;return x===42n?42:0}f(43n)",
        "function f(x){return x++ + x+1}f('20')",
        "function f(x){return ++x+x}f('20')",
        "function f(x){return (x++ === 41n && x===42n)?42:0}f(41n)",
        "function f(x){let y=x++;return 1/y===-Infinity?42:0}f(-0)",
        "function f(x){let n=()=>x; x++;return n()}f(41)",
        "function f(x){++x;return arguments[0]}f(41)",
        "let x=41;try{const x=0; x++}catch(e){x++}x",
        "let sum=0;for(let i='0';i<6;i++){sum+=7}sum",
        "let a=0;var y=1;while(true){a+=7;if(++y>6)break}a",
        "let y=0;while(false){y++}y+42",
        "let a=1;switch(0){case 0:a+=41;break;default:a=4}a",
        "let a=3;if(true){a=42}else{a=0}a",
        "function f(a){if(false)return a;return true?a:0}f(42)",
    ] {
        check(source)
    }
}

#[test]
fn write_facts_include_every_operand_and_list_predecessor() {
    for src in [
        "let x=20;x+=(x=22);x",
        "let x=21;x+=x++;x",
        "function g(a,b){return a}let x=20;x+=g(x=22,0);x",
        "let x=20;x+[(x=22),0][0]",
        "let x=20;x+({a:x=22,b:3}).a",
        "let x=20;x+({[x=22]:x})[22]",
        "let x=20;x+({...[x=22]})[0]",
        "let x=20;x+([...[x=22]])[0]",
        "let x=20;x+((x=22)?x:0)",
        "let x=20;x+((x=22)&&x)",
        "function f(){let x=20;let y=()=>{x=3;return 22};x+=y();return x}f()",
        "function f(x){x+=arguments[0]=22;return x}f(20)",
        "function f(x){let y=()=>22;return x+y()}f(20)",
        "let x=20;let f=function(a){return a};x+(f(x=22))",
        "let x=20;x+((x=0,()=>22)())",
        "let x=20;x+=({get y(){x=0;return 22}}).y;x",
        "let x=40n;x+=2n;x===42n?42:0",
    ] {
        check(src)
    }
}
