#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn callbacks_observe_arguments_receivers_and_live_elements() {
    for s in [
        "let sum=0;let a=[12,14,16];let r=a.forEach(function(v,i,b){if(a===b&&v===a[i])sum+=v});r===undefined&&sum",
        "let a=[1,,3];let n=0;a.forEach(function(x,i,b){if(i===0){b[1]=41;delete b[2];b.push(99)}n+=x});n",
        "let a=[40,,];Array.prototype[1]=2;let n=0;a.forEach(x=>n+=x);n",
        "let a=[1];let x={n:41};a.forEach(function(){this.n+=arguments[0]},x);x.n",
        "let a=[42];let n=0;a.forEach(function(v){'use strict';if(this===1&&arguments.length===3&&arguments[1]===0&&arguments[2]===a)n=v},1);n",
        "let n=0;Array.prototype.forEach.call('42',function(x,i,b){if(b[i]===x)n=n*10+ +x});n",
        "let n=0;let o={get length(){n++;return {valueOf(){n++;return 1}}},get 0(){n++;return 39}};Array.prototype.forEach.call(o,x=>n+=x);n",
        "let a=[41];let n=0;a.forEach(function(x,v,i,b){if(b===a)n+=x+v+i}.bind(null,1));n",
        "let n=0;[1,2].forEach(x=>[6,8].forEach(y=>n+=x*y));n",
        "let a=[41];let n=0;a.forEach(function(x,i,b){x++;n=arguments[0]});n",
        "let n=0;let a=[10,32];let t=[];a.forEach(function(){t.push(()=>arguments[0])});t[0]()+t[1]()",
        "let n=0;Array.prototype.forEach.call({0:1,1:2,length:2.9},function(x,i,b){n+=x*14});n",
    ] {
        check(s)
    }
}

#[test]
fn predicates_and_searches_have_distinct_hole_rules() {
    for s in [
        "Array(2).every(()=>false)&&!Array(2).some(()=>true)&&42",
        "let n=0;[,,].forEach(()=>n++);n===0&&[,,].findIndex(x=>x===undefined)===0&&42",
        "[,42].findLast(v=>v>0)",
        "[41,42].find(x=>x>41)",
        "let a=[{n:42}];a.find((x,i,b)=>{delete b[i];return true}).n",
        "let a=[1,2,3];a.findLastIndex(x=>x===1)===0&&a.findIndex(()=>false)===-1&&42",
        "let n=0;[1,2,3].some(v=>{n+=v;return v===2});n===3&&42",
        "let n=0;![1,2,3].every(v=>{n+=v;return v<2})&&n===3&&42",
        "let a=[1,'x'];a.findIndex(isNaN)===1&&a.some(Number.isFinite)&&42",
        "[null,0,42].find(Boolean)",
        "[42].find(Math.max.bind(null,1))",
        "Array.prototype.findLastIndex.call({length:9007199254740991},()=>true)===9007199254740990&&42",
    ] {
        check(s)
    }
}

#[test]
fn callback_failures_stop_before_the_next_access() {
    for s in [
        "let n=0;let o={get length(){n++;throw 41}};try{Array.prototype.some.call(o,1)}catch(e){n+e}",
        "try{[].forEach(123)}catch(e){e instanceof TypeError&&42}",
        "try{Array.prototype.find.call(null,()=>1)}catch(e){e instanceof TypeError&&42}",
        "let o={length:2,get 0(){return 42},get 1(){throw 0}};Array.prototype.find.call(o,()=>true)",
        "let n=0;let o={length:2,get 0(){throw 42},get 1(){n++}};try{Array.prototype.forEach.call(o,()=>n++)}catch(e){e-n}",
        "let n=0;try{[42,1].forEach(x=>{n+=x;throw x})}catch(e){n===e&&n}",
        "try{[1n].some(isNaN)}catch(e){e instanceof TypeError&&42}",
        "let n=0;try{[1].every(()=>[42].some(v=>{throw v}))}catch(e){n=e};n",
    ] {
        check(s)
    }
}

#[test]
fn large_gaps_respect_prototypes_and_newly_inserted_fields() {
    for s in [
        "let a=[];a[999999]=42;let n=0;a.forEach(x=>n+=x);n",
        "let a=[];a[999999]=20;Array.prototype[1500]=11;let n=0;a.forEach((x,i)=>{n+=x;if(i===1500)a[2500]=11});n",
        "let a=[];a[999999]=42;Array.prototype[90000]=0;a.every((x,i)=>{delete a[999999];return x===0})&&42",
        "let o={length:4294967296,'4294967295':42};let n=0;Array.prototype.forEach.call(o,x=>n+=x);n",
        "let a={length:4294967295,'4294967294':42};Array.prototype.some.call(a,(x,i)=>x===42&&i===4294967294)&&42",
        "let a=[];a.length=1000000;a.findIndex(v=>v===undefined)===0&&42",
        "let s='';let p={get 40000(){s+='a';return 1}};let o=Object.create(p);o.length=50000;o[48000]=2;Array.prototype.forEach.call(o,x=>s+=x);s==='a12'&&42",
    ] {
        check(s)
    }
}

#[test]
fn folds_distinguish_absence_and_explicit_undefined() {
    for src in [
        "let x=0;try{[].reduce(()=>0)}catch(e){if(e instanceof TypeError)x+=40}try{[,,].reduceRight(()=>0)}catch(e){x+=2}x",
        "Array(2).reduce(()=>0,undefined)===undefined&&Array(1).reduceRight(()=>0,42)",
        "let n=0;[,undefined,42].reduce((a,b)=>{n++;return a===undefined?b:0})===42&&n===1&&42",
        "let n=0;let r=[42,,].reduceRight(()=>n++);n===0&&r",
        "let a=[undefined];a.reduce((x,y)=>x===undefined&&y===undefined?42:0,undefined)",
        "let n=0;try{Array.prototype.reduce.call({get length(){n+=40;return 0}},null,0)}catch(e){if(e instanceof TypeError)n+=2}n",
        "let r=0;try{[42].reduce(0)}catch(e){r=42}r",
        "Array.prototype.reduce.call('42',(a,b)=>10*a+ +b,0)",
        "[2,4].reduceRight((a,b)=>a*10+b)",
        "[40,2].reduce((a,b)=>a+b)",
        "[{v:21},{v:21}].reduce((a,b)=>({v:a.v+b.v})).v",
        "Number.isNaN([2,40].reduce(Math.max))&&42",
    ] {
        check(src);
    }
}

#[test]
fn reductions_preserve_calls_and_live_sparse_lookup() {
    for src in [
        "let a=[40,2];a.reduce(function(x,y,i,o){'use strict';if(this===undefined&&arguments.length===4&&o===a&&i===1)return x+y})",
        "let a=[42,2];a.reduceRight(function(x,y,i,o){return arguments[3]===a&&arguments.length===4&&i===0?y:x})",
        "[20,20].reduce(function(z,x,y){return z+x+y}.bind(null,2))",
        "let a=[1,,2];a.reduce((x,y,i,o)=>{if(!i){o[1]=41;delete o[2];o.push(8)}return x+y},0)",
        "let a=[1,,40];a.reduceRight((x,y,i,o)=>{if(i===2){Array.prototype[1]=2;delete o[0]}return x+y},0)",
        "let n=0;let v=Array.prototype.reduceRight.call({length:4,get 3(){n++;return 39},get 1(){n++;return 1}},(x,y)=>x+y);n+v",
        "let a=Array(4294967295);a[0]=40;a[100]=2;a.reduceRight((x,y)=>x+y)",
        "let a=Array(4294967295);Array.prototype[5]=40;a[100]=2;a.reduceRight((x,y)=>x+y)",
        "let a=[1,2],n=0;try{a.reduce((x,y)=>{n+=y;throw 41},0)}catch(e){n+=e}n",
        "let a={length:3,get 1(){throw 42}};let n=0;try{Array.prototype.reduceRight.call(a,()=>0)}catch(e){n=e}n",
        "let a=[40,1,1];a.reduce((x,y)=>[x,y].reduceRight((a,b)=>a+b))",
        "let b=[{n:40},1,1];b.reduce((x,y)=>({n:x.n+y})).n",
        "let f=Array.prototype.reduceRight.bind([40,2]);f((a,b)=>a+b)",
        "let a=Object.create(new String('24'));Object.defineProperty(a,'length',{value:50000});Array.prototype.reduceRight.call(a,(x,y)=>10*x+ +y,0)",
        "let a=Object.create(new Uint8Array(2));Object.defineProperty(a,'length',{value:50000});Array.prototype.reduceRight.call(a,(x,y)=>x+21,0)",
        "let a=Object.create(new String('2'));a[9]=4;Object.defineProperty(a,'length',{value:50000});Array.prototype.reduceRight.call(a,(x,y)=>x*10+ +y,0)",
        "let a={length:4294967296,4294967295:40,0:2};Array.prototype.reduceRight.call(a,(x,y)=>x+y)",
        "let a={length:9007199254740991,9007199254740990:42},n=0;try{Array.prototype.reduceRight.call(a,(x,y)=>{throw y},0)}catch(e){n=e}n",
    ] {
        check(src);
    }
}

#[test]
fn pushes_preserve_every_fuel_cut() {
    check_cuts(&[
        "let a=[];a.push(39,40,41)+a[0]",
        "let a=[];Array.prototype.push.call(a,5,7,10,20);a[0]+a[1]+a[2]+a[3]",
        "let a=[1];let n=0;Object.defineProperty(Object.prototype,2,{set(v){n=v;this[0]=12}});Object.defineProperty(Array.prototype,3,{value:1,writable:false});try{a.push(10,18,7);0}catch(e){a[0]+a[1]+a.length+n}",
        "let a=[];Object.defineProperty(Array.prototype,1,{set(v){Object.preventExtensions(this)}});try{a.push(41,1,2);0}catch(e){a.length+a[0]}",
        "let a=[];let p=Array.prototype.push;Object.setPrototypeOf(a,null);p.call(a,10,12,20);a[0]+a[1]+a[2]",
        "let a=[];a.length=9998;a.push(10,12,20);a[9998]+a[9999]+a[10000]",
        "let a=[];a.push({n:41},'t');a[0].n+a[1].length",
        "let a=[];a.push.apply(a,[39,40,41])+a[0]",
        "let a=[];a.push()+42",
        "let a=[];Object.defineProperty(a,'length',{writable:false});try{a.push();0}catch(e){e instanceof TypeError?42:0}",
        "let a=[];a.push(1);a.push=function(x){return x+this.length};a.push(41)",
        "let a=[];let n=0;let p=new Proxy(a,{set(t,k,v){n++;t[k]=v;return true}});p.push(40);n+a[0]",
        "let a=[];let n=0;Object.defineProperty(a,'push',{get(){n++;return Array.prototype.push}});a.push(41);n+a[0]",
        "let a=[40];let p=Array.prototype.push.bind(a);p(2);a[0]+a[1]",
        "let a=[];a.push(...[1,2,39]);a[0]+a[1]+a[2]",
        "let n=0,a=[];Object.defineProperty(Array.prototype,1,{set(v){n+=v}});a.push(10,12,20);a[0]+n+a[2]",
        "let a=[];Object.defineProperty(Array.prototype,1,{value:0,writable:false});try{a.push(41,2);0}catch(e){a[0]+a.length}",
        "let a=[];a.length=4294967294;try{a.push(40,2);0}catch(e){e instanceof RangeError?a[4294967294]+a[4294967295]:0}",
        "let a=[];Object.preventExtensions(a);try{a.push(1);0}catch(e){a.length===0&&e instanceof TypeError?42:0}",
    ]);
}

#[test]
fn scalar_replies_preserve_every_fuel_cut() {
    check_cuts(&[
        "[39,40].map((x,i)=>x+i+1)[1]",
        "[40,2].reduce((a,b)=>a+b,0)",
        "[42,1,2].sort((a,b)=>a-b)[2]",
        "[42].map((x,i,a,missing)=>missing===undefined?x:0)[0]",
        "let x=40;[2].map(y=>x+y)[0]",
        "let n=0;[20,21].map(x=>{n++;return x+20})[0]+n",
        "let n=0;try{[1,2].map(x=>{n++;if(x===2)throw 40})}catch(e){n+e}",
    ]);
}

fn check_cuts(scripts: &[&str]) {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for &src in scripts {
        let p = compile_script(src).unwrap();
        let mut slow = Task::start(&p, 1 << 18).unwrap();
        for cut in 1..=1024 {
            let expected = slow.resume(&mut 1);
            let mut task = Task::start(&p, 1 << 18).unwrap();
            let mut budget = cut;
            assert_eq!(task.resume(&mut budget), expected, "{src} at {cut}");
            assert_eq!(budget, 0);
            if expected != Progress::Paused {
                assert_eq!(expected, Progress::Done(Value::Number(42.)));
                break;
            }
            assert_eq!(task.position(), slow.position(), "{src} at {cut}");
            task.collect().unwrap();
            assert_eq!(task.resume(&mut 1024), Progress::Done(Value::Number(42.)));
            assert!(cut < 1024);
        }
    }
}

#[test]
fn native_continuations_keep_retry_and_collection_boundaries() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script(
        "let a=[4,2,1,3], total=0;for(let i=0;i<42;i++){total+=a.map(x=>x+1).sort((x,y)=>x-y)[0]-1}total",
    ).unwrap();
    for interval in [None, core::num::NonZeroU32::new(3)] {
        let mut baseline = None;
        for chunk in [1, 7, 65536] {
            let mut task = Task::with_limits(&program, 1 << 18, 65536).unwrap();
            task.set_collection_interval(interval);
            let mut steps = 0;
            loop {
                let mut fuel = chunk;
                let progress = task.resume(&mut fuel);
                steps += chunk - fuel;
                assert!(steps < 50000);
                if progress != Progress::Paused {
                    assert_eq!(progress, Progress::Done(Value::Number(42.)));
                    break;
                }
                assert_eq!(fuel, 0);
            }
            let stats = task.heap_stats();
            assert!(stats.collections > 1);
            let outcome = (
                steps,
                stats.collections,
                stats.allocations,
                stats.peak_bytes,
            );
            assert_eq!(*baseline.get_or_insert(outcome), outcome);
        }
    }
}

#[test]
fn inherited_array_reads_recheck_the_live_descriptor() {
    check_cuts(&[
        "let a=[];a.push(1);Array.prototype.push=function(x){return x+this.length};a.push(41)",
        "let a=[];a.push(1);a.push=42;let n=a.push;delete a.push;a.push(2)===2&&n",
        "let a=[];a.push(1);delete Array.prototype.push;Object.prototype.push=42;a.push",
        "let a=[41];let n=0;a.push;Object.defineProperty(Array.prototype,'push',{get(){n++;return this[0]}});a.push+n",
        "let a=[];a.push;Object.setPrototypeOf(a,{push:42});a.push",
        "let a=[];let p=Array.prototype;p.x=1;let k='x';a[k];delete p.x;p.y=0;p.x=42;a[k]",
        "let a=[];let p=Array.prototype;p[3]=1;let k='3';a[k];p[1]=0;p[3]=42;a[k]",
    ]);
}

#[test]
fn compound_folds_preserve_every_fuel_cut() {
    check_cuts(&[
        "[1,2,3].reduce((s,x)=>s+x*x,28)",
        "[1,2,3].reduceRight((s,x,i)=>s*2+x+i,2)-1",
        "new Int16Array([1,2,3]).reduce((s,x,i)=>s+(x<<i),25)",
        "new Uint8Array([0,2,3,9]).subarray(1,3).reduceRight((s,x,i)=>s*10+x+i,0)",
        "let a=[1,2,3];a.reduce((s,x,i,b)=>s+x*b[i],28)",
        "let a=[1,2,3],m=1;Object.defineProperty(a,1,{get(){m=2;return 2}});a.reduce((s,x)=>s+x*m,31)",
        "let n=0;[1,2,3].reduce((s,x)=>{n++;return s+x*x},25)+n",
        "let a=[1,2,3];a.reduce((s,x,i)=>s+x+i) + 33",
    ]);
}

#[test]
fn numeric_capture_lifetime_ends_at_observable_reads_and_scan_exit() {
    check_cuts(&[
        "(()=>{let k=3;return new Int16Array([1,2,3]).reduceRight((s,x,i)=>s+x*k+i,21)})()",
        "(()=>{let k=1,a=[1,2,3];Object.defineProperty(a,1,{get(){k=4;return 2}});return a.reduce((s,x)=>k*x+s,21)})()",
        "(()=>{let k=1,a=[1,2,3];Object.defineProperty(a,1,{get(){k={valueOf(){return 3}};return 2}});return a.reduceRight((s,x)=>s+x*k,30)})()",
        "(()=>{let k=2,f=(s,x)=>s+x*k,a=[1,2,3];let r=a.reduce(f,0);k=5;return a.reduce(f,r)})()",
        "(()=>{let k=-0;return Object.is([1,2].reduce((s,x)=>k*x+s,-0),-0)?42:0})()",
        "(()=>{let k=1;return [1,2,3].reduce((s,x)=>s+x*k++,28)})()",
    ]);
}

#[test]
fn numeric_folds_preserve_order_and_resume_at_observable_reads() {
    for src in [
        "[1,2,3].reduce((a,b)=>a+b,36)",
        "[1,2,43].reduceRight((a,b)=>b-a,0)",
        "[2,3,7].reduce((a,b)=>a*b,1)",
        "[2,3].reduce((a,b)=>a/b,252)",
        "[100,50].reduce((a,b)=>a%b,142)",
        "Array.prototype[1]=20;[10,,12].reduce((a,b)=>a+b,0)",
        "let n=0;let a=[10,20,11];Object.defineProperty(a,1,{get(){n++;return 20}});a.reduce((x,y)=>x+y,0)+n",
        "[10,20,'2'].reduce((a,b)=>a+b,0)==='302'?42:0",
    ] {
        check(src);
    }
}

#[test]
fn numeric_view_scans_preserve_indices_and_resume_live_reads() {
    for src in [
        "let a=new Int16Array([1,2,3,4]);a.reduce((s,x)=>s+x,32)",
        "let a=new Uint32Array([4,8,16]);a.reduceRight((s,x)=>s-x,70)",
        "let a=new Float64Array([0,42,0]);a.findLast((x,i)=>i===1)",
        "let a=new Float32Array([1,2,3,4]);a.findIndex(x=>x>2)+40",
        "let a=new Uint16Array([1,2,3,4]);a.findLastIndex(x=>x<3)+41",
        "let a=new Int8Array([1,-2,-3]);a.every(x=>x>0)===false&&a.some(x=>x<0)?42:0",
        "let a=new Uint32Array([99,20,22,99]);a.subarray(1,3).reduce((x,y)=>x+y)",
        "let a=new BigInt64Array([9007199254740993n,-9007199254740951n]);Number(a.reduce((x,y)=>x+y,0n))",
        "let a=new Uint8Array([1,2,3]);a.reduce((s,x,i)=>{if(!i)a[1]=38;return s+x},0)",
        "let b=new ArrayBuffer(3,{maxByteLength:5});let a=new Uint8Array(b);a.set([1,2,3]);a.reduce((s,x,i)=>{if(!i)b.resize(1);return s+(x===undefined?20:x)},1)",
        "let a=[1,2,{valueOf(){return 39}}];a.reduceRight((x,y)=>x+y,0)",
        "let a=[1,2,3];Object.defineProperty(a,1,{get(){a[2]=39;return 2}});a.reduce((x,y)=>x+y,0)",
    ] {
        check(src);
    }
}

#[test]
fn numeric_view_scans_match_single_step_fuel() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for source in [
        "let a=new Uint8Array([2,4,6,8,10,12]);a.reduce((x,y)=>x+y,0)",
        "let a=new Uint8Array([2,4,6,8,10,12]);a.reduceRight((x,y)=>x-y,84)",
        "let a=new Int32Array([2,4,6,8,10,12]);a.findLastIndex(x=>x<7)+40",
        "let a=new Int32Array([2,4,6,8,10,12]);a.every(x=>x>0)?42:0",
    ] {
        let program = compile_script(source).unwrap();
        let mut reference = Task::start(&program, 1 << 18).unwrap();
        for cut in 1..=1000 {
            let result = reference.resume(&mut 1);
            let mut fast = Task::start(&program, 1 << 18).unwrap();
            let mut fuel = cut;
            assert_eq!(fast.resume(&mut fuel), result, "{source} at {cut}");
            assert_eq!(fuel, 0);
            if result == Progress::Done(Value::Number(42.)) {
                break;
            }
            assert_eq!(result, Progress::Paused);
            assert_eq!(reference.position(), fast.position(), "{source} at {cut}");
            assert_eq!(fast.resume(&mut 1000), Progress::Done(Value::Number(42.)));
            assert!(cut < 1000);
        }
    }
}

#[test]
fn comparison_scans_honor_short_circuit_coercion_and_captures() {
    for src in [
        "let a=[0,42,0];Object.defineProperty(a,2,{get(){throw 1}});a.find(x=>x>=42)",
        "let a=[0,0,0];let limit=9;Object.defineProperty(a,1,{get(){limit=1;return 0}});a.findIndex((x,i)=>i>=limit)+41",
        "let a=new Float64Array([NaN,-0,42]);a.findIndex(x=>x!==x)===0&&a.findLast(x=>0<x)",
        "let a=[1,1,2,3];a.findIndex((x,i)=>x===i)+41",
        "let a=[0,'42'];a.some(x=>x===42)===false&&a.some(x=>x==42)?42:0",
        "let a=[1,,3];a.every(x=>x!=0)&&a.findIndex(x=>x===undefined)===1?42:0",
        "let a=new Uint16Array([1,2,3]);let t=2;let f=x=>x>t;let i=a.findIndex(f);t=1;i*20+a.find(f)",
        "let a=[1,2];let n=0;a.every(x=>{n++;return x<2});n+40",
        "let a=[41,42];a.find((x,i,base,missing)=>missing===undefined&&i===1)",
    ] {
        check(src);
    }
}

#[test]
fn native_property_writes_preserve_keys_across_callbacks() {
    for source in [
        "let keys='';let a=new Proxy([], {set(t,k,v){keys+=typeof k+':'+k+',';t[k]=v;return true}});a.push(42);keys==='string:0,string:length,'&&a[0]",
        "let log=0;let p={get length(){log++;return 0},set length(n){log+=n+this[0]}};let a=Object.create(p);Array.prototype.push.call(a,40);log",
        "let r=/a/g;let m=r.exec('a');r.lastIndex===1&&m[0]==='a'&&42",
        "let o={};Object.defineProperty(o,'length',{value:0,writable:false});try{Array.prototype.push.call(o,42)}catch(e){e instanceof TypeError&&o[0]}",
    ] {
        check(source);
    }
}
