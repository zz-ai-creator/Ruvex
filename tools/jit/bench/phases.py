"""Run the focused Linux JIT matrix serially, with one warmed process per arm."""
import argparse
import subprocess
import sys
from pathlib import Path

# The Boa control and the synthetic probe are reported independently.
ROUND_CASES = [
    {
        20: 'basic/call-loop',
        21: 'basic/call-loop probes/args',
        22: 'closures/create',
        23: 'closures/invoke probes/capture',
    },
    {
        24: 'properties/access',
        25: 'basic/call-loop probes/linked',
        26: 'properties/access probes/fields',
        32: 'closures/invoke',
    },
    {
        28: 'basic/nested-loop probes/exit',
        27: 'basic/nested-loop probes/branch',
        30: 'basic/nested-loop probes/xor',
        31: 'basic/nested-loop probes/versions',
    },
    {
        29: 'basic/call-loop probes/array probes/views',
        33: 'basic/call-loop probes/groups',
        34: 'basic/call-loop probes/trunc',
        35: 'basic/call-loop probes/shared',
        36: 'basic/call-loop probes/cse',
    },
    {
        37: 'basic/call-loop',
        38: 'basic/call-loop probes/trunc',
        39: 'basic/nested-loop probes/exit',
        40: 'basic/nested-loop probes/xor',
        41: 'basic/call-loop probes/shared',
        42: 'basic/call-loop probes/cse closures/create closures/invoke properties/access',
    },
    {
        43: 'basic/call-loop closures/invoke',
        44: 'basic/nested-loop probes/licm',
        45: 'basic/nested-loop probes/nested',
        46: 'basic/call-loop probes/linked',
        47: 'basic/nested-loop probes/array',
    },
    {
        48: 'properties/access',
        49: 'properties/access probes/write',
        50: 'closures/create closures/invoke probes/capture probes/captures',
        51: 'basic/call-loop probes/views probes/narrow',
        52: 'strings/concat strings/replace json/stringify_deep probes/length',
    },
    {
        53: 'basic/nested-loop probes/versions',
        54: 'closures/invoke probes/shared',
        55: 'closures/invoke probes/shared probes/packed',
        56: 'basic/call-loop basic/nested-loop properties/access',
    },
    {
        57: 'basic/call-loop closures/invoke',
        58: 'closures/invoke',
        59: 'closures/invoke probes/capture',
        60: 'basic/call-loop probes/cse',
        61: 'basic/nested-loop closures/invoke',
        62: 'properties/access basic/nested-loop',
    },
    {
        63: 'basic/nested-loop closures/invoke',
        64: 'properties/access',
        65: 'basic/nested-loop probes/xor probes/dynamic-bits',
        66: 'basic/call-loop probes/licm',
        67: 'basic/nested-loop probes/array',
        68: 'basic/nested-loop probes/exit',
    },
    {
        69: 'properties/access prototypes/chain',
        70: 'properties/access probes/write probes/two-fields',
        71: 'basic/call-loop probes/linked probes/literal-call',
        72: 'closures/create probes/captures probes/one-capture',
        73: 'basic/call-loop probes/views probes/narrow',
        74: 'strings/concat strings/replace json/stringify_deep probes/length probes/text-cell',
    },
    {
        75: 'basic/call-loop probes/versions',
        76: 'closures/invoke probes/shared',
        77: 'closures/invoke probes/packed probes/adjacent',
        78: 'basic/nested-loop probes/linked probes/adjacent',
        79: 'basic/nested-loop probes/exit',
        80: 'basic/call-loop probes/branch probes/rare',
    },
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('driver')
    parser.add_argument('output', type=Path)
    parser.add_argument('--before', required=True)
    parser.add_argument('--round', type=int, choices=range(1, len(ROUND_CASES) + 1))
    parser.add_argument('--cpu', default='2')
    parser.add_argument('--scripts', default='target/boa/benches/scripts')
    args = parser.parse_args()
    args.output.mkdir(exist_ok=True)
    for number, cases in enumerate(ROUND_CASES, 1):
        if args.round and args.round != number:
            continue
        for phase, names in cases.items():
            print(f'Round {number}, phase {phase}', flush=True)
            subprocess.run([
                sys.executable, '-B', str(Path(__file__).with_name('ablate.py')),
                args.driver, str(args.output / str(phase)), '--before', args.before,
                '--phase', str(phase), '--cpu', args.cpu, '--scripts', args.scripts,
                '--only', *names.split(),
            ], check=True)


if __name__ == '__main__':
    main()
