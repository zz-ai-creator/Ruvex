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
