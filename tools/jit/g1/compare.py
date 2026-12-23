"""Verify both complete ledgers and check every status transition, including fault-to-fault."""
import collections
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path('tools/conformance').resolve()))
from compare import load, diff
from run import digest

before, after, off, on = map(Path,sys.argv[1:])
for folder, binary in ((before,off),(after,on)):
    meta=json.loads((folder/'summary.json').read_text())
    if meta['driver']!=digest(binary) or len(meta['inputs'])!=8:
        raise ValueError('driver or partition mismatch')
old,previous=load(before)
new,current=load(after)
report=diff(old,new)
report['before']=collections.Counter(old.values())
report['after']=collections.Counter(new.values())
report['detail_changes']=collections.Counter(
    f'{status} -> {current[k]}' for k,status in previous.items() if status!=current[k])
report['fault_changes']=[
    [*k,old[k],new[k],previous[k],current[k]] for k in sorted(old)
    if (old[k]!=new[k] or previous[k]!=current[k])
    and new[k] in {'timeout','unrun','mismatch','driver-error','invalid-bytecode','storage-error','harness-error','limit'}]
print(json.dumps(report,indent=2))
if report['regressions'] or report['fault_changes'] or any(
    report['after'][s] for s in ['timeout','unrun','driver-error']):
    raise SystemExit(1)
