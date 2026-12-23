#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn keyed_collections_preserve_identity_order_and_close() {
    for src in [
        "[...new Set().add(42)][0]",
        "[...new Map().set('key',42)][0][1]",
        "new Map().set('a',42).get('a')",
        "new Set([1,1,2]).size+40",
        "let k={};let m=new Map([[k,42]]);!m.has({})&&m.get(k)",
        "let m=new Map([[-0,1],[NaN,20],[0,22]]);m.size===2&&Object.is(m.keys().next().value,0)&&m.get(0)+m.get(NaN)",
        "let s=Symbol();new Map([[s,42]]).get(s)",
        "let m=new Map([['ab',42]]);m.get('a'+'b')",
        "new Map([[42n,42]]).get(41n+1n)",
        "let s=new Set([1,2]);let it=s.values();it.next();s.delete(2);s.add(42);it.next().value",
        "let s=new Set([1,2]);let it=s.values();it.next();s.clear();s.add(42);it.next().value",
        "let m=new Map([[1,20],[2,2]]);let n=0;m.forEach((v,k)=>{n+=v;if(k===1)m.set(3,20)});n",
        "let m=new Map([[1,2]]);let [k,v]=m.entries().next().value;k+v+39",
        "let s=new Set([42]);s.keys===s.values&&s.values===s[Symbol.iterator]&&s.keys().next().value",
        "let m=new Map([[1,42]]);m.entries===m[Symbol.iterator]&&m.values().next().value",
        "let n=0;let it={[Symbol.iterator](){return this},next(){return {value:1}},return(){n=42;return {}}};try{new Map(it)}catch(e){n}",
        "let s=new Set([1,2]);try{Map.prototype.has.call(s,2)}catch(e){e instanceof TypeError&&42}",
        "let a=new Map();for(let i=0;i<20;i++)a.set(i,i);a.get(19)+a.size+3",
    ] {
        check(src)
    }
}

#[test]
fn algebra_and_grouping_resume_after_observable_effects() {
    for src in [
        "Map.groupBy([42,1,2],x=>x%2).get(0)[0]",
        "let k={};Map.groupBy([42],()=>k).get(k)[0]",
        "let m=new Map();m.getOrInsert(1,42);m.getOrInsert(1,0)",
        "let m=new Map();m.getOrInsertComputed(-0,k=>{m.set(0,1);return Object.is(k,0)&&42});m.get(0)",
        "let a=new Set([1,42]);a.intersection(new Set([42])).values().next().value",
        "new Set([1,42]).difference(new Set([1])).values().next().value",
        "new Set([1]).union(new Set([42])).has(42)&&42",
        "new Set([42,2]).symmetricDifference(new Set([2])).values().next().value",
        "new Set([1]).isSubsetOf(new Set([1,2]))&&42",
        "!new Set([1]).isSupersetOf(new Set([2]))&&42",
        "new Set([1,2]).isDisjointFrom(new Set([42]))&&42",
        "let n=0;let b={get size(){n+=10;return 1},get has(){n+=10;return ()=>true},get keys(){n+=22;return ()=>{throw 0}}};new Set([42]).intersection(b).has(42)&&n",
        "let a=new Set([42]);let b={size:1,has(){a.clear();return true},keys(){}};a.difference(b).size===0&&42",
        "let n=0;let b={size:1,has(){},keys(){return {next(){return {value:1}},return(){n++;return {}}}}};!new Set([1,2]).isDisjointFrom(b)&&n===1&&42",
    ] {
        check(src)
    }
}

#[test]
fn construction_resolves_the_derived_prototype_before_the_adder() {
    for src in [
        "class M extends Map{};let a=new M([[1,42]]);a instanceof M&&a.get(1)",
        "class S extends Set{add(k){return super.add(k+1)}}let a=new S([41]);a.has(42)&&42",
        "function F(){}let a=Reflect.construct(Map,[],F);Object.getPrototypeOf(a)===F.prototype&&42",
        "function F(){}let a=Reflect.construct(Set,[],F);Object.getPrototypeOf(a)===F.prototype&&42",
    ] {
        check(src)
    }
}

#[test]
fn weak_keys_survive_suspensions_without_becoming_enumerable() {
    for src in [
        "let k={};new WeakMap([[k,42]]).get(k)",
        "let k=Symbol('x');let s=new WeakSet([k]);s.has(k)&&!s.has(Symbol.for('x'))&&42",
        "let s=new WeakSet();s.add(Symbol.iterator).has(Symbol.iterator)&&42",
        "let m=new WeakMap();try{m.set(Symbol.for('x'),42)}catch(e){e instanceof TypeError&&42}",
        "let m=new WeakMap();let k={};m.getOrInsertComputed(k,x=>{m.set(x,0);return 42});m.get(k)",
        "let s=new WeakSet();try{Set.prototype.clear.call(s)}catch(e){e instanceof TypeError&&42}",
        "let k={};let m=new WeakMap();let a=m.set(k,42);a===m&&m.has(k)&&m.delete(k)&&!m.has(k)&&42",
        "let n=0;let it={[Symbol.iterator](){return this},next(){return {value:1}},return(){n=42;return {}}};try{new WeakSet(it)}catch(e){n}",
        "class S extends WeakSet{};let k={};let s=new S([k]);s instanceof S&&s.has(k)&&42",
    ] {
        check(src)
    }
}

#[test]
fn numeric_keys_survive_growth_deletion_and_reinsertion() {
    check(
        r#"let m=new Map(),s=new Set();
        for(let i=-32;i<32;i++){m.set(i,i+1);s.add(i)}
        m.set(-0,42);m.set(0/0,1);m.set(Math.sqrt(-1),2);
        s.add(-0);s.add(NaN);s.add(0/0);
        let ok=m.size===65&&s.size===65&&m.get(NaN)===2&&m.get(0)===42;
        for(let i=1;i<32;i++)ok=ok&&m.delete(i)&&s.delete(-i);
        for(let i=1;i<32;i++){m.set(i,i);s.add(-i)}
        ok&&m.get(30)===30&&s.has(-30)&&m.size===65&&s.size===65&&42"#,
    );
}
