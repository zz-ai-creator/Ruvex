"""Black-box primitive expression checks. Never import an engine into this process."""
import argparse
from dataclasses import dataclass
import hashlib
import json
import math
from pathlib import Path
import random
import re
import shutil
import struct
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
SEED = 65842
NUMBERS = ["0", "1", "2", "9", "1.25", "1e-305", "1.7976931348623157e308",
           "1e309", "5e-324", "3.141592653589793", "9007199254740993"]
ATOMS = [*NUMBERS, "null", "true", "false"]
OPS = ["+", "-", "*", "/", "%", "<", "<=", ">", ">=", "===", "!=="]
TOKEN = re.compile(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?")


def encode(value):
    if type(value) is str:
        return "text:" + value.encode("utf-16-be", errors="surrogatepass").hex()
    if value is None:
        return "null"
    if type(value) is bool:
        return "true" if value else "false"
    if math.isnan(value):
        return "NaN"
    return struct.pack(">d", value).hex()


def canonical(raw):
    value = raw.strip()
    if re.fullmatch(r"(?:0|-?[1-9][0-9]*)n", value):
        return "integer:" + value[:-1]
    if value in {"Thrown(TypeError)", "Thrown(RangeError)"}:
        return value
    if value.startswith('"'):
        return encode(json.loads(value))
    if value in {"null", "true", "false", "NaN"}:
        return value
    if value in {"Infinity", "-Infinity"}:
        return encode(float(value))
    if TOKEN.fullmatch(value):
        n = float(value)
        if math.isfinite(n):
            return encode(n)
    raise ValueError("not a canonical primitive")


def numeric(x):
    return 0.0 if x is None else float(x)


def truth(x):
    return bool(x) and not math.isnan(numeric(x))


def binary(op, left, right):
    if op in ("===", "!=="):
        equal = type(left) is type(right) and left == right
        return equal if op == "===" else not equal
    a, b = numeric(left), numeric(right)
    if op == "+":
        return a + b
    if op == "-":
        return a - b
    if op == "*":
        return a * b
    if op == "/":
        if b == 0:
            if a == 0 or math.isnan(a):
                return math.nan
            return math.copysign(math.inf, a * math.copysign(1.0, b))
        return a / b
    if op == "%":
        if not b or math.isinf(a):
            return math.nan
        return math.fmod(a, b)
    return {"<": a < b, ">": a > b, "<=": a <= b, ">=": a >= b}[op]


def generate(rng, depth):
    op = rng.choice([*OPS, "?:", "negate", "!", "positive", "lit"]) if depth else "lit"
    if op == "lit":
        s = rng.choice(ATOMS)
        return s, json.loads(s, parse_int=float)
    a, x = generate(rng, depth - 1)
    if op == "!":
        return f"(!{a})", not truth(x)
    if op == "negate":
        return f"(-{a})", -numeric(x)
    if op == "positive":
        return f"(+{a})", numeric(x)
    b, y = generate(rng, depth - 1)
    if op == "?:":
        c, z = generate(rng, depth - 1)
        return f"({a} ? {b} : {c})", y if truth(x) else z
    return f"({a} {op} {b})", binary(op, x, y)


def corpus(count):
    items = [
        ("-0", -0.0), ("0 / -0", math.nan), ("-1 / -0", math.inf), ("1 / -0", -math.inf),
        ("0 / 0 === 0 / 0", False), ("0 === -0", True), ("null === 0", False),
        ("false !== 0", True), ("+true + null", 1.0), ("-6 % 3", -0.0),
        ("-3 % 2", -1.0), ("(1e309 - 1e309) ? 0 : 3", 3.0),
        ("1 + 2 * 3", 7.0), ("12 / 3 / 2", 2.0), ("2 < 3 === 3 > 1", True),
        ("false ? 1 : true ? -0 : 4", -0.0), ("4 - -1", 5.0),
        ("-5e-324 / 2", -0.0), ("9007199254740993", 9007199254740992.0),
        ("1. + 1e-1", 1.1), ("1e309 % 3", math.nan), ("!null", True),
        ("(2 + 2) % -3", 1.0), ("0 - 1 - 2", -3.0),
    ]
    if not len(items) <= count <= 2048:
        raise ValueError("select 24 to 2048 expressions")
    rng = random.Random(SEED)
    seen = {s for s, _ in items}
    while len(items) < count:
        src, value = generate(rng, rng.randrange(1, 6))
        if src not in seen:
            items.append((src, value))
            seen.add(src)
    return [{"id": i, "source": s, "expected": encode(v)} for i, (s, v) in enumerate(items)]


def render_number(n):
    """Use CPython's round-trip digits with JS placement of the decimal point."""
    if n == 0:
        return "0"
    if n < 0:
        return "-" + render_number(-n)
    head, _, exponent = repr(n).partition("e")
    whole, _, fraction = head.partition(".")
    raw = whole + fraction
    digits = raw.lstrip("0")
    point = len(whole) + int(exponent or 0) - (len(raw) - len(digits))
    digits = digits.rstrip("0")
    if point < -5 or point > 21:
        return digits[0] + ("." + digits[1:] if len(digits) > 1 else "") + f"e{point - 1:+}"
    if point <= 0:
        return "0." + "0" * -point + digits
    return digits.ljust(point, "0") if point >= len(digits) else digits[:point] + "." + digits[point:]


def string_cases(count):
    if not 24 <= count <= 2048:
        raise ValueError("select 24 to 2048 expressions")
    samples = [
        (r"'\uD800' + 'x'", "\ud800x"), (r"'\uD83D' + '\uDE42'", "🙂"),
        (r"'\u{1F642}' === '\uD83D\uDE42'", True),
        (r"'\uD800' < '\uE000'", True), ("'10' < '2'", True),
        (r"'\x00' + null + false", "\0nullfalse"), ("'a' + (1/-0)", "a-Infinity"),
        ("true + '!' + (0/0)", "true!NaN"), ("'' + -0", "0"),
        (r"1 / +'\ufeff-0\u2028'", -math.inf), ("+'0x20000000000003'", 9007199254740996.0),
        ("+'-0b11'", math.nan), ("'inf' * 1", math.nan), ("'0o71' / '3'", 19.0),
        ("'3' - '4'", -1.0), ("'A' >= 0", False), ("'2' === 2", False),
        ("'' ? 42 : 'x'", "x"), ("'\\0' ? 1 : false", 1.0),
        ("'\\t' + '\\n'", "\t\n"), ("'1' + 1e-7", "11e-7"), ("'' + 1e21", "1e+21"),
        ("'' + 1e20", "100000000000000000000"), ("'' + 5e-324", "5e-324"),
    ]
    rng = random.Random(SEED)
    seen = {s for s, _ in samples}
    while len(samples) < count:
        i = len(samples)
        if i % 3 == 0:
            n = struct.unpack(">d", rng.getrandbits(64).to_bytes(8, "big"))[0]
            if not math.isfinite(n):
                continue
            src, expected = f"'' + ({repr(n)})", render_number(n)
        elif i % 3 == 1:
            # Keep ordering at code-unit granularity even for surrogate pairs.
            left = [rng.randrange(65536) for _ in range(rng.randrange(1, 9))]
            right = [rng.randrange(65536) for _ in range(rng.randrange(1, 9))]
            a, b = ["".join(chr(u) for u in t) for t in (left, right)]
            op = rng.choice(["+", "<", ">", "===", "!=="])
            src = f"{json.dumps(a)} {op} {json.dumps(b)}"
            expected = {"+": a+b, "<": left < right, ">": left > right,
                        "===": left == right, "!==": left != right}[op]
        else:
            n = rng.getrandbits(rng.randrange(1, 1024))
            src = "+'" + rng.choice([bin, oct, hex])(n) + "'"
            expected = float(n)
        if src not in seen:
            samples.append((src, expected))
            seen.add(src)
    return [{"id": i, "source": s, "expected": encode(v)} for i, (s, v) in enumerate(samples)]


def quotient_remainder(a, b):
    # Python // rounds negative non-integral quotients downward.
    q = (abs(a) // abs(b)) * (-1 if (a < 0) != (b < 0) else 1)
    return q, a - q * b


def integer_cases(count):
    """Independent Python integer oracle, including truncation toward zero."""
    if not 24 <= count <= 2048:
        raise ValueError("select 24 to 2048 expressions")
    samples = [
        ("-0n", "integer:0"), ("!0n", "true"), ("1n === 1", "false"),
        ("1n / 0n", "Thrown(RangeError)"), ("-7n % -0n", "Thrown(RangeError)"),
        ("2n + 1", "Thrown(TypeError)"), ("+0n", "Thrown(TypeError)"),
        ("2n - '2'", "Thrown(TypeError)"), ("true * 3n", "Thrown(TypeError)"),
        ("1n + '0'", encode("10")), ("'' + -1n", encode("-1")),
        ("1n < '3.0'", "false"), ("0n <= '  '", "true"),
        ("'-0xff' <= 0n", "false"), ("0n < '0xff'", "true"),
        ("0n ? 1n / 0n : 0o777n", "integer:511"),
        ("0x2000_0000_0000_01n > 9007199254740992", "true"),
        ("-9007199254740993n < -9007199254740992", "true"),
        ("9007199254740993n === 9007199254740992n", "false"),
        ("(-1n) / 10n", "integer:0"), ("0n >= 0/0", "false"),
        ("-0n === 0b0n", "true"), ("1n >= 5e-324", "true"), ("0n > -5e-324", "true"),
    ]
    rng = random.Random(SEED ^ 0xa771)
    seen = {s for s, _ in samples}

    def literal(number):
        return rng.choice([str, bin, oct, hex])(number) + "n"

    while len(samples) < count:
        a = rng.getrandbits(rng.randint(1, 2048)) * rng.choice([-1, 1])
        b = (rng.getrandbits(rng.randint(1, 1024)) or 1) * rng.choice([-1, 1])
        op = rng.choice(["+", "-", "*", "/", "%", "<", ">=", "text", "double", "round", "equal", "compound"])
        x, y = literal(a), literal(b)
        if op in ("+", "-", "*", "/", "%"):
            q, r = quotient_remainder(a, b)
            z = {"+": a+b, "-": a-b, "*": a*b, "/": q, "%": r}[op]
            src, expected = f"{x} {op} {y}", "integer:" + str(z)
        elif op == "compound":
            src, expected = f"(({x} * {y}) + {x}) % {y}", "integer:" + str(quotient_remainder(a*b+a, b)[1])
        elif op == "text":
            src, expected = f"({x} + ':') + {y}", encode(f"{a}:{b}")
        elif op == "double":
            n = struct.unpack(">d", rng.getrandbits(64).to_bytes(8, "big"))[0]
            if not math.isfinite(n):
                continue
            src, expected = f"{repr(n)} < {x}", encode(n < a)
        elif op == "round":
            n = rng.getrandbits(rng.randint(53, 1023)) * rng.choice([-1, 1])
            src, expected = f"{literal(n)} >= {hex(n)}", encode(n >= float(n))
        elif op == "equal":
            src, expected = f"(({x} - {y}) + {y}) === {x}", "true"
        else:
            src, expected = f"{x} {op} {y}", encode(a < b if op == "<" else a >= b)
        if src not in seen:
            samples.append((src, expected))
            seen.add(src)
    return [{"id": i, "source": s, "expected": result} for i, (s, result) in enumerate(samples)]


def property_cases(count):
    import properties
    return [{"id": i, "source": src, "expected": encode(expected)}
            for i, (src, expected) in enumerate(properties.samples(SEED, count))]


def bit_cases(count):
    if not 24 <= count <= 2048:
        raise ValueError("select 24 to 2048 expressions")
    rng = random.Random(SEED ^ 0x65b1)
    samples = [
        ("1n >>> 0n", "Thrown(TypeError)"), ("1 | 2n", "Thrown(TypeError)"),
        ("'1' << 2n", "Thrown(TypeError)"), ("1n & 1", "Thrown(TypeError)"),
        ("-1n >> 0xffffffffffffffffn", "integer:-1"), ("0n << 0xffffffffffffffffn", "integer:0"),
        ("0n == null", "false"), ("1n == true", "true"), ("'1.0' != 1n", "true"),
        ("-1 >>> 0", encode(4294967295.0)), ("~(0/0)", encode(-1.0)),
    ]
    used = {s for s, _ in samples}
    while len(samples) < count:
        a = rng.getrandbits(rng.randrange(1, 2049)) * rng.choice([-1, 1])
        b = rng.getrandbits(rng.randrange(1, 1025)) * rng.choice([-1, 1])
        k = rng.randrange(-2048, 2049)
        x, y = f"{a}n", f"{b}n"
        expr, value = rng.choice([
            (f"{x} & {y}", a & b), (f"{x} | {y}", a | b),
            (f"{x} ^ {y}", a ^ b), (f"~{x}", ~a),
            (f"{x} << {k}n", a << k if k >= 0 else a >> -k),
            (f"{x} >> {k}n", a >> k if k >= 0 else a << -k),
            (f"{x} == '{a}'", True), (f"{x} != '{b}'", a != b),
            (f"(~{x} | {y}) & {x}", (~a | b) & a),
        ])
        if expr not in used:
            used.add(expr)
            samples.append((expr, encode(value) if type(value) is bool else "integer:" + str(value)))
    return [{"id": i, "source": src, "expected": expected} for i, (src, expected) in enumerate(samples)]


def power_cases(count):
    # Keep exact binary64 comparisons even when Number::exponentiate
    # permits an implementation approximation. Report deviations separately.
    from decimal import Decimal, localcontext
    if not 16 <= count <= 4096:
        raise ValueError("power count must be in 16..4096")
    rows = [
        ("2 ** 3 ** 2", encode(512.)), ("2 ** -1075", encode(0.)),
        ("(-0) ** 3", encode(-0.)), ("(-0) ** -3", encode(-math.inf)),
        ("(-1) ** (1/0)", "NaN"), ("(0/0) ** 0", encode(1.)),
        ("(-2) ** 0.5", "NaN"), ("(-1/0) ** -3", encode(-0.)),
        ("2n ** (-1n)", "Thrown(RangeError)"), ("3n ** 0", "Thrown(TypeError)"),
        ("0n ** 0n", "integer:1"), ("(-1n) ** (1n << 130n)", "integer:1"),
        ("2 ** -1074", encode(5e-324)), ("2 ** 1024", encode(math.inf)),
        ("(5e-324) ** 0.5", encode(2.0 ** -537)), ("(-2) ** -3", encode(-0.125)),
    ]
    rng = random.Random(SEED)
    with localcontext() as ctx:
        ctx.prec = 120
        for i in range(count - len(rows)):
            if i % 4 == 0:
                a, n = rng.randint(-100000, 100000), rng.randint(0, 180)
                rows.append((f"({a}n) ** {n}n", "integer:" + str(a ** n)))
                continue
            if i % 4 == 1:
                x = 1. + rng.choice([-1, 1]) * rng.randrange(1, 1024) * 2.0 ** -52
                n = rng.uniform(-720, 720) / (x - 1.)
            elif i % 4 == 2:
                x = math.ldexp(rng.uniform(0.5, 1.), rng.randint(-1073, 1023))
                n = rng.uniform(-2., 2.)
            else:
                x, n = rng.uniform(0.125, 10.), rng.uniform(-350., 350.)
            expected = float(Decimal.from_float(x) ** Decimal.from_float(n))
            rows.append((f"({x!r}) ** ({n!r})", encode(expected)))
    return [{"id": i, "source": src, "expected": expected} for i, (src, expected) in enumerate(rows)]


@dataclass(frozen=True)
class Driver:
    name: str
    binary: Path
    mode: str

    def command(self, source):
        # Only the closed expression generator above supplies source.
        if self.mode == "expression":
            return [str(self.binary), source]
        output = "print" if self.mode == "print" else "console.log"
        js = (f"const x=({source}); {output}(typeof x==='string'?JSON.stringify(x):"
              "typeof x==='bigint'?String(x)+'n':(Object.is(x,-0)?'-0':String(x)));")
        js = "try {" + js + "} catch(e) {" + output + "('Thrown('+e.name+')')}"
        return [str(self.binary), "-e", js]

    def run(self, source, remaining):
        try:
            result = subprocess.run(self.command(source), capture_output=True,
                                    stdin=subprocess.DEVNULL, timeout=min(3, remaining))
            if result.returncode:
                if (self.mode == "expression" and result.returncode == 1 and not result.stdout
                        and result.stderr.strip() in (b"Thrown(TypeError)", b"Thrown(RangeError)")):
                    return {"value": canonical(result.stderr.decode("ascii"))}
                return {"error": "exit", "code": result.returncode}
            return {"value": canonical(result.stdout.decode("utf8"))}
        except subprocess.TimeoutExpired:
            return {"error": "timeout"}
        except ValueError:
            return {"error": "invalid-output"}


def driver(spec):
    name, mode, path = spec
    binary = shutil.which(path)
    if mode not in {"expression", "console", "print"} or not binary:
        raise ValueError(f"invalid driver {name}")
    return Driver(name, Path(binary).resolve(), mode)


def run(out, count, engines, suite="primitive"):
    if len(engines) < 2 or len({e.name for e in engines}) != len(engines):
        raise ValueError("provide at least two distinctly named drivers")
    if out.resolve().is_relative_to(ROOT):
        raise ValueError("use a directory outside the source tree")
    out.mkdir(parents=True, exist_ok=False)
    cases = {"primitive": corpus, "text": string_cases, "integer": integer_cases, "bits": bit_cases,
             "property": property_cases, "power": power_cases}[suite](count)
    results = {e.name: {"passed": 0, "failed": 0, "unrun": count,
                        "artifact": hashlib.sha256(e.binary.read_bytes()).hexdigest(),
                        "mode": e.mode} for e in engines}
    deadline = time.perf_counter() + 260
    with (out / "cases.jsonl").open("x", encoding="utf8") as log:
        for c in cases:
            if time.perf_counter() >= deadline:
                break
            row = dict(c, results={})
            for engine in engines:
                remaining = deadline - time.perf_counter()
                if remaining <= 0:
                    break
                actual = engine.run(c["source"], remaining)
                passed = actual.get("value") == c["expected"]
                row["results"][engine.name] = {**actual, "passed": passed}
                totals = results[engine.name]
                totals["passed" if passed else "failed"] += 1
                totals["unrun"] -= 1
            print(json.dumps(row, sort_keys=True), file=log, flush=True)
    summary = {"suite": suite, "seed": SEED, "count": count, "engines": results,
               "corpus": hashlib.sha256(json.dumps(cases, sort_keys=True).encode()).hexdigest(),
               "harness": hashlib.sha256(Path(__file__).read_bytes()).hexdigest()}
    if suite == "property":
        summary["generator"] = hashlib.sha256(Path(__file__).with_name("properties.py").read_bytes()).hexdigest()
    (out / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary))
    return all(r["passed"] == count for r in results.values())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--count", type=int, default=256)
    parser.add_argument("--suite", choices=["primitive", "text", "integer", "bits", "property", "power"], default="primitive")
    parser.add_argument("--engine", nargs=3, action="append", required=True,
                        metavar=("NAME", "MODE", "PATH"))
    args = parser.parse_args()
    if not run(args.output, args.count, [driver(item) for item in args.engine], args.suite):
        raise SystemExit(1)
