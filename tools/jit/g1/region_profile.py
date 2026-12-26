"""Diagnostic clocks only. Do not merge instrumented durations into speedups."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

root = Path(sys.argv[1])
driver = root/'b3'
suite = json.loads(Path(__file__).with_name('suite.json').read_text())
cpu = min(os.sched_getaffinity(0))
os.sched_setaffinity(0,{cpu})
start = time.monotonic()
with (root/'diagnostic.jsonl').open('x') as log:
    for index,(case,sha) in enumerate(suite.items()):
        if not case.startswith(('boa/basic/','compute/','variant/')):
            continue
        path = Path('target/g1/cases')/(case.replace('/','-')+'.js')
        if hashlib.sha256(path.read_bytes()).hexdigest()!=sha:
            raise ValueError(case)
        order = [218,219,220,221]
        expected = None
        for phase in order[index%4:]+order[:index%4]:
            env = dict(os.environ,G1_PHASE=str(phase),G1_ENABLE='1',G1_TRACE='1')
            proc = subprocess.run([driver,path],env=env,check=True,capture_output=True,
                                  text=True,timeout=min(30,290+start-time.monotonic()))
            rows = [line.split() for line in proc.stdout.splitlines()[1:]]
            result = [row[4:6] for row in rows]
            if len(rows)!=7 or (expected is not None and result!=expected):
                raise ValueError((case,phase))
            expected = result
            counters = [0]*7
            for x,y in re.findall(r'^boundary (\d+) (\d+)',proc.stderr,re.M):
                counters[0]+=int(x)
                counters[1]+=int(y)
            for segment in re.findall(r'^ns (\[.*?\])',proc.stderr,re.M):
                for j,n in enumerate(json.loads(segment)):
                    counters[2+j]+=n
            counters[6]=sum(int(x) for x in re.findall(r'^detail (\d+)',proc.stderr,re.M))
            print(json.dumps([phase,case,counters,rows,proc.stderr]),file=log,flush=True)
print(cpu,hashlib.sha256(driver.read_bytes()).hexdigest(),time.monotonic()-start)
