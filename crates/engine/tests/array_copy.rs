#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn array_continuations_trace_temporaries_through_nested_callbacks() {
    for src in [
        "let a=[1,2];let x=0;Object.defineProperty(a,1,{get(){return {v:40}},set(o){x=o.v}});a[0]={v:2};a.reverse();a[0].v+x",
        "let a=[1,2];let b=a.filter(x=>[x].map(y=>y+40)[0]===42);b[0]+40",
        "let a=[[[{v:40}]],[[{v:2}]]];let b=a.flat(2);b[0].v+b[1].v",
        "let a=[40,2];a.constructor={get [Symbol.species](){return class extends Array{}}};let b=a.slice();b[0]+b[1]",
        "let a=[1,2,3];let b=a.splice(1,1,{v:40});a[1].v+b[0]",
    ] {
        check(src);
    }
}

#[test]
fn snapshot_and_publication_stop_at_observable_elements() {
    for src in [
        "let a=[7,6,5,4,3,2,1];let n=0;Object.defineProperty(a,3,{get(){n++;a[6]=0;return 4},set(x){n+=x}});a.sort((x,y)=>x-y);a[0]===0&&n===5&&42",
        "let a=[7,6,5,4,3,2,1];Object.defineProperty(a,3,{writable:false});try{a.sort((x,y)=>x-y)}catch(e){e instanceof TypeError&&a.join()==='1,2,3,4,3,2,1'&&42}",
        "let a=[7,6,5,4,3,2,1];let n=0;try{a.sort((x,y)=>{if(!n++)Object.freeze(a);return x-y})}catch(e){e instanceof TypeError&&a.join()==='7,6,5,4,3,2,1'&&42}",
        "let a=[9,8,7,6,5,4,3,2,1];let n=0;Object.defineProperty(a,2,{get(){return 7},set(x){n=x;Object.defineProperty(a,5,{writable:false})}});try{a.sort((x,y)=>x-y)}catch(e){e instanceof TypeError&&n===3&&a.join()==='1,2,7,4,5,4,3,2,1'&&42}",
        "let a=[5,4,3,2,1];let n=0;a.sort((x,y)=>{if(!n++)Object.defineProperty(a,2,{set(v){n=40+v}});return x-y});a[0]===1&&a[2]===undefined&&n===43&&42",
    ] {
        check(src);
    }
}

#[test]
fn tagged_merge_observes_the_same_conversion_log_as_an_opaque_comparator() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script(
        r#"
        function run(opaque) {
            let log = '', calls = 0;
            function box(n) {
                return { valueOf() { log += n + ','; return n; } };
            }
            let a = [];
            for (let i=0; i<71; i++) {
                let n=(i*31)%71;
                a[i] = i%9===0 ? box(n) : n;
            }
            a.sort(opaque ? (x,y)=>{ calls++; return x-y } : (x,y)=>x-y);
            if (opaque && !calls) throw 0;
            for (let i=0; i<71; i++) if (+a[i] !== i) throw 1;
            return log;
        }
        run(true) === run(false) && 42
    "#,
    )
    .unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 1_000_000),
        Progress::Done(Value::Number(42.))
    );
}

#[test]
fn merge_boundaries_preserve_stable_buckets_and_holes() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for n in [31, 32, 63, 65, 127, 255, 4095, 4096, 4097] {
        let source = format!(
            r#"
            let a = new Array({n}), count = 0;
            for (let i = 0; i < a.length; i++) {{
                if (i % 11 !== 0) {{ a[i] = i; count++; }}
            }}
            a.sort((x, y) => x % 7 - y % 7);
            let at = 0;
            for (let k = 0; k < 7; k++) {{
                for (let i = k; i < a.length; i += 7) {{
                    if (i % 11 !== 0 && a[at++] !== i) throw 1;
                }}
            }}
            for (let i = count; i < a.length; i++) if (i in a) throw 2;
            at === count && 42
        "#
        );
        let program = compile_script(&source).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        let mut fuel = 4_000_000;
        assert_eq!(
            task.resume(&mut fuel),
            Progress::Done(Value::Number(42.)),
            "length {n}"
        );
    }
}

#[test]
fn numeric_merges_match_single_step_fuel_across_runs() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for src in [
        "let a=[];for(let i=36;i>=0;i--)a.push(i===13?'13':i);a.sort((x,y)=>x-y);for(let i=0;i<37;i++)if(+a[i]!==i)throw 0;typeof a[13]==='string'&&42",
        "let a=new Array(36).fill(1);let v={valueOf(){return 2}};a[15]=v;a[31]=undefined;a.sort((x,y)=>x-y);a[34]===v&&a[35]===undefined&&42",
        "let a=new Array(35).fill(2);a[10]='2';a[19]=-0;a[20]=0;a.sort((x,y)=>x-y);Object.is(a[0],-0)&&Object.is(a[1],0)&&a[12]==='2'&&42",
        "let a=new Array(32).fill(1);a[17]={valueOf(){throw 42}};try{a.sort((x,y)=>x-y)}catch(e){e}",
        "let a=[];for(let i=0;i<37;i++)a.push((i*17)%37);a.sort((x,y)=>x-y);for(let i=0;i<37;i++)if(a[i]!==i)throw 0;42",
        "let a=[];for(let i=0;i<64;i++)a.push(i);a.sort((x,y)=>y-x);for(let i=0;i<64;i++)if(a[i]!==63-i)throw 0;42",
        "let a=new Array(35).fill(0);a[18]=-0;a.sort((x,y)=>x/y);Object.is(a[18],-0)&&42",
        "let a=new Array(39).fill(42);let k=2;a[4]=1;a.sort((x,y)=>(x-y)*k);a[0]===1&&a[1]",
    ] {
        let program = compile_script(src).unwrap();
        let mut expected = None;
        for slice in [1, 2, 3, 4, 5, 7, 11, 16, 23, 64, 255, 100_000] {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let mut spent = 0;
            loop {
                let mut fuel = slice;
                let result = task.resume(&mut fuel);
                spent += slice - fuel;
                assert!(spent <= 100_000);
                if result != Progress::Paused {
                    assert_eq!(
                        result,
                        Progress::Done(Value::Number(42.)),
                        "{src} at {slice}"
                    );
                    break;
                }
                assert_eq!(fuel, 0);
                if slice == 11 {
                    task.collect().unwrap();
                }
            }
            assert_eq!(spent, *expected.get_or_insert(spent), "{src} at {slice}");
        }
    }
}

#[test]
fn sort_snapshot_preserves_numbers_and_observable_sparse_reads() {
    for src in [
        "let a=new Array(33).fill(2);a[32]=42;a.sort((x,y)=>{a.length=0;return x-y});a.length===33&&a[32]",
        "let a=new Array(33).fill(2);a[0]=42;try{a.sort(()=>{throw 1})}catch(e){a[0]}",
        "let a=new Array(33).fill(2);a[32]=42;a.sort();a[32]",
        "let a=new Array(32).fill(2);a[31]=42;a[30]=undefined;delete a[29];a.sort((x,y)=>x-y);a[29]===42&&a[30]===undefined&&!Object.hasOwn(a,31)&&42",
        "let a=new Array(32).fill(3);a[0]=-0;a[1]=0;a[31]=42;a.sort((x,y)=>x-y);Object.is(a[0],-0)&&Object.is(a[1],0)&&a[31]",
        "let a=new Array(32);a[8]=42;a[3]=2;let proto=Object.create(Array.prototype);proto[5]=1;Object.setPrototypeOf(a,proto);a.sort((x,y)=>x-y);a[0]===1&&a[1]===2&&!Object.hasOwn(a,8)&&a[2]",
        "let a=new Array(32).fill(2);let o={valueOf(){return 42}};a[31]=o;a.sort((x,y)=>x-y);a[31]===o&&42",
        "let a=new Array(32).fill(1);let n=0;Object.defineProperty(a,31,{get(){n++;return '42'},set(v){n+=+v},configurable:true});a.sort((x,y)=>x-y);n-1",
    ] {
        check(src);
    }
}

#[test]
fn slice_preserves_sparse_lookup_and_species() {
    for src in [
        "let a=[,42,1].slice(0,-1);a.length===2&&!(0 in a)?a[1]:0",
        "function R(n){this.n=n}let a=[1,40,2];a.constructor={[Symbol.species]:R};let b=a.slice(1);b.n+b[0]",
        "let p=Object.create(Array.prototype);p[1]=42;let a=[,,];Object.setPrototypeOf(a,p);a.slice(1)[0]",
        "let a=[,41];Object.defineProperty(a,0,{get(){a[1]++;return 0}});a.slice()[1]",
        "Array.prototype.slice.call('42').reduce((x,v)=>x*10+Number(v),0)",
        "[1,42,3].slice(-2.9,-1)[0]",
        "class A extends Array{}let b=new A(42,0).slice(0,1);b instanceof A?b[0]:0",
        "let n=0;function C(){return {set length(v){n=v}}}let a=[41];a.constructor={[Symbol.species]:C};a.slice()[0]+n",
    ] {
        check(src);
    }
}

#[test]
fn splice_mutates_in_order_and_preserves_partial_effects() {
    for src in [
        "let a=[0,20,1,22];let b=a.splice(1,2);a[1]+b[0]",
        "let a=[42];a.splice(0,0,3,2,1);a[3]",
        "let a=[,42,1];let b=a.splice(0,2);!(0 in b)&&a.length===1?b[1]:0",
        "let o={0:2,1:40,length:2};let r=Array.prototype.splice.call(o,0,1);r[0]+o[0]",
        "let a=[1,42,0];a.splice(1)[0]",
        "let a=[42];let b=a.splice(0,undefined);a[0]+b.length",
        "function C(n){this.n=n}let a=[40,0];a.constructor={[Symbol.species]:C};let b=a.splice(0,2);b.n+b[0]",
        "let a=[1,42,3];Object.defineProperty(a,1,{writable:false});try{a.splice(0,1)}catch(e){}a[0]",
    ] {
        check(src);
    }
}

#[test]
fn concat_observes_spreadability_on_each_input() {
    for src in [
        "[1].concat(42)[1]",
        "[1].concat([0],[2,42])[3]",
        "let a=[,].concat([42]);0 in a?0:a[1]",
        "let o={0:42,length:1,[Symbol.isConcatSpreadable]:true};[].concat(o)[0]",
        "let a=[42];a[Symbol.isConcatSpreadable]=false;[].concat(a)[0][0]",
        "function C(n){this.x=n}let a=[41];a.constructor={[Symbol.species]:C};let b=a.concat();b[0]+b.length+b.x",
        "let a=[0,20];Object.defineProperty(a,0,{get(){a[1]=42;return 0}});[].concat(a)[1]",
        "let p=Object.create(Array.prototype);p[0]=42;let a=[,];Object.setPrototypeOf(a,p);[].concat(a)[0]",
    ] {
        check(src);
    }
}

#[test]
fn decimal_property_reads_cross_the_array_index_boundary() {
    for source in [
        "let a={4294967294:10,4294967295:12,4294967296:20,length:4294967297};let b=Array.prototype.slice.call(a,-3);b[0]+b[1]+b[2]",
        "let n=0;let p={get 4294967295(){n++;return 41}};let a=Object.create(p);a.length=4294967296;Array.prototype.slice.call(a,-1)[0]+n",
        "let a={length:4294967296};let k='';let p=new Proxy(a,{get(t,i){if(i==='length')return t.length;k=i;return 42},has(){return true}});let x=Array.prototype.slice.call(p,-1)[0];k==='4294967295'?x:0",
    ] {
        check(source);
    }
}

#[test]
fn observable_bounds_precede_constructor() {
    for src in [
        "let n=0;let a=[42];Object.defineProperty(a,'constructor',{get(){n=n*10+3}});let b=a.slice({valueOf(){n=n*10+1;return 0}},{valueOf(){n=n*10+2;return 1}});n===123?b[0]:0",
        "let a=[42];a.slice({valueOf(){a[1]=10;return 0}}).length+41",
        "let o={get length(){return {valueOf(){return 2}}},get 1(){return 42},get constructor(){throw 1}};Array.prototype.slice.call(o,-1)[0]",
        "let a=[42];let n=0;a.constructor={get [Symbol.species](){n++;return null}};a.slice()[0]+n-1",
        "let x=0;let a=[42];a.constructor=1;try{a.slice(1,1)}catch(e){if(e instanceof TypeError)x=42}x",
        "let a=[42];a.slice(-Infinity,Infinity)[0]",
        "let o={length:9007199254740991,9007199254740990:42};Array.prototype.slice.call(o,-1)[0]",
        "let a=[42];function C(){return a}a.constructor={[Symbol.species]:C};a.slice(0,1)===a?a[0]:0",
        "let o={length:4294967296};let x=0;try{Array.prototype.slice.call(o)}catch(e){if(e instanceof RangeError)x=42}x",
        "let a=[{valueOf(){return 42}}];a.constructor={[Symbol.species]:Uint8Array};let n=0;try{a.slice()}catch(e){if(e instanceof TypeError)n=42}n",
    ] {
        check(src);
    }
}

#[test]
fn splice_setters_do_not_fill_getters_and_exceptions_commit_prefix() {
    for src in [
        "let v=0;let a={length:3,set 0(x){v=x;return 90},1:40,2:2};Array.prototype.splice.call(a,0,1);a[1]+v",
        "let a=[1,2,3];function C(){return {set length(v){a[1]=40;return 99}}}a.constructor={[Symbol.species]:C};a.splice(0,1);a[0]+a[1]-1",
        "let a=[1,42,3];Object.defineProperty(a,2,{configurable:false});let v=0;try{a.splice(0,1)}catch(e){if(e instanceof TypeError)v=a[0]}v",
        "let v=0;let a=[1,2,3];Object.defineProperty(a,1,{set(x){throw x+39},get(){return 1}});try{a.splice(0,1)}catch(e){v=e}v",
        "let n=0;let a={1:41,get length(){n++;return 2},set length(x){n+=x}};Array.prototype.splice.call(a,0,1);n+a[0]-1",
        "let a=[0,,42];a.splice(0,1);!(0 in a)?a[1]:0",
        "let a=[1,,42];a.splice(0,0,1,2);!(3 in a)?a[4]:0",
        "let a=[1,2,3];let x=a.splice(-1,Infinity,41);x[0]+a[2]-2",
        "let a=[42];let b=a.splice();a[0]+b.length",
        "let a={length:9007199254740991};let x=0;try{Array.prototype.splice.call(a,0,0,1)}catch(e){if(e instanceof TypeError)x=42}x",
        "let o={length:4294967298,4294967297:42};Array.prototype.splice.call(o,-2,1);o[4294967296]",
        "let a=new Uint8Array(1);let n=0;try{Array.prototype.splice.call(a,0,1,{valueOf(){return 42}})}catch(e){if(e instanceof TypeError)n=a[0]}n",
    ] {
        check(src);
    }
}

#[test]
fn concat_distinguishes_getters_holes_and_bounds() {
    for src in [
        "let a=[42];let b=[3];Object.defineProperty(a,Symbol.isConcatSpreadable,{get(){b[Symbol.isConcatSpreadable]=false;return true}});let r=a.concat(b);r[1]===b?r[0]:0",
        "let a=[42];a[Symbol.isConcatSpreadable]=undefined;[].concat(a)[0]",
        "let o={length:{valueOf(){return 1}},0:42,get [Symbol.isConcatSpreadable](){return 1}};[].concat(o)[0]",
        "let o={get length(){throw 1},v:42};Array.prototype.concat.call(o)[0].v",
        "let a=[41];function C(n){return {set length(v){this.n=v}}}a.constructor={[Symbol.species]:C};let b=a.concat();b.n+b[0]",
        "let a=[];let x=0;try{[0].concat({length:9007199254740991,[Symbol.isConcatSpreadable]:true})}catch(e){if(e instanceof TypeError)x=42}x",
        "let a=[42];a[Symbol.isConcatSpreadable]=null;[].concat(a)[0][0]",
        "let a=[42];a.constructor={[Symbol.species]:null};a.concat(1)[0]",
        "let o=Array.prototype.concat.call('42');Number(o[0].valueOf())",
        "let o={length:2,1:42,[Symbol.isConcatSpreadable]:true};let a=[3].concat(o);1 in a?0:a[2]",
    ] {
        check(src);
    }
}

#[test]
fn skip_only_unobservable_sparse_ranges() {
    for src in [
        "let a=Array(4294967295);a[4294967294]=42;a.slice()[4294967294]",
        "let a=Array(4294967295);a[4294967294]=42;[].concat(a)[4294967294]",
        "let a=Array(4294967295);a[4294967294]=42;a.splice(0,1);a[4294967293]",
        "let a=Array(4294967294);a[31]=2;a[99]=40;a.splice(0,0,23);!(31 in a)&&!(99 in a)?a[32]+a[100]:0",
        "let a=Array(4294967295);a[100]=42;a[33]=1;let b=a.splice(0,4294967295);a.length===0?b[100]:0",
        "let a=Array(4294967295);a[37]=42;Array.prototype[100]=2;a.splice(0,2);!(37 in a)&&a[98]===2?a[35]:0",
    ] {
        check(src);
    }
}

#[test]
fn change_by_copy_uses_live_reads_and_dense_results() {
    for src in [
        "let a=[,1,2];a.constructor=null;let b=a.with(-1,42);a[2]===2&&0 in b&&b[2]",
        "let a=[1,2];Object.defineProperty(a,0,{get(){throw 0}});a.with(-0.5,42)[0]",
        "let a=[40,1];Object.defineProperty(a,1,{get(){a[0]+=2;return 0}});a.toReversed()[1]",
        "let a=[1,,3];let b=a.toSpliced(0,1,40,2);b.length===4&&2 in b&&b[0]+b[1]",
        "let a=[42,0];Object.defineProperty(a,1,{get(){throw 0}});a.toSpliced(1)[0]",
        "Array.prototype.toSpliced.call('42').join('')==='42'&&42",
        "try{[].with(0,1)}catch(e){e instanceof RangeError&&42}",
        "try{Array.prototype.toReversed.call({length:2**32})}catch(e){e instanceof RangeError&&42}",
        "try{Array.prototype.toSpliced.call({length:2**53},0,0,0)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(src)
    }
}

#[test]
fn stable_sort_preserves_holes_and_observable_conversions() {
    for src in [
        "let a=[{x:42},{x:1},{x:2}];a.sort((x,y)=>{a.length=0;return x.x-y.x});a[2].x",
        "let a=[9,2,4,7,6,5,1,8,3];let b=a.toSorted((x,y)=>x-y);b.join('')==='123456789'&&a[0]===9&&42",
        "let a=[30,20,31,21,32,22,33];a.sort((x,y)=>(x>=30)-(y>=30));a.join()==='20,21,22,30,31,32,33'&&42",
        "let a=[3,2,1];a.sort((x,y)=>[x-y,0].sort((a,b)=>b-a)[0]||x-y);a.join()==='1,2,3'&&42",
        "let a=[42,1];let b=a.toSorted((x,y)=>x-y);a[0]===42&&b[1]",
        "let a=[42,1,3,2,4];a.sort((x,y)=>x-y);a.join()==='1,2,3,4,42'&&42",
        "let a=[42,1];a.sort(()=>NaN);a[0]",
        "let a=[undefined,42];a.sort(()=>{throw 1});a[0]",
        "let n=0;Array.prototype.sort.call({length:1,get 0(){n+=40;return 2},set 0(v){n+=v}});n",
        "let b=new ArrayBuffer(4,{maxByteLength:8});let a=new Uint8Array(b);a.set([42,3,1,2]);Array.prototype.sort.call(a,(x,y)=>{b.resize(8);return x-y});a[3]",
        "let b=new ArrayBuffer(4,{maxByteLength:8});let a=new Uint8Array(b);a.set([50,42,44,43]);Array.prototype.sort.call(a,(x,y)=>{b.resize(2);return x-y});a[0]",
        "let a=[2,10,42];a.sort()===a&&a.join()==='10,2,42'&&42",
        "let a=[,undefined,42,,];a.sort();a[0]===42&&1 in a&&!(2 in a)&&42",
        "let a=[,,42];let b=a.toSorted();2 in b&&!(0 in a)&&b[0]",
        "let a=[42,41,20,21];a.toSorted((x,y)=>({valueOf(){return (x>>4)-(y>>4)}}))[2]",
        "let a=[{toString(){return 'a'},x:42},{toString(){return 'a'},x:0}];a.sort()[0].x",
        "let a=[42,2,3];try{a.sort(()=>{throw 1})}catch(e){a[0]}",
        "let a=[42,1];a.sort((x,y)=>{a[0]=0;return NaN});a[0]",
        "let a=[undefined,42];a.sort(()=>{throw 1})[0]",
        "let n=0;let a={length:2,get 0(){return 42},set 0(v){n=v},1:99};Array.prototype.sort.call(a);n",
        "try{[Symbol(),1].sort()}catch(e){e instanceof TypeError&&42}",
        "try{Array.prototype.toSorted.call({length:2**32})}catch(e){e instanceof RangeError&&42}",
    ] {
        check(src)
    }
}

#[test]
fn flattening_resumes_nested_reads_mapping_and_species_definitions() {
    for src in [
        "[,,[,,[42]],,].flat(Infinity)[0]",
        "let a=[,[42]].flat(-Infinity);a.length===1&&a[0][0]",
        "let a=[42];a[1]=a;a.flat(1).length===3&&a[0]",
        "let a=[1,,3];let n=0;let r=a.flatMap(function(x,i,b){n++;return [[x],,this.k+i]}, {k:40});n===2&&r.length===4&&r[3]",
        "let a=[1,0];let b=[2];Object.defineProperty(b,0,{get(){a[1]=41;return 1}});let r=a.flatMap((x,i)=>i?x:b);r[0]+r[1]",
        "let a=[,];Object.setPrototypeOf(a,{0:42});[a].flat()[0]",
        "let a=[42];a.constructor={[Symbol.species]:function(n){this.k=n}};let b=a.flat();b.k===0&&b.length===undefined&&b[0]",
        "let a=new Proxy([42],{});[a].flat()[0]",
        "let r=Proxy.revocable([],{});r.revoke();try{[r.proxy].flat()}catch(e){e instanceof TypeError&&42}",
        "let a=[42];let n=0;a.constructor={[Symbol.species]:function(){return new Proxy({},{defineProperty(o,k,d){n++;o[k]=d.value;return true}})}};let b=a.flat();n===1&&b[0]",
        "let a=[42];for(let i=0;i<24;i++)a=[a];a.flat(Infinity)[0]",
    ] {
        check(src)
    }
}

#[test]
fn flattening_uses_heap_frames_and_respects_fuel() {
    use ruvex_engine::{Progress, Task, Value, compile_script};

    let deep =
        compile_script("let a=[42];for(let i=0;i<2048;i++)a=[a];a.flat(Infinity)[0]").unwrap();
    let mut task = Task::start(&deep, 1 << 22).unwrap();
    assert_eq!(
        task.resume(&mut 500_000),
        Progress::Done(Value::Number(42.))
    );

    let cycle = compile_script("let a=[];a[0]=a;a.flat(Infinity)").unwrap();
    let mut task = Task::start(&cycle, 1 << 18).unwrap();
    for _ in 0..8 {
        let mut fuel = 128;
        assert_eq!(task.resume(&mut fuel), Progress::Paused);
        assert_eq!(fuel, 0);
        task.collect().unwrap();
    }
}

#[test]
fn array_layout_transitions_preserve_accessors_prototypes_and_key_order() {
    for src in [
        "let a=[40,2,3];delete a[1];let p=Object.create(Array.prototype);p[1]=2;Object.setPrototypeOf(a,p);a.tag=true;a[0]+a[1]",
        "let a=[1,2,3];Object.defineProperty(a,1,{get(){return 42},configurable:false});a[1000]=4;try{a.length=0}catch(e){}a.length===2&&a[1]",
        "let a=[0,42];let k=Symbol();a[k]=4;a['01']=1;Reflect.ownKeys(a)[4]===k&&a[1]",
        "let a=[42];a[999]=2;delete a[999];Object.freeze(a);a[1000]=9;a.length===1000&&a[0]",
    ] {
        check(src);
    }
}

#[test]
fn final_length_assignment_observes_write_barriers() {
    for src in [
        "let a=[];Object.defineProperty(a,'length',{writable:false});try{a.push();0}catch(e){e instanceof TypeError?42:0}",
        "let n=0;let a=new Proxy([],{set(t,k,v){if(k==='length')n++;t[k]=v;return true}});a.push(41);a[0]+n",
        "let n=0;let o={get length(){return 42},set length(v){n=v}};Array.prototype.push.call(o);n",
        "let a=[];Object.defineProperty(Array.prototype,0,{set(v){}});a.push(42);a.length===1&&!(Object.hasOwn(a,0))?42:0",
    ] {
        check(src);
    }
}

#[test]
fn singleton_sort_observes_lookup_writeback_and_deletion() {
    for source in [
        "let log='';let a=new Proxy({0:42,length:1},{has(){log+='h';return true},get(t,k){log+=k==='length'?'l':'g';return t[k]},set(){log+='s';return true}});Array.prototype.sort.call(a,()=>{throw 1});if(log!=='lhgs')throw 1;42",
        "try{Object.freeze([42]).sort();throw 1}catch(e){if(!(e instanceof TypeError))throw e}42",
        "let a=Object.create({0:42,length:1});Array.prototype.sort.call(a);if(!Object.hasOwn(a,'0'))throw 1;42",
        "let log='';Array.prototype.sort.call(new Proxy({length:1},{has(){log+='h';return false},deleteProperty(){log+='d';return true}}));if(log!=='hd')throw 1;42",
    ] {
        check(source);
    }
}

#[test]
fn sort_stops_on_first_failed_proxy_deletion() {
    for source in [
        "let n=0;let p=new Proxy({length:2},{has(){return false},deleteProperty(){n++;return false}});try{Array.prototype.sort.call(p)}catch(e){if(e instanceof TypeError)n+=41};n",
        "let n=0;let p=new Proxy({length:2},{has(){return false},deleteProperty(){n++;throw 41}});try{Array.prototype.sort.call(p)}catch(e){n+=e};n",
    ] {
        check(source);
    }
}

#[test]
fn constructors_can_return_the_global_object() {
    for source in [
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.map(x=>x+1);r===globalThis&&r[0]===42&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.filter(x=>true);r===globalThis&&r[0]===41&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.slice();r===globalThis&&r[0]===41&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.concat();r===globalThis&&r[0]===41&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.splice(0,1);r===globalThis&&r[0]===41&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.flat();r===globalThis&&r[0]===41&&42",
        "let a=[41];a.constructor={[Symbol.species]:function(){return globalThis}};let r=a.flatMap(x=>[x]);r===globalThis&&r[0]===41&&42",
        "function C(){return globalThis}let r=Array.of.call(C,42);r===globalThis&&r.length===1&&r[0]",
        "function C(){return globalThis}let r=Array.from.call(C,{length:1,0:42});r===globalThis&&r.length===1&&r[0]",
        "function C(){return globalThis}let r=Array.from.call(C,[42]);r===globalThis&&r.length===1&&r[0]",
        "function C(){return globalThis}let n=0;Object.defineProperty(globalThis,'length',{set(v){n=v+41}});Array.from.call(C,[0]);n",
        "function C(){return globalThis}let n=0;Object.defineProperty(globalThis,'length',{value:1});try{Array.of.call(C,42)}catch(e){if(e instanceof TypeError)n=globalThis[0]};n",
        "function C(){return globalThis}let n=0;Object.defineProperty(globalThis,0,{value:4});let i={[Symbol.iterator](){return this},next(){return {value:1}},return(){n++;return {}}};try{Array.from.call(C,i)}catch(e){if(e instanceof TypeError)n+=41};n",
        "function C(){return globalThis}Object.defineProperty(globalThis,0,{configurable:true,set(){throw 0}});Array.of.call(C,42);Object.getOwnPropertyDescriptor(globalThis,'0').value",
        "function C(){return globalThis}let n=0;Object.preventExtensions(globalThis);try{Array.of.call(C,42)}catch(e){if(e instanceof TypeError)n=42};n",
    ] {
        check(source);
    }
}
