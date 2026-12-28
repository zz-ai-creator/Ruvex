#[path = "support/stepped.rs"]
mod stepped;

use stepped::check;

#[test]
fn dynamic_assignment_checks_inherited_and_own_descriptors_after_growth() {
    check(
        r#"
        let o = {}, seen = 0;
        function put(k, v) { o[k] = v; }
        for (let i = 0; i < 48; ++i) put("field" + i, i);
        Object.defineProperty(Object.prototype, "sink", {
            configurable: true, set(v) { if (this === o) seen = v; }
        });
        put("sink", 7);
        if (seen !== 7 || Object.hasOwn(o, "sink")) throw 1;
        delete Object.prototype.sink;
        put("sink", 9);
        Object.defineProperty(o, "field8", { writable: false });
        put("field8", 11);
        if (o.field8 !== 8 || o.sink !== 9) throw 2;
        Object.preventExtensions(o);
        put("field9", 42);
        put("late", 3);
        if (Object.hasOwn(o, "late") || Object.keys(o).length !== 49) throw 3;
        o.field9
    "#,
    );
}

#[test]
fn delete_and_reinsert_preserve_hints_prototypes_and_key_order() {
    check(
        r#"
        let proto = { k17: 21 };
        let o = Object.create(proto);
        for (let i = 0; i < 65; i++) o['k' + i] = i;
        function read() { return o.k17 + o.k64; }
        if (read() !== 81) throw 1;
        delete o.k17;
        if (read() !== 85 || Object.hasOwn(o, 'k17')) throw 2;
        o.k17 = 42;
        if (read() !== 106 || Object.keys(o)[64] !== 'k17') throw 3;
        Object.defineProperty(o, 'k18', { configurable: false });
        if (delete o.k18) throw 4;
        delete o.k0;
        let k = Symbol();
        o[k] = 1;
        o[0] = 2;
        let keys = Reflect.ownKeys(o);
        if (keys[0] !== '0' || keys[1] !== 'k1' || keys[64] !== 'k17' || keys[65] !== k) throw 5;
        o.k17
    "#,
    );
}

#[test]
fn insert_before() {
    check(r#"let p={label:20};let r=p.label;p[4]=1;p.label+=2;r+p.label"#);
}

#[test]
fn erase_before() {
    check(r#"let p={a:1,b:3,c:20,d:21};let x=p.c;delete p.b;p.c+=2;x+p.c"#);
}

#[test]
fn readd_after() {
    check(r#"let p={a:1,b:20,c:3};let x=p.b;delete p.b;p.b=22;p.b+x"#);
}

#[test]
fn switch_receiver() {
    check(
        r#"function f(p){p.value+=1;return p.value}let a={value:20},b={a:1,b:2,value:20};f(a)+f(b)"#,
    );
}

#[test]
fn keys_collide() {
    check(
        r#"let a={ab:2,ac:1,abc:3,abcd:4,abcde:5,abcdef:6};let s=0;for(let i=0;i<2;i++){s+=a.ac+a.ab+a.abc+a.abcd+a.abcde+a.abcdef}s"#,
    );
}

#[test]
fn non_ascii() {
    check(
        r#"let a={'\ud800':10,'\ud801':11};let r=a['\ud800']+a['\ud801'];delete a['\ud800'];a['\ud800']=10;r+a['\ud800']+a['\ud801']"#,
    );
}

#[test]
fn data_to_accessor() {
    check(r#"let p={q:20};let x=p.q;Object.defineProperty(p,'q',{get(){return 22}});p.q+x"#);
}

#[test]
fn setter_replacement() {
    check(r#"let p={q:21};let x=p.q;Object.defineProperty(p,'q',{set(v){x+=v}});p.q=21;x"#);
}

#[test]
fn inherited_write() {
    check(
        r#"let a={set v(x){this.out=x}};let o=Object.create(a);Object.defineProperty(o,'v',{value:20,configurable:true});let x=o.v;delete o.v;o.v=22;x+o.out"#,
    );
}

#[test]
fn frozen_strict() {
    check(
        r#"'use strict';let o={p:41};let v=o.p;Object.freeze(o);try{o.p=0}catch(e){if(e instanceof TypeError)v++}v"#,
    );
}

#[test]
fn mapped_parameter() {
    check(r#"function f(a){let x=arguments[0];a+=2;return arguments[0]+x}f(20)"#);
}

#[test]
fn proxy_record() {
    check(
        r#"let o={q:10};let r=o.q;let p=new Proxy(o,{get(t,k){return t[k]*2},set(t,k,v){t[k]=v;return true}});p.q=16;p.q+r"#,
    );
}

#[test]
fn symbol_suffix() {
    check(r#"let k=Symbol(),p={q:20};p[k]=1;let x=p.q;delete p.q;p.q=21;p.q+x+p[k]"#);
}

#[test]
fn array_length() {
    check(
        r#"let p={length:20},a=[1,2,3];let n=p.length;a.length=2;p.length=20;n+a.length+p.length"#,
    );
}

#[test]
fn deferred_member() {
    check(
        r#"let a={join:20};let n=a.join;let f=Array.prototype.join;typeof f==='function'?n+22:0"#,
    );
}

#[test]
fn write_object() {
    check(r#"let a={p:1};a.p={n:42};let r=a.p;a.p=null;r.n"#);
}

#[test]
fn repeat_key() {
    check(
        r#"function read(x){return x.cost}let a={cost:1},b={v:9,cost:2};let n=0;for(let i=0;i<14;i++){n+=read(a)+read(b)}n"#,
    );
}

#[test]
fn signed_shift() {
    check(r#"let n=-84; n>>=33; -n"#);
}

#[test]
fn unsigned_wrap() {
    check(r#"let n=-4294967254.9; n>>>0"#);
}

#[test]
fn large_shift() {
    check(r#"let n=9223372036854777856; ((n|0)===2048&&(n>>>10)===2)?42:0"#);
}

#[test]
fn coercion_order() {
    check(
        r#"let log=0,a={valueOf(){log=log*10+4;return 7}},b={valueOf(){log=log*10+2;return 5}};let n=a^b;n===2?log:0"#,
    );
}

#[test]
fn throwing_lhs() {
    check(r#"let n=0;try{({valueOf(){n=42;throw 7}})&({valueOf(){n=8}})}catch(e){}n"#);
}

#[test]
fn number_bigint() {
    check(r#"let n=0;try{n=1n|5}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn bigint_signed() {
    check(r#"let n=-84n;Number(-(n>>1n))"#);
}

#[test]
fn bigint_unsigned() {
    check(r#"let n=0;try{n=84n>>>1n}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn nonfinite() {
    check(r#"let x=Infinity,y=NaN;42+(x|y)+(y>>>-1)"#);
}

#[test]
fn double_complement() {
    check(r#"let n=42.9;~~n"#);
}

#[test]
fn negative_zero() {
    check(r#"let n=-0;Object.is(n<<0,0)&&Object.is(n>>>0,0)?42:0"#);
}

#[test]
fn detached_bytelength() {
    check(
        r#"let b=new ArrayBuffer(4);let v=new DataView(b,1,2);b.transfer();let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn auto_bytelength() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2);b.resize(1);let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteLength"#,
    );
}

#[test]
fn fixed_bytelength() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2,2);b.resize(1);let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteLength"#,
    );
}

#[test]
fn detached_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(4);let v=new DataView(b,1,2);b.transfer();let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn auto_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2);b.resize(1);let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteOffset"#,
    );
}

#[test]
fn fixed_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2,2);b.resize(1);let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteOffset"#,
    );
}

#[test]
fn take_large() {
    check(
        r#"let log=0;let p={get next(){log+=2;return function(){return {done:true}}},return(){log=0;return {}}};Iterator.prototype.take.call(p,{valueOf(){log=40;return 9007199254740992}});log"#,
    );
}

#[test]
fn take_invalid() {
    check(
        r#"let n=0,p={get next(){n=-10},return(){n+=2;return {}}};try{Iterator.prototype.take.call(p,NaN)}catch(e){if(e instanceof RangeError)n+=40}n"#,
    );
}

#[test]
fn drop_large() {
    check(
        r#"let log=0;let p={get next(){log+=2;return function(){return {done:true}}},return(){log=0;return {}}};Iterator.prototype.drop.call(p,{valueOf(){log=40;return 9007199254740992}});log"#,
    );
}

#[test]
fn drop_invalid() {
    check(
        r#"let n=0,p={get next(){n=-10},return(){n+=2;return {}}};try{Iterator.prototype.drop.call(p,NaN)}catch(e){if(e instanceof RangeError)n+=40}n"#,
    );
}

#[test]
fn inherited_caller() {
    check(r#"function f(){}let n=0;try{n=f.caller}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn thrower_descriptor() {
    check(
        r#"let a=Object.getOwnPropertyDescriptor(Function.prototype,"caller");let b=Object.getOwnPropertyDescriptor(Function.prototype,"arguments");a.get===a.set&&a.get===b.get&&b.get===b.set&&a.configurable&&!a.enumerable?42:0"#,
    );
}

#[test]
fn restricted_caller_access_does_not_expose_invoking_frames() {
    for call in ["f()", "f.call(null)", "f.apply()", "f.bind(null)()"] {
        check(&format!(
            "function g(){{return arguments.callee.caller}}function f(){{return g()}}function invoke(){{'use strict';return {call}}}try{{invoke()}}catch(e){{e instanceof TypeError&&42}}"
        ));
    }
}

#[test]
fn strict_eval_enters_the_sloppy_callee_before_restricted_access() {
    for property in ["g.caller", "arguments.callee.caller"] {
        check(&format!(
            r#"let entered=0;function g(){{entered++;return {property}}}
            function f(){{return g()}}
            function run(){{"use strict";return eval("f()")}}
            try{{run()}}catch(e){{entered===1&&e instanceof TypeError&&42}}"#
        ));
    }
    check(
        r#"function g(){return g.caller}function f(){return g()}
        Object.defineProperty(g,"caller",{value:42});
        (function(){"use strict";return eval("f()")})()"#,
    );
}

#[test]
fn lexical_functions_are_instantiated_at_block_entry() {
    for src in [
        "'use strict';{f(); function f(){return 42}}",
        "let f=0;{function f(){return 42} f()}",
        "let f=42;{function f(){return 0}} f",
        "function outer(){let x=40;{return f();function f(){return x+2}}}outer()",
        "let a=[];for(let i=0;i<3;i++){let x=i;a.push(f);function f(){return x}}a[0]()*100+a[1]()*40+a[2]()",
        "let n=0;{function f(){return g()}function g(){return 42}n=f()}n",
        "let n=0;switch(1){case 1:n=f();break;case 2:function f(){return 42}}n",
        "function x(){return 40}let y=x();{function x(){return 2} y+=x()}y",
        "42;{function g(){}}",
        "let f;try{throw 42}catch(e){f=g;function g(){return e}}f()",
        "let a;{a=f;function f(){return f===a&&42}}a()",
        "{function* g(){yield 42}g().next().value}",
    ] {
        check(src)
    }
}

#[test]
fn sloppy_block_functions_update_only_eligible_variable_bindings() {
    for src in [
        "{function f(){return 42}}f()",
        "function foo(){let a=f;{function f(){return 42}}return a===undefined&&f()}foo()",
        "function foo(x){{function x(){return 2}}return x}foo(42)",
        "let f=42;{function f(){return 0}}f",
        "'use strict';{function g(){return 1}}typeof g==='undefined'&&42",
        "var f=42;if(false){function f(){return 0}}f",
        "var f=1;{f=42;function f(){}}f",
        "function outer(){var f=42;{return read();function f(){return 0}}function read(){return f}}outer()",
        "let a;{a=f;function f(){return 42}}a===f&&f()",
    ] {
        check(src)
    }
}

#[test]
fn block_functions_respect_parameter_and_lexical_conflicts() {
    for src in [
        "function run(){try{throw 0}catch(f){{function f(){return 42}}}return f()}run()",
        "function run(arguments){{function arguments(){}}return arguments}run(42)",
        "function run(){{function arguments(){return 42}}return arguments()}run()",
        "function run(){let x;{x=f;function f(){return 0}function f(){return 42}}return x()}run()",
        "function run(){let f=42;{let f;{function f(){return 0}}}return f}run()",
    ] {
        check(src)
    }
    for src in [
        "'use strict';{function f(){}function f(){}}",
        "{function f(){}function* f(){}}",
        "{let f;function f(){}}",
        "{function f(){}var f}",
        "try{}catch(f){function f(){}}",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}");
    }
}

#[test]
fn global_prototype_reads_follow_ordinary_links() {
    for source in [
        "Object.getPrototypeOf(globalThis)===Object.prototype&&42",
        "Reflect.getPrototypeOf(globalThis).isPrototypeOf(globalThis)&&42",
        "Object.prototype.isPrototypeOf.call(globalThis,Object.create(globalThis))&&42",
        "try{Object.getPrototypeOf(null)}catch(e){e instanceof TypeError&&42}",
        "try{Object.prototype.isPrototypeOf.call(null,globalThis)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(source);
    }
}

#[test]
fn script_keys_exclude_lexicals_and_do_not_trigger_accessors() {
    for source in [
        "var item=1;let secret=2;let k=Object.keys(globalThis);k.includes('item')&&!k.includes('secret')&&!k.includes('Date')&&42",
        "let count=0;Object.defineProperty(globalThis,'z',{get(){count++},enumerable:true});globalThis[9]=0;globalThis[2]=0;let k=Object.keys(globalThis);k[0]==='2'&&k[1]==='9'&&k.includes('z')&&count===0&&42",
        "delete globalThis.Date;let k=Object.getOwnPropertyNames(globalThis);!k.includes('Date')&&k.includes('Math')&&k.includes('undefined')&&!k.includes('k')&&42",
        "delete globalThis.Date;globalThis.Date=1;let k=Object.getOwnPropertyNames(globalThis);k.includes('Date')&&k.indexOf('Date')===k.lastIndexOf('Date')&&42",
    ] {
        check(source);
    }
}

#[test]
fn global_descriptor_maps_snapshot_keys_before_getters() {
    for source in [
        "var x={value:40};let s=Symbol();globalThis[s]={value:2};let o=Object.defineProperties({},globalThis);o.x+o[s]",
        "let n=0;Object.defineProperty(globalThis,'x',{enumerable:true,get(){n++;globalThis.y={value:1};return {value:41}}});let o=Object.defineProperties({},globalThis);!('y' in o)&&o.x+n",
        "var x={value:1};var y=null;let o={};try{Object.defineProperties(o,globalThis)}catch(e){e instanceof TypeError&&!('x' in o)&&42}",
    ] {
        check(source);
    }
}

#[test]
fn literal_prototype_reads_revalidate_every_link() {
    for source in [
        "function read(o){return o.x}let p={x:10},o=Object.create(p),n=read(o);o.x=12;n+=read(o);delete o.x;p.x=20;n+read(o)",
        "function read(o){return o.x}let p={x:10},o=Object.create(p),n=read(o);Object.setPrototypeOf(o,{x:32});n+read(o)",
        "function read(o){return o.x}let p={x:20},o=Object.create(p),n=read(o);o.y=22;Object.defineProperty(p,'x',{get(){return this.y}});n+read(o)",
        "let p={x:42},q=Object.create(p);Object.defineProperty(q,'x',{get:undefined});Object.create(q).x===undefined&&42",
        "let p=new Proxy({x:1},{get(t,k,r){return r.y}});let o=Object.create(p);o.y=42;o.x",
        "let p={x:42};for(let i=0;i<6;i++)p=Object.create(p);p.x",
    ] {
        check(source);
    }
}

#[test]
fn dynamic_property_keys_keep_descriptor_and_receiver_semantics() {
    for source in [
        "let a={abc:10,adc:30},x='a'+'bc',y='a'+'dc';a[x]++;a[y]++;a[x]+a[y]",
        "let a={abc:1},k='a'+'bc';a[k]=23;delete a[k];a[k]===undefined&&(a[k]=42)",
        "let a={abc:1},k='a'+'bc';a[k]=20;Object.defineProperty(a,k,{get(){return this.y}});a.y=42;a[k]",
        "let a=Object.freeze({abc:42}),k='a'+'bc';a[k]=0;a[k]",
        "'use strict';let a=Object.freeze({abc:42}),k='a'+'bc';try{a[k]=0}catch(e){e instanceof TypeError&&a[k]}",
        "let k='a'+'bc',p={get abc(){return this.z},set abc(v){this.z=v}};let a=Object.create(p);a[k]=42;a[k]",
        "let k='a'+'bc',a=new Proxy({abc:3},{get(t,n){return t[n]+2},set(t,n,v){t[n]=v*2;return true}});a[k]=20;a[k]",
        "let a={},r=0;for(let n of [0,1,32,33]){let k='x'.repeat(n);a[k]=10;a[k]++;r+=a[k]}r-2",
        "let a={x:20},k=('y'+'x')[1];a[k]+=22;a.x",
        "let a=new Uint8Array([1,2]),k='1'.repeat(1);a[k]=298;a[1]",
        "let a=new Uint8Array([42]),k='-'+'0';a[k]=7;a[k]===undefined&&a[0]",
        "let a={},x='a'.repeat(128)+'b',y='a'.repeat(128)+'c';a[x]=10;a[y]=32;a[x]+a[y]",
        r"let a={},x='a'+'\uD800z',y='a'+'\uD801z';a[x]=10;a[y]=32;a[x]+a[y]",
        "let a=[0,42],k='len'+'gth';a[k]=1;a[1]===undefined&&a[k]===1&&42",
    ] {
        check(source);
    }
}

#[test]
fn reads_feed_arithmetic_and_branches_at_each_fuel_cut() {
    for src in [
        "let p={x:17,y:8,active:true};if(p.active)p.x=p.x*2+p.y;p.x",
        "let p={x:0,active:true};do{p.x+=2;p.active=p.x<42}while(p.active);p.x",
        "let n=0,p={get x(){n++;return 20},get active(){n++;return true}};p.active?p.x*2+n:0",
        "let p={x:2};let q=Object.create(p);q.x*20+q.x",
        "let a=[true,20];a[0]?a[1]*2+2:0",
        "let p={x:40};eval('let q={y:2}; p.x+q.y')",
    ] {
        check(src);
    }
}

#[test]
fn numeric_compound_updates_respect_descriptors_and_reentry() {
    for src in [
        "let p={x:40,y:2};p.x+=p.y;p.x",
        "let p={x:42};Object.freeze(p);p.x+=1;p.x",
        "'use strict';let p={x:42};Object.freeze(p);try{p.x+=1}catch(e){e instanceof TypeError&&p.x}",
        "let n=0,p={get x(){n++;return 40},set x(v){n+=v}};p.x+=1;n",
        "let p={x:40,get y(){this.x=0;return 2}};p.x+=p.y;p.x",
        "let q={x:40},p=Object.create(q);p.x+=2;q.x===40&&p.x",
        "let p={x:'4'};p.x+=2;p.x==='42'&&42",
        "let p={x:0};p.x/=-1;Object.is(p.x,-0)&&42",
    ] {
        check(src);
    }
}

#[test]
fn dynamic_store_across_descriptor_and_order_changes() {
    check(
        r#"let k="a".repeat(40), p={a:1}; p[k]=1; p[k]=2;
        delete p.a; p[k]=3; p[2]=1; p[k]=4; let s=p[k];
        Object.defineProperty(p,k,{writable:false}); p[k]=99; s+=p[k];
        delete p[k]; Object.defineProperty(p,k,{set(v){s+=v}}); p[k]=34; s"#,
    );
}

#[test]
fn borrowed_string_stores_preserve_prefix_and_unit_keys() {
    check(
        r#"let k="abc"; k+="def"; let p={abcdef:1,b:0,"":0};
        let old=k; k+="ghi"; p[old]=20; p[k[1]]=21; p[k.slice(0,0)]=1;
        p.abcdef+p.b+p[""]"#,
    );
}

#[test]
fn dynamic_keys_share_affixes_across_more_than_one_cache_width() {
    check(
        r#"let p={}, keys=[];
        for(let i=0;i<70;i++){let k="point"+(100+i)+"x";keys[i]=k;p[k]=i}
        for(let i=69;i>=0;i--){p[keys[i]]+=1}
        let s=42;for(let i=0;i<70;i++){if(p[keys[i]]!==i+1)s=0}s"#,
    );
}

#[test]
fn record_loop_resumes_at_accessor_or_read_only_store() {
    check(
        r#"let count=0,p={x:0,get y(){count++;return 1}};
        for(let i=0;i<21;i++){p.x+=p.y}p.x+count"#,
    );
    check(
        r#"let p={x:42};Object.defineProperty(p,"x",{writable:false});
        for(let i=0;i<30;i++)p.x=i;p.x"#,
    );
    check(
        r#"let p=[{x:0},{x:0}];for(let i=0;i<42;i++){
        let r=p[i&1]; r.x+=1}p[0].x+p[1].x"#,
    );
}

#[test]
fn reconstructed_names_recheck_collisions_receivers_and_descriptors() {
    for script in [
        r"let x='a', y='\u00a2', p={a:1,'\u00a2':2};p[x+'']=19;p[y+'']=23;p[x+'']+p[y+'']",
        r"let x='a', y='\u00a1', p={a:10,'\u00a1':32}; for(let i=0;i<4;i++){p[x+'']++;p[y+'']--} p[x+'']+p[y+'']",
        "let p={p1:1,p2:2},q={p2:3,p1:4};for(let i=0;i<4;i++){p['p'+1]+=q['p'+1]}delete p.p2;p[0]=0;p['p'+1]+25",
        "let a={p0:5},s=0; s+=a['p'+0]; Object.defineProperty(a,'p0',{get(){return 10},set(v){s+=v}});a['p'+0]=27;s+a['p'+0]",
        "let p={p1:10}, a=Object.create(p);let n=a['p'+1];a['p'+1]=22;n+=a['p'+1];delete a.p1;n+a['p'+1]",
        "let a={abcdefghij:17,abcdefghijk:25},s='abcdefghi';a[s+'j']+a[s+'jk']",
        r"let a={}, k='\ud800';a[k+'1']=42; a[k+'2']=10; a[k+'1']",
    ] {
        check(script);
    }
}

#[test]
fn repeated_number_updates() {
    check("let p={x:0,y:0};for(let i=0;i<6;i++){p.y+=1;p.x+=p.y;}p.x*2");
    check("let p={x:1};for(let i=0;i<5;i++){p.x+=p.x;}p.x+10");
    check("let p={x:0,get y(){this.x=100;return 7}};for(let i=0;i<6;i++){p.x+=p.y;}p.x");
    check("let p=Object.freeze({x:42});for(let i=0;i<6;i++){p.x+=1;}p.x");
}

#[test]
fn small_literal_capacity_never_changes_definition_order() {
    for src in [
        "let p={x:40,y:2};p.x+p.y",
        "let p={a:1,b:2,c:39};p.a+p.b+p.c",
        "let p={a:1,b:2,a:40};Object.keys(p).join('')==='ab'&&p.a+p.b",
        "let p={a:39,b:1,c:2};p.d=1;delete p.b;p.a+p.c+p.d",
        "let p={a:40,b:1,c:1};Object.keys(p).length===3&&p.a+p.b+p.c",
    ] {
        check(src);
    }
}

#[test]
fn compiler_bounds_object_capacity_independently_of_value_complexity() {
    for (fields, expected) in [
        ("", 0),
        ("a:1", 1),
        ("a:1+2,b:3*4", 2),
        ("a:1,b:2,a:3", 3),
        ("a:1,b:2,c:3,d:4", 0),
    ] {
        let p = ruvex_engine::compile_script(&format!("({{{fields}}})")).unwrap();
        let op = (0..p.words().len())
            .filter_map(|pc| p.at(pc))
            .find(|d| d.op == ruvex_bytecode::Op::NewObject)
            .unwrap();
        assert_eq!((op.b, op.c), (expected, 0));
    }
    check("eval('let p={a:6*6,b:2*3};p.a+p.b')");
}

#[test]
fn numeric_updates_revalidate_both_fields_on_each_receiver() {
    for src in [
        "let a=[{x:0,y:7},{y:7,x:0}];for(let i=0;i<6;i++){let p=a[i&1];p.x+=p.y}a[0].x+a[1].x",
        "let p={__proto__:{y:7},x:0};for(let i=0;i<6;i++){p.x+=p.y}p.x",
        "let p={x:42,y:1};Object.defineProperty(p,'x',{writable:false});for(let i=0;i<6;i++){p.x+=p.y}p.x",
        "let p={x:0,y:7};Object.defineProperty(p,'y',{writable:false});for(let i=0;i<6;i++){p.x+=p.y}p.x",
        "let p={x:0,y:7};for(let i=0;i<6;i++){p.x+=p.y;delete p.y;p.y=7}p.x",
    ] {
        check(src);
    }
}

#[test]
fn compact_record_edges_survive_collection_and_key_changes() {
    for src in [
        "let p={x:1,y:2};p.x={v:40};p[1]=0;Object.keys(p).join('')==='1xy'&&p.x.v+p.y",
        "let p={x:40,y:2},s=Symbol();p[s]=p.y;delete p.y;p.x+p[s]",
        "let p={x:40,y:2};Object.defineProperty(p,'x',{get(){return 40}});p.additional=2;p.x+p.additional",
        "let p={x:40,y:2};delete p.x;p.x=40;Object.keys(p).join('')==='yx'&&p.x+p.y",
    ] {
        check(src);
    }
}

#[test]
fn private_literal_fields_use_registers_only_for_proven_reads() {
    for (src, materialized) in [
        (
            "(function(){let p={x:40,y:1};let q=p;q.x+=p.y;return p.x+q.y})()",
            false,
        ),
        (
            "(function(){let p={x:20,y:1};let q=p;let r=q;let t=r;t.x+=q.y;return p.x+r.x})()",
            false,
        ),
        (
            "(function(){let sum=0;for(let i=0;i<4;i++){let p={x:i,y:3};p.x+=p.y;let q=p;sum+=q.x+q.y+3}return sum})()",
            false,
        ),
        ("(function(){let p={x:42};let q=p;return q})().x", true),
        (
            "(function(){let p={x:42};let q=p;return (o=>o.x)(q)})()",
            true,
        ),
        (
            "(function(){let p={x:41};let q=p;q={x:1};return p.x+q.x})()",
            true,
        ),
        (
            "(function(){let p={x:42};let q=p;return ()=>q.x})()()",
            true,
        ),
        (
            "(function(){let p={x:42};let q=p;q.x=q;return p.x===q?42:0})()",
            true,
        ),
        (
            "(function(){let p={x:42};let q=p;let a=[];a[0]=q;return a[0].x})()",
            true,
        ),
        (
            "(function(){let p={x:42};let q=p;return q===p?42:0})()",
            true,
        ),
        (
            "(function(){let p={x:38,y:1};p.x+=p.y;p.y=3;return p.x+p.y})()",
            false,
        ),
        (
            "(function(){'use strict';let p={x:6,y:7};p.x*=p.y;return p.x})()",
            false,
        ),
        (
            "(function(){let p={x:42};p.x=p;return p.x===p?42:0})()",
            true,
        ),
        ("(function(){let p={x:1};p.y=41;return p.y+p.x})()", true),
        ("(function(k){let p={x:1};p[k]=42;return p.x})('x')", true),
        (
            "(function(){let p={x:42};let v=p.x;p.x=4;return v})()",
            false,
        ),
        ("(function(x){let p={a:x,b:x+2};return p.a+p.b})(20)", false),
        ("(function(x){let p={a:0,a:x};return p.a})(42)", false),
        (
            "(function(){let sum=0;for(let i=0;i<6;i++){let p={n:i,v:i+1,ok:i<6};let n=p.n;sum+=p.ok?n+p.v+1:0}return sum})()",
            false,
        ),
        ("(function(){let p={a:42};return p})().a", true),
        (
            "(function(){let p={a:42};let x=p.a;return (o=>o.a)(p)})()",
            true,
        ),
        (
            "(function(){let p={a:41};let x=p.a;p.a++;return p.a})()",
            true,
        ),
        (
            "(function(k){let p={a:42};let x=p.a;return p[k]})('a')",
            true,
        ),
        (
            "(function(){let p={a:42};let x=p.a;return (()=>p.a)()})()",
            true,
        ),
        (
            "(function(){let p={a:42};return p.a+(p.missing===undefined?0:1)})()",
            true,
        ),
        (
            "(function(){let p={a:42};let x=p.a;return eval('p.a')})()",
            true,
        ),
        (
            "(function(){let p={a:42};try{return p.a}finally{}})()",
            true,
        ),
    ] {
        let program = ruvex_engine::compile_script(src).unwrap();
        assert_eq!(
            (0..program.words().len())
                .any(|pc| program.at(pc).unwrap().op == ruvex_bytecode::Op::NewObject),
            materialized || cfg!(feature = "disable-record-replacement"),
            "{src}"
        );
        check(src);
    }
}

#[test]
fn global_proxy_own_keys_invariants() {
    for source in [
        "let p=new Proxy(globalThis,{ownKeys(){return []}});let n=0;try{Reflect.ownKeys(p)}catch(e){if(e instanceof TypeError)n=42};n",
        "let p=new Proxy(globalThis,{ownKeys(){return ['a','a']}});let n=0;try{Reflect.ownKeys(p)}catch(e){if(e instanceof TypeError)n=42};n",
        "let p=new Proxy(globalThis,{ownKeys(t){return Reflect.ownKeys(t)}});Reflect.ownKeys(p).length===Reflect.ownKeys(globalThis).length&&42",
        "let p=new Proxy(globalThis,{ownKeys(){return ['Infinity','NaN','undefined']}});Reflect.ownKeys(p).length===3&&42",
        "globalThis.a=42;let p=new Proxy(globalThis,{});Object.keys(p).includes('a')&&42",
    ] {
        check(source);
    }
}

#[test]
fn global_copy_observes_original_order_and_live_properties() {
    for source in [
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=(()=>{let a=[];for(let k in g)a.push(k);return a})();a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.keys(g);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.getOwnPropertyNames(g);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Reflect.ownKeys(g);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.keys(new Proxy(g,{}));a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.keys(Object.getOwnPropertyDescriptors(g));a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.keys({...g});a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{enumerable:true});let a=Object.entries(g).map(x=>x[0]);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{get(){return 42},enumerable:true});let a=Object.keys(g);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;Object.defineProperty(g,'Date',{value:42,enumerable:true});let a=Object.keys(g);a.indexOf('Date')>=0&&a.indexOf('Date')<a.indexOf('z')&&42",
        "let g=globalThis;g.z=1;delete g.Date;g.Date=42;let a=Object.keys(g);a.indexOf('Date')>a.indexOf('z')&&42",
        "var x=41;let hidden=0;globalThis.y=1;let a={...globalThis};!('hidden' in a)&&a.x+a.y",
        "let g=globalThis,k=Symbol();g[k]=42;let a={...g};a[k]",
        "let g=globalThis,k=Symbol();g[k]=42;g.a=1;let {[k]:x,a,...rest}=g;!(k in rest)&&!('a' in rest)&&x",
        "let g=globalThis;Object.defineProperty(g,'a',{enumerable:true,get(){delete g.b;g.c=1;return 42}});g.b=0;let o={...g};!('b' in o)&&!('c' in o)&&o.a",
        "let g=globalThis;Object.defineProperty(g,'q',{enumerable:true,get(){throw 42}});let n=0;try{let o={...g}}catch(e){n=e};n",
        "let g=globalThis;g[9]=41;g[1]=1;let o={...g};Object.keys(o)[0]==='1'&&o[9]+o[1]",
        "let g=globalThis;Object.defineProperty(g,'__proto__',{enumerable:true,value:42});let a={...g};Object.hasOwn(a,'__proto__')&&a.__proto__",
        "let g=globalThis;let n=0;Object.defineProperty(g,'Date',{get(){n++;return 41},enumerable:true});let {Date:x,...a}=g;!('Date' in a)&&x+n",
    ] {
        check(source);
    }
}

#[test]
fn restricted_caller_through_sloppy_callee_and_forwarders() {
    check(
        r#"function f(){return arguments.callee.caller}function g(){'use strict';return f()}let n=0;for(let h of [f,g,f.bind(null),new Proxy(f,{})]){try{h();throw 1}catch(e){if(e instanceof TypeError)n++}};n===4&&42"#,
    );
}

#[test]
fn iterator_limit_coercion_precedes_next_or_close() {
    check(
        r#"let n=0;for(let m of ['take','drop'])for(let x of [NaN,-1,2**53,Infinity]){let s='',p={get next(){s+='n';return ()=>({done:true})},return(){s+='r';return {}}};try{Iterator.prototype[m].call(p,{valueOf(){s+='v';return x}})}catch(e){if(!(e instanceof RangeError)||x>=0)throw e}if(s!==(x>=0?'vn':'vr'))throw 1;n++};n===8&&42"#,
    );
}

#[test]
fn conditional_and_labelled_functions_preserve_declaration_scope() {
    for src in [
        "if(true)function f(){return 42}else function f(){return 1};f()",
        "if(false)function f(){return 0}else function f(){return 42};f()",
        "var f=42;if(false)function f(){};f",
        "function foo(f){if(true)function f(){return 1}return f};foo(42)",
        "let f=42;if(true)function f(){return 0};f",
        "function outer(){return f();a:b:function f(){return 42}};outer()",
        "let n;{n=f();a:b:function f(){return 42}};n",
        "let v=0;for(let x of [true,false]){if(x)function f(){return 20}else function f(){return 22}v+=f()};v",
        "Object.defineProperty(globalThis,'f',{value:1,writable:true,configurable:true});eval('if(true)function f(){return 42}');!Object.getOwnPropertyDescriptor(globalThis,'f').enumerable&&f()",
        "eval('if(false)function f(){}');Object.hasOwn(globalThis,'f')&&f===undefined&&42",
    ] {
        check(src);
    }
}

#[test]
fn temporary_property_names_survive_writes_and_callbacks() {
    for source in [
        r#"let o={};for(let n of [31,32,33,80]){let k='x'.repeat(n);o[k]=n;o[k]+=1}o['x'.repeat(32)]+o['x'.repeat(33)]-25"#,
        r#"let o={};o[-0]=40;o[1n]=2;o[0]+o['1']"#,
        r#"let n=0,k={toString(){n++;return 'z'.repeat(33)}};let o={set [k](v){n+=v}};o[k]=40;n"#,
        r#"let o={};o['\ud800']=40;o['\ufffd']=2;o['\ud800']+o['\ufffd']"#,
        r#"let p=new Proxy({}, {set(t,k,v){t[k]=v+1;return true}});p[true]=41;p.true"#,
    ] {
        check(source);
    }
}

#[test]
fn global_and_inherited_reads_resolve_once() {
    for source in [
        "globalThis.x=42;let o=Object.create(globalThis);let n=o.x;delete globalThis.x;!('x' in o)&&n",
        "let n=0;Object.defineProperty(globalThis,'g',{get(){n++;return this.x}});let o=Object.create(globalThis);o.x=41;('g' in o)&&o.g+n",
        "let n=0;Object.defineProperty(globalThis,'g',{get(){n++},configurable:true});delete globalThis.g;42-n",
        "let o=Object.create(null);o.caller=40;o.apply=2;o.caller+o.apply",
        "let o={};let p=Object.create(o);o.x=21;let n=p.x;delete o.x;Object.setPrototypeOf(o,{x:21});p.x+n",
    ] {
        check(source);
    }
}
