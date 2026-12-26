"""Recompute paired development results and check instrumented traces."""
import csv
import hashlib
import json
import re
import sys
from pathlib import Path
from statistics import geometric_mean, median

root = Path(sys.argv[1])
suite = json.loads(Path(__file__).with_name('suite.json').read_text())
cases = [c for c in suite if c.startswith(('boa/basic/', 'compute/', 'variant/'))]
main = [c for c in cases if not c.startswith('variant/')]


def require(ok, name):
    if not ok:
        raise ValueError(name)


def evaluate(name, binary, control, phase, groups, repeats=7, subset=None):
    selected=cases if subset is None else subset
    scored=[c for c in selected if not c.startswith('variant/')]
    folder = root / name
    digest = hashlib.sha256((root / binary).read_bytes()).hexdigest()
    config, full, cpu, drivers = json.loads((folder/'env.json').read_text())
    summary = json.loads((folder/'summary.json').read_text())
    require(summary.get('repeats',7)==repeats, name)
    require(config == phase and not full and summary['control'] == control and
            summary['seconds'] < 300 and summary['groups'] == groups, name)
    require(all(drivers[m][0] == digest for m in ('off', 'before', 'after')), name)
    records = {}
    counts = [0]*4
    histogram = [0]*128
    contracts = 0
    for line in (folder/'raw.jsonl').read_text().splitlines():
        case, group, mode, rows, trace = json.loads(line)
        key = case, group, mode
        require(key not in records and len(rows) == repeats, key)
        records[key] = rows
        if mode == 'after':
            for r in rows:
                counts = [a+int(b) for a,b in zip(counts, r[5:9], strict=True)]
            details = re.findall(r'^detail \d+ \[.*?\] (\[.*?\])(?: (\d+))?$',trace,re.M)
            require(len(details) == repeats,key)
            for h, n in details:
                histogram[:32] = [a+b for a,b in zip(histogram[:32],json.loads(h), strict=True)]
                contracts += int(n or 0)
            for h in re.findall(r'^long (\[.*?\])$',trace,re.M):
                histogram[32:] = [a+b for a,b in zip(histogram[32:],json.loads(h),strict=True)]
    require(len(records) == groups*len(selected)*3 and counts == summary['counts'],name)
    for c in selected:
        for g in range(groups):
            ref = records[c,g,'off']
            for m in ('before','after'):
                for x,y in zip(ref,records[c,g,m],strict=True):
                    require(x[4:6] == y[4:6] and int(y[6]) <= int(y[5]),(c,g,m))
    def ratio(case, mode, i):
        def sample(m, g):
            return median(int(r[i]) for r in records[case,g,m])
        return median(sample(mode,g)/sample('after',g) for g in range(groups))
    for index, mode in enumerate(('off','before','after')):
        for case in selected:
            require(abs(summary['cases'][case][index]-ratio(case,mode,0))<1e-9,(name,case))
    def metrics(mode):
        return [geometric_mean(ratio(c,mode,i) for c in scored) for i in range(3)]
    for m in ('before','off'):
        require(all(abs(x-y)<1e-9 for x,y in zip(metrics(m),summary[m],strict=True)),name)
    paid, native, entries, deopts = counts
    require(contracts <= native and native <= paid and summary["coverage"] == native/paid, name)
    if not name.startswith("sweep/") and (147 <= phase <= 178 or 222 <= phase <= 239 or phase in range(200,218) and phase != 202):
        require(sum(histogram)>0 or native==0,name)
    if sum(histogram):
        require(sum((i+1)*n for i,n in enumerate(histogram)) == native,name)
    def percentile(p):
        if sum(histogram):
            return next(i for i in range(1,129) if sum(histogram[:i]) >= p*sum(histogram))
    return [name,control,phase,groups,cpu,*metrics('before'),*metrics('off'),native/paid,
            native/entries if entries else 0,percentile(.5),percentile(.95),contracts,deopts,
            ','.join(summary['regressions']['off'])]


def collect(rounds):
    for k in range(1,rounds+1):
        first = 145+(k-1)*6
        end = first+5
        base = 140 if k==1 else first-1
        for phase in range(first,end+1):
            yield evaluate(str(phase),f'b{k}',base if phase==first else phase-1,phase,3)
        yield evaluate(f'round-{k}',f'b{k}',base,end,5)
        for phase in range(first,end+1):
            yield evaluate(f'remove-{phase}',f'b{k}',end,phase+55,3)
    for c,p,g in [(146,147,3),(150,203,3),(140,150,5)]:
        yield evaluate(f'fix{p}','bfix',c,p,g)


if __name__=='__main__':
    rows=list(collect(int(sys.argv[2])))
    if int(sys.argv[2])==3 and (root/"total/summary.json").exists():
        rows.append(evaluate("total","b3",140,162,5))
    with (root/'regions.csv').open('w', newline='') as f:
        writer=csv.writer(f)
        writer.writerow('name control phase groups cpu speed cpu_speed rss_speed off off_cpu off_rss coverage steps p50 p95 contracted deopts slow'.split())
        writer.writerows(rows)
    print('verified',len(rows))
