"""Verify development evidence and write CSV. This never grants G1."""
import csv
import json
import sys
from pathlib import Path
from statistics import geometric_mean, median


def check(ok, context):
    if not ok:
        raise ValueError(context)


def inspect(folder, phase, full, writer):
    manifest = json.loads(Path(__file__).with_name('suite.json').read_text())
    cases = [c for c in manifest if not c.startswith('holdout/') and
             (full or c.startswith(('boa/basic/', 'compute/', 'variant/')))]
    engines = ['off', 'before', 'after']
    if full:
        engines += ['plain', 'boa', 'quick']
    groups = range(5 if full else 3)
    p, mode, cpu, binaries = json.loads((folder/'env.json').read_text())
    check((p, mode) == (phase, full), folder)
    check(binaries['before'] == binaries['after'] == binaries['off'], folder)
    check(set(binaries) == set(engines), folder)
    summary = json.loads((folder/'summary.json').read_text())
    check(0 < summary['seconds'] < 300, folder)
    data = {}
    for line in (folder/'raw.jsonl').read_text().splitlines():
        case, group, engine, samples, stderr = json.loads(line)
        key = case, group, engine
        check(key not in data and len(samples) == 7, key)
        data[key] = samples
    check(len(data) == len(cases)*len(groups)*len(engines), folder)
    ratios = []
    grand = [0]*4
    for c in cases:
        for g in groups:
            ref = data[c,g,'off']
            for e in engines:
                for a,b in zip(ref, data[c,g,e], strict=True):
                    check(a[4] == b[4] or float(a[4]) == float(b[4]), (c,g,e))
                    check(min(map(int,b[:3])) > 0, (c,g,e))
                    if e in ('off','before','after','plain'):
                        check(a[5] == b[5] and 0 <= int(b[6]) <= int(b[5]), (c,g,e))
                        check(int(b[8]) <= int(b[7]) and int(b[10]) <= 4 << 20, (c,g,e))
        def values(e, column):
            return [median(int(s[column]) for s in data[c,g,e]) for g in groups]
        def paired(e, column=0):
            return [a/b for a,b in zip(values(e,column),values('after',column))]
        def regression(e):
            v = paired(e)
            return sum(r < 1 for r in v) >= len(v)-1 and median(v) < 1/1.05
        samples = [s for g in groups for s in data[c,g,'after']]
        totals = [sum(int(s[i]) for s in samples) for i in range(5,9)]
        grand = [x+y for x,y in zip(grand,totals)]
        change = median(paired('before'))
        if not c.startswith('variant/'):
            ratios.append(change)
        writer.writerow([folder.name,c,cpu,median(values('after',0)),median(values('after',1)),
                         median(values('after',2)),max(int(s[2]) for s in samples),
                         change,median(paired('off')),median(paired('before',1)),
                         1/median(paired('before',2)),*totals,totals[1]/totals[0],
                         regression('before'),regression('off'),median(values('after',10)),
                         median(values('after',11)),binaries['after'][1]])
    check(grand == summary['counts'], folder)
    check(abs(geometric_mean(ratios)-summary['before'][0]) < 1e-9, folder)
    print(folder.name, '%.4f' % geometric_mean(ratios), grand)


if __name__ == '__main__':
    root = Path(sys.argv[1])
    last = int(sys.argv[2])
    check(last in (102,108,114),last)
    with (root/'development.csv').open('w',newline='') as f:
        writer = csv.writer(f)
        writer.writerow('phase case cpu wall_ns cpu_ns rss_kib peak_sample_kib speedup_before speedup_off cpu_before_over_after rss_after_over_before paid native entries deopts coverage slow_before slow_off pages_bytes compile_ns binary_bytes'.split())
        for phase in range(97,last+1):
            inspect(root/str(phase),phase,False,writer)
            if phase % 6 == 0:
                inspect(root/f'r{phase}',phase,True,writer)
                rows = (root/f'f{phase}'/'diff.jsonl').read_text().splitlines()
                check(len(rows) == 1272, phase)
                for line in rows:
                    path, mode, x, y = json.loads(line)
                    check(x[0] == y[0] and y[0] not in ('timeout','unrun','driver-error'),path)
