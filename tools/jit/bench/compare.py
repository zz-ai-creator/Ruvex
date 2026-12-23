"""Alternate frozen JIT, interpreter and optional historical release drivers."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess


def stats(line):
    return {key: int(n) for key, n in re.findall(r'(\w+): (\d+)', line)}


def batch(script, configs):
    with ExitStack() as stack:
        hosts = {}
        results = {}
        for key, path in configs.items():
            env = dict(os.environ, BENCH_STEP='1', BENCH_JIT='1')
            for name in ('BENCH_DISABLE', 'BENCH_PROFILE'):
                env.pop(name, None)
            if key == 'interpreter':
                env.pop('BENCH_JIT')
            p = stack.enter_context(subprocess.Popen(
                [str(path.resolve()), str(script)], env=env, stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True))
            stack.callback(p.kill)
            hosts[key] = p
            header = p.stdout.readline().split()
            if not header or header[0] != 'base':
                raise RuntimeError((script, key, p.stderr.read()))
            results[key] = dict(warm_rss=int(header[1]), samples=[])
        order = list(hosts)
        for i in range(15):
            pos = (i // 2) % len(order)
            run = order[pos:] + order[:pos]
            for key in (run if i % 2 == 0 else reversed(run)):
                p = hosts[key]
                p.stdin.write('next\n')
                p.stdin.flush()
                row = p.stdout.readline().split()
                if len(row) != 5:
                    raise RuntimeError((script, key, p.stderr.read()))
                results[key]['samples'].append([*map(int, row[:4]), row[-1]])
        for key, p in hosts.items():
            if p.wait(timeout=10):
                raise RuntimeError(p.stderr.read())
            log = p.stderr.read()
            start, end = [stats(x) for x in log.splitlines() if 'Stats {' in x]
            for field in ('compiled', 'compile_ns', 'promotions'):
                if start.get(field) != end.get(field):
                    raise ValueError((key, field, 'changed after freeze'))
            paid = int(re.search(r'paid=(\d+)', log)[1])
            native = end['native_fuel'] - start['native_fuel']
            if not 0 <= native <= paid or not paid:
                raise ValueError((key, native, paid))
            results[key].update(start=start, end=end, paid=paid, hit=100*native/paid)
        if len({(v['paid'], tuple(row[-1] for row in v['samples']))
                for v in results.values()}) != 1:
            raise ValueError((script, 'fuel or output mismatch'))
        return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('driver', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('scripts', type=Path, nargs='+')
    parser.add_argument('--before', type=Path)
    parser.add_argument('--cpu', type=int, default=2)
    args = parser.parse_args()
    os.sched_setaffinity(0, {args.cpu})
    args.output.mkdir(exist_ok=False)
    configs = {'general': args.driver, 'interpreter': args.driver}
    if args.before:
        configs['before'] = args.before
    for i, script in enumerate(args.scripts):
        data = batch(script, configs)
        (args.output / f'{i}-{script.stem}.json').write_text(
            json.dumps(dict(script=str(script), results=data)))
        print(script, [(key, round(median(row[0] for row in v['samples'])/1e6, 4),
                        round(v['hit'], 2)) for key, v in data.items()], flush=True)


if __name__ == '__main__':
    main()
