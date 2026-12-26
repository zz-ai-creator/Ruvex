"""Linux serial short tests, paired by case and group. From repository root."""
import hashlib, json, os, platform, subprocess, sys, time
from pathlib import Path

here=Path(__file__).parent
base=Path('target/g1')
cases=json.loads((here/'suite.json').read_text())
drivers={'plain':base/'plain-bench','jit':base/'native-bench','disabled':base/'native-bench',
         'history':base/'history-bench','boa':Path('target/j/boa22'),'quick':Path('target/j/qjs')}
second=sys.argv[2:]==['--second']
third=sys.argv[2:]==['--third']
if sys.argv[2:] and not (second or third):
    raise SystemExit('usage: measure.py OUTPUT [--second|--third]')
if second or third:
    root=Path('target/g4' if third else 'target/g2')
    drivers.update(plain=root/'plain-bench',jit=root/'native-bench',disabled=root/'native-bench')
if third:
    for candidate in (drivers['jit'],root/'on'):
        if subprocess.check_output([candidate,'--g1-candidate'],text=True).strip()!='178':
            raise ValueError('candidate mismatch')
def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()
out=Path(sys.argv[1])
out.mkdir(parents=True,exist_ok=False)
cpu=sorted(os.sched_getaffinity(0))[0]
os.sched_setaffinity(0,{cpu})
info={'evaluation':3 if third else 2 if second else 1,'platform':platform.platform(),'cpu':cpu,'drivers':{}}
for key,binary in drivers.items():
    stripped=out/(key+'.stripped')
    subprocess.run(['strip','--strip-all','-o',stripped,binary],check=True)
    info['drivers'][key]={'sha256':digest(binary),'bytes':binary.stat().st_size,'stripped':stripped.stat().st_size}
    stripped.unlink()
for key,expected in [('boa','df3fff4fffcac5c9e6cacd5886c02352492eb422b9bcc6efd85a3830cdc9c757'),
                     ('quick','990c623d7d1f6e9fca75e83f195d5f7e95ae8293cd17d952783db4ae924f53fd')]:
    if info['drivers'][key]['sha256']!=expected:
        raise ValueError('reference driver changed')
(out/'environment.json').write_text(json.dumps(info,indent=2))
for case,expected in cases.items():
    if digest(base/'cases'/(case.replace('/','-')+'.js'))!=expected:
        raise ValueError('frozen input changed')
start=time.monotonic()
with (out/'raw.jsonl').open('x') as log:
    for group in range(5):
        names=list(drivers)
        names=names[group:]+names[:group]
        if group%2:names.reverse()
        for case in list(cases)[::1 if group%2==0 else -1]:
            path=base/'cases'/(case.replace('/','-')+'.js')
            for engine in names:
                env=dict(os.environ)
                env.pop('G1_ENABLE',None)
                env.pop('G1_PHASE',None)
                env.pop('G1_SHORT',None)
                env.pop('G1_TRACE',None)
                if (second or third) and engine=='jit':env['G1_TRACE']='1'
                if engine=='jit':env['G1_ENABLE']='1'
                item=dict(case=case,group=group,engine=engine)
                remaining=285-(time.monotonic()-start)
                if remaining<=0:raise SystemExit('serial short-test time budget exhausted')
                try:
                    run=subprocess.run([drivers[engine],path],env=env,text=True,capture_output=True,timeout=min(20,remaining))
                    if run.returncode: raise ValueError(run.stderr[-450:])
                    if (second or third) and engine=='jit':
                        if not any(s.startswith('warm Stats {') for s in run.stderr.splitlines()):
                            raise ValueError('missing warm telemetry')
                        item['warm_stats']=run.stderr.strip()
                    header,*lines=run.stdout.splitlines()
                    if not header.startswith('base ') or len(lines)!=7:raise ValueError('sample count')
                    item['warm_kib']=int(header.split()[1])
                    item['samples']=[]
                    for line in lines:
                        wall,cpu_ns,rss,dirty,result,*stats=line.split()
                        row=dict(ns=int(wall),cpu=int(cpu_ns),rss=int(rss),dirty=int(dirty),result=result)
                        if stats:
                            row.update(zip(('paid','native','entries','deopts','osr','cache','compile_ns'),map(int,stats),strict=True))
                        item['samples'].append(row)
                except (subprocess.TimeoutExpired,ValueError) as e:
                    item['error']=str(e)
                    print(case,engine,e,flush=True)
                print(json.dumps(item),file=log,flush=True)
        print('group',group+1,round(time.monotonic()-start,2),flush=True)
