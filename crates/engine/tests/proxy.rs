#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn reads_stop_at_the_first_descriptor_or_proxy() {
    for source in [
        "let n=0,p=new Proxy({},{get(t,k,r){n++;return r===a&&k==='x'?41:0}});let a=Object.create(Object.create(p));a.x+n",
        "let p=new Proxy({},{get(){throw 1}});let a=Object.create(p);Object.defineProperty(a,'x',{value:42});a.x",
        "let p=new Proxy({},{get(){throw 1}});let a=Object.create(p);Object.defineProperty(a,'x',{get(){return this===b?42:0}});let b=Object.create(a);b.x",
        "let p=new Proxy({},{get(){throw 1}});let a=new Uint8Array(1);Object.setPrototypeOf(a,p);a[3]===undefined&&a['-0']===undefined?42:0",
        "let n=0,p=new Proxy({},{get(t,k,r){n++;return k==='3'&&r===a?41:0}});let a=Object.create(p);a[3]+n",
        "let n=0;let k={toString(){n++;return 'x'}};let p=new Proxy({},{get(t,k){n++;return k==='x'?40:0}});let a=Object.create(p);a[k]+n",
        "let p=Proxy.revocable({},{}),a=Object.create(p.proxy);p.revoke();let v=0;try{a.x}catch(e){if(e instanceof TypeError)v=42}v",
    ] {
        check(source);
    }
}

#[test]
fn writes_stop_at_the_first_descriptor_or_proxy() {
    for source in [
        "let n=0,p=new Proxy({},{set(t,k,v,r){n++;return r===a&&v===41&&k==='x'}});let a=Object.create(Object.create(p));let v=(a.x=41);n+v",
        "let n=0,p=new Proxy({},{set(t,k,v,r){n+=r===a&&k==='x'?v:0;return true}});let a=Object.create(p);a.x=42;n",
        "let p=new Proxy({},{set(){throw 1}});let a=Object.create(p);Object.defineProperty(a,'x',{value:0,writable:true});a.x=42;a.x",
        "let p=new Proxy({},{set(){throw 1}});let a=Object.create(p),n=0;Object.defineProperty(a,'x',{set(v){if(this===b)n=v}});let b=Object.create(a);b.x=42;n",
        "let p=new Proxy({},{set(){throw 1}});let a=new Uint8Array(1);Object.setPrototypeOf(a,p);a[3]=5;a['-0']=7;a[0]=42;a[0]",
        "let n=0,p=new Proxy({},{set(){n++;return false}});let a=Object.create(p);a.x=1;try{(function(){'use strict';a.x=2})()}catch(e){if(e instanceof TypeError)n+=40}n",
        "let n=0,p=new Proxy({},{set(t,k,v,r){Object.setPrototypeOf(r,null);n++;return true}});let a=Object.create(p);a.x=3;a.x=41;n+a.x",
        "let n=0;let k={toString(){n++;return 'x'}};let p=new Proxy({},{set(t,k,v){n+=k==='x'?v:0;return true}});let a=Object.create(p);a[k]=41;n",
        "let p=Proxy.revocable({},{}),a=Object.create(p.proxy);p.revoke();let v=0;try{a.x=1}catch(e){if(e instanceof TypeError)v=42}v",
    ] {
        check(source);
    }
}

#[test]
fn proxy_construction() {
    check("typeof new Proxy({},{})==='object'&&typeof Proxy.prototype==='undefined'?42:0");
}

#[test]
fn proxy_requires_new() {
    check("let n=0;try{Proxy({},{})}catch(e){if(e instanceof TypeError)n=42}n");
}

#[test]
fn proxy_requires_objects() {
    check("let n=0;try{new Proxy(null,{})}catch(e){if(e instanceof TypeError)n=42}n");
}

#[test]
fn proxy_ordinary_read() {
    check("new Proxy({x:42},{}).x");
}

#[test]
fn proxy_trap_this() {
    check(
        "let h={get(t,k,r){return this===h&&r===p&&k==='x'?t.x:0}};let p=new Proxy({x:42},h);p.x",
    );
}

#[test]
fn proxy_get_key_object() {
    check(
        "let n=0;let p=new Proxy({},{get(t,k){return k==='x'?41:0}});p[{toString(){n++;return 'x'}}]+n",
    );
}

#[test]
fn proxy_indexed_key() {
    check("new Proxy({},{get(t,k){return k==='1'?42:0}})[1]");
}

#[test]
fn proxy_symbol_key() {
    check("let k=Symbol();new Proxy({},{get(t,v){return v===k?42:0}})[k]");
}

#[test]
fn proxy_write() {
    check("let t={};let p=new Proxy(t,{set(a,k,v,r){a[k]=v+1;return true}});p.x=41;t.x");
}

#[test]
fn proxy_forward_write() {
    check("let t={};let p=new Proxy(t,{});p.x=42;t.x");
}

#[test]
fn proxy_strict_write() {
    check(
        "'use strict';let r=0;try{new Proxy({},{set(){return false}}).x=1}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_has() {
    check("'x' in new Proxy({},{has(t,k){return k==='x'}})?42:0");
}

#[test]
fn proxy_delete() {
    check(
        "let t={x:1};let p=new Proxy(t,{deleteProperty(o,k){return delete o[k]}});delete p.x&&!('x' in t)?42:0",
    );
}

#[test]
fn proxy_own_keys() {
    check("let p=new Proxy({},{ownKeys(){return ['x','y']}});Reflect.ownKeys(p)[1]==='y'?42:0");
}

#[test]
fn proxy_descriptor() {
    check(
        "let p=new Proxy({},{getOwnPropertyDescriptor(){return {value:42,configurable:true}}});Reflect.getOwnPropertyDescriptor(p,'x').value",
    );
}

#[test]
fn proxy_define() {
    check(
        "let v=0;let p=new Proxy({},{defineProperty(t,k,d){v=d.value;return true}});Reflect.defineProperty(p,'x',{value:42})?v:0",
    );
}

#[test]
fn proxy_prototype() {
    check("let a={v:42};Reflect.getPrototypeOf(new Proxy({},{getPrototypeOf(){return a}})).v");
}

#[test]
fn proxy_set_prototype() {
    check(
        "let r=0;let p=new Proxy({},{setPrototypeOf(t,v){r=v.x;return true}});Reflect.setPrototypeOf(p,{x:42})?r:0",
    );
}

#[test]
fn proxy_extensible() {
    check("Reflect.isExtensible(new Proxy({},{isExtensible(){return true}}))?42:0");
}

#[test]
fn proxy_prevent_extensions() {
    check("!Reflect.preventExtensions(new Proxy({},{preventExtensions(){return false}}))?42:0");
}

#[test]
fn proxy_revocation() {
    check(
        "let r=Proxy.revocable({x:1},{}),n=0;r.revoke();r.revoke();try{r.proxy.x}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_call_receiver() {
    check("function f(n){return this.x+n}let p=new Proxy(f,{});p.call({x:40},2)");
}

#[test]
fn proxy_apply() {
    check("let p=new Proxy(function(){},{apply(t,r,a){return a[0]+a[1]}});p(40,2)");
}

#[test]
fn proxy_construct() {
    check("function F(n){this.n=n}let p=new Proxy(F,{});new p(42).n");
}

#[test]
fn proxy_construct_trap() {
    check(
        "function F(){}let p=new Proxy(F,{construct(t,a,n){return {x:n===p?a[0]:0}}});new p(42).x",
    );
}

#[test]
fn proxy_array_brand() {
    check("Array.isArray(new Proxy([],{}))?42:0");
}

#[test]
fn proxy_revoked_array() {
    check(
        "let r=Proxy.revocable([],{}),n=0;r.revoke();try{Array.isArray(r.proxy)}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_frozen_get() {
    check(
        "let r=0;let p=new Proxy(Object.freeze({x:1}),{get(){return 2}});try{p.x}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_frozen_set() {
    check(
        "let r=0;let p=new Proxy(Object.freeze({x:1}),{set(){return true}});try{p.x=2}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_missing_trap() {
    check("let p=new Proxy({x:42},{get:null});Reflect.get(p,'x')");
}

#[test]
fn proxy_handler_getter() {
    check("let n=0;let p=new Proxy({x:41},{get get(){n++;return (t,k)=>t[k]}});p.x+n");
}

#[test]
fn proxy_throw_getter() {
    check("let n=0;let p=new Proxy({},{get get(){throw 42}});try{p.x}catch(e){n=e}n");
}

#[test]
fn proxy_revoked_callable() {
    check(
        "let r=Proxy.revocable(function(){},{});r.revoke();let n=0;try{r.proxy()}catch(e){if(e instanceof TypeError)n=42}typeof r.proxy==='function'?n:0",
    );
}

#[test]
fn proxy_revoked_construct() {
    check(
        "let r=Proxy.revocable(function(){},{});r.revoke();let n=0;try{new r.proxy()}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_revoking_getter() {
    check(
        "let r=Proxy.revocable({x:40},{get get(){r.revoke();return t=>t.x}});let n=r.proxy.x;try{r.proxy.x}catch(e){if(e instanceof TypeError)n+=2}n",
    );
}

#[test]
fn proxy_revoking_forward() {
    check("let r=Proxy.revocable({x:42},{get get(){r.revoke();return null}});r.proxy.x");
}

#[test]
fn proxy_revocable_lengths() {
    check(
        "let r=Proxy.revocable({},{});Proxy.length===2&&Proxy.revocable.length===2&&r.revoke.name===''&&r.revoke.length===0?42:0",
    );
}

#[test]
fn proxy_prototype_forwarding() {
    check("let t={get x(){return this.n}};Reflect.get(new Proxy(t,{}),'x',{n:42})");
}

#[test]
fn proxy_define_forward() {
    check("let n=0;let p=new Proxy({},{defineProperty(t,k,d){n=d.value;return true}});p.x=42;n");
}

#[test]
fn proxy_define_normalized() {
    check(
        "let p=new Proxy({},{defineProperty(t,k,d){return d.writable===true&&Object.getPrototypeOf(d)===Object.prototype&&!('get' in d)}});Reflect.defineProperty(p,'x',{writable:1})?42:0",
    );
}

#[test]
fn proxy_strict_delete() {
    check(
        "'use strict';let n=0;try{delete new Proxy({},{deleteProperty(){return false}}).x}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_trap_non_callable() {
    check("let n=0;try{new Proxy({},{get:1}).x}catch(e){if(e instanceof TypeError)n=42}n");
}

#[test]
fn proxy_nonconstructor() {
    check(
        "let n=0;try{new (new Proxy(()=>0,{construct(){return {}}}))()}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_construct_primitive() {
    check(
        "let n=0;try{new (new Proxy(function(){},{construct(){return 1}}))()}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_new_target() {
    check("function F(){this.n=new.target}let p=new Proxy(F,{});new p().n===p?42:0");
}

#[test]
fn proxy_new_target_getter() {
    check(
        "function F(){this.n=new.target}let p=new Proxy(F,{get(t,k){return {v:42}}});let r=new p();r.n===p?r.v:0",
    );
}

#[test]
fn proxy_alternate_proxy() {
    check(
        "function F(){this.x=new.target}let p=new Proxy(function(){},{get(){return {v:42}}});let r=Reflect.construct(F,[],p);r.x===p?r.v:0",
    );
}

#[test]
fn proxy_trap_not_replaced() {
    check("let p=new Proxy({x:42},{});Reflect.get=()=>0;p.x");
}

#[test]
fn proxy_reentrant_keys() {
    check(
        "let n=0;let p=new Proxy({},{ownKeys(){return {get length(){n++;return 1},get 0(){n++;return 'x'}}}});Reflect.ownKeys(p)[0]==='x'?40+n:0",
    );
}

#[test]
fn proxy_duplicate_keys() {
    check(
        "let n=0;try{Reflect.ownKeys(new Proxy({},{ownKeys(){return ['x','x']}}))}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_frozen_missing_keys() {
    check(
        "let n=0;try{Object.keys(new Proxy(Object.freeze({x:1}),{ownKeys(){return []}}))}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_symbol_keys() {
    check(
        "let s=Symbol();let p=new Proxy({},{ownKeys(){return ['a',s]}});Object.getOwnPropertySymbols(p)[0]===s&&Object.getOwnPropertyNames(p)[0]==='a'?42:0",
    );
}

#[test]
fn proxy_key_filter() {
    check(
        "let p=new Proxy({x:1,y:2},{ownKeys(){return ['y','x']},getOwnPropertyDescriptor(t,k){return {configurable:true,enumerable:k==='y'}}});let a=Object.keys(p);a.length===1&&a[0]==='y'?42:0",
    );
}

#[test]
fn proxy_nonextensible_property() {
    check(
        "let n=0;try{Reflect.has(new Proxy(Object.preventExtensions({x:1}),{has(){return false}}),'x')}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_descriptor_invariant() {
    check(
        "let n=0;try{Object.getOwnPropertyDescriptor(new Proxy({},{getOwnPropertyDescriptor(){return {value:1}}}),'x')}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_nonextensible_keys() {
    check(
        "let n=0;try{Reflect.ownKeys(new Proxy(Object.preventExtensions({}),{ownKeys(){return ['x']}}))}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_frozen_signed_zero() {
    check(
        "let n=0;try{new Proxy(Object.freeze({x:-0}),{get(){return 0}}).x}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_descriptor_conversion() {
    check(
        "let n=0;let p=new Proxy({},{getOwnPropertyDescriptor(){return {get value(){n++;return 41},configurable:true}}});Object.getOwnPropertyDescriptor(p,'x').value+n",
    );
}

#[test]
fn proxy_call_retrieval() {
    check(
        "let n=0;let p=new Proxy(function(){},{get apply(){n++;return function(t,r,a){return this.v+a[0]}},v:40});p(1)+n",
    );
}

#[test]
fn proxy_call_forwarded() {
    check("let p=new Proxy(Math.max,{});Reflect.apply(p,{},[1,42])");
}

#[test]
fn proxy_bind_callable() {
    check("let p=new Proxy(function(a,b){return a+b},{});p.bind(null,1)(41)");
}

#[test]
fn proxy_revoked_ordering() {
    check(
        "let n=0;let p=Proxy.revocable({},{});p.revoke();try{Reflect.get(p.proxy,{toString(){n++;return 'x'}})}catch(e){if(e instanceof TypeError)n+=41}n",
    );
}

#[test]
fn proxy_set_receiver() {
    check("let a={},p=new Proxy(a,{});Reflect.set({x:1},'x',42,p)?a.x:0");
}

#[test]
fn proxy_setter_fallback() {
    check("let a={set x(v){this.y=v}};let p=new Proxy(a,{});p.x=42;a.y");
}

#[test]
fn proxy_spread_isolation() {
    check("function f(a,b){return a+b}let p=new Proxy({x:40},{});f(...[p.x,2])");
}

#[test]
fn proxy_get_prototype() {
    check("let p=new Proxy({get x(){return this.y}},{});let o=Object.create(p);o.y=42;o.x");
}

#[test]
fn proxy_inherited_write() {
    check(
        "let n=0;let p=new Proxy({},{set(t,k,v,r){n=r===o?v:0;return true}});let o=Object.create(p);o.x=42;n",
    );
}

#[test]
fn proxy_has_prototype() {
    check("let p=new Proxy({},{has(){return true}});'extra' in Object.create(p)?42:0");
}

#[test]
fn proxy_read_shadow() {
    check(
        "let p=new Proxy({},{get(){throw 0}});let o=Object.create(p);Object.defineProperty(o,'x',{value:42});o.x",
    );
}

#[test]
fn proxy_instance_trap() {
    check(
        "function F(){}let p=new Proxy({},{getPrototypeOf(){return F.prototype}});p instanceof F?42:0",
    );
}

#[test]
fn proxy_instance_constructor() {
    check("function F(){}let p=new Proxy(F,{});new p() instanceof p?42:0");
}

#[test]
fn proxy_has_own_methods() {
    check("let p=new Proxy({x:42},{});p.hasOwnProperty('x')&&p.propertyIsEnumerable('x')?p.x:0");
}

#[test]
fn proxy_tag_array() {
    check("Object.prototype.toString.call(new Proxy([],{}))==='[object Array]'?42:0");
}

#[test]
fn proxy_tag_revoke() {
    check(
        "let p=Proxy.revocable([],{get(){p.revoke()}});Object.prototype.toString.call(p.proxy)==='[object Array]'?42:0",
    );
}

#[test]
fn proxy_for_in() {
    check("let p=new Proxy([40,2],{enumerate(){throw 0}});let n=0;for(let k in p){n+=p[k]}n");
}

#[test]
fn proxy_for_in_keys() {
    check(
        "let a={z:1,x:1};let p=new Proxy(a,{ownKeys(){return ['z','x']}});let n='';for(let k in p){n+=k;delete p.x}n==='z'?42:0",
    );
}

#[test]
fn proxy_for_in_inherited() {
    check("let p=new Proxy({x:42},{});let r=Object.create(p);let n=0;for(let k in r)n+=r[k];n");
}

#[test]
fn proxy_sealed_target() {
    check(
        "let t={x:42},p=new Proxy(t,{});Object.seal(p)===p&&Object.isSealed(t)&&Object.isSealed(p)?p.x:0",
    );
}

#[test]
fn proxy_frozen_target() {
    check(
        "let t={x:42},p=new Proxy(t,{});Object.freeze(p)===p&&Object.isFrozen(t)&&Object.isFrozen(p)?p.x:0",
    );
}

#[test]
fn proxy_seal_reject() {
    check(
        "let r=0;try{Object.seal(new Proxy({a:1},{defineProperty(){return false}}))}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_descriptors() {
    check("let p=new Proxy({v:42},{});Object.getOwnPropertyDescriptors(p).v.value");
}

#[test]
fn proxy_spread() {
    check("let p=new Proxy({x:42},{});let a={...p};a.x");
}

#[test]
fn proxy_spread_excludes() {
    check(
        "let p=new Proxy({x:40,y:2},{getOwnPropertyDescriptor(t,k){if(k==='x')throw 0;return Reflect.getOwnPropertyDescriptor(t,k)}});let {x,...r}=p;x+r.y",
    );
}

#[test]
fn proxy_class_field() {
    check(
        "let n=0;class A{constructor(){return new Proxy({},{defineProperty(t,k,d){n=d.value;return true}})}}class B extends A{x=42}new B();n",
    );
}

#[test]
fn proxy_map_holes() {
    check(
        "let s=\"\";let a=new Proxy([1,2,3],{has(t,k){s+=k;return k!=1},get(t,k){if(k===\"1\")throw 0;return t[k]}});let b=a.map(x=>x*2);s===\"012\"&&b[2]===6&&!(1 in b)?42:0",
    );
}

#[test]
fn proxy_strict_set() {
    check(
        "let p=new Proxy([0],{set(){return false}});let r=0;try{p.fill(1)}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_copy_sparse() {
    check(
        "let s=\"\";let p=new Proxy([,,1,2],{deleteProperty(t,k){s+=k;return delete t[k]}});p.copyWithin(2,0,2);s===\"23\"&&!(3 in p)?42:0",
    );
}

#[test]
fn proxy_nested_concat() {
    check("let a=new Proxy(new Proxy([42],{}),{});[].concat(a)[0]");
}

#[test]
fn proxy_species_output() {
    check(
        "let s=\"\";let a=[41];a.constructor={[Symbol.species]:function(){return new Proxy({},{defineProperty(t,k,d){s+=k;return Reflect.defineProperty(t,k,d)},set(t,k,v){s+=k;t[k]=v;return true}})}};let b=a.slice();s===\"0length\"&&b.length===1?b[0]+1:0",
    );
}

#[test]
fn proxy_factory_output() {
    check(
        "function A(){return new Proxy({},{defineProperty(){return false}})}let r=0;try{Array.of.call(A,1)}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_get_only() {
    check(
        "let a=new Proxy([1,,3],{has(){throw 0}});a.includes(undefined)&&a.findIndex(x=>x===undefined)===1?42:0",
    );
}

#[test]
fn proxy_revoked_fallback() {
    check(
        "let pair=Proxy.revocable(function(){},{get(t,k){pair.revoke()}});let r=0;try{new pair.proxy()}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_live_prototype() {
    check(
        "let a={n:42};let pair=Proxy.revocable(function(){},{get(t,k){pair.revoke();return a}});new pair.proxy().n",
    );
}

#[test]
fn proxy_descriptor_order() {
    check(
        "let s=\"\";let d=new Proxy({1:{value:1},2:{value:41}},{ownKeys(){return [\"2\",\"1\"]},get(t,k){s+=\"r\"+k;return t[k]}});let a=new Proxy({},{defineProperty(t,k,v){s+=\"w\"+k;return Reflect.defineProperty(t,k,v)}});Object.defineProperties(a,d);s===\"r2r1w2w1\"?a[1]+a[2]:0",
    );
}

#[test]
fn proxy_descriptor_snapshot() {
    check(
        "let writes=0;let a=new Proxy({},{defineProperty(){writes++;return true}});try{Object.defineProperties(a,{x:{value:1},y:{get:1}})}catch(e){}42-writes",
    );
}

#[test]
fn proxy_prototype_scalar() {
    check(
        "let v=0;let p=new Proxy({},{set(t,k,x,r){v=r+x;return true}});Object.setPrototypeOf(Number.prototype,p);(40).k=2;v",
    );
}

#[test]
fn proxy_prototype_scalar_get() {
    check(
        "let p=new Proxy({},{get(t,k,r){return r+1}});Object.setPrototypeOf(Number.prototype,p);(41).x",
    );
}

#[test]
fn proxy_length_conversion_phase() {
    check(
        "let a=[];let n=0;Object.defineProperties(a,{length:{value:{toString(){n++;return \"40\"}}}});a.length+n",
    );
}

#[test]
fn proxy_proxy_length_conversion() {
    check(
        "let a=[];let p=new Proxy({length:{value:{valueOf(){return 42}}}},{});Object.defineProperties(a,p);a.length",
    );
}

#[test]
fn global_proxy_invariants() {
    for source in [
        "let p=new Proxy(this,{});p.Date===Date&&42",
        "let p=new Proxy(this,{});Reflect.ownKeys(p).includes('Math')&&42",
        "let p=new Proxy(this,{get(){return 42}});p.Date",
        "let p=new Proxy(this,{get(){return 0}});try{p.NaN}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{set(){return true}});Object.freeze(this);try{p.Date=0}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{has(){return false}});try{'Infinity' in p}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{deleteProperty(){return true}});Object.seal(this);try{delete p.Math}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{getOwnPropertyDescriptor(){}});try{Object.getOwnPropertyDescriptor(p,'undefined')}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{ownKeys(){return []}});try{Reflect.ownKeys(p)}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{ownKeys:Reflect.ownKeys});Reflect.ownKeys(p).includes('Date')&&42",
        "let p=new Proxy(this,{defineProperty(){return true}});try{Object.defineProperty(p,'Infinity',{value:2})}catch(e){e instanceof TypeError&&42}",
        "var item=1;let p=new Proxy(this,{has(){return false}});try{'item' in p}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{get(t,k){Object.defineProperty(t,k,{value:42,configurable:false,writable:false});return 1}});try{p.Math}catch(e){e instanceof TypeError&&Math}",
        "let p=new Proxy(this,{get(t,k){delete t[k];return 42}});p.Math===42&&typeof Math==='undefined'&&42",
        "let p=new Proxy(this,{has(t,k){Object.preventExtensions(t);return false}});try{'Date' in p}catch(e){e instanceof TypeError&&42}",
        "let s=Symbol();Object.defineProperty(this,s,{value:1});let p=new Proxy(this,{get(){return 0}});try{p[s]}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{get(){return 1}});Object.defineProperty(this,'Math',{get:undefined,configurable:false});try{p.Math}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{ownKeys(t){Object.preventExtensions(t);return Reflect.ownKeys(t).filter(k=>k!=='Date')}});try{Reflect.ownKeys(p)}catch(e){e instanceof TypeError&&42}",
        "let p=new Proxy(this,{get(){return NaN}});Number.isNaN(p.NaN)&&42",
        "let p=new Proxy(this,{getOwnPropertyDescriptor:Reflect.getOwnPropertyDescriptor});Object.getOwnPropertyDescriptor(p,'Date').value===Date&&42",
        "let p=new Proxy(this,{getPrototypeOf:Reflect.getPrototypeOf});Object.preventExtensions(this);Object.getPrototypeOf(p)===Object.prototype&&42",
    ] {
        check(source);
    }
}

#[test]
fn primitive_conversion_observes_get_traps_and_receiver() {
    for source in [
        "let p=new Proxy({},{get(t,k){if(k===Symbol.toPrimitive||k==='toString')return;if(k==='valueOf')return ()=>42;throw 1}});if(String.prototype.padEnd.call(p,7,'bloopie')!=='42bloop')throw 2;42",
        "let o={[Symbol.toPrimitive](h){if(this!==p)throw 1;return 42}},p=new Proxy(Object.create(new Proxy(o,{})),{});String(p);42",
        "let o={[Symbol.toPrimitive](h){if(this!==p)throw 1;return 42}},p=new Proxy(Object.create(new Proxy(o,{})),{});Number(p);42",
        "let o={[Symbol.toPrimitive](h){if(this!==p)throw 1;return 42}},p=new Proxy(Object.create(new Proxy(o,{})),{});p+1;42",
        "let o={[Symbol.toPrimitive](h){if(this!==p)throw 1;return 42}},p=new Proxy(Object.create(new Proxy(o,{})),{});p+'a';42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='toString'?'t':k==='valueOf'?'v':'x';if(k==='valueOf')return ()=>42}});String(p);if(log!=='stv')throw 1;42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='toString'?'t':k==='valueOf'?'v':'x';if(k==='valueOf')return ()=>42}});String.prototype.padEnd.call(p,7,\"bloopie\");if(log!=='stv')throw 1;42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='toString'?'t':k==='valueOf'?'v':'x';if(k==='valueOf')return ()=>42}});Number(p);if(log!=='sv')throw 1;42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='toString'?'t':k==='valueOf'?'v':'x';if(k==='valueOf')return ()=>42}});p+1;if(log!=='sv')throw 1;42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='toString'?'t':k==='valueOf'?'v':'x';if(k==='valueOf')return ()=>42}});p==0;if(log!=='sv')throw 1;42",
        "let p=new Proxy({},{get(t,k,r){if(r!==p||k!==Symbol.toPrimitive)throw 1;return function(h){if(this!==p||h!=='string')throw 1;return 'x'}}});if(({x:42})[p]!==42)throw 1;42",
        "let p=new Proxy({},{get(t,k){if(k===Symbol.toPrimitive)return h=>h==='default'?42:0}});if(p+0!==42)throw 1;42",
        "let p=new Proxy({},{get(t,k){if(k===Symbol.toPrimitive)return h=>h==='number'?42:0}});if(+p!==42)throw 1;42",
        "let log='',p=new Proxy({},{get(t,k){log+=k===Symbol.toPrimitive?'s':k==='valueOf'?'v':'t'}});try{p==0;throw 1}catch(e){if(!(e instanceof TypeError)||log!=='svt')throw 2}42",
        "let r=Proxy.revocable({},{get(t,k){r.revoke()}});try{String(r.proxy);throw 1}catch(e){if(!(e instanceof TypeError))throw 1}42",
        "let x=Object.create(new Proxy({},{get(t,k,r){if(r!==x)throw 1;if(k==='valueOf')return function(){if(this!==x)throw 1;return 42}}}));if(+x!==42)throw 1;42",
        "let x=new Proxy({},{get(){throw 42}});try{+x;throw 1}catch(e){if(e!==42)throw 1}42",
        "let x=new Proxy({},{get(t,k){if(k===Symbol.toPrimitive)return 1}});try{+x;throw 1}catch(e){if(!(e instanceof TypeError))throw 1}42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn nested_invariants_survive_outer_revocation() {
    for (trap, action, expected) in [
        ("get(){r.revoke();return 2}", "q.x", "d!"),
        (
            "set(){r.revoke();return true}",
            "Reflect.set(q,'x',2)",
            "d!",
        ),
        ("set(){r.revoke();return false}", "Reflect.set(q,'x',2)", ""),
        ("has(){r.revoke();return true}", "'x' in q", ""),
        ("has(){r.revoke();return false}", "'x' in q", "d!"),
        (
            "deleteProperty(){r.revoke();return true}",
            "Reflect.deleteProperty(q,'x')",
            "d!",
        ),
        (
            "getOwnPropertyDescriptor(){r.revoke()}",
            "Object.getOwnPropertyDescriptor(q,'x')",
            "d!",
        ),
        (
            "getOwnPropertyDescriptor(){r.revoke();return {value:1}}",
            "Object.getOwnPropertyDescriptor(q,'x')",
            "de",
        ),
        (
            "defineProperty(){r.revoke();return true}",
            "Reflect.defineProperty(q,'x',{value:1})",
            "de",
        ),
        (
            "ownKeys(){r.revoke();return []}",
            "Reflect.ownKeys(q)",
            "ekd!",
        ),
    ] {
        check(&format!(
            r#"
            let log='', t=Object.defineProperty({{}},'x',{{value:1}});
            let inner=new Proxy(t,{{
                getOwnPropertyDescriptor(t,k){{log+='d';return Reflect.getOwnPropertyDescriptor(t,k)}},
                isExtensible(){{log+='e';return true}},
                ownKeys(){{log+='k';return ['x']}}
            }});
            let r=Proxy.revocable(inner,{{{trap}}}),q=r.proxy;
            try{{{action}}}catch(e){{if(!(e instanceof TypeError))throw e;log+='!'}}
            log==='{expected}'&&42
        "#
        ));
    }
}

#[test]
fn retained_keys_survive_trap_mutation_and_revoke() {
    check(
        r#"let t={x:1}, h={get(t,k){h.get=()=>41;return t[k]}};
        let p=new Proxy(t,h);p.x+p.x"#,
    );
    check(
        r#"let k='long-'+'key',seen='',r=Proxy.revocable({},{
        get get(){r.revoke();return (t,key)=>{seen=key;return 42}}
    }); let v=r.proxy[k];seen===k&&v"#,
    );
    check(
        r#"let t={},p=new Proxy(t,{get(t,k){
        Object.defineProperty(t,k,{value:1});return 2}});
        let n=0;try{p.x}catch(e){if(e instanceof TypeError)n=42}n"#,
    );
}
