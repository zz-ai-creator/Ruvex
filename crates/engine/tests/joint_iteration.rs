#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn values_order() {
    check("Object.values({z:2,2:4,0:3}).join('')==='342'?42:0");
}

#[test]
fn values_string() {
    check("Object.values('xy').join('')==='xy'?42:0");
}

#[test]
fn values_wrapper() {
    check("Object.values(Object('ab'))[1]==='b'?42:0");
}

#[test]
fn values_bigint() {
    check("Object.values(1n).length===0?42:0");
}

#[test]
fn values_null() {
    check("try{Object.values(null);0}catch(e){e instanceof TypeError?42:0}");
}

#[test]
fn values_delete() {
    check("let o={get x(){delete this.y;this.z=1;return 42},y:1};Object.values(o).length===1?42:0");
}

#[test]
fn values_change() {
    check(
        "let o={get x(){Object.defineProperty(this,'y',{enumerable:false});return 42},y:9};Object.values(o).length===1?42:0",
    );
}

#[test]
fn values_prototype() {
    check("let o=Object.create({k:2});o.v=42;Object.values(o).join('')==='42'?42:0");
}

#[test]
fn entries_string() {
    check("Object.entries('ab')[1].join('')==='1b'?42:0");
}

#[test]
fn entries_pair() {
    check("let p=Object.entries({x:1,y:2});p[0]!==p[1]&&Array.isArray(p[1])?42:0");
}

#[test]
fn entries_proxy() {
    check(
        "let s='';let p=new Proxy({a:1,b:2},{ownKeys(){return ['b','a']},getOwnPropertyDescriptor(t,k){s+='d'+k;return Reflect.getOwnPropertyDescriptor(t,k)},get(t,k){s+=k;return t[k]}});Object.entries(p);s==='dbbdaa'?42:0",
    );
}

#[test]
fn entries_symbols() {
    check(
        "let k=Symbol();let p=new Proxy({x:42,[k]:0},{getOwnPropertyDescriptor(t,y){if(y===k)throw 0;return Reflect.getOwnPropertyDescriptor(t,y)}});Object.entries(p)[0][1]",
    );
}

#[test]
fn entries_get_throw() {
    check("try{Object.entries({get a(){throw 42}})}catch(e){e}");
}

#[test]
fn values_private() {
    check(
        "Reflect.ownKeys=Reflect.get=Reflect.getOwnPropertyDescriptor=()=>{throw 0};Object.values({x:42})[0]",
    );
}

#[test]
fn assign_target() {
    check("let o={};Object.assign(o,null,undefined,{x:3},{x:42})===o?o.x:0");
}

#[test]
fn assign_box() {
    check("let o=Object.assign(2,'abc');o[1]==='b'&&o.valueOf()===2?42:0");
}

#[test]
fn assign_symbol() {
    check("let s=Symbol();Object.assign({},{[s]:42})[s]");
}

#[test]
fn assign_setter() {
    check("let v=0;Object.assign({set x(y){v=y}},{x:42});v");
}

#[test]
fn assign_reject() {
    check(
        "let a={};Object.defineProperty(a,'z',{value:0});try{Object.assign(a,{x:42,z:1,y:2});0}catch(e){e instanceof TypeError&&a.y===undefined?a.x:0}",
    );
}

#[test]
fn assign_proxy() {
    check(
        "let n=0;let o=new Proxy({},{set(t,k,v){n+=v;return true}});Object.assign(o,{x:40},{y:2});n",
    );
}

#[test]
fn assign_getter() {
    check("let o={get x(){delete this.y;return 40},y:3};let v=Object.assign({y:2},o);v.x+v.y");
}

#[test]
fn assign_inherited() {
    check("let v=0;let o=Object.create({set x(y){v=y}});Object.assign(o,{x:42});v");
}

#[test]
fn assign_return_false() {
    check(
        "let o=new Proxy({},{set(){return false}});try{Object.assign(o,{x:1});0}catch(e){e instanceof TypeError?42:0}",
    );
}

#[test]
fn assign_revoked() {
    check(
        "let r=Proxy.revocable({},{});r.revoke();try{Object.assign({},r.proxy);0}catch(e){e instanceof TypeError?42:0}",
    );
}

#[test]
fn from_duplicate() {
    check("Object.fromEntries([['a',0],['a',42]]).a");
}

#[test]
fn from_prototype() {
    check(
        "let o=Object.fromEntries([['__proto__',42]]);Object.getPrototypeOf(o)===Object.prototype?o.__proto__:0",
    );
}

#[test]
fn from_symbol() {
    check("let k=Symbol();Object.fromEntries([[k,42]])[k]");
}

#[test]
fn from_pair_order() {
    check(
        "let s='';let k={toString(){s+='k';return 'a'}};Object.fromEntries([{get 0(){s+='0';return k},get 1(){s+='1';return 42}}]);s==='01k'?42:0",
    );
}

#[test]
fn from_close() {
    check("let n=0;function* f(){try{yield 7}finally{n=42}}try{Object.fromEntries(f())}catch{}n");
}

#[test]
fn from_close_key() {
    check(
        "let n=0;function* f(){try{yield [{toString(){throw 1}},0]}finally{n=41}}try{Object.fromEntries(f())}catch(e){n+e}",
    );
}

#[test]
fn from_close_get() {
    check(
        "let n=0;function* f(){try{yield {get 1(){throw 2}}}finally{n=40}}try{Object.fromEntries(f())}catch(e){n+e}",
    );
}

#[test]
fn from_proxy() {
    check("Object.fromEntries([new Proxy(['x',42],{})]).x");
}

#[test]
fn from_missing() {
    check("let o=Object.fromEntries([{}]);Object.hasOwn(o,'undefined')?42:0");
}

#[test]
fn group_by() {
    check("let o=Object.groupBy([40,2,3],x=>x%2);o[0][0]+o[0][1]");
}

#[test]
fn group_null() {
    check(
        "let o=Object.groupBy([42],()=> '__proto__');Object.getPrototypeOf(o)===null?o.__proto__[0]:0",
    );
}

#[test]
fn group_symbol() {
    check("let s=Symbol();Object.groupBy([42],()=>s)[s][0]");
}

#[test]
fn group_coercion() {
    check("let n=0;let k={toString(){n++;return 'x'}};let o=Object.groupBy([40,1],()=>k);o.x[0]+n");
}

#[test]
fn group_text() {
    check("let o=Object.groupBy('abca',(v,i)=>v);o.a.join('')==='aa'?42:0");
}

#[test]
fn group_index() {
    check("let o=Object.groupBy([40,2],(x,i)=>i);o[0][0]+o[1][0]");
}

#[test]
fn group_iterator_close() {
    check(
        "let n=0;function* f(){try{yield 1}finally{n=40}}try{Object.groupBy(f(),()=>{throw 2})}catch(e){n+e}",
    );
}

#[test]
fn group_callback_check() {
    check(
        "let o={get [Symbol.iterator](){throw 0}};try{Object.groupBy(o,1);0}catch(e){e instanceof TypeError?42:0}",
    );
}

#[test]
fn group_close_key() {
    check(
        "let n=0;function* f(){try{yield 1}finally{n=40}}try{Object.groupBy(f(),()=>({toString(){throw 2}}))}catch(e){n+e}",
    );
}

#[test]
fn zip_short() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let a=Iterator.zip([[40,1],[2]]).toArray();a.length===1?a[0][0]+a[0][1]:0}",
    );
}

#[test]
fn zip_long() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let a=Iterator.zip([[0,40],[9]],{mode:'longest',padding:[1,2]}).toArray();a[1][0]+a[1][1]}",
    );
}

#[test]
fn zip_padding_short() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let r=Iterator.zip([[],[],[42]],{mode:'longest',padding:[2]}).next().value;r[0]===2&&r[1]===undefined?r[2]:0}",
    );
}

#[test]
fn zip_strict() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let r=Iterator.zip([[42],[1]],{mode:'strict'}).toArray();r[0][0]}",
    );
}

#[test]
fn zip_empty() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{Iterator.zip([]).next().done&&Iterator.zipKeyed({}).next().done?42:0}",
    );
}

#[test]
fn zip_direct() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let x={next(){return {value:42}}};Iterator.zip([x]).next().value[0]}",
    );
}

#[test]
fn zip_text() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{Iterator.zip([Object('xy')]).next().value[0]==='x'?42:0}",
    );
}

#[test]
fn zip_reject_text() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{try{Iterator.zip(['xy']);0}catch(e){e instanceof TypeError?42:0}}",
    );
}

#[test]
fn zip_no_coerce() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{try{Iterator.zip([],{mode:{toString(){throw 0}}});0}catch(e){e instanceof TypeError?42:0}}",
    );
}

#[test]
fn zip_ignore_padding() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{Iterator.zip([[42]],{get padding(){throw 0}}).next().value[0]}",
    );
}

#[test]
fn zip_next_cache() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let x={next(){return {value:42}}};let z=Iterator.zip([x]);x.next=()=>{throw 0};z.next().value[0]}",
    );
}

#[test]
fn zip_reverse() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let v='';let i=function(x){return {next(){return {value:0}},return(){v+=x;return {}}}};let z=Iterator.zip([i('a'),i('b'),i('c')]);z.return();v==='cba'?42:0}",
    );
}

#[test]
fn zip_short_reverse() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let v='';let i=function(x){return {next(){return {value:0}},return(){v+=x;return {}}}};Iterator.zip([i('a'),[],i('c')]).next();v==='ca'?42:0}",
    );
}

#[test]
fn zip_strict_left() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let r={next(){return {get value(){throw 0}}},return(){n=42;return {}}};try{Iterator.zip([[],r],{mode:'strict'}).next()}catch(e){e instanceof TypeError?n:0}}",
    );
}

#[test]
fn zip_strict_right() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{try{Iterator.zip([[1],[]],{mode:'strict'}).next();0}catch(e){e instanceof TypeError?42:0}}",
    );
}

#[test]
fn zip_close_error() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let v=0;let i=function(x){return {return(){v+=x;throw x}}};let z=Iterator.zip([i(2),i(20)]);try{z.return()}catch(e){v+e}}",
    );
}

#[test]
fn zip_close_primitive() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let i={return(){return 1}};try{Iterator.zip([i]).return();0}catch(e){e instanceof TypeError?42:0}}",
    );
}

#[test]
fn zip_error_precedence() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let x={next(){throw 42},return(){throw 3}},y={return(){throw 1}};try{Iterator.zip([x,y]).next()}catch(e){e}}",
    );
}

#[test]
fn zip_next_failure() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let x={next(){throw 2},return(){n=0;return {}}},y={return(){n=40;return {}}};try{Iterator.zip([x,y]).next()}catch(e){n+e}}",
    );
}

#[test]
fn zip_acquire_reverse() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let v='';let x={return(){v+='a';return {}}};let f=function*(){try{yield x;yield 1}finally{v+='b'}};try{Iterator.zip(f())}catch(e){v==='ab'?42:0}}",
    );
}

#[test]
fn zip_acquire_next() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let a={return(){n=40;return {}}};try{Iterator.zip([a,{get next(){throw 2}}])}catch(e){n+e}}",
    );
}

#[test]
fn zip_padding_close() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let f=function*(){try{yield 2;yield 0}finally{n=42}};Iterator.zip([[1]],{mode:'longest',padding:f()});n}",
    );
}

#[test]
fn zip_padding_fail() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let i={return(){n=40;return {}}};let f=function*(){try{yield 3}finally{throw 2}};try{Iterator.zip([i],{mode:'longest',padding:f()})}catch(e){n+e}}",
    );
}

#[test]
fn zip_start_reentry() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let i={return(){n=z.next().done?42:0;return {}}};let z=Iterator.zip([i]);z.return();n}",
    );
}

#[test]
fn zip_yield_reentry() {
    check(
        "if(typeof Iterator.zip!=='function'){0}else{let n=0;let i={next(){return {value:1}},return(){try{z.next()}catch(e){n=e instanceof TypeError?42:0}return {}}};let z=Iterator.zip([i]);z.next();z.return();n}",
    );
}

#[test]
fn zip_key_short() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let a=Iterator.zipKeyed({x:[40,2],y:[2]}).toArray();a.length===1?a[0].x+a[0].y:0}",
    );
}

#[test]
fn zip_key_long() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let a=Iterator.zipKeyed({x:[40],y:[]},{mode:'longest',padding:{y:2}}).next().value;a.x+a.y}",
    );
}

#[test]
fn zip_key_strict() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let a=Iterator.zipKeyed({x:[40],y:[2]},{mode:'strict'}).toArray();a[0].x+a[0].y}",
    );
}

#[test]
fn zip_key_symbol() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let k=Symbol();Iterator.zipKeyed({[k]:[42]}).next().value[k]}",
    );
}

#[test]
fn zip_key_proto() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let r=Iterator.zipKeyed({['__proto__']:[42]}).next().value;Object.getPrototypeOf(r)===null?r.__proto__:0}",
    );
}

#[test]
fn zip_key_delete() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let o={get a(){delete this.b;return [42]},b:[1]};let r=Iterator.zipKeyed(o).next().value;Object.keys(r).length===1?r.a:0}",
    );
}

#[test]
fn zip_key_undefined() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let r=Iterator.zipKeyed({x:[42],y:undefined}).next().value;!('y' in r)?r.x:0}",
    );
}

#[test]
fn zip_key_inherit() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let o=Object.create({y:[0]});o.x=[42];let r=Iterator.zipKeyed(o).next().value;!('y' in r)?r.x:0}",
    );
}

#[test]
fn zip_key_proxy() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let p=new Proxy({a:[2],b:[40]},{ownKeys(){return ['b','a']}});let r=Iterator.zipKeyed(p).next().value;Object.keys(r)[0]==='b'?r.a+r.b:0}",
    );
}

#[test]
fn zip_key_throw() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let n=0;let a={return(){n=40;return {}}};try{Iterator.zipKeyed({a,get b(){throw 2}})}catch(e){n+e}}",
    );
}

#[test]
fn zip_key_pad_throw() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let n=0;let a={return(){n=40;return {}}};try{Iterator.zipKeyed({a},{mode:'longest',padding:{get a(){throw 2}}})}catch(e){n+e}}",
    );
}

#[test]
fn zip_key_fresh() {
    check(
        "if(typeof Iterator.zipKeyed!=='function'){0}else{let a=Iterator.zipKeyed({x:[2,40]}).toArray();a[0]!==a[1]?a[0].x+a[1].x:0}",
    );
}

/// Dense allocations force storage retries at different points of the
/// same operation. Collecting at every pause alone cannot exercise them.
#[test]
fn heap_pressure_preserves_each_step_and_close() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let src = r#"
        let calls=0,closes=0,getters=0;
        function column(){
            let n=0;
            return {
                get next(){getters++;return function(){calls++;return {value:++n}}},
                return(){closes++;return {}}
            };
        }
        let ok=true;
        for(let i=0;i<50;i++){
            let z=Iterator.zipKeyed({a:column(),b:[20,21],c:column()});
            let a=z.next().value,b=z.next().value;
            if(a.a!==1||b.c!==2||a.b+b.b!==41||!z.next().done)ok=false;
            let t=Iterator.zip([[40,41],[],[2]],{mode:'longest',padding:[8,9,1]});
            let pair=t.take(2).toArray();
            if(pair.length!==2||pair[1][2]!==1||pair[1][0]+pair[1][2]!==42)ok=false;
            let values=Object.values(Object.fromEntries(Object.entries({a:1,b:i})));
            if(values.length!==2||values[1]!==i)ok=false;
        }
        ok&&calls===250&&closes===100&&getters===100?42:0
    "#;
    let program = compile_script(src).unwrap();
    for bytes in [131072, 137203, 145611, 174009, 200491, 247861] {
        let mut t = Task::with_limits(&program, 1 << 18, bytes).unwrap();
        assert_eq!(
            t.resume(&mut 1_000_000),
            Progress::Done(Value::Number(42.)),
            "{bytes}"
        );
        assert!(t.heap_stats().collections > 0);
    }
}

#[test]
fn duplicate_sources_and_errors_are_per_record() {
    check("let n=0;let x={return(){n++;return {}}};Iterator.zip([x,x]).return();n===2?42:0");
    check(
        "let n=0;let x={get return(){n++;throw 20}};try{Iterator.zip([x,x]).return()}catch(e){e+n+20}",
    );
    check("let z=Iterator.zip([[1],[]],{mode:'strict'});try{z.next()}catch{}z.next().done?42:0");
    check(
        "let k=Symbol();let z=Iterator.zipKeyed({[k]:[],x:[2]},{mode:'longest',padding:{[k]:40}});let r=z.next().value;r[k]+r.x",
    );
    check(
        "let i=0;let x={next(){return {get value(){throw 2}}},return(){i=0;return {}}};let y={return(){i+=40;return {}}};try{Iterator.zip([x,y]).next()}catch(e){i+e}",
    );
}

#[test]
fn joint_iteration_resumes_without_replaying_user_code() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let script = r#"
        let pulls=0, reads=0, closes=0, methods=0;
        function source(count,base){
            let i=0;
            return {
                get next(){
                    methods++;
                    return function(){
                        pulls++;
                        if(i===count)return {done:true};
                        let v=base+i++;
                        return {get value(){reads++;return v}};
                    }
                },
                return(){closes++;return {}}
            }
        }
        function run(keyed,longest){
            const n=4000, a=source(n,10000), b=source(n+3,20000);
            const mode=longest?'longest':'shortest';
            const it=keyed
                ? Iterator.zipKeyed({a,b},{mode,padding:{a:-1}})
                : Iterator.zip([a,b],{mode,padding:[-1]});
            const rows=longest?n+3:n;
            for(let i=0;i<rows;i++){
                const step=it.next(), row=step.value;
                if(step.done || (keyed?row.a:row[0])!==(i<n?10000+i:-1)
                    || (keyed?row.b:row[1])!==20000+i)throw 1;
            }
            if(!it.next().done || !it.next().done)throw 2;
            if(methods!==2 || reads!==n+rows || pulls!==reads+(longest?2:1)
                || closes!==(longest?0:1))throw 3;
            methods=reads=pulls=closes=0;
        }
        run(false,false);run(false,true);run(true,false);run(true,true);42
    "#;
    let program = compile_script(script).unwrap();
    let run = |slice: u64| {
        let mut task = Task::with_limits(&program, 1 << 18, 1 << 20).unwrap();
        let mut work = 0;
        loop {
            let mut remaining = slice;
            let progress = task.resume(&mut remaining);
            work += slice - remaining;
            assert!(work <= 16_000_000);
            if progress != Progress::Paused {
                assert_eq!(progress, Progress::Done(Value::Number(42.)));
                return work;
            }
            assert_eq!(remaining, 0);
            task.collect().unwrap();
        }
    };
    let work = run(16_000_000);
    assert!(work > 1_000_000);
    assert_eq!(run(1_000_000), work);
    assert_eq!(run(7919), work);
}
