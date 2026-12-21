#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn shift_observes_effects_and_holes() {
    for s in [
        "[42,1].shift()",
        "let a=[0,,42];a.shift();0 in a?0:a[1]",
        "let a=[,3];Array.prototype[0]=42;a.shift()",
        "let v=0;let a={length:3,set 0(n){v=n;return 99},1:40,2:2};Array.prototype.shift.call(a);v+a[1]",
        "let x=0;let a={get length(){return -1},set length(n){x=42+n}};Array.prototype.shift.call(a);x",
        "let a=[0,42,3];Object.defineProperty(a,1,{writable:false});try{a.shift()}catch(e){}a[0]",
        "let a=Array(4294967295);a[4294967294]=42;a.shift();a[4294967293]",
        "let a=[42,2];Object.defineProperty(a,0,{get(){a[1]++;return 39},set(v){this.n=v}});a.shift()+a.n",
    ] {
        check(s);
    }
}

#[test]
fn unshift_observes_effects_and_holes() {
    for s in [
        "let a=[1,2];a.unshift(42);a[0]",
        "let a=[,42];a.unshift(1,2);2 in a?0:a[3]",
        "let a=[,];Array.prototype[0]=42;a.unshift(1);a[1]",
        "Array.prototype.unshift.call({length:42})",
        "let x=0;try{Array.prototype.unshift.call({length:9007199254740991},1)}catch(e){if(e instanceof TypeError)x=42}x",
        "let a={0:39,length:1};let n=Array.prototype.unshift.call(a,1,2);a[2]+n",
        "let a=Array(4294967294);a[9]=42;a.unshift(0);!(9 in a)&&a[10]",
        "let a=[40];let n=0;Object.defineProperty(a,0,{get(){return 40},set(x){n=x}});a.unshift(2);n+a[1]",
    ] {
        check(s);
    }
}

#[test]
fn fill_observes_effects_and_holes() {
    for s in [
        "let a={length:3};Array.prototype.fill.call(a,42,1,2);0 in a||2 in a?0:a[1]",
        "let a=[,0];a.fill(42)===a?a[0]:0",
        "let a=[1,0];a.fill(41,-1,Infinity);a[1]+a[0]",
        "let a={length:9007199254740991};Array.prototype.fill.call(a,42,-1);a[9007199254740990]",
        "let a=new Uint8Array(2),n=19;Array.prototype.fill.call(a,{valueOf(){n++;return n}});a[0]+a[1]+1",
        "let a=[1,2];Object.defineProperty(a,1,{writable:false});try{a.fill(42)}catch(e){}a[0]",
        "let a=[0,1];let k=0;a.fill(42,{valueOf(){a.length=1;k++;return 1}});k===1?a[1]:0",
        "let n=0;try{Array.prototype.fill.call('x',42)}catch(e){if(e instanceof TypeError)n=42}n",
    ] {
        check(s);
    }
}

#[test]
fn copy_observes_effects_and_holes() {
    for s in [
        "[1,2,42].copyWithin(0,1)[1]",
        "[1,42,3].copyWithin(1,0)[2]",
        "let a=[1,,42];a.copyWithin(0,1);0 in a?0:a[1]",
        "let a=[0,,];Array.prototype[1]=42;a.copyWithin(0,1)[0]",
        "let a={0:42,length:3};Array.prototype.copyWithin.call(a,-1,0,1)[2]",
        "let n=0;[1].copyWithin({valueOf(){n=4;return 3}},{valueOf(){n=n*10+2;return 0}});n",
        "let a=Array(4294967295);a[31]=42;a.copyWithin(1,0);!(31 in a)&&a[32]",
        "let n=0;let o={length:6,get 0(){n=n*10+4;return 0},get 1(){n=n*10+2;return 1}};Array.prototype.copyWithin.call(o,4,0,2);n",
        "let n=0;let o={length:1,get 0(){n+=40;return 2},set 0(v){n+=v}};Array.prototype.copyWithin.call(o,0);n",
    ] {
        check(s);
    }
}

#[test]
fn reverse_observes_effects_and_holes() {
    for s in [
        "let a=[,42];a.reverse();1 in a?0:a[0]",
        "let a=[,0];Array.prototype[0]=42;a.reverse()[1]",
        "let a=[0,1];let n=0;Object.defineProperty(a,0,{get(){a[1]=42;return 2},set(x){n=x}});a.reverse();n",
        "let a=[42,,];a.reverse();0 in a?0:a[1]",
        "let a={length:3,0:42};Array.prototype.reverse.call(a)[2]",
        "let a=[0,42];Object.defineProperty(a,1,{writable:false});try{a.reverse()}catch(e){}a[0]",
        "let a=Array(4294967295);a[31]=42;a.reverse();!(31 in a)&&a[4294967263]",
        "let a=[42,,];Object.defineProperty(a,1,{get(){delete a[0];return 0}});let v=0;try{a.reverse()}catch(e){if(e instanceof TypeError)v=42}v",
        "let v=0;let o={length:2,get 0(){return 2},set 0(x){v=x;return 99},get 1(){return 40},set 1(x){v+=x}};Array.prototype.reverse.call(o);v",
    ] {
        check(s);
    }
}
