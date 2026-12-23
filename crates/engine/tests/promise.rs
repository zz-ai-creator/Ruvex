#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn promises_construct_and_resolve_across_gc() {
    for src in [
        "let n=0;let p=new Promise((yes,no)=>{n=42;yes(1);throw 2});p instanceof Promise&&n",
        "let p=Promise.resolve(1);Promise.resolve(p)===p&&42",
        "let a=Promise.withResolvers();a.resolve(1);a.reject(2);a.promise instanceof Promise&&42",
        "let n=0;let a=Promise.withResolvers();a.resolve({get then(){n++;a.resolve({get then(){n=0}});throw 1}});a.resolve({get then(){n=0}});n+41",
        "let n=0;function C(exec){exec(v=>n=v,()=>{})};let p=Promise.resolve.call(C,42);p instanceof C&&n",
        "let n=0;function C(exec){exec(()=>{},v=>n=v)};Promise.reject.call(C,42);n",
        "class P extends Promise{};let p=P.resolve(0);p instanceof P&&P.resolve(p)===p&&42",
        "try{new Promise(42)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(src)
    }
}

#[test]
fn reaction_registration_observes_species_and_catch_is_generic() {
    for src in [
        "let n=42;let p=Promise.resolve(0);let q=p.then(()=>n=0);q!==p&&q instanceof Promise&&n",
        "let o={then(a,b){return this===o&&a===undefined&&b}};Promise.prototype.catch.call(o,42)",
        "let p=Promise.resolve(0);p.constructor={[Symbol.species]:function C(f){f(()=>{},()=>{});this.x=42}};p.then().x",
        "let p=Promise.resolve(0);p.constructor=null;try{p.then()}catch(e){e instanceof TypeError&&42}",
        "let r=Promise.withResolvers();let p=r.promise.then();r.reject(1);p instanceof Promise&&42",
    ] {
        check(src)
    }
}

#[test]
fn promise_try_forwards_all_arguments_and_rejects_abrupt_completions() {
    for src in [
        "let n=0;function C(exec){exec(v=>n=v,e=>n=0)};Promise.try.call(C,(a,b,c,d,e)=>a+b+c+d+e,10,10,10,10,2);n",
        "let n=0;function C(exec){exec(()=>{},e=>n=e)};Promise.try.call(C,()=>{throw 42});n",
        "let n=0;function C(exec){exec(()=>{},e=>n=e instanceof TypeError?42:0)};Promise.try.call(C,3);n",
    ] {
        check(src)
    }
}

#[test]
fn combinators_preserve_order_and_close_only_after_consuming_a_value() {
    for src in [
        "let n=0;function C(f){f(v=>n=v[0]+v[1],()=>{})}C.resolve=x=>({then(f){f(x);f(0)}});Promise.all.call(C,[40,2]);n",
        "let n=0;function C(f){f(v=>n=v[0].value+v[1].reason,()=>{})}C.resolve=x=>({then(y,r){if(x===40){y(x);r(0)}else{r(x);y(0)}}});Promise.allSettled.call(C,[40,2]);n",
        "let n=0;function C(f){f(()=>{},e=>n=e.errors[0]+e.errors[1])}C.resolve=x=>({then(y,r){r(x);r(0)}});Promise.any.call(C,[40,2]);n",
        "let n=0;function C(f){f(()=>{},e=>n+=e)}C.resolve=()=>{throw 40};let a={[Symbol.iterator](){return this},next(){return {value:1}},return(){n+=2;throw 0}};Promise.race.call(C,a);n",
        "let n=0;function C(f){f(()=>{},e=>n+=e)}C.resolve=x=>x;let a={[Symbol.iterator](){return this},next(){throw 42},return(){n+=2}};Promise.all.call(C,a);n",
        "let e=new AggregateError([40],'x',{cause:2});e instanceof Error&&e.message==='x'&&e.errors[0]+e.cause",
        "let n=0;function C(f){f(()=>n++,()=>n++)}C.resolve=x=>x;Promise.race.call(C,[]);42-n",
    ] {
        check(src)
    }
}

#[test]
fn aggregate_new_target() {
    check(
        "let x={v:42};let n=new Proxy(function(){},{get(t,p){if(p==='prototype')return x;return t[p]}});Reflect.construct(AggregateError,[[]],n).v",
    )
}

#[test]
fn eval_passes_through_values_and_is_not_a_constructor() {
    check("let o={x:42};eval(o)===o&&eval(o).x");
    check("try{Promise.any.call(eval,[])}catch(e){e instanceof TypeError&&42}");
}

#[test]
fn try_returns_the_original_capability_even_for_promise_results() {
    check("let p=Promise.resolve(1);let q=Promise.try(()=>p);p!==q&&q instanceof Promise&&42");
    check(
        "class C extends Promise{};let p=C.resolve();let q=C.try(()=>p);p!==q&&q instanceof C&&42",
    );
}

#[test]
fn combinator_callbacks_survive_collection_and_ignore_second_calls() {
    for src in [
        "let out;let f=[];function C(exec){exec(v=>out=v,()=>{})}C.resolve=x=>({then(y,n){f.push(y,n)}});Promise.allSettled.call(C,[1,2]);f[3](2);f[2](0);f[0](40);f[1](0);out[0].value+out[1].reason",
        "let n=0;let f=[];function C(exec){exec(()=>{},e=>n=e.errors[0]+e.errors[1])}C.resolve=x=>({then(y,r){f.push(r)}});Promise.any.call(C,[1,2]);f[1](2);f[1](0);f[0](40);n",
        "let n=0;function C(f){f(v=>n=v.length,e=>n=0)}C.resolve=x=>({then(f){f(x)}});Promise.all.call(C,Array(42));n",
        "let n=0;function C(f){f(()=>{},e=>n+=e)}C.resolve=x=>x;let a={[Symbol.iterator](){return this},next(){return {get value(){throw 42}}},return(){n+=2}};Promise.any.call(C,a);n",
    ] {
        check(src)
    }
}

#[test]
fn promise_try_preserves_capability_order_and_abrupt_completion() {
    for source in [
        "let log='';class P extends Promise{constructor(f){log+='c';super(f)}}let p=P.resolve(1);log='';let q=P.try(()=>{log+='f';return p});if(log!=='cf'||p===q||!(q instanceof P))throw 1;42",
        "let n=0;function C(f){f(()=>{throw 1},e=>{if(e instanceof TypeError)n++})}let p=Promise.try.call(C,null);if(n!==1||!(p instanceof C))throw 1;42",
        "let n=0;function C(f){f(()=>{throw 42},()=>{n++})}try{Promise.try.call(C,()=>1);throw 1}catch(e){if(e!==42||n)throw 1}42",
    ] {
        check(source);
    }
}

#[test]
fn try_uses_private_argument_list_and_rejects_non_callable() {
    for source in [
        "let n=0;function C(exec){exec(v=>n=v,()=>n=0)};Object.defineProperty(Array.prototype,0,{set(){throw 1},configurable:true});Promise.try.call(C,x=>x,42);n",
        "let n=0;function C(exec){exec(v=>n=v,e=>n=e instanceof TypeError?42:0)};Promise.try.call(C,42);n",
    ] {
        check(source);
    }
}

#[test]
fn promise_try_preserves_callback_arguments_and_abrupt_completions() {
    for n in 0..=5 {
        let args = ",item".repeat(n);
        check(&format!(
            r#"
            let out=0,item={{}},order='';
            function C(exec){{order+='c'; exec(v=>{{order+='r';out=v}},()=>{{throw 1}})}}
            function callback(){{'use strict';order+='f';
                if(this!==undefined||arguments.length!=={n})throw 1;
                for(let i=0;i<{n};i++)if(arguments[i]!==item)throw 2;
                return 42;
            }}
            let p=Promise.try.call(C,callback{args});
            p instanceof C && order==='cfr' && out
        "#
        ));
        check(&format!(
            r#"
            let out=0,item={{}};
            function C(exec){{exec(()=>{{throw 1}},e=>{{if(e===item)out=42}})}}
            Promise.try.call(C,()=>{{throw item}}{args});
            out
        "#
        ));
    }
    for src in [
        "function C(f){f(v=>out=v,()=>{})}let out;Promise.try.call(C,Math.max,1,42,3);out",
        "function C(f){f(v=>out=v,()=>{})}let out;let f=((a,b)=>a+b).bind(null,40);Promise.try.call(C,f,2);out",
        "function C(f){f(v=>out=v,()=>{})}let out;let p=new Proxy(()=>0,{apply(t,r,a){return r===undefined&&a.length===2?42:0}});Promise.try.call(C,p,1,2);out",
        "let out=0;function C(f){f(()=>{},e=>out=e instanceof TypeError?42:0)}class X{}Promise.try.call(C,X);out",
    ] {
        check(src);
    }
}

#[test]
fn promise_try_borrows_traced_argument_ranges() {
    for src in [
        "let out;function C(f){f(v=>out=v,()=>{})}Promise.try.call(C,Math.max,...[1,2,3,4,42,5]);out",
        "let out;function C(f){f(v=>out=v,()=>{})}function f(...x){return x.length===7&&x[0]+x[6]}Promise.try.call(C,f.bind(null,40),1,2,3,4,5,2);out",
        "let out;function C(f){f(v=>out=v,()=>{})}let f=new Proxy(()=>0,{apply(t,r,a){return r===undefined&&a.length===5&&a[4]}});Promise.try.call(C,f,1,2,3,4,42);out",
        "let out;function C(f){f(v=>out=v,e=>out=e)}let cb=(a,b,c,d,e)=>{throw e};Reflect.apply(Promise.try,C,[cb,1,2,3,4,42]);out",
        "let out;function C(f){f(v=>out=v,()=>{})}function f(a,b,c,d,e){Promise.try.call(C,Math.max,1,2,3,4,e);return arguments[0]+out}Promise.try.call(C,f,2,2,3,4,40);out",
        "let out;function C(f){f(v=>out=v,e=>out=e instanceof TypeError?42:0)}let p=Proxy.revocable(()=>0,{});p.revoke();Promise.try.call(C,p.proxy,1,2,3,4,5);out",
        "let out;function C(f){f(v=>out=v,e=>out=e instanceof TypeError?42:0)}Promise.try.call(C,0,1,2,3,4,5);out",
    ] {
        check(src);
    }
}
