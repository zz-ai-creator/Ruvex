"""Run from repository root. Supplement, never replace, semantic review."""
import hashlib
import json
from pathlib import Path
import re

# Anchor 5209589, including shallow checkouts. Changes require review.
ROOT = Path('tools/jit')
SUITE = ROOT / 'g1/suite.json'
PINS = {
    SUITE: 'a3c002f8c36a6cacb308e211d29b0083de5b618a73404ea04b214c8823909f30',
    Path('docs/jit-next.md'): '162fcf91a26c0e83eb17b0e9f1d4a699934381da9ea15ffc8685ed6e57bcddfc',
}
POLICY = 'a130b39f83c9f6c6f0079b85cec8709fb87be440634ad65d578ce24405f89f19'


def forbidden(names):
    blocked = [re.escape(name) for name in names]
    blocked += [
        r'include_(?:str|bytes)!',
        r'\b(?:benchmark|shape_cache|feedback_ic|source_text|function_name)\b',
        r'(?:/cases/|/benches/|/g1/suite)',
    ]
    return re.compile('|'.join(blocked), re.I)


def audit():
    for path, expected in PINS.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise SystemExit(f'independent requalification required for {path}')
    original = Path('AGENTS.md').read_bytes().partition(
        b'## Optional JIT and mandatory G1 gate\n'
    )[2].partition(b'\n- On jit-next read')[0]
    if hashlib.sha256(original).hexdigest() != POLICY:
        raise SystemExit('review required for baseline AGENTS.md policy')
    files = [Path('crates/vm/src/jit.rs'), Path('crates/vm/src/lib.rs')]
    files.extend(Path("crates/vm/src/jit").rglob("*.rs"))
    for lib in (ROOT, ROOT/'native'):
        files.extend((lib/'src').rglob('*.rs'))
        files.append(lib/'Cargo.toml')
        if (lib/'build.rs').exists():
            files.append(lib/'build.rs')
    pattern = forbidden(json.loads(SUITE.read_text()))
    for file in files:
        for i, line in enumerate(file.read_text().splitlines(), 1):
            if pattern.search(line.split('//')[0]):
                raise SystemExit(f'review forbidden dependency or selection at {file}:{i}')
    print('static audit passed', len(files))


if __name__ == '__main__':
    audit()
