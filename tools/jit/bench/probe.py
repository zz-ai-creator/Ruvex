"""Independent process samples, from target/j. No dynamic compilation after warmup."""
import json,os,pathlib,re,statistics as st,subprocess as sp,time
p=pathlib.Path('numeric.js')
p.write_text("function main(){let s=0;for(let i=0;i<1000000;i++)s+=i;return s}")
runs={e:[] for e in ['plain','interp','auto','boa22','qjs']}
with open('numeric.jsonl','w') as f:
    for i in range(15):
        order=list(runs)
        for e in order[i%5:]+order[:i%5]:
            exe='jitbench' if e in ('interp','auto') else e
            env=os.environ.copy()
            env.pop('BENCH_JIT',None)
            if e=='auto':env['BENCH_JIT']='1'
            start=time.monotonic_ns()
            proc=sp.run(['taskset','-c','2','./'+exe,str(p)],env=env,capture_output=True,text=True,check=True)
            elapsed=time.monotonic_ns()-start
            lines=proc.stdout.splitlines()
            assert len(lines)==16 and all(float(l.split()[-1])==499999500000 for l in lines[1:])
            comp=list(map(int,re.findall(r'compile_ns: (\d+)',proc.stderr)))
            if e=='auto':assert comp[0]>0 and comp[0]==comp[1]
            runs[e].append([st.median(float(l.split()[j]) for l in lines[1:])/1e6 for j in [0,1]]+[int(lines[0].split()[1])/1024,elapsed/1e6,comp[0]/1e6 if comp else 0])
            print(json.dumps([i,e,elapsed,lines,proc.stderr]),file=f)
for e,v in runs.items():
    print(e,*[round(st.median(x),5) for x in zip(*v)])
print('compile p95 nearest rank ms',max(r[-1] for r in runs['auto']))
