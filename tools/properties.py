"""Closed primitive property cases with a UTF-16 code unit oracle."""
import json
import random


def samples(seed, count):
    if not 24 <= count <= 2048:
        raise ValueError("select 24 to 2048 expressions")
    cases = [
        ("''.length", 0), ("('a'+'b').length", 2),
        (r"'\ud834\udd1e'.length", 2),
        (r"'\ud834\udd1e'[0]", "\ud834"), (r"'\ud834\udd1e'[1]", "\udd1e"),
        (r"'\ud800'[0]", "\ud800"), (r"'\u0000'[0]", "\0"),
        ("'xyz'[-0]", "x"), ("'xyz'[1n]", "y"), ("'xyz'['2']", "z"),
        ("'abc'[1].length", 1), ("('a'+'b')[1][0]", "b"),
        ("'abc'['len'+'gth']", 3),
        ("'abc'['01'] === undefined", True), ("'a'['-0'] === undefined", True),
        ("'x'[1/0] === undefined", True), ("'x'[0/0] === undefined", True),
        ("'x'[1n << 128n] === undefined", True), ("'xy'[1.5] === undefined", True),
        ("'xy'[-1] === undefined", True), ("'x'[1] === undefined", True),
        ("(42).length === undefined", True),
        ("true[0] === undefined", True), ("0n['length'] === undefined", True),
    ]
    rng = random.Random(seed)
    seen = {s for s, _ in cases}
    while len(cases) < count:
        units = [rng.randrange(65536) for _ in range(rng.randint(1, 12))]
        split = rng.randrange(len(units) + 1)

        def literal(values):
            return "'" + "".join(f"\\u{u:04x}" for u in values) + "'"

        base = f"({literal(units[:split])}+{literal(units[split:])})"
        index = rng.randint(-1, len(units))
        key = rng.choice([str(index), str(index)+"n", json.dumps(str(index)),
                          f"{index}+0", f"'{index}' + ''"])
        if rng.randrange(4) == 0:
            source, expected = base+".length", len(units)
        elif 0 <= index < len(units):
            source, expected = f"{base}[{key}]", chr(units[index])
        else:
            source, expected = f"{base}[{key}] === undefined", True
        if source not in seen:
            cases.append((source, expected))
            seen.add(source)
    return cases
