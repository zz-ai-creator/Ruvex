#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn proxy_nested_get_invariant() {
    check("let p=new Proxy({x:42},{});new Proxy(p,{get(t,k){return t[k]}}).x");
}

#[test]
fn proxy_nested_has_invariant() {
    check("let p=new Proxy({x:0},{});let q=new Proxy(p,{has(){return false}});(\"x\" in q)?0:42");
}

#[test]
fn proxy_nested_descriptor_invariant() {
    check(
        "let p=new Proxy({x:42},{});let q=new Proxy(p,{getOwnPropertyDescriptor:Reflect.getOwnPropertyDescriptor});Object.getOwnPropertyDescriptor(q,\"x\").value",
    );
}

#[test]
fn proxy_nested_keys() {
    check(
        "let p=new Proxy({x:42},{});let q=new Proxy(p,{ownKeys:Reflect.ownKeys});Object.keys(q)[0]===\"x\"?42:0",
    );
}

#[test]
fn proxy_missing_has() {
    check(
        "let p=new Proxy({},{isExtensible(){throw 1}});Reflect.has(new Proxy(p,{has(){return false}}),\"x\")?0:42",
    );
}

#[test]
fn proxy_delete_true() {
    check(
        "let p=new Proxy({x:1},{});Reflect.deleteProperty(new Proxy(p,{deleteProperty(){return 1}}),\"x\")?42:0",
    );
}

#[test]
fn proxy_set_true() {
    check("let p=new Proxy({x:1},{});Reflect.set(new Proxy(p,{set(){return 1}}),\"x\",2)?42:0");
}

#[test]
fn proxy_define_true() {
    check(
        "let p=new Proxy({},{});Reflect.defineProperty(new Proxy(p,{defineProperty(){return 1}}),\"x\",{value:2})?42:0",
    );
}

#[test]
fn proxy_get_prototype() {
    check(
        "let t={};let p=new Proxy(Object.create(t),{});Object.preventExtensions(p);let q=new Proxy(p,{getPrototypeOf(){return t}});Object.getPrototypeOf(q)===t?42:0",
    );
}

#[test]
fn proxy_set_prototype() {
    check(
        "let t={};let p=new Proxy(Object.create(t),{});Object.preventExtensions(p);let q=new Proxy(p,{setPrototypeOf(){return 1}});Reflect.setPrototypeOf(q,t)?42:0",
    );
}

#[test]
fn proxy_is_extensible() {
    check(
        "let p=new Proxy({},{});let q=new Proxy(p,{isExtensible(t){return Reflect.isExtensible(t)}});Object.isExtensible(q)?42:0",
    );
}

#[test]
fn proxy_prevent_extensions() {
    check(
        "let p=new Proxy({},{});let q=new Proxy(p,{preventExtensions(t){return Reflect.preventExtensions(t)}});Object.preventExtensions(q)===q?42:0",
    );
}

#[test]
fn proxy_get_invariant() {
    check(
        "let p=new Proxy(Object.freeze({x:1}),{});let q=new Proxy(p,{get(){return 2}});let r=0;try{q.x}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_set_invariant() {
    check(
        "let p=new Proxy(Object.freeze({x:1}),{});let q=new Proxy(p,{set(){return true}});let r=0;try{q.x=2}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_internal_throw() {
    check(
        "let p=new Proxy({},{getOwnPropertyDescriptor(){throw 42}});let q=new Proxy(p,{get(){return 1}});let r=0;try{q.x}catch(e){r=e}r",
    );
}

#[test]
fn proxy_nested_revocation() {
    check(
        "let a=Proxy.revocable({},{});let q=new Proxy(a.proxy,{get(){a.revoke();return 1}});let r=0;try{q.x}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_descriptor_order() {
    check(
        "let s=\"\";let t=new Proxy({},{getOwnPropertyDescriptor(){s+=\"a\"},isExtensible(){s+=\"b\";return true}});let p=new Proxy(t,{getOwnPropertyDescriptor(){return {get value(){s+=\"c\";return 42},configurable:true}}});let d=Object.getOwnPropertyDescriptor(p,\"x\");s===\"abc\"?d.value:0",
    );
}

#[test]
fn proxy_proxy_descriptor() {
    check("let d=new Proxy({value:42},{});let t={};Object.defineProperty(t,\"x\",d);t.x");
}

#[test]
fn proxy_proxy_as_descriptor_result() {
    check(
        "let d=new Proxy({value:42,configurable:true},{});let t=new Proxy({},{getOwnPropertyDescriptor(){return d}});Object.getOwnPropertyDescriptor(t,\"x\").value",
    );
}

#[test]
fn proxy_keys_order() {
    check(
        "let s=\"\";let p=new Proxy({a:1,b:2},{ownKeys(){s+=\"k\";return [\"a\",\"b\"]},getOwnPropertyDescriptor(t,k){s+=k;return Reflect.getOwnPropertyDescriptor(t,k)},isExtensible(){s+=\"e\";return true}});let q=new Proxy(p,{ownKeys(){return []}});Reflect.ownKeys(q);s===\"ekab\"?42:0",
    );
}

#[test]
fn proxy_frozen_value() {
    check(
        "let t=Object.freeze({x:42});let p=new Proxy(t,{});let q=new Proxy(p,{get(t,k){return t[k]}});q.x",
    );
}

#[test]
fn proxy_set_receiver() {
    check("let t=new Proxy({x:1},{});let q=new Proxy(t,{set:Reflect.set});q.x=42;t.x");
}

#[test]
fn proxy_extensibility_mismatch() {
    check(
        "let p=new Proxy({},{});let q=new Proxy(p,{isExtensible(){return false}});let r=0;try{Object.isExtensible(q)}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_hidden_trap() {
    check(
        "let p=new Proxy({},{isExtensible(){throw 42}});let q=new Proxy(p,{setPrototypeOf(){return true}});let r=0;try{Reflect.setPrototypeOf(q,null)}catch(e){r=e}r",
    );
}

#[test]
fn proxy_json_proxy() {
    check("let p=new Proxy({a:42},{});JSON.stringify(p)==='{\"a\":42}'?42:0");
}

#[test]
fn proxy_object_omit() {
    check("JSON.stringify({a:undefined,b:1,c:function(){},d:Symbol()})==='{\"b\":1}'?42:0");
}

#[test]
fn proxy_array_proxy() {
    check("let p=new Proxy([null,,true],{});JSON.stringify(p)===\"[null,null,true]\"?42:0");
}

#[test]
fn proxy_hook_order() {
    check(
        "let s=\"\";let o={a:{toJSON(k){s+=\"t\"+k;return 41}}};let t=JSON.stringify(o,function(k,v){s+=\"r\"+k;return k===\"a\"&&this===o?v+1:v});s===\"rtara\"&&t==='{\"a\":42}'?42:0",
    );
}

#[test]
fn proxy_root_this() {
    check(
        "let ok=false;let s=JSON.stringify(41,function(k,v){ok=this[k]===v&&k===\"\";return v+1});ok&&s===\"42\"?42:0",
    );
}

#[test]
fn proxy_list_order() {
    check("JSON.stringify({a:1,b:2,c:3},[\"b\",\"a\",\"b\"])==='{\"b\":2,\"a\":1}'?42:0");
}

#[test]
fn proxy_array_space() {
    check("JSON.stringify([1,{}],null,2)==='[\\n  1,\\n  {}\\n]'?42:0");
}

#[test]
fn proxy_object_space() {
    check("JSON.stringify({a:[42]},null,\"x\")==='{\\nx\"a\": [\\nxx42\\nx]\\n}'?42:0");
}

#[test]
fn proxy_cycle() {
    check("let a={};a.a=a;let r=0;try{JSON.stringify(a)}catch(e){if(e instanceof TypeError)r=42}r");
}

#[test]
fn proxy_same_sibling() {
    check("let a={n:42};JSON.stringify([a,a])==='[{\"n\":42},{\"n\":42}]'?42:0");
}

#[test]
fn proxy_raw_nested() {
    check("JSON.stringify([JSON.rawJSON(\"42.00\")])===\"[42.00]\"?42:0");
}

#[test]
fn proxy_getter_changes() {
    check(
        "let t={get a(){delete this.b;this.c=3;return 42},b:1};JSON.stringify(t)==='{\"a\":42}'?42:0",
    );
}

#[test]
fn proxy_replacer_dedup() {
    check(
        "let t={1:42,2:1};JSON.stringify(t,[1,new Number(1),new String(\"1\")])==='{\"1\":42}'?42:0",
    );
}

#[test]
fn proxy_sparse() {
    check("let a=[,42,,];Object.setPrototypeOf(a,{0:1});JSON.stringify(a)===\"[1,42,null]\"?42:0");
}

#[test]
fn proxy_replacer_throw() {
    check(
        "let x=0;try{JSON.stringify([1],function(k,v){if(k===\"0\")throw 42;return v})}catch(e){x=e}x",
    );
}

#[test]
fn proxy_raw_replacer() {
    check(
        "JSON.stringify({n:42n},function(k,v){return typeof v===\"bigint\"?String(v):v})==='{\"n\":\"42\"}'?42:0",
    );
}

#[test]
fn proxy_proxy_keys() {
    check(
        "let s=\"\";let p=new Proxy({a:1,b:2},{get(t,k){s+=\"g\"+k;return t[k]},getOwnPropertyDescriptor(t,k){s+=\"d\"+k;return Reflect.getOwnPropertyDescriptor(t,k)},ownKeys(){s+=\"o\";return [\"b\",\"a\"]}});let r=JSON.stringify(p);s===\"gtoJSONodbdagbga\"&&r==='{\"b\":2,\"a\":1}'?42:0",
    );
}

#[test]
fn proxy_proxy_runtime() {
    check(
        "let s=\"\";let p=new Proxy([42],{get(t,k){s+=k;return t[k]},has(){throw 0}});JSON.stringify(p)===\"[42]\"&&s===\"toJSONlength0\"?42:0",
    );
}

#[test]
fn proxy_number() {
    check("JSON.parse(\" 4.2e1 \")");
}

#[test]
fn proxy_negative_zero() {
    check("Object.is(JSON.parse(\"-0\"),-0)?42:0");
}

#[test]
fn proxy_duplicate() {
    check("JSON.parse('{\"x\":1,\"x\":42}').x");
}

#[test]
fn proxy_proto() {
    check(
        "let v=JSON.parse('{\"__proto__\":{\"x\":42}}');Object.getPrototypeOf(v)===Object.prototype?v.__proto__.x:0",
    );
}

#[test]
fn proxy_unicode() {
    check("JSON.parse('\"\\\\uD83D\\\\uDE03\"')===\"😃\"?42:0");
}

#[test]
fn proxy_surrogate() {
    check("JSON.parse('\"\\\\uD800\"').charCodeAt(0)===55296?42:0");
}

#[test]
fn proxy_escape() {
    check("JSON.parse('\"a\\\\tb\\\\n\\\\/\"')===\"a\\tb\\n/\"?42:0");
}

#[test]
fn proxy_array() {
    check("JSON.parse('[true,false,null,{\"k\":[42]}]')[3].k[0]");
}

#[test]
fn proxy_parse_order() {
    check(
        "let s=\"\";JSON.parse('{\"a\":[1,2],\"b\":3}',function(k,v){s+=k+\"!\";return v});s===\"0!1!a!b!!\"?42:0",
    );
}

#[test]
fn proxy_delete() {
    check(
        "let a=JSON.parse('[1,42]',function(k,v){return k===\"0\"?undefined:v});a.length===2&&!(0 in a)?a[1]:0",
    );
}

#[test]
fn proxy_source() {
    check("JSON.parse(\" 4.20e+01 \",function(k,v,c){return c.source===\"4.20e+01\"?v:0})");
}

#[test]
fn proxy_string_source() {
    check("JSON.parse('\"\\\\u0041\"',function(k,v,c){return c.source==='\"\\\\u0041\"'?42:0})");
}

#[test]
fn proxy_source_loss() {
    check(
        "let o=JSON.parse('{\"a\":0,\"b\":1}',function(k,v,c){if(k===\"a\")this.b=42;if(k===\"b\"&&\"source\" in c)throw 0;return v});o.b",
    );
}

#[test]
fn proxy_receiver() {
    check(
        "JSON.parse('42',function(k,v,c){return this[k]===42&&k===\"\"&&arguments.length===3?v:0})",
    );
}

#[test]
fn proxy_syntax_error() {
    check("let v=0;try{JSON.parse(\"[1,]\")}catch(e){if(e instanceof SyntaxError)v=42}v");
}

#[test]
fn proxy_coercion() {
    check("let x={toString(){return \"42\"}};JSON.parse(x)");
}

#[test]
fn proxy_reject_invalid_parent_before_query() {
    check(
        "let n=0;let p=new Proxy({},{isExtensible(){n++;return true}});let q=new Proxy(p,{getPrototypeOf(){return 1}});try{Reflect.getPrototypeOf(q)}catch(e){if(e instanceof TypeError)n+=42}n",
    );
}

#[test]
fn proxy_revoked_short_circuit() {
    check(
        "let t=Proxy.revocable({},{});let p=new Proxy(t.proxy,{set(){t.revoke();return false}});Reflect.set(p,\"x\",1)?0:42",
    );
}

#[test]
fn proxy_false_has_absent() {
    check(
        "let t=new Proxy({},{isExtensible(){throw 0}});let p=new Proxy(t,{getOwnPropertyDescriptor(){}});Object.hasOwn(p,\"x\")?0:42",
    );
}

#[test]
fn proxy_trap_object() {
    check(
        "let s=\"\";let d=new Proxy({value:42},{has(t,k){s+=\"h\"+k;return k in t},get(t,k){s+=\"g\"+k;return t[k]}});let v={};Object.defineProperty(v,\"x\",d);s===\"henumerablehconfigurablehvaluegvaluehwritablehgethset\"?v.x:0",
    );
}

#[test]
fn proxy_getter_descriptor() {
    check("let v={};let d=new Proxy({get(){return 42}},{});Reflect.defineProperty(v,\"x\",d);v.x");
}

#[test]
fn proxy_after_has_mutation() {
    check(
        "let t=Object.create(new Proxy({},{has(){Object.setPrototypeOf(t,{value:42});return true}}));let o={};Object.defineProperty(o,\"x\",t);o.x",
    );
}

#[test]
fn proxy_inherited_proxy_array() {
    check(
        "let a=Array(2);let p=new Proxy({},{has(t,k){return k===\"1\"},get(t,k){return k===\"constructor\"?Array:42}});Object.setPrototypeOf(a,p);let b=Array.prototype.map.call(a,x=>x);0 in b?0:b[1]",
    );
}

#[test]
fn proxy_get_same_nan() {
    check(
        "let p=new Proxy(Object.freeze({x:NaN}),{});let q=new Proxy(p,{get(){return NaN}});Number.isNaN(q.x)?42:0",
    );
}

#[test]
fn proxy_get_negative_zero() {
    check(
        "let p=new Proxy(Object.freeze({x:-0}),{});let q=new Proxy(p,{get(){return 0}});let r=0;try{q.x}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_same_value_after_snapshot() {
    check(
        "let t={};let p=new Proxy(t,{isExtensible(){Object.freeze(t);return false}});let q=new Proxy(p,{getOwnPropertyDescriptor(){return {value:42,configurable:true}}});let r=0;try{Object.getOwnPropertyDescriptor(q,\"x\")}catch(e){if(e instanceof TypeError)r=42}r",
    );
}

#[test]
fn proxy_ownkeys_delay() {
    check(
        "let a=Object.freeze({a:1,b:2});let p=new Proxy(a,{getOwnPropertyDescriptor(t,k){if(k===\"b\")throw 42;return Reflect.getOwnPropertyDescriptor(t,k)}});let q=new Proxy(p,{ownKeys(){return []}});let r=0;try{Reflect.ownKeys(q)}catch(e){r=e}r",
    );
}

#[test]
fn proxy_ownkeys_symbol() {
    check(
        "let x=Symbol();let t=Object.preventExtensions({[x]:42});let p=new Proxy(t,{});let q=new Proxy(p,{ownKeys(){return [x]}});q[Reflect.ownKeys(q)[0]]",
    );
}

#[test]
fn proxy_ownkeys_dupes() {
    check(
        "let p=new Proxy({},{isExtensible(){throw 0}});let q=new Proxy(p,{ownKeys(){return [\"a\",\"a\"]}});let n=0;try{Reflect.ownKeys(q)}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn proxy_nested_prototype_chain() {
    check(
        "let p=new Proxy({x:1},{});let t=Object.create(p);let h=Object.create(new Proxy({get(){return 42}},{}));new Proxy(t,h).x",
    );
}

#[test]
fn proxy_proxy_list_and_gap() {
    check(
        "let s=\"\";let p=new Proxy([\"x\"],{get(t,k){s+=k;return t[k]}});let v=new Number(1);v.valueOf=()=>{s+=\"g\";return 1};let r=JSON.stringify({x:1},p,v);s===\"length0g\"&&r==='{\\n \"x\": 1\\n}'?42:0",
    );
}

#[test]
fn proxy_replacer_breaks_cycle() {
    check(
        "let a=[0];a[0]=a;JSON.stringify(a,function(k,v){return k===\"0\"?42:v})===\"[42]\"?42:0",
    );
}

#[test]
fn proxy_space_clamp() {
    check("JSON.stringify([0],null,99)===\"[\\n          0\\n]\"?42:0");
}

#[test]
fn proxy_array_proxy_holes() {
    check("let a=new Proxy([,42],{has(){throw 0}});JSON.stringify(a)===\"[null,42]\"?42:0");
}

#[test]
fn proxy_raw_roundtrip() {
    check(
        "let x=JSON.parse('{\"a\":12345678901234567890}',(k,v,c)=>k===\"a\"?JSON.rawJSON(c.source):v);JSON.stringify(x)==='{\"a\":12345678901234567890}'?42:0",
    );
}

#[test]
fn proxy_delete_frozen_revive() {
    check(
        "let a=JSON.parse('[41,1]',function(k,v){if(k===\"0\"){Object.freeze(this);return 0}if(k===\"1\")return undefined;return v});a[0]+a[1]",
    );
}

#[test]
fn proxy_replace_proxy_revive() {
    check(
        "let n=0;JSON.parse('[1,2]',function(k,v,c){if(k===\"0\")this[1]=new Proxy({x:2},{defineProperty(){n=42;return false}});return v});n",
    );
}

#[test]
fn proxy_array_grows_revive() {
    check(
        "let r=JSON.parse('{\"x\":1,\"a\":[41]}',function(k,v,c){if(k===\"x\")this.a.push(1);if(k===\"1\"&&\"source\" in c)throw 0;return v});r.a[0]+r.a[1]",
    );
}

#[test]
fn proxy_duplicate_record() {
    check("JSON.parse('{\"a\":4,\"a\":42.0}',(k,v,c)=>k===\"a\"&&c.source!==\"42.0\"?0:v).a");
}

#[test]
fn proxy_source_object() {
    check(
        "JSON.parse('{\"x\":1}',function(k,v,c){if(k===\"\")return !(\"source\" in c)&&Object.getPrototypeOf(c)===Object.prototype?42:0;return v})",
    );
}

#[test]
fn proxy_parse_no_eval() {
    check("let n=0;try{JSON.parse('{\"x\": (n=4)}')}catch(e){if(e instanceof SyntaxError)n+=42}n");
}

#[test]
fn proxy_parse_no_callback_on_error() {
    check(
        "let n=0;try{JSON.parse(\"[0,1,]\",()=>n++)}catch(e){if(e instanceof SyntaxError)n+=42}n",
    );
}

#[test]
fn proxy_parse_escapes() {
    check(
        "let v=JSON.parse('\"\\\\u0000\\\\uDFFF\"');v.charCodeAt(0)===0&&v.charCodeAt(1)===57343?42:0",
    );
}

#[test]
fn proxy_reject_numbers() {
    check(
        "let n=0;for(let v of [\"01\",\"1.\",\"-\",\"1e-\",\"Infinity\",\"NaN\",\"0x10\"]){try{JSON.parse(v)}catch(e){if(e instanceof SyntaxError)n+=6}}n",
    );
}

#[test]
fn proxy_reject_structure() {
    check(
        "let n=0;for(let v of [\"[}\",\"{]\",\"[1,]\",\"{}x\",\"[1 2]\",\"[,,]\",\"{'a':1}\"]){try{JSON.parse(v)}catch(e){if(e instanceof SyntaxError)n+=6}}n",
    );
}
