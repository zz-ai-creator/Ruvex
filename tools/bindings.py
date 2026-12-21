"""Closed Script corpus for declaration, completion and name-resolution development."""
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import random
import re
import subprocess
from time import perf_counter
import argparse
import shutil

from workspace import check_output

SEED = 112839
CASES = (
    ("var x;", "undefined"),
    ("let x;", "undefined"),
    ("3; var x = 4;", "3"),
    ("1; {let x=0; const y=x+1;}", "1"),
    ("{var x=3;} x", "3"),
    ("x; var x=4;", "undefined"),
    ("var x=1; var x; x", "1"),
    ("var x=1; var x=2; x", "2"),
    ("let x=42; {let x=1; x;} x", "42"),
    ("let x=1; {const y=x; x = y+2;} x", "3"),
    ("let x=1; {let x=2; {let x=3; x;} x;}", "2"),
    ("let a=1,b=a+1; const c=a+b; c", "3"),
    ("let a,b; a = b = 3; a+b", "6"),
    ("const x=2n; x * 0x1_0000_0000n", "8589934592n"),
    ("let x=1\nx = x + 2\nx", "3"),
    ("let x; x = 5", "5"),
    ("let x=2; {const y=3; x+y;} var z;", "5"),
    ("var x=2; {let x=3; x;} x", "2"),
    ("{let x=1;} {let x=2; x;}", "2"),
    ("let x=0; false ? missing : (x=3); x", "3"),
    ("let x=1; true ? x : uninitialized; let uninitialized=2;", "1"),
    ("let x=1; { x; let x; }", "runtime-ReferenceError"),
    ("let x=x", "runtime-ReferenceError"),
    ("let a=b,b=2;", "runtime-ReferenceError"),
    ("{x=1; let x;}", "runtime-ReferenceError"),
    ("x; const x=3;", "runtime-ReferenceError"),
    ("{let hidden=1;} hidden", "runtime-ReferenceError"),
    ("'use strict'; missing = 1", "runtime-ReferenceError"),
    ("const x=3; x=4;", "runtime-TypeError"),
    ("const x=3; x=missing;", "runtime-ReferenceError"),
    ("const x=3; x=1n/0n;", "runtime-RangeError"),
    ("let x; let x;", "parse-SyntaxError"),
    ("let x; var x;", "parse-SyntaxError"),
    ("var x; const x=1;", "parse-SyntaxError"),
    ("let x; {var x;}", "parse-SyntaxError"),
    ("{let x; {var x;}}", "parse-SyntaxError"),
    ("const x;", "parse-SyntaxError"),
    ("const x=1, x=2;", "parse-SyntaxError"),
    ("let x=missing; const x=1;", "parse-SyntaxError"),
    ("const x=1; {const x=2; x;}", "2"),
)


def corpus():
    rows = list(CASES)
    rng = random.Random(SEED)
    for i in range(128 - len(rows)):
        a, b, c = (rng.randrange(-1000, 1001) for _ in range(3))
        name = f"name{i}"
        if i % 4 == 0:
            src = f"let {name}={a}; {{let {name}={b}; {name}={c};}} {name}"
            expected = a
        elif i % 4 == 1:
            src = f"var {name}={a}; {{const add={b}; {name}={name}+add;}} {name} * {c}"
            expected = (a + b) * c
        elif i % 4 == 2:
            src = f"const {name}={a}; let result={name} < {b} ? {name} : {c}; result"
            expected = a if a < b else c
        else:
            src = f"var {name}; {{var {name}={a};}} {name} + {b} * {c}; let done;"
            expected = a + b*c
        rows.append((src, str(expected)))
    return rows


def command(binary, src, reference):
    if not reference:
        return [binary, src]
    # Each fixed source is compiled as a Script and executed in its own realm.
    wrapper = """
    const vm = require('node:vm');
    let program;
    try { program = new vm.Script(SOURCE); }
    catch (e) { console.log('parse-' + e.name); }
    if (program) {
        try {
            const out = program.runInNewContext();
            console.log(typeof out === 'bigint' ? String(out)+'n' : String(out));
        } catch (e) { console.log('runtime-' + (e != null && require('node:util').types.isNativeError(e) ? e.name : 'Thrown')); }
    }
    """
    return [binary, "-e", wrapper.replace("SOURCE", json.dumps(src))]


def invoke(binary, src, reference, deadline):
    left = deadline-perf_counter()
    if left <= 0:
        raise TimeoutError("binding corpus expired")
    r = subprocess.run(command(binary, src, reference), capture_output=True,
                       stdin=subprocess.DEVNULL, timeout=min(3, left))
    if r.returncode == 0 and not r.stderr:
        return r.stdout.decode().strip()
    if not reference and r.returncode == 1 and not r.stdout:
        message = r.stderr.decode().strip()
        syntax = re.fullmatch(r"Compile\(Syntax\(Error \{ at: [0-9]+, kind: ([A-Za-z]+) \}\)\)", message)
        if syntax and syntax[1] in {"InvalidToken", "InvalidBinding"}:
            return "parse-SyntaxError"
        if message == "Uncaught":
            return "runtime-Thrown"
        if message in {"Thrown(TypeError)", "Thrown(RangeError)", "Thrown(ReferenceError)", "Thrown(SyntaxError)"}:
            return "runtime-" + message[7:-1]
        if syntax and syntax[1] in {"Expected", "Trailing"}:
            return "unsupported-syntax"
        if re.fullmatch(r"Compile\(Unsupported\(Span \{ start: [0-9]+, end: [0-9]+ \}\)\)", message):
            return "unsupported-compile"
        if message in {"Unsupported(PrimitivePrototype)", "Unsupported(ObjectPrototype)",
                       "Unsupported(ObjectCoercion)", "Unsupported(ObjectTransfer)"}:
            return "unsupported-runtime"
    return "process-error"


def numeric_result(python, src, deadline):
    """Run a closed, integer-valued Script in a separate QuickJS-NG process."""
    wrapper = """
import _quickjs, math, sys
value = _quickjs.Context().eval(sys.argv[1])
# A JS Number can cross the binding as an int or a double. Normalize
# only exact integers and keep negative zero distinguishable.
if type(value) is float and value.is_integer() and abs(value) < 2**31:
    if value != 0 or math.copysign(1.0, value) > 0:
        value = int(value)
if type(value) is not int or abs(value) >= 2**31:
    raise ValueError('expected a signed integer completion')
print(value)
"""
    left = deadline - perf_counter()
    if left <= 0:
        raise TimeoutError("numeric reference expired")
    answer = subprocess.run([python, "-IB", "-c", wrapper, src], check=True,
                            capture_output=True, stdin=subprocess.DEVNULL, timeout=min(3, left))
    if answer.stderr:
        raise ValueError("unexpected diagnostic in numeric reference")
    return answer.stdout.decode("ascii").strip()


def reference_identity(python):
    wrapper = """
import _quickjs, hashlib, importlib.metadata, json, pathlib
print(json.dumps(dict(version=importlib.metadata.version('quickjs-ng'),
                      extension=hashlib.sha256(pathlib.Path(_quickjs.__file__).read_bytes()).hexdigest())))
"""
    return json.loads(subprocess.check_output([python, "-IB", "-c", wrapper], timeout=3))


def run(binary, node, folder, suite='binding', numeric_reference=None):
    check_output(folder)
    folder.mkdir(parents=True, exist_ok=False)
    deadline = perf_counter()+240
    from object_gate import SUITES
    samples = corpus() if suite == "binding" else SUITES[suite][0].corpus()
    counts = Counter()
    receipt = {"suite": suite, "driver": sha256(Path(__file__).read_bytes()).hexdigest(),
               "ruvex": sha256(binary.read_bytes()).hexdigest(),
               "node": sha256(node.read_bytes()).hexdigest(),
               "corpus": sha256(json.dumps(samples).encode()).hexdigest()}
    if numeric_reference:
        receipt["quickjs_ng"] = reference_identity(numeric_reference)
        receipt["node_disagreements"] = 0
    with (folder/"cases.jsonl").open("x", encoding="utf8") as log:
        for src, expected in samples:
            ref = invoke(node, src, True, deadline)
            extra = {}
            if numeric_reference:
                if not re.fullmatch(r"-?[0-9]+", ref):
                    raise ValueError(f"unexpected Node completion {ref}")
                extra["node_result"] = ref
                receipt["node_disagreements"] += int(ref != expected)
                ref = numeric_result(numeric_reference, src, deadline)
            got = invoke(binary, src, False, deadline)
            status = ("bad-reference" if ref != expected else "match" if got == expected
                      else "unsupported" if got.startswith("unsupported-") else "mismatch")
            counts[status] += 1
            print(json.dumps(dict(source=src, expected=expected, reference=ref,
                                  candidate=got, status=status, **extra)), file=log)
    receipt["counts"] = counts
    print(json.dumps(receipt))
    (folder/"summary.json").write_text(json.dumps(receipt, indent=2), encoding="utf8")
    return 1 if counts["bad-reference"] or counts["mismatch"] else 2 if counts["unsupported"] else 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--node", default="node")
    parser.add_argument("--numeric-reference", type=Path,
                        help="Python executable with quickjs-ng, keeps Node observations separately")
    from object_gate import SUITES
    parser.add_argument("--suite", choices=["binding", *SUITES], default="binding")
    options = parser.parse_args()
    node = shutil.which(options.node)
    if not node:
        parser.error("missing Node executable")
    raise SystemExit(run(options.binary.resolve(), Path(node).resolve(), options.output, options.suite,
                         options.numeric_reference))
