"""Verify all three rounds and recompute the formal G1 evidence."""
import csv
import subprocess
import sys

from regions import root, evaluate, require, cases
from second import formal, digest, load


def rows(rounds):
    for k, (base,end) in enumerate(((162,168),(168,174),(174,177))[:rounds],1):
        binary=f'b{k}'
        for n in range(base+1,end+1):
            yield evaluate(str(n),binary,n-1,n,3,3)
        yield evaluate(f'round-{k}',binary,base,end,5,3)
        for n in range(base+1,end+1):
            yield evaluate(f'remove-{n}',binary,end,n+59,3,3)
        if k==1:
            for n in (237,238,239):
                yield evaluate(f'bridge-{n}',binary,end,n,3,3)
        if k==3:
            yield evaluate('178',binary,end,178,3,3)
            yield evaluate('candidate',binary,162,178,5,3)


def sweep():
    selected=[c for c in cases if c.startswith(('compute/', 'variant/'))]
    phases=[133,134,115,120,127,128,*range(121,127),129,130,131,132,116,117,118,119,
            *range(135,141),*range(145,178)]
    require(len(set(phases))==len(phases)==59,'sweep inventory')
    for i,n in enumerate(phases):
        base=next(t for t in [140,162,168,174,177] if n<=t)
        yield evaluate(f'sweep/{n}','sweep-bench',base,179+i if i<58 else 240,3,3,selected)


if __name__=='__main__':
    count=int(sys.argv[2])
    require(1<=count<=3,'rounds')
    records=list(rows(count))
    if '--formal' in sys.argv or '--sweep' in sys.argv:
        records.extend(sweep())
    with (root/'development.csv').open('w',newline='') as f:
        writer=csv.writer(f)
        writer.writerow('name control phase groups cpu speed cpu_speed rss_speed off off_cpu off_rss coverage steps p50 p95 contracted deopts slow'.split())
        writer.writerows(records)
    print('verified',len(records))
    if sys.argv[3:]==['--formal']:
        require(count==3 and digest(root/'b3')==digest(root/'native-bench'),'candidate changed')
        for name in ('on','native-bench'):
            require(subprocess.check_output([root/name,'--g1-candidate'],text=True).strip()=='178',name)
        for name in ('history','boa','quick'):
            info=load(root/'formal/environment.json')
            require(info['drivers'][name]['sha256']==load(root/'references.json')[name],name)
        formal(3)
