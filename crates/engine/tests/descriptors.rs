#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn create_and_define_share_the_same_descriptor_conversion() {
    for s in [
        "let p={x:40};let o=Object.create(p,{y:{value:2}});o.x+o.y",
        "let o=Object.create(null,{x:{value:42}});Object.getPrototypeOf(o)===null&&o.x",
        "let o={};let r=Object.defineProperties(o,{x:{value:42}});let d=Object.getOwnPropertyDescriptor(r,'x');o===r&&!d.writable&&!d.enumerable&&!d.configurable&&d.value",
        "let d=Object.create({value:42});Object.create(null,{x:d}).x",
        "let o=Object.create(null,{x:{get(){return this.y+1}},y:{value:41}});o.x",
        "let n=0;let o=Object.defineProperties({},{x:{set(v){n=v}}});o.x=42;n",
        "let o={x:40};Object.defineProperties(o,{x:{},y:{value:2}});o.x+o.y",
        "let d={x:{value:42}};Object.defineProperties(d,d);d.x",
        "Object.create(null,{['__proto__']:{value:42}}).__proto__",
        "let d={['\\uD800']:{value:42}};Object.defineProperties({},d)['\\uD800']",
        "let o={x:42};Object.defineProperties(o,false)===o&&Object.defineProperties(o,'').x",
        "let o=Object.create({x:42},undefined);o.x",
        "try{Object.create(null,null)}catch(e){e instanceof TypeError&&42}",
        "try{Object.defineProperties({},'x')}catch(e){e instanceof TypeError&&42}",
        "let n=42;try{Object.defineProperties(0,{get x(){n=0}})}catch(e){n}",
        "Object.defineProperties.length===2&&Object.defineProperties.name==='defineProperties'&&42",
    ] {
        check(s)
    }
}

#[test]
fn snapshot_keys_but_recheck_enumerability_and_read_getters_once() {
    for s in [
        "let n=0;let p={get a(){delete this.b;this.c={value:1};n++;return {value:41}},b:{value:0}};let o=Object.create(null,p);!('b' in o)&&!('c' in o)&&o.a+n",
        "let p={get a(){Object.defineProperty(this,'b',{enumerable:true});return {value:40}}};Object.defineProperty(p,'b',{configurable:true,value:{value:2}});let o=Object.create(null,p);o.a+o.b",
        "let p={get a(){delete this.a;return {value:42}}};Object.create(null,p).a",
        "let d={value:42};let p={a:d,get b(){d.value=1;return {value:2}}};Object.defineProperties({},p).a",
        "let k=0;let p={get x(){k=k*10+2;return {}},get 3(){k=k*10+4;return {}}};Object.defineProperties({},p);k",
        "let p=Object.create({z:{value:1}});p.x={value:42};let o=Object.create(null,p);!('z' in o)&&o.x",
        "let n=0;let o=Object.create(null,{get x(){n++;return {get value(){n++;return 40}}}});o.x+n",
        "let o=Object.create(null,{get x(){return Object.create({value:42})}});o.x",
        "let p={get x(){return {value:20}},get y(){return {value:22}}};let o=Object.defineProperties.apply(null,[{},p]);o.x+o.y",
    ] {
        check(s)
    }
}

#[test]
fn conversion_errors_precede_commit_and_write_errors_keep_previous_writes() {
    for s in [
        "let o={};try{Object.defineProperties(o,{x:{value:1},y:{value:2,get:undefined}})}catch(e){!('x' in o)&&e instanceof TypeError&&42}",
        "let o={};try{Object.defineProperties(o,{x:{value:1},y:2})}catch(e){!('x' in o)&&42}",
        "let o={};try{Object.defineProperties(o,{x:{value:1},get y(){throw 42}})}catch(e){!('x' in o)&&e}",
        "let n=0;try{Object.create(null,{x:{get:1,get set(){n++}}})}catch(e){n===0&&42}",
        "let o={};try{Object.defineProperties(o,{x:{value:1},y:{get value(){throw 42}}})}catch(e){!('x' in o)&&e}",
        "let o={};Object.defineProperty(o,'y',{value:1});try{Object.defineProperties(o,{x:{value:41},y:{value:2},z:{}})}catch(e){!('z' in o)&&o.x+o.y}",
        "let o={};let p={get a(){return {value:41}},get b(){return {value:('a' in o)?0:1}}};Object.defineProperties(o,p);o.a+o.b",
    ] {
        check(s)
    }
}

#[test]
fn length_conversion_and_descending_delete_resume_without_repeating_getters() {
    for s in [
        "let a=[1,2,3];Object.defineProperties(a,{length:{value:1},x:{value:41}});a.length+a.x",
        "let a=[1,2];let n=0;let v={valueOf(){n++;return 1}};Object.defineProperty(a,'length',{value:v});39+a.length+n",
        "let n=0;let a=[1,2,3];Object.defineProperties(a,{length:{value:{valueOf(){n++;return 1}}},x:{value:39}});a.length+a.x+n",
        "let a=[1,2,3];let i=0;try{Object.defineProperties(a,{length:{value:{valueOf(){return ++i}}}})}catch(e){e instanceof RangeError&&a.length===3&&i+40}",
        "let a=[1,2,3];let i=0;Object.defineProperty(a,'length',{value:{valueOf(){return i++?1:4294967297}}});i+a.length+39",
        "let n=0;let a=[1,2,3];let v={valueOf(){n++;return 1}};let p={length:{value:v},get x(){return {value:n+41}}};Object.defineProperties(a,p);a.length+a.x",
        "let n=0;let a=[1,2,3];let v={get valueOf(){n++;return ()=>1}};Object.defineProperties(a,{length:{value:v}});n+a.length+39",
        "let a=[0,1,2];Object.defineProperty(a,'1',{configurable:false});try{Object.defineProperties(a,{length:{value:0,writable:false},x:{value:0}})}catch(e){!('x' in a)&&!(2 in a)&&!Object.getOwnPropertyDescriptor(a,'length').writable&&a.length+40}",
        "let a=[1,2];let n=0;let v={valueOf(){n++;if(n===2)throw 40;return 0}};try{Object.defineProperties(a,{length:{value:v}})}catch(e){e+a.length}",
    ] {
        check(s)
    }
}

#[test]
fn accessor_helpers_preserve_keys_descriptors_and_receivers() {
    for src in [
        "let o={},k=Symbol(),f=function(){return this.x};o.x=42;o.__defineGetter__(k,f);o.__lookupGetter__(k)===f&&o[k]",
        "let a={},b=Object.create(a);a.__defineSetter__('x',function(v){this.y=v});b.x=42;b.y",
        "let a={get x(){throw 1}},b=Object.create(a);b.__lookupGetter__('x')===Object.getOwnPropertyDescriptor(a,'x').get&&42",
        "let a={get x(){throw 1}},b=Object.create(a,{x:{value:1}});b.__lookupGetter__('x')===undefined&&42",
        "let n=0;try{({}).__defineSetter__({toString(){n++;return 'x'}},undefined)}catch(e){n===0&&e instanceof TypeError&&42}",
        "let n=0;let p=new Proxy({get x(){throw 1}},{getOwnPropertyDescriptor(t,k){n++;return Reflect.getOwnPropertyDescriptor(t,k)}});let k={toString(){n++;return 'x'}};({__proto__:p}).__lookupGetter__(k);n===2&&42",
        "Object.defineProperty(this,'field',{value:1,writable:true});Object.defineProperties(this,{field:{value:42}});this.field",
        "this.value=42;let o={};Object.defineProperty(o,'x',this);o.x",
        "var value=42;let o={};Object.defineProperty(o,'x',this);o.x",
        "Object.prototype.value=42;let o={};Object.defineProperty(o,'x',this);o.x",
    ] {
        check(src);
    }
}
