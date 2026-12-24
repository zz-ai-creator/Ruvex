"""Development differential only. No conformance claim."""
from pathlib import Path
import os,sys,time,json
sys.path.insert(0,str(Path('tools/conformance').resolve()))
from run import linked_sources,probe,SHARD

root=Path("target/work/test262")
phase=int(sys.argv[1])
out=Path(sys.argv[2])
out.mkdir(parents=True,exist_ok=False)
host=Path(os.environ['CARGO_TARGET_DIR'])/'release/g1-conformance'
prefixes=('test/language/statements/if/', 'test/language/statements/while/',
          'test/language/statements/do-while/', 'test/language/statements/for/',
          'test/language/expressions/addition/','test/language/expressions/less-than/',
          'test/language/expressions/strict-equals/')
entries=[e for e in linked_sources(root/'tests.tar.gz',root/'index/cases.jsonl')
         if e[0]['path'].startswith(prefixes)]
if not entries:
    raise ValueError('no cases')
deadline=time.perf_counter()+260
with (out/'diff.jsonl').open('x') as log:
    for i in range(0,len(entries),SHARD):
        batch=entries[i:i+SHARD]
        before=list(probe(Path('target/g1/off').resolve(),batch,deadline,[]))
        os.environ.update(G1_TEST_PHASE=str(phase),G1_NATIVE_LOG=str((out/'steps').resolve()))
        after=list(probe(host.resolve(),batch,deadline,[]))
        for entry,x,y in zip(batch,before,after,strict=True):
            print(json.dumps([entry[0]['path'],entry[1],x,y]),file=log)
            if x[0]!=y[0] or y[0] in ('driver-error','timeout','unrun'):
                raise ValueError((entry[0]['path'],x,y))
print('matched statuses',len(entries),'native steps',sum(int(x.split()[2]) for x in (out/'steps').read_text().splitlines()))
