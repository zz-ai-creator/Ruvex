"""Check binary64 summation against an exact rational reference."""
import argparse
from fractions import Fraction
from hashlib import sha256
import json
import math
from pathlib import Path
import random
import struct
import subprocess
from time import perf_counter

from bindings import reference_identity
from differential import Driver, ROOT, encode


def expected(values):
    if any(math.isnan(x) for x in values) or (math.inf in values and -math.inf in values):
        return math.nan
    for sign in (math.inf, -math.inf):
        if sign in values:
            return sign
    if all(x == 0 and math.copysign(1, x) == -1 for x in values):
        return -0.0
    result = sum(map(Fraction.from_float, values), Fraction(0))
    try:
        return float(result)
    except OverflowError:
        return math.inf if result > 0 else -math.inf


def vectors():
    big = float.fromhex("0x1.fffffffffffffp1023")
    small = math.ulp(0.0)
    half = math.ulp(big) / 2
    yield from [[], [-0.0], [-0.0, 0.0], [math.nan], [math.inf], [-math.inf],
                [math.inf, -math.inf], [big, half], [big, half, -small],
                [-big, -half, small], [big, small, -big], [big, big, -big, -big]]
    rng = random.Random(59093)

    def finite():
        while True:
            x, = struct.unpack(">d", rng.getrandbits(64).to_bytes(8, "big"))
            if math.isfinite(x):
                return x

    for i in range(128):
        # Vary both the guard position and the parity of the retained bit.
        x = math.ldexp(1.0, -1021 + (i * 631 % 2045))
        if i & 1:
            x = math.nextafter(x, math.inf)
        if i & 2:
            x = -x
        yield [x, math.copysign(math.ulp(x) / 2, x), small * ((i % 3) - 1)]
        noise = [finite() for _ in range(16)]
        yield noise
        residual = finite()
        yield [*noise, residual, *(-v for v in noise)]
        yield [*(-v for v in reversed(noise)), *noise, residual]


def cases():
    def literal(x):
        if math.isnan(x):
            return "NaN"
        if math.isinf(x):
            return "-Infinity" if x < 0 else "Infinity"
        return repr(x)

    return [("Math.sumPrecise([" + ",".join(map(literal, xs)) + "])", encode(expected(xs)))
            for xs in vectors()]


def external_value(python, source, end):
    wrapper = """
import _quickjs, math, struct, sys
x = _quickjs.Context().eval(sys.argv[1])
if type(x) not in (float, int):
    raise ValueError('expected a Number')
print('NaN' if math.isnan(x) else struct.pack('>d', x).hex())
"""
    remaining = end - perf_counter()
    if remaining <= 0:
        raise TimeoutError("external reference expired")
    return subprocess.check_output([python, "-IB", "-c", wrapper, source],
                                   stdin=subprocess.DEVNULL, text=True,
                                   timeout=min(3, remaining)).strip()


def verify(binary, output, python=None):
    if output.resolve().is_relative_to(ROOT):
        raise ValueError("keep local records outside the repository")
    inputs = cases()
    engine = Driver("Ruvex", binary.resolve(), "expression")
    end = perf_counter() + 240
    count = 0
    reference_count = 0
    output.mkdir(parents=True, exist_ok=False)
    with (output / "cases.jsonl").open("x", encoding="utf8") as log:
        for source, answer in inputs:
            remaining = end - perf_counter()
            if remaining <= 0:
                raise TimeoutError("summation check expired")
            result = engine.run(source, remaining)
            count += int(result == {"value": answer})
            row = dict(source=source, expected=answer, result=result)
            if python:
                row["quickjs_ng"] = external_value(python, source, end)
                reference_count += int(row["quickjs_ng"] == answer)
            print(json.dumps(row), file=log)
    summary = dict(total=len(inputs), matches=count, binary=sha256(binary.read_bytes()).hexdigest(),
                   corpus=sha256(json.dumps(inputs).encode()).hexdigest())
    if python:
        summary.update(quickjs_ng=reference_identity(python), reference_matches=reference_count)
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary))
    return count == len(inputs) and (not python or reference_count == count)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--numeric-reference", type=Path, help="Python executable with quickjs-ng")
    options = parser.parse_args()
    if not verify(options.binary, options.output, options.numeric_reference):
        raise SystemExit(1)
