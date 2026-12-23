#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn shift_observes_effects_and_holes() {
    for s in [
        "[42,1].shift()",
        "let a=[0,,42];a.shift();0 in a?0:a[1]",
        "let a=[,3];Array.prototype[0]=42;a.shift()",
        "let v=0;let a={length:3,set 0(n){v=n;return 99},1:40,2:2};Array.prototype.shift.call(a);v+a[1]",
        "let x=0;let a={get length(){return -1},set length(n){x=42+n}};Array.prototype.shift.call(a);x",
        "let a=[0,42,3];Object.defineProperty(a,1,{writable:false});try{a.shift()}catch(e){}a[0]",
        "let a=Array(4294967295);a[4294967294]=42;a.shift();a[4294967293]",
        "let a=[42,2];Object.defineProperty(a,0,{get(){a[1]++;return 39},set(v){this.n=v}});a.shift()+a.n",
    ] {
        check(s);
    }
}

#[test]
fn unshift_observes_effects_and_holes() {
    for s in [
        "let a=[1,2];a.unshift(42);a[0]",
        "let a=[,42];a.unshift(1,2);2 in a?0:a[3]",
        "let a=[,];Array.prototype[0]=42;a.unshift(1);a[1]",
        "Array.prototype.unshift.call({length:42})",
        "let x=0;try{Array.prototype.unshift.call({length:9007199254740991},1)}catch(e){if(e instanceof TypeError)x=42}x",
        "let a={0:39,length:1};let n=Array.prototype.unshift.call(a,1,2);a[2]+n",
        "let a=Array(4294967294);a[9]=42;a.unshift(0);!(9 in a)&&a[10]",
        "let a=[40];let n=0;Object.defineProperty(a,0,{get(){return 40},set(x){n=x}});a.unshift(2);n+a[1]",
    ] {
        check(s);
    }
}

#[test]
fn fill_observes_effects_and_holes() {
    for s in [
        "let a={length:3};Array.prototype.fill.call(a,42,1,2);0 in a||2 in a?0:a[1]",
        "let a=[,0];a.fill(42)===a?a[0]:0",
        "let a=[1,0];a.fill(41,-1,Infinity);a[1]+a[0]",
        "let a={length:9007199254740991};Array.prototype.fill.call(a,42,-1);a[9007199254740990]",
        "let a=new Uint8Array(2),n=19;Array.prototype.fill.call(a,{valueOf(){n++;return n}});a[0]+a[1]+1",
        "let a=[1,2];Object.defineProperty(a,1,{writable:false});try{a.fill(42)}catch(e){}a[0]",
        "let a=[0,1];let k=0;a.fill(42,{valueOf(){a.length=1;k++;return 1}});k===1?a[1]:0",
        "let n=0;try{Array.prototype.fill.call('x',42)}catch(e){if(e instanceof TypeError)n=42}n",
    ] {
        check(s);
    }
}

#[test]
fn copy_observes_effects_and_holes() {
    for s in [
        "[1,2,42].copyWithin(0,1)[1]",
        "[1,42,3].copyWithin(1,0)[2]",
        "let a=[1,,42];a.copyWithin(0,1);0 in a?0:a[1]",
        "let a=[0,,];Array.prototype[1]=42;a.copyWithin(0,1)[0]",
        "let a={0:42,length:3};Array.prototype.copyWithin.call(a,-1,0,1)[2]",
        "let n=0;[1].copyWithin({valueOf(){n=4;return 3}},{valueOf(){n=n*10+2;return 0}});n",
        "let a=Array(4294967295);a[31]=42;a.copyWithin(1,0);!(31 in a)&&a[32]",
        "let n=0;let o={length:6,get 0(){n=n*10+4;return 0},get 1(){n=n*10+2;return 1}};Array.prototype.copyWithin.call(o,4,0,2);n",
        "let n=0;let o={length:1,get 0(){n+=40;return 2},set 0(v){n+=v}};Array.prototype.copyWithin.call(o,0);n",
    ] {
        check(s);
    }
}

#[test]
fn reverse_observes_effects_and_holes() {
    for s in [
        "let a=[,42];a.reverse();1 in a?0:a[0]",
        "let a=[,0];Array.prototype[0]=42;a.reverse()[1]",
        "let a=[0,1];let n=0;Object.defineProperty(a,0,{get(){a[1]=42;return 2},set(x){n=x}});a.reverse();n",
        "let a=[42,,];a.reverse();0 in a?0:a[1]",
        "let a={length:3,0:42};Array.prototype.reverse.call(a)[2]",
        "let a=[0,42];Object.defineProperty(a,1,{writable:false});try{a.reverse()}catch(e){}a[0]",
        "let a=Array(4294967295);a[31]=42;a.reverse();!(31 in a)&&a[4294967263]",
        "let a=[42,,];Object.defineProperty(a,1,{get(){delete a[0];return 0}});let v=0;try{a.reverse()}catch(e){if(e instanceof TypeError)v=42}v",
        "let v=0;let o={length:2,get 0(){return 2},set 0(x){v=x;return 99},get 1(){return 40},set 1(x){v+=x}};Array.prototype.reverse.call(o);v",
    ] {
        check(s);
    }
}

#[test]
fn fill_stops_before_observable_assignments() {
    for src in [
        "let a=Array(12).fill(1);Object.defineProperty(a,7,{writable:false});try{a.fill(6)}catch(e){}a[6]===6&&a[7]===1&&a[8]===1?42:0",
        "let a=Array(12).fill(1),n=0;Object.defineProperty(a,5,{set(v){n+=v;this[3]=2}});a.fill(7);n===7&&a[3]===2&&a[11]===7?42:0",
        "let a=Array(16),v={x:42};a.fill(v,4,15);a.fill(1,6,14);!(3 in a)&&!(15 in a)&&a[4]===a[14]&&a[13]===1?a[4].x:0",
        "let a=Array(42);a.fill(1);a.reduce((x,y)=>x+y,0)",
        "let a=Array(8);Object.defineProperty(a, 'length', {writable:false});a.fill(7,1,-1);a.reduce((x,y)=>x+y,0)",
        "let a=Array(8);Object.defineProperty(a,5,{value:2,writable:false});try{a.fill(8)}catch(e){}a.reduce((x,y)=>x+y,0)",
        "let a=Array(5),n=0;Object.defineProperty(Array.prototype,3,{set(v){n+=v}});a.fill(14);n+a[2]+a[4]",
        "let a=Array(5);Object.defineProperty(a,2,{set(v){this.length=1}});a.fill(14);a[0]+a[3]+a[4]",
        "let a=[1,2,,3];Object.preventExtensions(a);try{a.fill(20)}catch(e){}a[0]+a[1]+(2 in a?0:2)",
        "let a=Array(7);a.fill({x:6});a.reduce((x,y)=>x+y.x,0)",
    ] {
        check(src);
    }
}

#[test]
fn dense_moves_preserve_overlap_descriptors_and_partial_writes() {
    for src in [
        "let a=[0,1,2,3,4,5,6,7];a.copyWithin(2,0,6);a.join('')==='01012345'&&42",
        "let a=[0,1,2,3,4,5,6,7];a.copyWithin(0,2);a.join('')==='23456767'&&42",
        "let a=[1,2,3,4,5,6,7,8,9];a.reverse();a.join('')==='987654321'&&42",
        "let a=[1,2,3,4,5,6,7,8];Object.defineProperty(a,5,{writable:false});try{a.reverse()}catch(e){}a.join('')==='87645621'&&42",
        "let a=[1,2,3,4,5,6,7,8];Object.defineProperty(a,5,{writable:false});try{a.copyWithin(3,0,5)}catch(e){}a.join('')==='12345645'&&42",
        "let a=[1,2,3,4,5,6,7,8],n=0;Object.defineProperty(a,2,{get(){n++;return 3},set(v){n+=v}});a.reverse();n===7&&a[5]===3&&42",
        "let a=[1,2,3,4,5,6,7,8];Object.defineProperty(a,3,{enumerable:false});a.reverse();!Object.keys(a).includes('3')&&a[3]===5&&42",
        "let a=[1,2,3,4,5,6,7,8];a.copyWithin(0,0);a[2]*a[6]*2",
    ] {
        check(src);
    }
}

#[test]
fn dense_moves_resume_across_partial_pair_budgets() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let p=compile_script("let a=[];for(let i=0;i<64;i++)a[i]={v:i};a.reverse();a.copyWithin(5,0,48);a.copyWithin(0,5,53);a[21].v").unwrap();
    let mut total = None;
    for quantum in [50000, 1, 5, 6, 7, 13, 37, 101] {
        let mut task = Task::start(&p, 1 << 18).unwrap();
        let mut consumed = 0;
        loop {
            let mut left = quantum;
            let result = task.resume(&mut left);
            consumed += quantum - left;
            assert!(consumed < 50000 && left < quantum);
            if result == Progress::Paused {
                task.collect().unwrap();
            } else {
                assert_eq!(result, Progress::Done(Value::Number(42.)));
                break;
            }
        }
        assert_eq!(*total.get_or_insert(consumed), consumed);
    }
}
