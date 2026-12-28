#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn ordered_bindings_and_defaults() {
    for src in [
        "let [a,b=a+2]=[40];b",
        "const [a=40,b=a+2]=[];b",
        "let [,a,,...b]=[1,40,3,2];a+b[0]",
        "let [a,...[b=2]]=[40];a+b",
        "let [a,...{length:n}]=[40,0,0];a+n",
        "var x=2;var [x=x+40]=[];x",
        "let x=1,[a=x,b=a+1]=[],c=a+b;c+39",
        "let [[a=41]=[],{x:b=a+1}={}]=[];b",
        "let [a=function(){},b=()=>42]=[];a.name==='a'&&b.name==='b'&&b()",
        "let n=42;let [a=(n=0),b=(n=1),c=(n=2)]=[null,false,0];n",
        "let [a,b,c]=['x',1,42];c",
        r"let [a,b]='\ud800\udc00x';a.length===2&&b==='x'&&42",
        "let [a=()=>b,b=42]=[];a()",
        "try {let [a=a]=[]}catch(e){e instanceof ReferenceError&&42}",
        "try {let [a=b,b=0]=[]}catch(e){e instanceof ReferenceError&&42}",
        "try {let [a]=[a]}catch(e){e instanceof ReferenceError&&42}",
        "let f;try{let [a=(f=()=>b),b=b]=[]}catch(e){}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "function f(){let [x,y=x+1]=arguments;return y}f(41)",
        "42;let []=[];let {}={}",
        "let n=0;for(let [i,j]=[40,2];i<42;i++)n=i+j-1;n",
    ] {
        check(src)
    }
}

#[test]
fn object_source_and_key_order() {
    for src in [
        "let {x,y=2}={x:40};x+y",
        "const {a:{x},b:[y]}={a:{x:20},b:[22]};x+y",
        "let {default:a,0:b,'#':c}={default:14,0:14,'#':14};a+b+c",
        r"let {'\ud800':x}={'\ud800':42};x",
        "let {__proto__:p}={};p===Object.prototype&&42",
        "let p={x:42};let {x}={__proto__:p};x",
        "let {0:c,length:n}='abc';c==='a'&&n*14",
        "let s=Symbol();let {[s]:n}={[s]:42};n",
        "let k='x';let {[k]:a,[a]:b}={x:'y',y:42};b",
        "let a={x:42};let {[(a=null,'x')]:b}=a;b",
        "let n=42;try{let {[(n=0)]:a}=null}catch(e){}n",
        "try{let {}=undefined}catch(e){e instanceof TypeError&&42}",
        "let n=0;let {a,b:a2}={get a(){n++;return 41},get b(){n++;return a+1}};n===2&&a2",
        "let n=0;const {[{toString(){n++;return 'x'}}]:z=41}={};z+n",
        "let {a:b=()=>42}={};b.name==='b'&&b()",
    ] {
        check(src)
    }
}

#[test]
fn nested_loops_and_fresh_headers() {
    for src in [
        "let n=0;for(let [x,y] of [[3,4],[5,6]])n+=x*y;n",
        "let a=[];for(const {x,y=x} of [{x:1},{x:41}])a.push(()=>y);a[0]()+a[1]()",
        "let a=[];for(var [x] of [[1],[21]])a.push(()=>x);a[0]()+a[1]()",
        "let n=0;for(let [a,b] in {xy:0})if(a==='x'&&b==='y')n=42;n",
        "for(let {0:a,length:b} in {ab:0})a==='a'&&b===2&&42",
        "let x=42;try{for(let [x] of [[x]]){}}catch(e){e instanceof ReferenceError&&x}",
        "let f;for(let [x] of (f=()=>x,[[0]])){}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "let n=0;for(const [x,...r] of [[1,2],[20,22]]){if(x<2)continue;n=x+r[0]}n",
    ] {
        check(src)
    }
}

#[test]
fn iterator_completion_and_exception_precedence() {
    for src in [
        "let n=0;let []={[Symbol.iterator](){return this},get next(){n=40},return(){n+=2;return {}}};n",
        "let n=0;let [,]={[Symbol.iterator](){return this},next(){return {get value(){n=-2}}},return(){n+=42;return {}}};n",
        "let n=0;let [,a=41,b,...r]={[Symbol.iterator](){return this},next(){n++;return {done:true}},return(){n=9}};b===undefined&&r.length===0&&n+a",
        "let i=0;let [x,y]={[Symbol.iterator](){return this},next(){this.next=null;return {value:20+2*i++}}};x+y",
        "let i=0;let [...r]={[Symbol.iterator](){return this},next(){return {done:i>=2,value:20+2*i++}},return(){throw 0}};r[0]+r[1]",
        "let n=42;try{let [a]={[Symbol.iterator](){return this},next(){throw 1},return(){n=0}}}catch(e){}n",
        "let n=42;try{let [a]={[Symbol.iterator](){return this},next(){return 1},return(){n=0}}}catch(e){}n",
        "let n=42;try{let [a]={[Symbol.iterator](){return this},next(){return {get done(){throw 0}}},return(){n=0}}}catch(e){}n",
        "let n=42;try{let [a]={[Symbol.iterator](){return this},next(){return {get value(){throw 0}}},return(){n=0}}}catch(e){}n",
        "let n=0;try{let [a=b,b]={[Symbol.iterator](){return this},next(){return {}},return(){n=42;throw 0}}}catch(e){e instanceof ReferenceError&&n}",
        "let n=0;try{let [a=b,b]={[Symbol.iterator](){return this},next(){return {}},get return(){n=42;throw 0}}}catch(e){e instanceof ReferenceError&&n}",
        "try{let []={[Symbol.iterator](){return this},return(){return 1}}}catch(e){e instanceof TypeError&&42}",
        "try{let []={[Symbol.iterator](){return this},return:1}}catch(e){e instanceof TypeError&&42}",
        "function it(v,k){return {[Symbol.iterator](){return this},next(){return {value:v}},return(){n=n*10+k;return {}}}}let n=0;let [[x]]=it(it(0,4),2);n",
        "function it(v,k){return {[Symbol.iterator](){return this},next(){return {value:v}},return(){n=n*10+k;throw 8}}}let n=0;try{for(let [{x}] of it(it(null,4),2)){}}catch(e){e instanceof TypeError&&n}",
        "let n=0;let b={[Symbol.iterator](){return this},next(){throw 1},return(){n=0}};try{let [[x]]={[Symbol.iterator](){return this},next(){return {value:b}},return(){n+=42;return {}}}}catch(e){}n",
    ] {
        check(src)
    }
}

#[test]
fn malformed_patterns_and_invalid_bindings() {
    for src in [
        "let {...r,x}={}",
        "let {...r,}={}",
        "let {...[a]}={}",
        "let {...{x}}={}",
        "let {...r=1}={}",
        "let [a,a]=[]",
        "const {x:a,y:a}={}",
        "let [a];",
        "var {};",
        "let [let]=[]",
        "const [a,...b,]=[]",
        "let [...r=1]=[]",
        "let [...a,b]=[]",
        "let [a.x]=[]",
        "let {0}={}",
        "let {true}={}",
        "let {a:b.c}={}",
        "let {x:}={}",
        "for(let [a]=[] of []){}",
        "for(let x,[a] of []){}",
        "for(var [a],[b] in {}){}",
        "for(const {a,a} of []){}",
        "'use strict';let {x:eval}={}",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}");
    }
}

#[test]
fn rest_excludes_before_read_and_snapshots_before_copy() {
    for src in [
        "let {x,...r}={x:40,y:2};!('x' in r)&&x+r.y",
        "let {...r}={x:42};r.x",
        "let n=0;let {x,...r}={get x(){n++;return 40},get z(){return 1}};x+n+r.z",
        "let k=Symbol(),s=Symbol();let {[k]:x,...r}={[k]:1,[s]:41};!(k in r)&&x+r[s]",
        "let n=0;let k={[Symbol.toPrimitive](){n++;return 'x'}};let {[k]:x,...r}={x:40,y:1};!('x' in r)&&n+x+r.y",
        "let {a:b,a:c,...r}={a:20,d:2};!('a' in r)&&b+c+r.d",
        "let {0:x,...r}='AB';x==='A'&&r[1]==='B'&&!('0' in r)&&42",
        "let {0:x,...r}=[40,2];!('length' in r)&&x+r[1]",
        "let {0:x,...r}=new Uint8Array([41,1]);x+r[1]",
        "let {__proto__:x,...r}={['__proto__']:42};!Object.hasOwn(r,'__proto__')&&x",
        "let obj={skip:40,get x(){delete this.y;this.z=1;return 2},y:1};let {skip,...r}=obj;!('y' in r)&&!('z' in r)&&r.x+skip",
        "let {toString:x,...r}={toString:0,constructor:42};r.constructor",
        "let n=0;for(const {x,...r} of [{x:40,y:2}])n=x+r.y;n",
        "let n=0;try{let [{x,...r}]={[Symbol.iterator](){return this},next(){return {value:{x:0,get z(){throw 2}}}},return(){n=40;return {}}}}catch(e){n+=e}n",
        "let {a:b,...r}={a:1,get x(){return b+40}};r.x+b",
        "if(false)let /*\n*/ {} 42",
        "for(let x of [])let\n{} 42",
    ] {
        check(src)
    }
}

#[test]
fn catch_parameters_have_their_own_environment() {
    for src in [
        "try{throw [40,2]}catch([a,b]){a+b}",
        "try{throw {x:40,y:2}}catch({x,...r}){x+r.y}",
        "try{throw [{}]}catch([{x=42}]){x}",
        "try{throw []}catch([x=40,y=x+2]){y}",
        "let n=40;try{throw []}catch([x=n+2]){let n=0;x}",
        "let n=42;try{throw {}}catch({a:f=()=>n}){let n=0;f()}",
        "let n='x';try{throw {x:42}}catch({[n]:x}){let n='y';x}",
        "let f;try{throw [40]}catch([a,g=()=>a]){a+=2;f=g}f()",
        "try{throw [0]}catch([a]){{let a=42;a}}",
        "let list=[];for(let i=20;i<=22;i+=2){try{throw [i]}catch([x]){list.push(()=>x)}}list[0]()+list[1]()",
        "try{try{throw []}catch([a=b,b]){0}}catch(e){e instanceof ReferenceError&&42}",
        "let n=0;try{try{throw null}catch({}){n++}finally{n=40}}catch(e){if(e instanceof TypeError)n+=2}n",
        "let n=0;try{throw {[Symbol.iterator](){return this},next(){return {value:40}},return(){n=2;return {}}}}catch([x]){x+n}",
        "try{throw {let:42}}catch({let}){let}",
        "try{throw {}}catch({x=42}){x}",
        "try{throw [42]}catch([x]){let y=x;y}",
    ] {
        check(src)
    }
    for src in [
        "try{}catch([a,a]){}",
        "try{}catch({x:a,y:a}){}",
        "try{}catch([a]){let a}",
        "try{}catch([a]){const a=1}",
        "try{}catch({x}){var x}",
        "try{}catch([a]){if(false){var a}}",
        "try{}catch([a]){var [a]=[]}",
        "try{}catch({...a}){let {x:a}={}}",
        "'use strict';try{}catch([arguments]){}",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}")
    }
}

#[test]
fn assignment_returns_rhs_and_preserves_references() {
    for src in [
        "let x;[x]=[42];x",
        "let n;({n=42}={});n",
        "let x;({n:x}={n:42});x",
        "let src=[42],before=src;let r=[src]=src;r===before&&src",
        "let a,b;[a,b]=[40,2];[a,b]=[b,a];b+a",
        "let a=[42],b;let t=([b]=a);t===a&&b",
        "let a,b;let r=([a]=[b]=[42]);r[0]===a&&b",
        "let a,b;[[a]=[40],{b=a+2}={}]=[];b",
        "let n;({n=function(){return 42}}={});n.name==='n'&&n()",
        "let k=Symbol(),x,r;({[k]:x,...r}={[k]:2,y:40});!(k in r)&&x+r.y",
        "let n,r;({a:n,...r}={a:40,b:2});r.b+n",
        "let o={},i=0;[o[i++]=42]=[];i===1&&o[0]",
        "let o={},i=0;({x:o[i++]=40,...o[i++]}={y:2});i===2&&o[1].y+o[0]",
        "let o={},r=o;[o.x=(o={},42)]=[];r.x",
        "let o={};[...o.x]=[42];o.x[0]",
        "let v;[...[v]]=[42];v",
        "let n;({x:[n]}={x:[42]});n",
        "let x;[x]/*]=*/=[42];x",
        "let x;({'\\'}':x}={'\\'}':42});x",
        "let x;[x=([x]=[42])[0]]=[];x",
        "let x;({__proto__:x,__proto__:x}={['__proto__']:42});x",
        "function f(){return 1}[f]=[()=>42];f()",
        "let x;function f(){[x]=[42]}f();x",
        "[loose]=[42];loose",
        "let a=40;1+([a]=[41])[0]",
        "const x=0;try{[x]=[1]}catch(e){e instanceof TypeError&&42}",
        "try{[x]=[0];let x}catch(e){e instanceof ReferenceError&&42}",
        "'use strict';try{[missing]=[0]}catch(e){e instanceof ReferenceError&&42}",
        "let o={};for([o.x] of [[41],[42]]){}o.x",
        "let x;for({x=42} of [{}]){}x",
        "let x,y;for([x,y] in {ab:0}){}x==='a'&&y==='b'&&42",
        "let x=0;for([x]=[40];x<42;x++){}x",
    ] {
        check(src)
    }
}

#[test]
fn assignment_order_and_abrupt_completion() {
    for src in [
        "let n=0,o={};[o[n++]]={[Symbol.iterator](){return this},next(){return {value:n+41}}};o[0]",
        "let n=0,o={};[o[n++]=41]={[Symbol.iterator](){return this},next(){return {done:true}}};o[0]+n",
        "let n=0,o={};[,o[n++]=41]=[];o[0]+n",
        "let n=0,o={};({a:o[n++]}={get a(){return n+41}});o[0]",
        "let n=0,o={};let k={toString(){n++;return 'x'}};({[k]:o[n++]}={get x(){return n+40}});o[1]",
        "let n=0,o={};({...o[n++]}={get x(){return n+41}});o[0].x",
        "let n=0;let o={set x(v){n+=v}};[o.x=42]=[];n",
        "let n=0,o={};[o.x]={[Symbol.iterator](){return this},next(){n++;return {get value(){return n+41}}}};o.x",
        "let n=0;let o={set x(v){throw v}};try{[o.x]={[Symbol.iterator](){return this},next(){return {value:40}},return(){n+=2;throw 1}}}catch(e){n+=e}n",
        "let n=0;function fail(){throw 40}try{[fail().x]={[Symbol.iterator](){return this},next(){n=100},return(){n+=2;return {}}}}catch(e){n+=e}n",
        "let n=0;function fail(){throw 42}try{[,fail().x]={[Symbol.iterator](){return this},next(){return {done:true}},return(){n++}}}catch(e){n+=e}n",
        "let o={};let c=0;for([o[c++]] of [[20],[22]]){}c===2&&o[0]+o[1]",
        "let n=0,o={set x(v){throw v}};try{for([o.x] of {[Symbol.iterator](){return this},next(){return {value:[40]}},return(){n+=2;return {}}}){}}catch(e){n+=e}n",
    ] {
        check(src)
    }
}

#[test]
fn reject_invalid_assignment_patterns() {
    for src in [
        "([a])=[1]",
        "([1]=[2])",
        "({a:1}={})",
        "([x+=1]=[])",
        "([a,...b,c]=[])",
        "([a,...b,]=[])",
        "([a,...b=1]=[])",
        "({...a,}={})",
        "({...{a}}={})",
        "({a.x}={})",
        "({[a]}={})",
        "({x(){}}={})",
        "({a:([b])}={})",
        "for([x]=[] of []){}",
        "'use strict';[eval]=[]",
        "'use strict';({arguments}={})",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}")
    }
}

#[test]
fn formal_slots_and_binding_order() {
    for src in [
        "function sum([a,b]){return a+b}sum([40,2])",
        "function f({n}){return n}f({n:42})",
        "function f(a,[b,c],{d},e){return a+b+c+d+e}f(2,[4,6],{d:10},20)",
        "function f({},{},[],{a},b){return a+b}f({},{},[],{a:22},20)",
        "function f([x=42]=[]){return x}f()",
        "let o={f({a,b=a+2}){return b}};o.f({a:40})",
        "(({n})=>n)({n:42})",
        "((a=40,/* ) */[b=a+2]=[])=>b)()",
        "((x=')', {n=42}={})=>n)()",
        "let n=0;let o={set x([a]){n=a}};o.x=[42];n",
        "function f({n}={n:42}){return n}f()",
        "function f(x,...[a,b]){return x+a+b}f(20,20,2)",
        "function f([a,b],{x=3},y=0){}f.length+40",
        "function f([a,b],{x=3},...rest){}f.length+40",
        "function f([a,b],{x=3}){}f.length+40",
        "function f(...{length:n,1:a}){return a+n}f(9,40)",
        "function f([a],...[b=2]){return a+b}f([40])",
        "function f({[k]:a},[b=a+2]){return b}let k='x';f({x:40},[])",
        "let k=0;function f({[k++]:a=40,[k++]:b=a,...r},c=k){return b+c}f({})",
        "let o={x:42,f({z=this.x}){return z}};o.f({})",
        "function F([a,b]){this.x=a+b}new F([40,2]).x",
        "let f=function([a,{b}]){return a+b};f.apply(null,[[40,{b:2}]])",
        "let f=([a,...x])=>a+x[0];f.call(null,[40,2])",
        "function f({a=()=>0},[b=function(){}]){return a.name==='a'&&b.name==='b'&&42}f({},[])",
    ] {
        check(src)
    }
}

#[test]
fn formal_scope_and_arguments() {
    for src in [
        "let n=40;function f({x=n},y=x+2){var n=9;return y}f({})",
        "function f([a],b){b=0;return a+arguments[1]}f([40],2)",
        "function f([a],b){arguments[1]=0;return a+b}f([40],2)",
        "function f([x]){try{return arguments.callee}catch(e){return e instanceof TypeError&&42}}f([1])",
        "function f([x]=[1],z=arguments[0]){return z===undefined&&42}f()",
        "function f({n=40,g=()=>n}){n+=2;return g}f({})()",
        "function f([x=40,g=()=>x]){var x=2;return g()+x}f([])",
        "function f([x=1,g=()=>x],a=(x=42)){return g()}f([])",
        "function f({g=()=>a},a){return g}f({},42)()",
        "function f([x=40,g=()=>++x],y=g()){var x;return x+1}f([])",
        "function f({g=()=>arguments[1]}){let arguments=1;return g}f({},42)()",
        "function f([arguments]){return arguments}f([42])",
        "let n=42;function f({g=()=>n}){var n=0;return g}f({})()",
        "function f([x=y,y=0]){}try{f([])}catch(e){if(e instanceof ReferenceError)42}",
        "function f([a]=[a]){}try{f()}catch(e){if(e instanceof ReferenceError)42}",
        "function f([g=()=>a,a=g()]){}try{f([])}catch(e){if(e instanceof ReferenceError)42}",
        "function f([g=()=>r[1]],...r){return g}f([],0,42)()",
    ] {
        check(src)
    }
}

#[test]
fn formal_cleanup_before_body() {
    for src in [
        "let n=0;function f([x]){return n+x}f({[Symbol.iterator](){return this},next(){return {value:40}},return(){n+=2;return {}}})",
        "let n=0;function f([x=x]){n=0}try{f({[Symbol.iterator](){return this},next(){return {}},return(){n+=40;return {}}})}catch(e){if(e instanceof ReferenceError)n+=2}n",
        "let n=0;function f({x},y=(n=1)){n=2}try{f(null)}catch(e){if(e instanceof TypeError)n+=42}n",
        "let n=0;function f([x]){n=1}try{f({[Symbol.iterator](){return this},next(){throw 42},return(){n=1;return {}}})}catch(e){n+=e}n",
        "let n=0;function f([x]){n=1}try{f({[Symbol.iterator](){return this},next(){return {value:5}},return(){throw 42}})}catch(e){n+=e}n",
    ] {
        check(src)
    }
}

#[test]
fn reject_conflicting_or_invalid_formals() {
    for src in [
        "function f([a],a){}",
        "function f(a,{x:a}){}",
        "function f({a},...a){}",
        "function f([x,x]){}",
        "function f([a]){let a}",
        "function f({a}){const a=2}",
        "function f({}){'use strict'}",
        "([x])=>{'use strict'}",
        "'use strict';function f({eval}){}",
        "function f([x.y]){}",
        "function f(...[x]=[]){}",
        "function f(...[x],a){}",
        "({set x([a],b){}})",
        "({get x({a}){}})",
        "([a],a)=>0",
        "({a})\n=>a",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}");
    }
}

#[test]
fn reuse_consumed_inputs_without_losing_arguments() {
    // This activation fits in the register window only if the 160 incoming
    // arguments can also hold their single-name bindings.
    let formals = (0..160)
        .map(|i| format!("[x{i}]"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..160)
        .map(|i| format!("[{i}]"))
        .collect::<Vec<_>>()
        .join(",");
    let src = format!("function f({formals}){{return x159-x117}}f({args})");
    let script = ruvex_engine::compile_script(&src).unwrap();
    assert!(script.functions()[1].slots < 180);
    check(&src);
    for src in [
        "function f([a,b,c],x,y,z){return a+b+c+x+y+z}f([1,2,3],4,5,27)",
        "function f({},[a,b,c],{},x,y){return a+b+c+x+y}f({},[1,2,3],{},4,32)",
        "function f(x,[a,b,c],y,...[z=27]){return a+b+c+x+y+z}f(4,[1,2,3],5)",
        "function f(x,[a,b,c],y,...[z]){return a+b+c+x+y+z}f(4,[1,2,3],5,27)",
        "function f([a,b],x=2,y=x+1,z=4){return a+b+x+y+z}f([10,23])",
        "function f([a,b],c){return arguments[0][1]+arguments[1]+a}f([1,2],39)",
    ] {
        check(src)
    }
}

#[test]
fn array_prefix_reads_and_reentry() {
    for src in [
        "function f([a,b]){return a+b}f([40,2])",
        "let [x,,y]=[39,0,3];x+y",
        "let a=[20,1];function f([x,y]){return x+y}let t=f(a);a[0]=19;a[1]=2;t+f(a)",
        "function f([a,b]){return ()=>a+b}f([30,12])()",
        "let n=0,p=Object.getPrototypeOf([].values());p.return=function(){n+=2;return {}};let [x]=[40];delete p.return;n+x",
        "let v=0,p=Object.getPrototypeOf(Object.getPrototypeOf([].values()));p.return=function(){v=2;return {}};let [x]=[40];delete p.return;v+x",
        "let n=40;Object.prototype.return=function(){n+=2;return {}};let [a]=[1];delete Object.prototype.return;n",
        "let n=0,p=Object.getPrototypeOf([].values());Object.defineProperty(p,'return',{get(){n=2},configurable:true});let [x]=[40];delete p.return;x+n",
    ] {
        check(src)
    }
}

#[test]
fn observe_iterator_lookup_and_early_close() {
    for src in [
        "let n=0,p=Object.getPrototypeOf([].values());p.return=function(){throw 42};try{let [a]=[1]}catch(e){n=e}delete p.return;n",
        "let p=Object.getPrototypeOf([].values()),next=p.next;p.next=function(){return {value:21}};let [x,y]=[3,4];p.next=next;x+y",
        "let a=[20,1];function f([x,y]){return x+y}let n=f(a);a[Symbol.iterator]=function(){return [2,19].values()};n+f(a)",
        "let p=Array.prototype,k=Symbol.iterator,o=p[k];p[k]=function(){return [40,2].values()};let [a,b]=[11,12];p[k]=o;a+b",
        "let p=Array.prototype,k=Symbol.iterator,o=p[k],n=0;delete p[k];try{let [a]=[1]}catch(e){if(e instanceof TypeError)n=42}p[k]=o;n",
        "let a=[0];Object.setPrototypeOf(a,{[Symbol.iterator](){return [42].values()}});let [x]=a;x",
        "let a=[0],n=0;Object.defineProperty(a,Symbol.iterator,{get(){n++;return function(){return [41].values()}}});let [x]=a;n+x",
        "let a=[1,2];Object.defineProperty(a,'0',{get(){a.length=1;return 42}});let [x,y]=a;y===undefined&&x",
    ] {
        check(src)
    }
}

#[test]
fn indexed_access_and_late_mutation() {
    for src in [
        "let p=Array.prototype;p[1]=2;let [a,b]=[40,,];delete p[1];a+b",
        "let a=[undefined,0];let [x=(a[1]=21),y]=a;x+y",
        "let a={};Object.defineProperty(a,'255',{get:function(){return this.x+arguments.length}.bind({x:42})});a[255]",
        "let o=Object.create({get 255(){return this.n+arguments.length}});o.n=42;o[255]",
        "let a={},n=0;Object.defineProperty(a,'2',{get(){throw 42}});try{a[2]}catch(e){n=e}n",
        "let a=[20],n=0;function f([x]){return x}let t=f(a);Object.prototype.return=function(){n=2;return {}};let u=f(a);delete Object.prototype.return;t+u+n",
        "let p=Object.getPrototypeOf([].values()),n=0,q=Object.getPrototypeOf(p);Object.setPrototypeOf(p,{return(){n++;return {}}});let [a]=[41];Object.setPrototypeOf(p,q);a+n",
        "let a=[40,2],n=0;Object.defineProperty(a,0,{get(){n++;return 39}});let [x,y]=a;n+x+y",
    ] {
        check(src)
    }
}

#[test]
fn dense_binding_allocations_match_iterator_lowering() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    fn allocations(count: u32, setup: &str) -> u64 {
        let src = format!(
            "{setup} function add([a,b]){{return a+b}} let a=[40,2],s=0;for(let i=0;i<{count};i++)s+=add(a);s"
        );
        let p = compile_script(&src).unwrap();
        let mut task = Task::start(&p, 1 << 18).unwrap();
        assert_eq!(
            task.resume(&mut 50_000),
            Progress::Done(Value::Number(f64::from(count) * 42.))
        );
        task.heap_stats().allocations
    }
    for setup in [
        "",
        "Object;",
        "Symbol.iterator;",
        "[].values().next();",
        "Iterator.prototype;",
    ] {
        // Ordinary iteration allocates an iterator and two step results per call.
        let extra = if cfg!(feature = "disable-array-prefix") {
            63 * 3
        } else {
            0
        };
        assert_eq!(
            allocations(1, setup) + extra,
            allocations(64, setup),
            "{setup}"
        );
    }
}

#[test]
fn shadowed_formals_and_sibling_captures() {
    for src in [
        "let x=40;function take(){return x}function skip([x]){return ()=>x}take()+skip([2])()",
        "let x=40;function skip([x]){return ()=>x}function take(){return ()=>x}skip([2])()+take()()",
        "let x=40;function f(a=()=>x){var x=0;return a}function g([x]){return x}f()()+g([2])",
        "let x=40;function f([x],g=()=>x){x++;return g}x+f([1])()",
        "let x=41;function f([a,b,c,d,x]){return ()=>x}x+f([0,1,2,3,1])()",
        "let x=40;function f([x]){return ()=>{x++;return x}}let g=f([1]);x+g()",
        "let x=40;function f([a,b,c,d,e]){return ()=>a+x}f([2,0,0,0,0])()",
        "let x=42;function f([a=x,x]){}try{f([])}catch(e){e instanceof ReferenceError&&x}",
    ] {
        check(src)
    }
}

#[test]
fn prefix_and_numeric_read_instruction_boundaries() {
    use ruvex_bytecode::Op;
    use ruvex_engine::compile_script;
    let contains = |source: &str, opcode| {
        let p = compile_script(source).unwrap();
        (0..p.words().len()).any(|pc| p.at(pc).unwrap().op == opcode)
    };
    for src in [
        "let [x]=[42];x",
        "function f([x,y]){return x+y}f([40,2])",
        "let [,,,,,,,,,,,,,,,x]=[1];x",
    ] {
        assert_eq!(
            contains(src, Op::ArrayPrefix),
            !cfg!(feature = "disable-array-prefix")
        );
        assert!(contains(src, Op::IteratorKey));
    }
    for src in [
        "let [,,,,,,,,,,,,,,,,x]=[1];x",
        "let [x=42]=[];x",
        "let [...x]=[42];x",
        "let x;[x]=[42];x",
        "let [{x}]=[{x:42}];x",
    ] {
        assert!(!contains(src, Op::ArrayPrefix));
        assert!(contains(src, Op::IteratorKey));
    }
    for (key, expected) in [
        ("0", true),
        ("255", true),
        ("256", false),
        ("1n", false),
        ("1.1", false),
    ] {
        assert_eq!(
            contains(&format!("let a=[];a[{key}]"), Op::GetIndex),
            expected
        );
    }
    for src in [
        "let o={};o[256]=42;o[256]",
        "let o={};o[255]=42;o[255]",
        "let n=0;try{null[255]}catch(e){if(e instanceof TypeError)n=42}n",
        "let x='42';x[0]*10+ +x[1]",
        "let a=[42];function f(){return arguments[0]}f(a[0])",
        "let o={get 0(){let x=[41];return x[0]+this.y}};o.y=1;o[0]",
    ] {
        check(src)
    }
}

#[test]
fn immediate_names_retain_utf16_and_getter_semantics() {
    for src in [
        "let o={n:42,get v(){return this.n+arguments.length}};o.v",
        "let o={n:42,get v(){return this.n+arguments.length}};let {v}=o;v",
        "let n=0;let o={get x(){n++;return 41}};let {x,...r}=o;x+n",
        "let x=0;let o={get v(){x++;return 41}};let n=o['v'];n+x",
        "let f=function(){return this.x+arguments.length};let o={};Object.defineProperty(o,'v',{get:f.bind({x:42})});o.v",
        r"let o={'\ud800':42};o['\ud800']",
        r"let o={ab:42};o['a\u0062']",
        "let x=0;try{let {v}={get v(){throw 42}}}catch(e){x=e}x",
        "let o=Object.create({get v(){return this.x}});o.x=42;o.v",
        "let o={x:41};let key='x',r=o[key];o.x++;o.x",
    ] {
        check(src)
    }
    let source = format!("let a={{x:42}};{}a.x", "a.x;".repeat(260));
    let program = ruvex_engine::compile_script(&source).unwrap();
    let contains = |op| (0..program.words().len()).any(|i| program.at(i).unwrap().op == op);
    assert!(contains(ruvex_bytecode::Op::GetLiteral));
    let x = [u16::from(b'x')];
    assert_eq!(
        program
            .strings()
            .iter()
            .filter(|s| s.as_slice() == x)
            .count(),
        1
    );
    check(&source);

    // Use distinct names to force the wide-key fallback even with pooling.
    let reads = (0..260).map(|i| format!("a.x{i};")).collect::<String>();
    let source = format!("let a={{x:42}};{reads}a.x");
    let program = ruvex_engine::compile_script(&source).unwrap();
    let contains = |op| (0..program.words().len()).any(|i| program.at(i).unwrap().op == op);
    assert!(contains(ruvex_bytecode::Op::GetLiteral));
    assert!(contains(ruvex_bytecode::Op::Get));
    check(&source);
}

#[test]
fn preserve_the_update_reference_without_recoercing_literal_names() {
    use ruvex_bytecode::Op;
    use ruvex_engine::compile_script;
    for src in [
        "let o={x:40};o.x+=2;o.x",
        "let o={x:41};o['x']++;o.x",
        r"let o={a:41};++o['\u0061']",
        "let o={x:40},a=o;o.x+=(o={x:0},2);a.x+o.x",
        "let n=0;try{null.x+=(n=1)}catch(e){if(e instanceof TypeError)n+=42}n",
    ] {
        check(src);
        let p = compile_script(src).unwrap();
        assert!(
            !(0..p.words().len())
                .any(|pc| matches!(p.at(pc).unwrap().op, Op::ToKey | Op::ReferenceKey))
        );
    }
    // Separate property definitions have their own conversion instructions.
    check("let n=0,o={get x(){n++;return 40},set x(v){n+=v}};o.x++;n");
    check("let n=0,k={toString(){n++;return 'x'}},o={x:40};o[k]++;o.x+n");
    check("let o={0:41};o[0]++;o[0]");
    check(
        "let n=0,k={toString(){n++;return 'x'}};try{null[k]++}catch(e){if(e instanceof TypeError)n+=42}n",
    );
}

#[test]
fn pooled_names_compare_utf16_units_without_normalization() {
    let src = r"let a={ab:1,'\ud800':2,'\ud801':39};a['a\u0062']+a['\ud800']+a['\ud801']";
    let program = ruvex_engine::compile_script(src).unwrap();
    for key in [&[97u16, 98][..], &[0xd800], &[0xd801]] {
        assert_eq!(
            program
                .strings()
                .iter()
                .filter(|s| s.as_slice() == key)
                .count(),
            1
        );
    }
    check(src);
}
