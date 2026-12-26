"""Recheck development and formal ledgers. A pass still needs independent review."""
import csv
import hashlib
import json
import subprocess
import sys
import tempfile
import shutil
from pathlib import Path
from statistics import geometric_mean, median

ROOT = Path(sys.argv[1])
SUITE = json.loads(Path(__file__).with_name('suite.json').read_text())
ROUNDS = ((133,134,115,120,127,128), (121,122,123,124,125,126),
          (129,130,131,132,116,117), (118,119,135,136,137,138), (139,140))


def require(ok, message):
    if not ok:
        raise ValueError(message)


def load(path):
    return json.loads(path.read_text())


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def development(folder, control, phase, groups, binary):
    path = ROOT / folder
    config, full, cpu, drivers = load(path/'env.json')
    require((phase,False) == (config,full),folder)
    require(all(drivers[k][0] == binary for k in ('off','before','after')),folder)
    cases = [c for c in SUITE if c.startswith(('boa/basic/','compute/','variant/'))]
    data = {}
    totals = [0]*4
    for line in (path/'raw.jsonl').read_text().splitlines():
        c,g,m,rows,_ = json.loads(line)
        key = c,g,m
        require(key not in data and len(rows)==7,key)
        data[key] = rows
        if m=='after':
            for r in rows:
                totals = [v+int(w) for v,w in zip(totals,r[5:9],strict=True)]
    require(len(data)==len(cases)*groups*3,folder)
    for c in cases:
        for g in range(groups):
            ref = data[c,g,'off']
            for m in ('after','before'):
                for x,y in zip(ref,data[c,g,m],strict=True):
                    require(x[4:6]==y[4:6] and int(y[6])<=int(y[5]),(c,g,m))
    def ratio(c,g,i):
        def sample(m):
            return median(int(r[i]) for r in data[c,g,m])
        return sample('before')/sample('after')
    ratios = [geometric_mean(median(ratio(c,g,i) for g in range(groups))
              for c in cases if not c.startswith('variant/')) for i in range(3)]
    stats = load(path/'summary.json')
    require(stats['control']==control and stats['groups']==groups and stats['seconds']<300,folder)
    require(stats['counts']==totals and all(abs(x-y)<1e-9 for x,y in
             zip(stats['before'],ratios,strict=True)),folder)
    return [folder,control,phase,groups,cpu,*ratios,stats['off'][0],*totals,
            totals[1]/totals[0],';'.join(stats['regressions']['before'])]


def formal(evaluation=2):
    tag={2:'g2',3:'g4'}[evaluation]
    folder=ROOT/'formal'
    info=load(folder/'environment.json')
    require(info['evaluation']==evaluation,'wrong evaluation')
    for k,name in [('plain','plain-bench'),('jit','native-bench'),('disabled','native-bench')]:
        require(info['drivers'][k]['sha256']==digest(ROOT/name),k)
    rows={}
    for line in (folder/'raw.jsonl').read_text().splitlines():
        record=json.loads(line)
        key=record['case'],record['group'],record['engine']
        require(key not in rows and len(record.get('samples',[]))==7,key)
        rows[key]=record['samples']
    require(len(rows)==600,'incomplete grid')
    for case in SUITE:
        for g in range(5):
            ref=rows[case,g,'plain']
            for mode in ('jit','disabled'):
                for x,y in zip(ref,rows[case,g,mode],strict=True):
                    require(x['paid']==y['paid'] and x['result']==y['result'],(case,g,mode))
                    require(y['native']<=y['paid'] and y['cache']<=4<<20,case)
    report=load(folder/'summary.json')
    require(not report['failures'] and report['native_samples']==700,'invalid performance data')
    diff=load(ROOT/'compare.json')
    # Recompute both reports from raw evidence without altering the originals.
    scripts = Path(__file__).parent
    with tempfile.TemporaryDirectory(dir=ROOT) as scratch:
        tmp = Path(scratch)
        shutil.copyfile(folder/'raw.jsonl', tmp/'raw.jsonl')
        subprocess.run([sys.executable, '-B', scripts/'summarize.py', tmp],
                       stdout=subprocess.DEVNULL, check=True)
        require(load(tmp/'summary.json') == report, 'formal summary mismatch')
        require((tmp/'cases.csv').read_bytes() == (folder/'cases.csv').read_bytes(),
                'formal cases mismatch')
    comparison = subprocess.run(
        [sys.executable, '-B', scripts/'compare.py', f'target/work/g1-{tag}-off/merged',
         f'target/work/g1-{tag}-on/merged', ROOT/'off', ROOT/'on'],
        capture_output=True, text=True)
    require(comparison.returncode in (0, 1) and json.loads(comparison.stdout) == diff,
            'ledger comparison mismatch')
    total=sum(diff['after'].values())
    for config in ('off','on'):
        meta=load(Path(f'target/work/g1-{tag}-{config}/merged/summary.json'))
        require(meta['driver']==digest(ROOT/config) and len(meta['inputs'])==8,config)
        require(meta['total']==total==103864,config)
    main=report['suites']['main']
    gates={
        'test262':not diff['regressions'] and not diff['fault_changes'] and
                  not any(diff['after'].get(k) for k in ('timeout','unrun','driver-error')),
        'plain':main['plain_speed']>=3, 'boa':main['boa_speed']>=5,
        'quick':main['quick_speed']>=1.5,
        'holdout':report['suites']['holdout']['plain_speed']>=2.5,
        'coverage':report['suites']['all']['coverage']>=.85,
        'compute':report['min_compute_coverage']>=.60,
        'retention':len(report['retention'])==4 and
                    all(x is not None and x>=.90 for x in report['retention'].values()),
        'regressions':not report['regressions'],
        'cpu':main['cpu_ratio']<=.4, 'rss':main['rss_ratio']<=1.3,
        'deopt':report['deopt_ratio'] is not None and report['deopt_ratio']<=.05,
        'disabled':main['disabled_ratio']<=1.01,
    }
    print(gates)
    (ROOT/'gates.json').write_text(json.dumps(gates,indent=2)+'\n')


if __name__ == '__main__':
    with (ROOT/'development.csv').open('w',newline='') as out:
        writer=csv.writer(out)
        writer.writerow('name before phase groups cpu wall_ratio cpu_ratio rss_ratio speed_off paid native entries deopts coverage slow'.split())
        last=114
        for num,phases in enumerate(ROUNDS,1):
            start=last
            binary=digest(ROOT/f'driver-{num}')
            for phase in phases:
                writer.writerow(development(str(phase),last,phase,3,binary))
                last=phase
            writer.writerow(development(f'round-{num}',start,last,5,binary))
    if sys.argv[2:]!=['--development']:
        for control,phase in ((114,133),(134,115),(127,128),(123,124),(124,125),(125,126),(132,116),(138,139),(139,140)):
            development(f"recheck/{phase}",control,phase,3,digest(ROOT/"native-bench"))
        formal()
