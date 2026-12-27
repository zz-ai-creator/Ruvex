"""Run one independent-result matrix or differential checks. Output is CSV."""
import argparse
import csv
from pathlib import Path
import random
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from integer_pairs import Case, OPS, cases, decode


def signed_cases(seed):
    """Include non-uniform leading bits, cancellation and division corrections."""
    rand = random.Random(seed)
    for i in range(1024):
        n = rand.randint(1, 4096)
        m = rand.randint(1, n)
        x = rand.getrandbits(n)
        y = rand.getrandbits(m) or 1
        if i % 4 == 0:
            x = (1 << n) + rand.choice([-1, 0, 1])
            y = (1 << m) + rand.choice([-1, 0, 1])
        elif i % 4 == 1:
            x = y * (rand.getrandbits(n - m + 1) or 1) + rand.choice([-1, 0, 1])
        elif i % 4 == 2:
            y = x or 1
        x *= rand.choice([-1, 1])
        y *= rand.choice([-1, 1])
        for op in OPS:
            rhs = rand.randint(-4200, 4200) if op in ("shl", "shr") else y
            yield Case(f"{op}-{i}", op, x, rhs, 1)


def smaller_numerators(seed):
    """Check the zero-quotient path outside the standard ordered matrix."""
    rng = random.Random(seed)
    for width in (1, 2, 3, 4, 5, 8, 16, 32, 64, 65, 128, 256):
        for sign in (-1, 1):
            x = rng.getrandbits(width * 32 - 2) | (1 << (width * 32 - 2))
            for kind, y in (("lower", x + (1 << (width * 32 - 3))), ("near", x + 1)):
                for op in ("div", "rem"):
                    yield Case(f"{op}-{width}-{sign}-{kind}", op, sign * x, y, 4096)


def word_boundaries(seed):
    """Separate stress set for extension, sign runs and result cancellation."""
    rng = random.Random(seed)
    for width in (1, 4, 5, 8, 9, 16, 32, 64, 65, 128):
        bits = width * 32
        top = 1 << (bits - 1)
        dense = top | rng.getrandbits(bits - 1)
        for sign in (-1, 1):
            x = sign * dense
            label = f"{width}-{'neg' if sign < 0 else 'pos'}"
            for op in ("shl", "shr"):
                for count in (-65, -32, -1, 0, 31, 63, 64, bits + 1):
                    yield Case(f"{op}-{label}-{count}", op, x, count, 1024)
            for op in ("and", "or", "xor"):
                for shape, rhs in (("short", -sign * 3), ("opposite", ~x), ("near", x ^ 1)):
                    yield Case(f"{op}-{label}-{shape}", op, x, rhs, 1024)
            for op in ("not", "neg"):
                yield Case(f"{op}-{label}-sparse", op, sign * top, 0, 1024)


def run(args):
    rng = random.Random(args.seed)
    generate = cases
    if args.smaller_numerators:
        generate = smaller_numerators
    elif args.word_boundaries:
        generate = word_boundaries
    items = (list(signed_cases(args.seed)) if args.check else
             [c._replace(reps=c.reps * args.scale) for c in generate(args.seed)])
    candidates = [(name, Path(path)) for name, path in args.control]
    candidates.extend(zip(("baseline", "u32", "u64", "ng"), args.executables, strict=True))
    if len({name for name, _ in candidates}) != len(candidates):
        raise ValueError("control labels must be unique and distinct from baseline, u32, u64 and ng")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("round", "arm", "case", "ns", "idle_bytes"))
    start = time.monotonic()
    for index in range(1 if args.check else args.rounds):
        if index % 2:
            arms.reverse()
            items.reverse()
        else:
            if index:
                items.reverse()
            arms = candidates.copy()
            rng.shuffle(items)
            rng.shuffle(arms)
        inputs = "".join(c.line(args.live) for c in items)
        for name, binary in arms:
            left = 235 - (time.monotonic() - start)
            if left <= 0:
                raise TimeoutError("matrix exceeded its time budget")
            result = subprocess.run(
                [str(binary.resolve()), "owned" if name == "ng" else "blocks"],
                input=inputs, stdout=subprocess.PIPE, text=True, check=True, timeout=left,
            )
            for case, ns, idle in decode(items, result.stdout):
                writer.writerow((index, name, case, ns, idle))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executables", nargs=4, type=Path, help="baseline, u32, u64, NG")
    parser.add_argument("--control", nargs=2, action="append", default=[], metavar=("LABEL", "EXE"),
                        help="add a frozen or alternate Rust driver using independently owned blocks")
    inputs = parser.add_mutually_exclusive_group()
    inputs.add_argument("--smaller-numerators", action="store_true",
                        help="measure both quotient and remainder for smaller dividends")
    inputs.add_argument("--word-boundaries", action="store_true",
                        help="measure signed shifts, cancellation and long runs of zero words")
    inputs.add_argument("--check", action="store_true", help="single-pass differential inputs")
    parser.add_argument("--rounds", type=int, default=24)
    parser.add_argument("--live", type=int, choices=(1, 8, 64), default=1)
    parser.add_argument("--scale", type=int, default=3)
    parser.add_argument("--seed", type=int, default=74461)
    options = parser.parse_args()
    if options.rounds < 2 or options.rounds % 2 or not 1 <= options.scale <= 0xffffffff // 4096:
        parser.error("use even rounds and a valid operation multiplier")
    if options.check and options.live != 1:
        parser.error("checks require one live result")
    run(options)
