#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn intrinsic_identity_and_overrides() {
    for s in [
        "let a=Object.create(Iterator.prototype);a.constructor=42;a.constructor",
        "let it=[].values(); it instanceof Iterator && it.constructor===Iterator &&42",
        "let a=Iterator.prototype;Object.prototype.toString.call(a)==='[object Iterator]'&&42",
        "let it=[].values();let a=Iterator;Iterator=1;it.constructor===a&&42",
        "let it=[].values();it[Symbol.toStringTag]='X';Object.prototype.toString.call(it)==='[object Array Iterator]'&&42",
        "let it=Object.create(Iterator.prototype);it[Symbol.toStringTag]='X';Object.prototype.toString.call(it)==='[object X]'&&42",
        "try{Iterator.prototype.constructor=42}catch(e){e instanceof TypeError&&42}",
        "try{new Iterator()}catch(e){e instanceof TypeError&&42}",
        "try{Iterator()}catch(e){e instanceof TypeError&&42}",
        "let get=Object.getOwnPropertyDescriptor(Iterator.prototype,'constructor').get;get.call(null)===Iterator&&42",
        "let o={set constructor(v){this.n=v}};Object.getOwnPropertyDescriptor(Iterator.prototype,'constructor').set.call(o,42);o.n",
    ] {
        check(s)
    }
}

#[test]
fn consumers_distinguish_missing_values_indexes_and_exhaustion() {
    for s in [
        "[1,2,3].values().reduce((a,b,i)=>a+b+i,33)",
        "Iterator.prototype.toArray.call([42].values())[0]",
        "[42].values().find(x=>true)",
        "let s=0; [1,41].values().forEach(x=>s+=x);s",
        "[].values().every(()=>false)&&![].values().some(()=>true)&&[].values().find(()=>true)===undefined&&42",
        "[].values().reduce(()=>41,undefined)===undefined&&42",
        "try{[].values().reduce(()=>41)}catch(e){e instanceof TypeError&&42}",
        "[39,2].values().reduce(function(a,b,i){return arguments.length===3&&a+b+i})",
        "let a=[40,,2].values().toArray();a.hasOwnProperty(1)&&a[0]+a[2]",
        "let o={get next(){delete this.next;let i=0;return function(){return i++?{done:true}:{value:42}}}};Iterator.prototype.toArray.call(o)[0]",
        "let n=0;let it={next(){return {get done(){n++;return true},get value(){throw 0}}},return(){throw 1}};Iterator.prototype.toArray.call(it).length+n+41",
        "let n=0;let it={next(){return {get done(){n++;return false},get value(){n++;return 40}}},return(){return {}}};Iterator.prototype.find.call(it,x=>true)+n",
        "let it={next(){return {value:{x:42}}},return(){return {}}};Iterator.prototype.find.call(it,x=>true).x",
    ] {
        check(s)
    }
}

#[test]
fn abrupt_completion_precedence_and_forwarded_calls() {
    for s in [
        "let n=0;try{Iterator.prototype.some.call({next(){return {value:1}},return(){n++;throw 35}},x=>{throw 41})}catch(e){e+n}",
        "let n=0;let o={next(){return {value:1}},return(){n++;return {}}};try{Iterator.prototype.some.call(o,Number.prototype.valueOf)}catch(e){n===1&&e instanceof TypeError&&42}",
        "let n=0;let o={next(){return {value:1}},return(){n++;return {}}};try{Iterator.prototype.some.call(o,()=>{throw 41})}catch(e){e+n}",
        "let n=0;let o={next(){return {value:1}},return(){n++;return {}}};try{Iterator.prototype.some.call(o,(function(){throw 41}).bind(null))}catch(e){e+n}",
        "let n=0;let o={get next(){throw 9},get return(){n++;throw 41}};try{Iterator.prototype.find.call(o,null)}catch(e){e instanceof TypeError&&n+41}",
        "let n=0;let o={next(){return {}},get return(){n++;throw 19}};try{Iterator.prototype.reduce.call(o,()=>{throw {v:41}},0)}catch(e){e.v+n}",
        "let n=0;let o={next(){return {}},return(){n++;throw 19}};try{Iterator.prototype.forEach.call(o,()=>{throw undefined})}catch(e){e===undefined&&n+41}",
        "let n=0;let o={next(){return {}},return(){n++;throw 19}};try{Iterator.prototype.forEach.call(o,()=>{[].length=-1})}catch(e){e instanceof RangeError&&n+41}",
        "let n=0;let o={next(){return {}},return(){n++;return 1}};try{Iterator.prototype.every.call(o,()=>false)}catch(e){e instanceof TypeError&&n+41}",
        "let n=0;let o={next(){return {}},get return(){n++;throw 41}};try{Iterator.prototype.some.call(o,()=>true)}catch(e){e+n}",
        "let n=0;let o={next(){return {}},return(){n++;return {}}};try{Iterator.prototype.find.call(o,Array.prototype.push)}catch(e){e instanceof TypeError&&n+41}",
        "let n=0;let o={next(){return {}},return(){n++;return {}}};try{Iterator.prototype.some.call(o,()=>Iterator.prototype.every.call(o,()=>{throw 40}))}catch(e){e+n}",
        "let n=0;let o={next(){return {}},return(){n++;return {}}};Iterator.prototype.some.call(o,()=>{try{throw 3}catch(e){return e===3}})&&n+41",
    ] {
        check(s)
    }
}

#[test]
fn advance_failures_do_not_close() {
    for s in [
        "let n=0;let it={get next(){throw 42},return(){n++;return {}}};try{Iterator.prototype.some.call(it,()=>true)}catch(e){e+n}",
        "let n=0;let it={next(){throw 42},return(){n++;return {}}};try{Iterator.prototype.forEach.call(it,()=>true)}catch(e){e+n}",
        "let n=0;let it={next(){return {get done(){throw 42}}},return(){n++;return {}}};try{Iterator.prototype.forEach.call(it,()=>true)}catch(e){e+n}",
        "let n=0;let it={next(){return {get value(){throw 42}}},return(){n++;return {}}};try{Iterator.prototype.forEach.call(it,()=>true)}catch(e){e+n}",
        "let n=0;let it={next(){return 1},return(){n++;return {}}};try{Iterator.prototype.toArray.call(it)}catch(e){e instanceof TypeError&&n+42}",
    ] {
        check(s)
    }
}

#[test]
fn precise_sum_observes_the_actual_protocol() {
    for s in [
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {value:n++,done:n>3}}}; Math.sumPrecise(a)+39",
        "Math.sumPrecise(new Uint8Array([40,2]))",
        "let a=[0];a[Symbol.iterator]=()=>[1e300,42,-1e300].values();Math.sumPrecise(a)",
        "let a=[42];delete Array.prototype[Symbol.iterator];try{Math.sumPrecise(a)}catch(e){e instanceof TypeError&&42}",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {value:'x'}},return(){n++;throw 23}};try{Math.sumPrecise(a)}catch(e){e instanceof TypeError&&n+41}",
        "let a=[40,0];Object.defineProperty(a,1,{get(){a[Symbol.iterator]=()=>[0].values();return 2}});Math.sumPrecise(a)",
        "let n=0;let a=[40,0];Object.defineProperty(a,1,{get(){Iterator.prototype.return=function(){n++;return {}};return 'bad'}});try{Math.sumPrecise(a)}catch(e){e instanceof TypeError&&41+n}",
        "let n=0;let it={get [Symbol.iterator](){n++;return function(){return [41].values()}}};Math.sumPrecise(it)+n",
        "String.prototype[Symbol.iterator]=()=>[42].values();Math.sumPrecise('a')",
        "Number.prototype[Symbol.iterator]=function(){return [+this].values()};Math.sumPrecise(42)",
        "let n=0;let it={[Symbol.iterator](){return this},next(){return {get value(){throw 42}}},return(){n++;return {}}};try{Math.sumPrecise(it)}catch(e){e+n}",
    ] {
        check(s)
    }
}

#[test]
fn grouping_and_limit_boundaries() {
    for s in [
        "let a=Iterator.from([1,2,3]).chunks(2).toArray();a.length===2&&a[1][0]===3&&a[0].length===2&&42",
        "let i=Iterator.from([1,2,3,4,5]).windows(2);let a=i.next().value;a[1]=0;i.toArray().join(';')==='2,3;3,4;4,5'&&42",
        "let i=Iterator.from([42]).chunks(4294967295);i.next().value[0]===42&&i.next().done&&42",
        "Iterator.from([42]).windows(4294967295).next().done&&42",
        "Iterator.from([42]).windows(4294967295,'allow-partial').next().value[0]",
        "let it=Iterator.from([1,2,3]).windows(2,'allow-partial');it.toArray().length===2&&42",
        "let it=Iterator.from([]).windows(2,'allow-partial');it.next().done&&42",
        "let n=0;try{Iterator.prototype.windows.call({get next(){n++},return(){n+=42;return {}}},1,'bad')}catch(e){if(!(e instanceof TypeError))throw e}n",
        "Iterator.from([42]).take(2**53).next().value",
        "Iterator.from([42]).drop(2**53).next().done&&42",
        "let n=0;let a={next(){return {done:++n>1,value:42}},return(){throw 0}};let it=Iterator.prototype.chunks.call(a,2);it.next().value[0]===42&&it.return().done&&42",
        "let n=0;try{Iterator.prototype.windows.call({return(){n++;throw 0},get next(){throw 1}},{valueOf(){throw 2}})}catch(e){if(!(e instanceof TypeError))throw e}n===1&&42",
        "let a=Iterator.from([{}, {}, {}, {}]).windows(2);let x=a.next().value,y=a.next().value;y[1].n=42;let z=a.next().value;x!==y&&y!==z&&x[1]===y[0]&&z[0].n",
        "let n=0;let a=Iterator.prototype.chunks.call({next(){if(++n===2)throw 1;return {value:1}},return(){n+=1}},2);try{a.next()}catch(e){}a.next().done&&n===2&&42",
        "let n=0;let i=Iterator.prototype.windows.call({next(){return {value:++n}},return(){n+=40;return {}}},2);i.next();i.return();i.return();n",
        "let n=0;let i=Iterator.prototype.windows.call({next(){try{i.next()}catch(e){if(e instanceof TypeError)n+=21}return {value:n}}},2);i.next().value[1]",
    ] {
        check(s)
    }
}

#[test]
fn wrapping_iteration_and_lazy_order() {
    for s in [
        "Iterator.from([1,2]).map((v,i)=>v+i).reduce((a,b)=>a+b,38)",
        "Iterator.concat([1,2],[3]).toArray().join('')==='123'&&42",
        "Iterator.from('abc').filter(v=>v==='a').toArray().join('')==='a'&&42",
        "Iterator.from([0,2,42,0]).drop(2.2).take(1).toArray()[0]",
        "let a=[21,21].values();Iterator.from(a)===a&&Iterator.from(a).reduce((x,y)=>x+y)",
        "let x=0;let it=Iterator.from({get next(){x++;return function(){return 41}}});x+it.next()",
        "let s=0;let iter={next(){return {value:1}},return(){s++;return {}}};Iterator.prototype.take.call(iter,2).toArray().length+s+39",
        "Iterator.from([20,0]).flatMap(n=>[n,n+1]).reduce((x,y)=>x+y)",
        "let k=0;let a={get [Symbol.iterator](){k++;return function(){k++;return [40].values()}}};let it=Iterator.concat([],a,[]);k===1&&it.next().value+k",
        "let k=0;let a={[Symbol.iterator](){throw 1}};Iterator.concat(a).return().done&&42",
        "let k=0;let a={next(){return {get value(){k++;return 41}}}};Iterator.prototype.drop.call(a,1).next().value+k",
        "let orig={next(){return arguments.length+42}};let w=Iterator.from(orig);orig.next=()=>0;w.next(1)",
        "let original={next(){},return(){return 42}};let it=Iterator.from(original);it.return(10)",
        "let o=Iterator.from({next(){}});try{[].values().next.call(o)}catch(e){e instanceof TypeError&&42}",
        "let n=0;let it=Iterator.from([1,2,3]).map(x=>++n);it.take(0).next().done&&n===0&&it.next().done&&42",
        "let it=Iterator.from([1,20]).map((x,i)=>x+i).filter(x=>x>2).flatMap(x=>[x,x]);it.reduce((a,b)=>a+b)",
        "Iterator.from([42]).drop(-0.9).take(Infinity).next().value",
        "let it=Iterator.concat([20],[],[22]);[...it].reduce((x,y)=>x+y)",
    ] {
        check(s)
    }
}

#[test]
fn active_helper_reentry_and_abrupt_cleanup() {
    for s in [
        "let s=0;let a={next(){return {value:41}},return(){s++;return {}}};let m=Iterator.prototype.map.call(a,x=>{throw x});try{m.next()}catch(e){m.next().done&&e+s}",
        "let n=0;let it=Iterator.prototype.filter.call({return(){if(it.next().done)n++;return {}}},x=>true);it.return();n+41",
        "let n=0;let it=Iterator.prototype.filter.call({next(){return {value:1}},return(){try{it.next()}catch(e){if(e instanceof TypeError)n++}return {}}},x=>true);it.next();it.return();n+41",
        "let s=0;let it=Iterator.prototype.flatMap.call({next(){return {}},return(){s++;throw 4}},()=>({next(){return {}},return(){s++;throw 40}}));it.next();try{it.return()}catch(e){e+s}",
        "let n=0;let it={return(){n++;return {}}};try{Iterator.prototype.drop.call(it,{valueOf(){throw 41}})}catch(e){e+n}",
        "let n=0;let it={return(){n++;return {}}};try{Iterator.prototype.take.call(it,NaN)}catch(e){e instanceof RangeError&&n+41}",
        "let n=0;let it={return(){n++;return {}}};try{Iterator.prototype.map.call(it,null)}catch(e){e instanceof TypeError&&n+41}",
        "let k=0;let it=Iterator.prototype.take.call({next(){throw 42},return(){k++;return {}}},1);try{it.next()}catch(e){it.next().done&&e+k}",
        "let k=0;let it=Iterator.prototype.map.call({next(){return {get done(){throw 42}}},return(){k++;return {}}},x=>1);try{it.next()}catch(e){it.next().done&&e+k}",
        "let k=0;let it=Iterator.prototype.flatMap.call({next(){return {}},return(){k++;return {}}},()=>({next(){throw 41},return(){k++;return {}}}));try{it.next()}catch(e){it.next().done&&e+k}",
        "let k=0;let it=Iterator.prototype.flatMap.call({next(){return {}},return(){k++;return {}}},()=>({get [Symbol.iterator](){throw 41}}));try{it.next()}catch(e){it.next().done&&e+k}",
        "let k=0;let it=Iterator.prototype.flatMap.call({next(){return {}},return(){k++;return {}}},()=>({next(){return {}},return(){k++;return {}}}));it.next();it.return();it.next().done&&40+k",
        "let k=0;let it=Iterator.prototype.flatMap.call({next(){return {}},return(){k++;return {}}},()=>42);try{it.next()}catch(e){it.next().done&&e instanceof TypeError&&41+k}",
        "let it=Iterator.from([1]).map(x=>it.next());try{it.next()}catch(e){it.next().done&&e instanceof TypeError&&42}",
        "let it=Iterator.from([1]).map(x=>x);try{it.next.call([].values())}catch(e){e instanceof TypeError&&42}",
        "let it=Iterator.from([1]).map(x=>x);try{[].values().next.call(it)}catch(e){e instanceof TypeError&&42}",
        "let n=0;let it=Iterator.prototype.take.call({next(){return {}},return(){n++;throw 41}},1);it.next();try{it.next()}catch(e){it.next().done&&e+n}",
    ] {
        check(s)
    }
}

#[test]
fn includes_handles_skips_and_closes() {
    for s in [
        "[0,NaN].values().includes(NaN,1)&&42",
        "try{[].values().includes(0,-0.1)}catch(e){e instanceof TypeError&&42}",
        "[-0].values().includes(0)&&42",
        "let it=[1,2].values();!it.includes(1,Infinity)&&it.next().done&&42",
        "let n=0;let it={next(){return {value:1}},return(){n++;return {}}};Iterator.prototype.includes.call(it,1)&&n===1&&42",
        "let n=0;let it={get next(){throw 0},return(){n++;return {}}};try{Iterator.prototype.includes.call(it,1,'0')}catch(e){e instanceof TypeError&&n===1&&42}",
    ] {
        check(s)
    }
}

// ECMA-262 edition 17, 27.1.3.3.2 and 27.1.3.3.11. A positive
// limit above the safe integer range still reaches GetIteratorDirect.
#[test]
fn limit_conversion_precedes_next_and_preserves_abrupt_completion() {
    for method in ["drop", "take"] {
        for source in [
            "let log='';let x={get next(){log+='n';return ()=>({done:true})},return(){log+='r';return {}}};let y=Iterator.prototype.M.call(x,{valueOf(){log+='v';return Number.MAX_SAFE_INTEGER+1}});if(log!=='vn'||!y.next().done||log!=='vn')throw 1;42",
            "let n=0;let o={get next(){throw 1},return(){n++;throw 2}};try{Iterator.prototype.M.call(o,{valueOf(){throw 42}})}catch(e){if(e!==42)throw e}if(n!==1)throw 0;42",
            "let n=0;let o={get next(){throw 1},get return(){n++;throw 2}};try{Iterator.prototype.M.call(o,NaN)}catch(e){if(!(e instanceof RangeError))throw e}if(n!==1)throw 0;42",
            "let n=0;let o={get next(){throw 1},return(){n++;return {}}};try{Iterator.prototype.M.call(o,Symbol())}catch(e){if(!(e instanceof TypeError))throw e}if(n!==1)throw 0;42",
            "let n=0;let o={get next(){throw 1},return(){n++;return {}}};try{Iterator.prototype.M.call(o,{[Symbol.toPrimitive](){throw 42}})}catch(e){if(e!==42)throw e}if(n!==1)throw 0;42",
            "let n=0;let o={get next(){throw 1},return(){n++;return {}}};try{Iterator.prototype.M.call(o,{get valueOf(){throw 42}})}catch(e){if(e!==42)throw e}if(n!==1)throw 0;42",
            "let n=0;let o=new Proxy({return(){n++;return {}}},{get(t,k,r){if(k==='next')throw 2;return Reflect.get(t,k,r)}});try{Iterator.prototype.M.call(o,-Infinity)}catch(e){if(!(e instanceof RangeError))throw e}if(n!==1)throw 0;42",
            "let n=0;let o={get next(){throw 42},return(){n++;return {}}};try{Iterator.prototype.M.call(o,Infinity)}catch(e){if(e!==42)throw e}if(n!==0)throw 0;42",
        ] {
            check(&source.replace("prototype.M.call", &format!("prototype.{method}.call")));
        }
    }
}

#[test]
fn from_observes_proxy_prototypes_after_capturing_next() {
    for source in [
        "let log='',p=new Proxy({next(){return {value:21}}},{get(t,k){log+=k===Symbol.iterator?'i':k==='next'?'n':'r';return t[k]},getPrototypeOf(){log+='p';return null}});let w=Iterator.from(p),n=w.next().value+w.next().value;w.return();w.return();log==='inprr'&&n===42?42:0",
        "let p=new Proxy({next(){}},{getPrototypeOf(){return Iterator.prototype}});Iterator.from(p)===p&&42",
        "let log='',proto=new Proxy({},{getPrototypeOf(){log+='p';return Iterator.prototype}}),x=Object.create(proto);Object.defineProperty(x,'next',{get(){log+='n'}});Iterator.from(x)===x&&log==='np'&&42",
        "let p=new Proxy({next(){}},{getPrototypeOf(){throw 42}});try{Iterator.from(p);throw 1}catch(e){e}",
        "let p=new Proxy({get next(){throw 42}},{getPrototypeOf(){throw 1}});try{Iterator.from(p);throw 1}catch(e){e}",
        "let r=Proxy.revocable({get next(){r.revoke();return ()=>{}}},{});try{Iterator.from(r.proxy);throw 1}catch(e){e instanceof TypeError&&42}",
        "let t={next(){return {value:42}}},p=new Proxy(t,{getPrototypeOf(){t.next=()=>{throw 1};return null}});Iterator.from(p).next().value",
        "let n=0,p=new Proxy({next(){}},{getPrototypeOf(){return ++n===3?Iterator.prototype:p}});Iterator.from(p)===p&&n===3&&42",
        "let p=new Proxy(Object.preventExtensions({next(){}}),{getPrototypeOf(){return Iterator.prototype}});try{Iterator.from(p);throw 1}catch(e){e instanceof TypeError&&42}",
    ] {
        check(source);
    }
}

#[test]
fn limit_conversion_preserves_abrupt_completion_through_close() {
    for op in ["take", "drop"] {
        for cleanup in [
            "get return(){n++;throw 3}",
            "return(){n++;throw 3}",
            "return(){n++;return 5}",
            "get return(){n++;return 6}",
            "get return(){n++;return null}",
        ] {
            for (limit, expected) in [
                ("{valueOf(){throw token}}", "e===token"),
                ("{get [Symbol.toPrimitive](){throw token}}", "e===token"),
                ("{get valueOf(){throw token}}", "e===token"),
                ("{[Symbol.toPrimitive]:3}", "e instanceof TypeError"),
                ("-1", "e instanceof RangeError"),
            ] {
                check(&format!(
                    "let token={{}},n=0;let i={{{cleanup},get next(){{n+=100}}}};\
                     try{{Iterator.prototype.{op}.call(i,{limit})}}\
                     catch(e){{if({expected})n+=41}};n"
                ));
            }
        }
    }
}

#[test]
fn iterator_setters_respect_global_and_proxy_own_descriptors() {
    for key in ["'constructor'", "Symbol.toStringTag"] {
        for body in [
            "delete globalThis[k];s.call(globalThis,42);Object.getOwnPropertyDescriptor(globalThis,k).value",
            "delete globalThis[k];let n=0;Object.defineProperty(globalThis,k,{set(v){if(this===globalThis)n=v}});s.call(globalThis,42);n",
            "delete globalThis[k];Object.defineProperty(globalThis,k,{value:0});let n=0;try{s.call(globalThis,42)}catch(e){if(e instanceof TypeError)n=42};n",
            "let log='';let p=new Proxy({},{getOwnPropertyDescriptor(t,x){log+='g'},defineProperty(t,x,d){log+='d';return x===k&&d.value===42&&d.writable&&d.enumerable&&d.configurable},set(){throw 1}});s.call(p,42)===undefined&&log==='gd'&&42",
            "let log='';let p=new Proxy({[k]:0},{getOwnPropertyDescriptor(t,x){log+='g';return Reflect.getOwnPropertyDescriptor(t,x)},set(t,x,v,r){log+='s';return x===k&&v===42&&r===p},defineProperty(){throw 1}});s.call(p,42)===undefined&&log==='gs'&&42",
            "let n=0;let p=new Proxy({},{getOwnPropertyDescriptor(){throw 42}});try{s.call(p,0)}catch(e){n=e};n",
            "let p=new Proxy({},{defineProperty(){return false}});let n=0;try{s.call(p,42)}catch(e){if(e instanceof TypeError)n=42};n",
            "let p=new Proxy({[k]:0},{set(){return false}});let n=0;try{s.call(p,42)}catch(e){if(e instanceof TypeError)n=42};n",
            "let p=Proxy.revocable({},{});p.revoke();let n=0;try{s.call(p.proxy,0)}catch(e){if(e instanceof TypeError)n=42};n",
            "let t=Object.create({set [k](v){throw 1}});let p=new Proxy(t,{});s.call(p,42);t[k]",
            "let t={[k]:1},log='';let p=new Proxy(t,{getOwnPropertyDescriptor(t,x){delete t[x];log+='g';return {configurable:true,value:1}},set(t,x,v,r){log+='s';return r===p&&v===42}});s.call(p,42);log==='gs'&&42",
            "let t={},log='';let p=new Proxy(t,{getOwnPropertyDescriptor(t,x){t[x]=1;log+='g'},defineProperty(t,x,d){log+='d';return d.enumerable&&d.configurable&&d.writable&&d.value===42}});s.call(p,42);log==='gd'&&42",
        ] {
            check(&format!(
                "let k={key},s=Object.getOwnPropertyDescriptor(Iterator.prototype,k).set;{body}"
            ));
        }
    }
}

#[test]
fn fresh_iterator_results_keep_key_order_and_own_descriptors() {
    for source in ["[o,2].values()", "(function*(){yield o;yield 2})()"] {
        let js = r#"let o={n:40},it=SOURCE;
        Object.defineProperty(Object.prototype,"done",{set(){throw 1},configurable:true});
        let a=it.next(),b=it.next(),c=it.next(),d=it.next();
        delete Object.prototype.done;
        let ok=a!==b&&c!==d&&a.value===o&&b.value===2&&c.done&&d.done;
        for(let r of [a,b,c,d]){
          ok=ok&&Reflect.ownKeys(r).join()==="value,done"&&Object.getPrototypeOf(r)===Object.prototype;
          for(let k of ["value","done"]){
            let desc=Object.getOwnPropertyDescriptor(r,k);
            ok=ok&&desc.configurable&&desc.enumerable&&desc.writable;
          }
        }
        a.done=true;delete c.value;ok&&!b.done&&("value" in d)&&a.value.n+b.value"#;
        check(&js.replace("SOURCE", source));
    }
}

#[test]
fn array_iteration_observes_growth_holes_reentry_and_exhaustion() {
    check(
        r#"let a=[1,,3],it=a.values(),n=it.next().value;
        let proto=Object.create(Array.prototype);
        Object.defineProperty(proto,1,{get(){return it.next().value+2}});
        Object.setPrototypeOf(a,proto);
        n+=it.next().value;a.push(36);n+=it.next().value;
        a.length=0;let end=it.next();a.push(7);
        end.done&&it.next().done&&n"#,
    );
    check(
        r#"let a=[7],it=a.keys(),k=it.next();a.push(9);
        k.value===0&&it.next().value===1&&it.next().done&&42"#,
    );
}

#[test]
fn array_next_uses_native_identity_and_commits_before_a_throwing_getter() {
    check(
        r#"let it=[40].values(),next=it.next;
        it.next=()=>({value:2});
        it.next().value+next.call(it).value"#,
    );
    check(
        r#"let a=[1,42],it=a.values();
        Object.defineProperty(a,0,{get(){throw 7}});
        try{it.next()}catch(e){e===7&&it.next().value}"#,
    );
    check(
        r#"let o={next:[].values().next};
        try{o.next()}catch(e){e instanceof TypeError&&42}"#,
    );
}

#[test]
fn direct_generator_resume_preserves_completion_and_abrupt_paths() {
    check(
        r#"function* g(){let a=yield 1;let b=yield a+1;return b}
        let it=g(),first=it.next(99),second=it.next(40,0),end=it.next(42);
        first.value===1&&second.value===41&&end.done&&it.next(3).done&&end.value"#,
    );
    check(
        r#"function* g(){try{it.next()}catch(e){if(e instanceof TypeError)yield 40}
        finally{yield 2}}
        let it=g(),a=it.next().value,b=it.return(9);
        !b.done&&it.next().value===9&&a+b.value"#,
    );
    check(
        r#"function* g(){try{yield 0}catch(e){return e}}
        let it=g(),next=it.next;next.call(it);let r=it.throw(42);
        r.done&&it.next().done&&r.value"#,
    );
}
