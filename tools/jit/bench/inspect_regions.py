"""Linux x86-64 diagnostic replay. Keep these runs outside both clocks."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('driver', type=Path)
    parser.add_argument('script', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--disable', default='')
    args = parser.parse_args()
    args.out.mkdir(exist_ok=False, parents=True)
    src = args.out / 'input.js'
    src.write_text('(function(console){\n' + args.script.read_text() +
                   '\nreturn main();})({log:function(){}});\n')
    cmd = [str(args.driver.resolve()), '--jit-force', '--jit-profile-json',
           '--jit-disable', args.disable]
    # Dump mode bypasses the compact emitter. Collect normal counters first.
    normal = subprocess.run([*cmd, str(src)], capture_output=True, text=True, check=True)
    dump = subprocess.run([*cmd, '--jit-dump-ir', str(src)], capture_output=True,
                          text=True, check=True)
    regions = subprocess.run([cmd[0], cmd[1], '--jit-dump-regions', *cmd[3:], str(src)],
                             capture_output=True, text=True, check=True)
    if dump.stdout != normal.stdout or regions.stdout != normal.stdout:
        raise ValueError('diagnostic replay returned different results')
    (args.out / 'sites.json').write_text(json.dumps(
        [json.loads(line) for line in normal.stderr.splitlines() if line.startswith('{')],
        indent=2))
    (args.out / 'ir.txt').write_text(dump.stderr)
    (args.out / 'regions.txt').write_text(regions.stderr)
    images = [('region', x) for x in dump.stderr.splitlines() if x.startswith('machine=')]
    images.extend((x.split()[0], x) for x in regions.stderr.splitlines()
                  if x.startswith(('installed ', 'frozen ')) and 'machine=' in x)
    for i, (stage, line) in enumerate(images):
        code = bytes.fromhex(line.partition('machine=')[2])
        path = args.out / f'{stage}-{i}.bin'
        path.write_bytes(code)
        asm = subprocess.check_output(['objdump', '-D', '-b', 'binary', '-m',
                                       'i386:x86-64', str(path)])
        path.with_suffix('.asm').write_bytes(asm)
        print(stage, i, len(code), hashlib.sha256(code).hexdigest())


if __name__ == '__main__':
    main()
