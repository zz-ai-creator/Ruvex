"""Reduce five paired groups without dropping cold misses or failed items."""
import csv,json,math,sys
from pathlib import Path
from statistics import median,geometric_mean

out=Path(sys.argv[1])
suite=json.loads(Path(__file__).with_name('suite.json').read_text())
engines=['history','plain','disabled','jit','boa','quick']
rows={}
for line in (out/'raw.jsonl').read_text().splitlines():
    sample=json.loads(line)
    key=sample['case'],sample['group'],sample['engine']
    if key in rows:raise ValueError('duplicate sample')
    rows[key]=sample
records=[]
failures=[]
def result(s):
    if s.startswith('s') or s=='u':return s
    return float(s)
for case in suite:
    data={}
    for group in range(5):
        expect=None
        for engine in engines:
            raw=rows.get((case,group,engine),{'error':'missing group'})
            if 'error' in raw:
                failures.append([case,group,engine,raw['error']])
                continue
            samples=raw['samples']
            observed=[result(row['result']) for row in samples]
            if expect is None:expect=observed
            if len(samples)!=7 or expect!=observed:
                failures.append([case,group,engine,'wrong sample count or output'])
                continue
            data[group,engine]={k:median(v[k] for v in samples) for k in samples[0] if k!='result'}
            data[group,engine]['peak']=max(v['rss'] for v in samples)
    rec={'case':case}
    def series(engine,k):
        return [data[i,engine][k] for i in range(5)]
    def ratios(a,b,k='ns'):
        return [x/y for x,y in zip(series(a,k),series(b,k))]
    ok={e for e in engines if all((i,e) in data for i in range(5))}
    for e in ok:
        for k in ('ns','cpu','rss'):
            rec[e+'_'+k]=median(series(e,k))
        rec[e+'_peak']=max(series(e,'peak'))
        if 'jit' in ok:rec[e+'_speed']=median(ratios(e,'jit'))
    if 'jit' in ok:
        for k in ('paid','native','entries','deopts','osr','compile_ns','cache'):
            rec[k]=median(series('jit',k))
        rec['coverage']=rec['native']/rec['paid']
    if {'plain','jit','disabled'}<=ok:
        rec['cpu_ratio']=median(ratios('jit','plain','cpu'))
        rec['rss_ratio']=median(ratios('jit','plain','rss'))
        rec['disabled_ratio']=median(ratios('disabled','plain'))
        pairs=ratios('jit','plain')
        rec['regression']=sum(x>1 for x in pairs)>=4 and median(pairs)>1.05
        saved=median(a-b for a,b in zip(series('plain','ns'),series('jit','ns')))
        rec['break_even']=math.ceil(rec['compile_ns']/saved) if saved>0 else 'never'
    records.append(rec)
with (out/'cases.csv').open('w') as f:
    w=csv.DictWriter(f,fieldnames=['case']+sorted(set().union(*(r.keys() for r in records))-{'case'}))
    w.writeheader()
    w.writerows(records)
def avg(items,key):
    if not items or not all(key in r for r in items):return None
    return geometric_mean(r[key] for r in items)
summary={'failures':failures,'groups':len(rows),'suites':{}}
for suite_name in ['main','boa','compute','app','holdout','variant','all']:
    selected=[r for r in records if suite_name=='all' or r['case'].split('/')[0] in (
        ['boa','compute','app'] if suite_name=='main' else [suite_name])]
    stats={k:avg(selected,k) for k in [e+'_speed' for e in engines]+['cpu_ratio','rss_ratio','disabled_ratio']}
    stats['size']=len(selected)
    stats['coverage']=sum(r['native'] for r in selected)/sum(r['paid'] for r in selected) if all('native' in r for r in selected) else None
    summary['suites'][suite_name]=stats
summary['regressions']=[r['case'] for r in records if r.get('regression')]
summary['retention']={}
summary['unfiltered_retention']={}
index={r['case']:r for r in records}
for name,r in index.items():
    if not name.startswith('variant/'):continue
    original=index[name.replace('variant/','compute/')].get('plain_speed')
    variant=r.get('plain_speed')
    ratio=(variant-1)/(original-1) if original and original>1 and variant else None
    summary['unfiltered_retention'][name]=ratio
    valid=r.get('native') and index[name.replace('variant/','compute/')].get('native')
    summary['retention'][name]=ratio if valid else None
if all('entries' in r for r in records):
    timed=[s for row in rows.values() if row['engine']=='jit' for s in row['samples']]
    total={k:sum(s[k] for s in timed) for k in ('native','paid','entries','deopts','osr')}
    summary['native_samples']=len(timed)
    summary['native_totals']=total
    summary['suites']['all']['coverage']=total['native']/total['paid']
    summary['deopt_ratio']=total['deopts']/total['entries'] if total['entries'] else None
summary['min_compute_coverage']=min((r.get('coverage',0) for r in records if r['case'].startswith('compute/')),default=0)
summary['peak_sample_kib']={e:max((r.get(e+'_peak',0) for r in records)) for e in engines}
(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps(summary['suites'],indent=2))
