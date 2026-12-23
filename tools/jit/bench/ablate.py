"""Linux short tests. Run from repository root with two release drivers."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
from contextlib import ExitStack
from statistics import median
from phases import ROUND_CASES

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('driver',type=Path)
parser.add_argument('output',type=Path)
parser.add_argument('--regressions',action='store_true',help='run the focused JIT regression matrix')
parser.add_argument('--before',type=Path)
parser.add_argument('--only',nargs='+',help='case names to repeat')
parser.add_argument('--scripts', type=Path,default=Path('target/boa/benches/scripts'))
parser.add_argument('--cpu',type=int,default=2)
order_phases = [phase for group in ROUND_CASES for phase in group]
parser.add_argument('--phase', type=int,choices=order_phases)
args=parser.parse_args()
args.output.mkdir(exist_ok=False)
os.sched_setaffinity(0,{args.cpu})
cases={
    'basic/call-loop':['inline','abi'],
    'basic/nested-loop':['unroll','simd','abi','constants'],
    'properties/access':['hybrid','property','pic','promotion','promotion,hybrid'],
    'closures/create':['closure','parent'],
    'closures/invoke':['closure','hybrid'],
    'json/stringify_deep':[],
    'strings/concat':[],
    'strings/replace':[],
    'probes/array':['unroll','simd'],
    'probes/lanes':['simd'],
    'probes/abi':['abi','linked','small_inline'],
    'probes/bitwise':['integer'],
    'probes/ranges':['ranges','integer'],
    'probes/constants':['constants'],
}
if args.regressions:
    cases = {
        'basic/nested-loop': ['stride','pair_loop','fold_loop','offset'],
        'closures/create': ['compact','parent'],
        'closures/invoke': ['reload','compact'],
        'probes/array': ['unroll','simd'],
        'probes/lanes': ['simd','pair_loop'],
        'probes/ranges': ['ranges','offset','offset,ranges'],
        'probes/left-mask': ['ranges','integer'],
        'probes/constants': ['constants','fold_loop'],
    }

if args.phase:
    if not args.only:
        parser.error('--phase requires --only')
    cases={case:[f'p{args.phase}'] for case in args.only}
    later = [f'p{i}' for i in order_phases[order_phases.index(args.phase)+1:]]
    if args.phase == 32:
        # Keep the short methods visible to both policies.
        later.append('p23')

def stats(line):
    return {name:int(x) for name,x in re.findall(r'(\w+): (\d+)',line)}

def batch(case,flags):
    script=(Path(__file__).parent if case.startswith('probes/') else args.scripts)/(case+'.js')
    configs={'default':args.driver, **{flag:args.driver for flag in flags}}
    if args.before:
        configs['before']=args.before
    with ExitStack() as stack:
        hosts={}
        results={}
        for key,path in configs.items():
            env=dict(os.environ,BENCH_STEP='1',BENCH_JIT='1')
            env.pop('BENCH_PROFILE',None)
            env.pop('BENCH_DISABLE',None)
            if key in flags:
                env['BENCH_DISABLE']=key
            if args.phase and key!='before':
                enabled = [f'+p{args.phase}'] if args.phase in (31, 32) else []
                excluded = [key] if key in flags else []
                env['BENCH_DISABLE'] = ','.join(later + excluded + enabled)
                if args.phase==20:
                    env['BENCH_PROFILE']='1'
            p=subprocess.Popen([str(path.resolve()),str(script)],env=env,stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            stack.callback(p.kill)
            hosts[key]=p
            header=p.stdout.readline().split()
            if not header or header[0]!='base':
                raise RuntimeError((case,key,p.stderr.read()))
            results[key]=dict(warm_rss=int(header[1]),samples=[])
        order=list(hosts)
        for i in range(15):
            # Rotate the leading arm, reversing each consecutive pair.
            pos=(i//2)%len(order)
            run=order[pos:]+order[:pos]
            for key in (run if i%2==0 else reversed(run)):
                p=hosts[key]
                p.stdin.write('next\n')
                p.stdin.flush()
                row=p.stdout.readline().split()
                if len(row)!=5:
                    raise RuntimeError((case,key,p.stderr.read()))
                results[key]['samples'].append([*map(int,row[:4]),row[-1]])
        for key,p in hosts.items():
            assert p.wait(timeout=10)==0
            log=p.stderr.read()
            start,end=[stats(x) for x in log.splitlines() if 'Stats {' in x]
            assert (start['compiled'],start['compile_ns'])==(end['compiled'],end['compile_ns'])
            paid=int(re.search(r'paid=(\d+)',log)[1])
            native=end['native_fuel']-start['native_fuel']
            assert 0<=native<=paid
            assert start['promotions'] == end['promotions']
            results[key].update(start=start,end=end,paid=paid,hit=100*native/paid)
        assert len({v['paid'] for v in results.values()})==1,case
        assert len({tuple(v[-1] for v in a['samples']) for a in results.values()})==1,case
        return results

for case,flags in cases.items():
    if args.only and case not in args.only:
        continue
    if not (flags or args.before):
        continue
    data=batch(case,flags)
    (args.output/(case.replace('/','_')+'.json')).write_text(json.dumps(data))
    print(case,[(k,round(median(x[0] for x in v['samples'])/1e6,4),round(v['hit'],2)) for k,v in data.items()],flush=True)
