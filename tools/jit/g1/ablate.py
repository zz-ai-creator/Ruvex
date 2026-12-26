"""python3 -B tools/jit/g1/ablate.py PHASE OUT [round]. Serial development only."""
import hashlib, json, os, subprocess, sys, time
from statistics import median, geometric_mean
from pathlib import Path

here = Path(__file__).parent
subprocess.run([sys.executable, '-B', here/'audit.py'], check=True)
phase = int(sys.argv[1])
out = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=False)
full = len(sys.argv) == 4 and sys.argv[3] == 'round'
paired_round = sys.argv[3:] == ['paired']
groups = 5 if full or paired_round else 3
short = os.getenv('G1_SHORT') is not None and not full
repeats = 3 if short else 7
control = int(os.environ['G1_CONTROL']) if phase > 114 else (
    96 if phase in (98,99) else phase-(6 if full else 1))
binary = Path(os.getenv('G1_BINARY',str(Path(os.environ['CARGO_TARGET_DIR'])/'release/g1-bench')))
drivers = dict(off=binary, before=binary, after=binary)
if full:
    drivers.update(plain=Path('target/g1/plain-bench'), boa=Path('target/j/boa22'), quick=Path('target/j/qjs'))
def sha(f):
    return hashlib.sha256(f.read_bytes()).hexdigest()
cases = {}
for name, digest in json.loads((here/'suite.json').read_text()).items():
    if short and os.getenv('G1_SWEEP') and not name.startswith(('compute/', 'variant/')):
        continue
    if name.startswith('holdout/') or (not full and not name.startswith(('boa/basic/', 'compute/', 'variant/'))):
        continue
    path = Path('target/g1/cases')/(name.replace('/','-')+'.js')
    if sha(path) != digest:
        raise ValueError(name)
    cases[name] = path
cpu = min(os.sched_getaffinity(0))
os.sched_setaffinity(0,{cpu})
info = {k:[sha(v),v.stat().st_size] for k,v in drivers.items()}
if full:
    for key in ['boa','quick']:
        if info[key][0] not in (here/'measure.py').read_text():
            raise ValueError(key)
(out/'env.json').write_text(json.dumps([phase,full,cpu,info]))
data = {}
start = time.monotonic()
with (out/'raw.jsonl').open('x') as log:
    for group in range(groups):
        batch_start=start
        order = list(drivers)
        order = order[group:]+order[:group]
        for case in list(cases)[::1 if group%2==0 else -1]:
            ref = None
            fuel = None
            for mode in order:
                env = dict(os.environ)
                env.pop('G1_ENABLE',None)
                if not short:env.pop('G1_SHORT',None)
                if mode in ('before','after'):
                    env['G1_ENABLE']='1'
                    env['G1_PHASE']=str(phase if mode=='after' else control)
                run = subprocess.run([drivers[mode],cases[case]],env=env,text=True,capture_output=True,
                                     check=True,timeout=min(25,290+batch_start-time.monotonic()))
                header,*lines = run.stdout.splitlines()
                rows = [x.split() for x in lines]
                if not header.startswith('base ') or len(rows)!=repeats:
                    raise ValueError((mode,case))
                print(json.dumps([case,group,mode,rows,run.stderr]),file=log,flush=True)
                values = [x[4] if x[4].startswith(('s','u')) else float(x[4]) for x in rows]
                if ref is not None and ref != values:
                    raise ValueError((case,mode,values,ref))
                ref = values
                if mode in ('off','before','after'):
                    paid = [int(x[5]) for x in rows]
                    if fuel is not None and paid != fuel:
                        raise ValueError((case,'budget'))
                    fuel = paid
                data[case,group,mode] = [median(int(x[i]) for x in rows) for i in (0,1,2)]
                if mode=='after':
                    data[case,group,mode].extend(sum(int(x[i]) for x in rows) for i in (5,6,7,8))
def ratio(case,mode,i):
    return median(data[case,g,mode][i]/data[case,g,'after'][i] for g in range(groups))
main = [c for c in cases if not c.startswith('variant/')]
stats = {mode:[geometric_mean(ratio(c,mode,i) for c in main) for i in range(3)] for mode in drivers}
totals = [sum(v[i] for k,v in data.items() if k[2]=='after') for i in range(3,7)]
stats.update(repeats=repeats,control=control,groups=groups,counts=totals,coverage=totals[1]/totals[0],seconds=time.monotonic()-start,
             cases={c:[ratio(c,m,0) for m in drivers] for c in cases},
             regressions={m:[c for c in cases if ratio(c,m,0)<1/1.05 and
                  sum(data[c,g,m][0]<data[c,g,'after'][0] for g in range(groups))>=groups-1]
                  for m in ('off','before')},
             slow=[c for c in main if ratio(c,'off',0)<1/1.05 and
                   sum(data[c,g,'off'][0]<data[c,g,'after'][0] for g in range(groups))>=groups-1])
(out/'summary.json').write_text(json.dumps(stats,indent=2))
print(phase,stats['before'],stats['off'],stats['coverage'],stats['seconds'],flush=True)
