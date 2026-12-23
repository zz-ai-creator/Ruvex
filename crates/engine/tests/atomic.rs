#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;
#[test]
fn integer_conversion_and_wraparound() {
    check(
        "let a=new Int8Array(1);Atomics.store(a,0,298.5)===298&&Atomics.add(a,0,128)===42&&Atomics.load(a,0)===-86&&42",
    );
    check(
        "let a=new BigUint64Array(1),v=18446744073709551658n;Atomics.store(a,0,v)===v&&Atomics.compareExchange(a,0,v,-1n)===42n&&a[0]===18446744073709551615n&&42",
    );
    check(
        "let a=new Int32Array(1);a[0]=2;Atomics.add(a,0,{valueOf(){a[0]=40;return 2}})===40&&a[0]",
    );
    check(
        "let b=new ArrayBuffer(8,{maxByteLength:16}),a=new Int32Array(b);let n=0;try{Atomics.store(a,1,{valueOf(){b.resize(0);return 3}})}catch(e){if(e instanceof TypeError)n=42}n",
    );
}

#[test]
fn wait_locations_and_count() {
    check(
        "let a=new Int32Array(new SharedArrayBuffer(16)),b=new BigInt64Array(a.buffer,8);Atomics.waitAsync(a,2,0);Atomics.waitAsync(b,0,0n);Atomics.notify(a,0)===0&&Atomics.notify(b,0,1)===1&&Atomics.notify(a,2)===1&&42",
    );
    check(
        "let a=new Int32Array(new SharedArrayBuffer(4));Atomics.wait(a,0,1)==='not-equal'&&Atomics.waitAsync(a,0,0,0).value==='timed-out'&&42",
    );
}
