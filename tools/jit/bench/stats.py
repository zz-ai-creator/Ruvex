"""Summarize 15 steady-state calls and require identical output markers."""
import csv,json,re,statistics as st
from collections import Counter
from decimal import Decimal
from pathlib import Path

engines=['interp','auto','boa22','qjs']
def marker(x):
    return x if x.startswith(('s','u')) else Decimal(x)

def load(src):
    good,failed,results={},{},{}
    for n,e,rc,peak,lines,err in map(json.loads,Path(src).read_text().splitlines()):
        k=n,e
        assert k not in good and k not in failed
        if rc or len(lines)!=16:
            failed[k]=('Intl' if n.startswith('intl/') else 'timeout' if rc==-9 else next((msg for msg in ['Limit','ReferenceError','TypeError','SyntaxError','stack overflow'] if msg in err),'error'))
            continue
        warm=int(lines[0].split()[1])
        rows=[r.split() for r in lines[1:]]
        results[k]=[marker(row[-1]) for row in rows]
        times,cpu,rss,dirty=[list(map(int,x)) for x in list(zip(*rows))[:4]]
        leaves=hits=compiled=ns=0
        if e in ['interp','auto','previous']:
            v=[list(map(int,re.findall(r': (\d+)',line))) for line in err.splitlines() if 'Stats {' in line]
            assert len(v)==2 and v[0][:2]==v[1][:2],err
            compiled,ns=v[0][:2]
            hits=v[1][5]-v[0][5]
            leaf_counts = re.findall(r'leaf_calls: (\d+)',err)
            if leaf_counts:leaves=int(leaf_counts[1])-int(leaf_counts[0])
        good[k]=[st.median(times)/1e6,st.median(cpu)/1e6,warm/1024,max(warm,peak,*rss)/1024,st.median(dirty)/1024,compiled,ns/1e6,leaves,hits]
    return good,failed,results

if __name__=='__main__':
    g,f,res=load('raw.jsonl')
    names=sorted({k[0] for k in g.keys()|f.keys()})
    if any(e=='previous' for _,e in g.keys()|f.keys()):
        engines.insert(0,'previous')
    assert len(names)==35 and len(g)+len(f)==35*len(engines)
    with open('coverage.csv','w') as out:
        w=csv.writer(out)
        w.writerow(['case','engine','entries','iterations','leaf_calls','guard_misses','deopts','code_bytes','native_fuel','total_fuel','native_percent'])
        for name,e,_,_,_,err in map(json.loads,Path('raw.jsonl').read_text().splitlines()):
            if e not in ('previous','auto','interp') or (name,e) not in g:
                continue
            before,after=[dict((k,int(v)) for k,v in re.findall(r'(\w+): (\d+)',line)) for line in err.splitlines() if 'Stats {' in line]
            def delta(k):
                return after[k]-before[k] if k in before else None
            paid=re.search(r'paid=(\d+)',err)
            total=int(paid.group(1)) if paid else None
            native=delta('native_fuel')
            if native is not None:
                assert total and 0<=native<=total
            w.writerow([name,e,delta('entries'),delta('iterations'),delta('leaf_calls'),delta('guard_misses'),delta('deopts'),after['code_bytes'],native,total,100*native/total if total else None])
    common=[]
    with open('details.csv','w') as d:
        w=csv.writer(d)
        w.writerow(['case','engine','status','ms','cpu_ms','warm_MiB','high_MiB','dirty_MiB','compiled','compile_ms','timed_leaf_calls','timed_native_iterations'])
        for n in names:
            if all((n,e) in g for e in engines):
                if len({tuple(res[n,e]) for e in engines})==1:common.append(n)
                else:print('markers differ',n,[res[n,e][0] for e in engines])
            for e in engines:
                w.writerow([n,e,f.get((n,e),'ok'),*g.get((n,e),[])])
    print('success',Counter(e for n,e in g),'failed',Counter((e,v) for (n,e),v in f.items()))
    with open('paired.csv','w') as d:
        w=csv.writer(d)
        w.writerow(['case']+[e+'_'+unit for unit in ['ms','cpu_ms','warm_MiB','high_MiB','dirty_MiB'] for e in engines]+['auto_iterations','auto_leaf_calls'])
        for n in common:w.writerow([n]+[g[n,e][i] for i in range(5) for e in engines]+[g[n,'auto'][-1],g[n,'auto'][-2]])
    for label,group in [('all',common),('regular',[n for n in common if not n.startswith('v8')]),('v8',[n for n in common if n.startswith('v8')]),('native',[n for n in common if any(g[n,'auto'][-2:])]),('fallback',[n for n in common if not any(g[n,'auto'][-2:])])]:
        print(label,len(group))
        if group:
            for e in engines:
                print(e,*[round(st.geometric_mean(g[n,e][i] for n in group),5) for i in range(5)])
