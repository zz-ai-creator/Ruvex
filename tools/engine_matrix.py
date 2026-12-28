"""Generate checked JS workloads and run isolated warm-script adapters."""
import argparse
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import time
from threading import Timer


BOA = "337a3668a0dc86dd401ea20906e782249a64a228"
FIXTURES = {
    "strings/concat": ("10_000", "40", 108, "b07e52ffff9942196eb8d19524869c51d6548b16b54edb5067fecec302767ba9"),
    "prototypes/chain": ("100_000", "32", 4032, "841f43f3cae0ca540db9b69cb1235e8c7d0a4c850a2243ea44df55c475dbd662"),
    "properties/access": ("50_000", "20", 19860, "92c8877a4695efb52c15306f978aef5822d093303606ed2404d6096d7a1a70e3"),
}


def core_workloads():
    yield "scalar", "6 * 7;", 42
    yield "math", "var x=1;" + "x=(x*3+7)%1009;" * 64 + "x;", 66
    yield "call", "function step(a,b){return (a*3+b)%1009;}var x=1;" + "x=step(x,7);" * 32 + "x;", 393
    yield "object", "var p={x:1,y:7};" + "p.x=(p.x*3+p.y)%1009;" * 32 + "p.x;", 393
    yield "string", "var s='';" + "s=s+'ab';" * 16 + "s==='" + "ab" * 16 + "'?42:0;", 42
    yield "loop", "(function(){let s=0;for(let i=0;i<100;i++)s+=i;return s})()", 4950
    yield "branch", '(function(){let x=0;for(let i=0;i<64;i++)x+=i%3?i:-i;return x})()', 630
    yield "bitwise", '(function(){let x=7;for(let i=0;i<32;i++)x=((x<<5)-x+i)^123;return x})()', 509755639
    yield "float", '(function(){let x=1.5;for(let i=0;i<32;i++)x=x*.875+i;return Math.floor(x*100)})()', 19291
    yield "builtin", '(function(){let x=0;for(let i=1;i<=32;i++)x+=Math.floor(Math.sqrt(i)*100);return x})()', 12317
    yield "closure", '(function(){let x=1;function f(i){return x+=i}for(let i=0;i<16;i++)f(i);return x})()', 121
    yield "recursion", '(function(){function f(n){return n<2?n:f(n-1)+f(n-2)}return f(7)})()', 13
    yield "prototype", '(function(){let a=Object.create({x:7}),n=0;for(let i=0;i<16;i++)n+=a.x;return n})()', 112
    yield "accessor", '(function(){let a={x:3,get y(){return this.x+1}},n=0;for(let i=0;i<16;i++)n+=a.y;return n})()', 64
    yield "array", '(function(){let a=[],n=0;for(let i=0;i<32;i++)a.push(i);for(let i=0;i<32;i++)n+=a[i];return n})()', 496
    yield "typed", '(function(){let a=new Uint16Array(32),n=0;for(let i=0;i<32;i++){a[i]=i*3000;n+=a[i]}return n})()', 832640
    yield "map", '(function(){let m=new Map(),n=0;for(let i=0;i<16;i++){m.set(i,i*3);n+=m.get(i)}return n})()', 360
    yield "set", '(function(){let s=new Set();for(let i=0;i<16;i++)s.add(i%7);return s.size})()', 7
    yield "unicode", '(function(){let s="a\\ud83d\\ude00β".repeat(8),n=0;for(let i=0;i<s.length;i++)n+=s.charCodeAt(i);return n})()', 905856
    yield "bigint", '(function(){let x=1n;for(let i=0;i<16;i++)x=x*31n+7n;return Number(x%997n)})()', 896
    yield "regex", '(function(){let re=/[a-z]+[0-9]+/g;return "abc12def34ghi56".match(re).length})()', 3
    yield "throw", '(function(){let n=0;for(let i=0;i<8;i++)try{throw i}catch(e){n+=e}return n})()', 28
    yield "iterator", '(function(){let n=0;for(let i of [1,2,3,4,5,6,7,8])n+=i;return n})()', 36
    yield "convert", '(function(){let n=0;for(let i=0;i<16;i++)n+=Number(String(i));return n})()', 120
    yield "dsp", """(function(){
 let seed=12345, mix=0, peak=0, sum=0;
 for(let i=0;i<128;i++){
   seed=(seed*1664525+1013904223)>>>0;
   let a=(seed&65535)-32768;
   let b=(seed>>>16)-32768;
   mix=(mix*5+a*3+b*2)>>3;
   if(mix>32767) mix=32767;
   if(mix< -32768) mix=-32768;
   let level=mix<0?-mix:mix;
   if(level>peak) peak=level;
   sum=(sum+level*(i+1))|0;
 }
 return sum+peak;
})()""", 67964216
    yield "particles", """(function(){
 let particles=[];
 for(let i=0;i<8;i++){
   particles.push({x:i*13,y:i*7,vx:i%11+1,vy:i%5+1});
 }
 let score=0;
 for(let t=0;t<4;t++){
   for(let i=0;i<8;i++){
     let p=particles[i];
     p.vy+=1;
     p.x+=p.vx; p.y+=p.vy;
     if(p.x>900||p.x<0) p.vx=-p.vx;
     if(p.y>=480){p.y=480;p.vy=-p.vy;}
     score=(score+p.x*31+p.y*17+i)|0;
   }
 }
 return score;
})()""", 76026
    yield "events", """(function(){
 function adjust(x,t){
   if(x>t) return (x*7+t)>>3;
   return (x*3+t)>>2;
 }
 let state=[0,0,0,0,0,0,0,0], total=0;
 for(let i=0;i<32;i++){
   let event={channel:i%8, value:(i*71+19)%1024, active:i%5!==0};
   let k=event.channel;
   state[k]=adjust(state[k],event.active?event.value:0);
   if(i%8===7){
     let label="frame-"+i+"-"+state[k];
     total+=state.reduce((a,b)=>a+b,0)+label.length;
   }
 }
 return total;
})()""", 6319
    yield "json", '(function(){let a=[];for(let i=0;i<8;i++)a.push({id:i,label:"item"+i});return JSON.parse(JSON.stringify(a))[7].label.length})()', 5
    yield "pipeline", '(function(){return Array.from({length:20},(_,i)=>i).filter(x=>x%2).map(x=>x*x).reduce((a,b)=>a+b,0)})()', 1330
    yield "sort", '(function(){let a=[11,45,32,5,7,21,80,1,98,55,19,4];a.sort((a,b)=>a-b);return a[3]*100+a[9]})()', 755
    yield "generator", '(function(){function* g(){for(let i=0;i<8;i++)yield i*i}let n=0;for(let x of g())n+=x;return n})()', 140
    yield "binary", '(function(){let d=new DataView(new ArrayBuffer(32)),n=0;for(let i=0;i<8;i++){d.setUint32(i*4,i*31,true);n+=d.getUint32(i*4,false)}return n})()', 14562623488
    yield "classes", '(function(){class A{constructor(x){this.x=x}f(){return this.x}}class B extends A{f(){return super.f()+1}}let n=0;for(let i=0;i<8;i++)n+=new B(i).f();return n})()', 36
    yield "tokenize", '(function(){let s="red:1,blue:3,green:2",n=0;for(let w of s.split(",")){let [k,v]=w.split(":");n+=k.length*Number(v)}return n})()', 25
    yield "dispatch", '(function(){let a=[x=>x+1,x=>x*3,x=>x-2],n=1;for(let i=0;i<24;i++)n=a[i%3](n);return n})()', 9841
    yield "proxy", '(function(){let obj=new Proxy({a:1},{get(t,k){return t[k]+2}}),sum=0;for(let i=0;i<16;i++)sum+=obj.a;return sum})()', 48


def workloads(fixtures):
    yield from core_workloads()
    yield from boa_workloads(fixtures)


def boa_workloads(fixtures):
    for name, (old, new, expected, digest) in FIXTURES.items():
        data = (fixtures / (name + ".js")).read_bytes().replace(b"\r\n", b"\n")
        if hashlib.sha256(data).hexdigest() != digest or data.count(old.encode()) != 1:
            raise ValueError(f"Use Boa {BOA} benches/scripts/{name}.js")
        yield name.split("/")[0], "(function(){\n" + data.decode().replace(old, new) + "\nreturn main()})()", expected


def data_workloads():
    """Separate JSON operations and property access without changing the headline matrix."""
    records = [{"id": i, "label": f"item{i}"} for i in range(8)]
    def encode(obj):
        return json.dumps(obj, separators=(",", ":"))

    text = encode(records)
    checksum = sum(ord(c) for c in text)
    yield "json-parse", (
        f"(function(){{let a=JSON.parse({encode(text)});"
        "return a.length+a[0].label.length+a[3].id+a[7].label.charCodeAt(4)})()"
    ), 71
    yield "json-stringify", (
        f"(function(){{let a={text};let s=JSON.stringify(a);"
        f"return s==={encode(text)}?s.length:-1}})()"
    ), len(text)
    yield "json-text", (
        f"(function(){{let s={encode(text)},n=0;"
        "for(let i=0;i<s.length;i++)n+=s.charCodeAt(i);return n})()"
    ), checksum
    for shape, setup, target, field in [
        ("fixed", "let o={x:1,y:2};", "o", ".x"),
        ("dynamic", "let o={x:1,y:2},keys=['x','y'];", "o", "[keys[i&1]]"),
        ("mono", "let a=[{x:1,y:2},{x:2,y:3},{x:3,y:4},{x:4,y:5}];", "a[i&3]", ".x"),
        ("poly", "let a=[{x:1},{y:3,x:2},{x:3,z:4},{z:5,y:6,x:4}];", "a[i&3]", ".x"),
    ]:
        access = target + field
        prefix = "(function(){" + setup
        yield "read-" + shape, (
            prefix + "let n=0;for(let i=0;i<64;i++)n+=" + access + ";return n})()"
        ), {"fixed": 64, "dynamic": 96}.get(shape, 160)
        end = {"fixed": "o.x", "dynamic": "o.x+o.y"}.get(shape, "a[0].x+a[1].x+a[2].x+a[3].x")
        yield "write-" + shape, (
            prefix + "for(let i=0;i<64;i++)" + access + "=i+1;return " + end + "})()"
        ), {"fixed": 64, "dynamic": 127}.get(shape, 250)
    yield "write-new", (
        "(function(){let o={};for(let i=0;i<32;i++)o['field'+i]=i;"
        "return o.field0+o.field15+o.field31})()"
    ), 46


def serialization_workloads(*, extended=False):
    """Keep the original three workloads independently reproducible."""
    yield next(row for row in data_workloads() if row[0] == "json-stringify")
    cases = [
        ("json-numbers", list(range(32))),
        ("json-mixed", [1, None, "x", True, {"v": 3}, [2, False], "line\n"] * 2),
    ]
    if extended:
        cases[1:1] = [
            ("json-lines", ["abcdefgh" * 10] * 12),
            ("json-escapes", [("a\nb\\c" + chr(2)) * 8] * 10),
            ("json-fields", {f"key{i}": "abcdef" * 16 for i in range(12)}),
            ("json-overflow", ["x" * 550, 42, "y" * 525, False]),
            ("json-nested", [[i, None, "a", False] for i in range(8)]),
        ]
    for name, array in cases:
        text = json.dumps(array, separators=(",", ":"))
        yield name, (
            f"(function(){{let a={text};let s=JSON.stringify(a);"
            f"return s==={json.dumps(text)}?s.length:-1}})()"
        ), len(text)


def select_workloads(fixtures, data, serialization):
    if serialization:
        return serialization_workloads(extended=serialization == "extended")
    return data_workloads() if data else workloads(fixtures)


def suite_options(parser):
    suites = parser.add_mutually_exclusive_group()
    suites.add_argument("--array-diagnostics", action="store_true", help="array operations and method controls")
    suites.add_argument("--data", action="store_true", help="JSON and property suite")
    suites.add_argument("--serialization-extended", dest="serialization", action="store_const",
                        const="extended", default=False, help="include string and buffer boundary cases")
    suites.add_argument("--serialization", action="store_true", help="record and array serialization suite")
    return suites


def measure(binary, source, answer, *, deadline=None):
    import psutil

    start = time.perf_counter_ns()
    with subprocess.Popen([binary, source, str(answer)], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as proc:
        timeout = 90 if deadline is None else min(90, max(0, deadline - time.monotonic()))
        timer = Timer(timeout, proc.kill)
        timer.start()
        try:
            line = proc.stdout.readline()
            wall = time.perf_counter_ns() - start
            if deadline is not None and time.monotonic() >= deadline:
                raise TimeoutError("batch deadline exceeded; split with --trial-range")
            if not line:
                raise ValueError(f"no result for {binary} {source}")
            memory = psutil.Process(proc.pid).memory_info()
            proc.communicate("\n", timeout=10)
            if proc.returncode:
                raise ValueError(f"adapter failed: {binary}")
        finally:
            timer.cancel()
            if proc.poll() is None:
                proc.kill()
    elapsed = list(map(float, line.split()))
    if len(elapsed) != 8 or not all(0 < x < float("inf") for x in elapsed):
        raise ValueError(proc.stdout)
    return elapsed[0], elapsed[1:], memory.rss, wall


def main(select=select_workloads):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs="+", type=Path)
    suite_options(parser)
    parser.add_argument("--cases", nargs="+")
    parser.add_argument("--trial-range", nargs=2, type=int, default=(0, 16), metavar=("START", "STOP"),
                        help="run a half-open range of the 16 rotated trials in a separate folder")
    parser.add_argument("--mirror-pairs", action="store_true",
                        help="reverse each even trial's engine order on the following trial")
    args = parser.parse_args()
    first, stop = args.trial_range
    if not 0 <= first < stop <= 16:
        parser.error("expected 0 <= START < STOP <= 16")
    if args.array_diagnostics:
        from engine_types import array_diagnostics
        suite = array_diagnostics()
    else:
        suite = select(args.fixtures, args.data, args.serialization)
    cases = {k: (s, a) for k, s, a in suite}
    names = args.cases or list(cases)
    if len(names) != len(set(names)) or not set(names) <= cases.keys():
        parser.error("unknown or duplicate workload")
    run_trials(args.output, args.adapters, cases, names, first, stop, mirror_pairs=args.mirror_pairs)


def trial_order(paths, trial, mirror_pairs):
    offset = (trial // 2 if mirror_pairs else trial) % len(paths)
    order = paths[offset:] + paths[:offset]
    return order[::-1] if mirror_pairs and trial % 2 else order


def run_trials(output, adapters, cases, names, first, stop, *, mirror_pairs=False):
    output.mkdir(parents=True, exist_ok=False)
    paths = [p.resolve(strict=True) for p in adapters]
    if len({p.stem for p in paths}) != len(paths):
        raise ValueError("adapter names must be unique")
    hashes = {p.stem: hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    (output / "hosts.json").write_text(json.dumps(hashes))
    if mirror_pairs:
        (output / "order.json").write_text(json.dumps(dict(
            protocol="mirror-pairs", engines=list(hashes), first=first, stop=stop, cases=names)))
    for name in names:
        (output / (name + ".js")).write_bytes(cases[name][0].encode())
    # Include adapter startup and warmup. Leave room for process teardown.
    deadline = time.monotonic() + 280
    with (output / "runs.jsonl").open("x") as out:
        for i in range(first, stop):
            order = trial_order(paths, i, mirror_pairs)
            start = i % len(names)
            for name in names[start:] + names[:start]:
                for path in order:
                    source = output / (name + ".js")
                    if time.monotonic() >= deadline:
                        raise TimeoutError("batch deadline exceeded; split with --trial-range")
                    compile_ns, batches, rss, wall = measure(path, source, cases[name][1], deadline=deadline)
                    print(json.dumps(dict(trial=i, case=name, engine=path.stem, compile_ns=compile_ns,
                                          rss=rss, wall_ns=wall, batches=batches, ns=statistics.median(batches))), file=out, flush=True)


if __name__ == "__main__":
    main()
