"""Run the architecture study serially. Output goes to a fresh directory."""
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent
SAMPLES = 16


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(cmd, cwd, deadline):
    left = deadline - time.monotonic()
    if left <= 0:
        raise TimeoutError(cmd)
    result = subprocess.run(cmd, cwd=cwd, check=True, text=True, timeout=left,
                            stdout=subprocess.PIPE)
    return result.stdout


def measurements(out):
    binary = ROOT / "target/release" / ("study-measure.exe" if os.name == "nt" else "study-measure")
    run(["cargo", "build", "--release", "-p", "study-measure", "--locked", "--offline",
         "--target-dir", str(ROOT / "target")], ROOT, time.monotonic() + 240)
    stamp = sha(binary)
    start = time.monotonic()
    raw = run([str(binary)], ROOT, start + 275)
    elapsed = time.monotonic() - start
    assert stamp == sha(binary)
    (out / "raw.csv").write_text(raw, encoding="utf-8")
    data = {}
    for row in csv.DictReader(raw.splitlines()):
        group = data.setdefault(row["group"], {})
        times = group.setdefault(row["variant"], [])
        assert int(row["round"]) == len(times)
        times.append((int(row["ns"]), int(row["storage_units"]), int(row["checksum"])))
    assert len(data) == 11
    summary = {}
    for title, entries in data.items():
        assert len({s for seq in entries.values() for _, _, s in seq}) == 1
        ref = next(iter(entries.values()))
        summary[title] = {}
        for name, seq in entries.items():
            assert len(seq) == SAMPLES
            ratios = [x[0] / y[0] for x,y in zip(seq, ref, strict=True)]
            summary[title][name] = dict(median_us=round(median(x[0] for x in seq)/1000, 2),
                                        ratio=round(median(ratios),3), faster=sum(r<1 for r in ratios),
                                        units=seq[0][1])
    return dict(executable=stamp, seconds=elapsed, groups=summary)


def build_graph(out):
    rows = []
    start = time.monotonic()
    deadline = start + 270
    with tempfile.TemporaryDirectory(prefix="architecture-") as scratch:
        copy = Path(scratch) / "study"
        shutil.copytree(ROOT, copy, ignore=shutil.ignore_patterns("target", ".local", "__pycache__"))
        def sample(name, target, selection, expected):
            begin = time.monotonic()
            records = run(["cargo", "build", "--offline", "--locked", "--quiet",
                           "--message-format=json", "--target-dir", str(target)] + selection, copy, deadline)
            ms = (time.monotonic() - begin)*1000
            changes = sorted(r["target"]["name"].replace("study_", "").replace("study-","")
                             for r in map(json.loads, records.splitlines())
                             if r["reason"] == "compiler-artifact" and not r["fresh"])
            assert changes == sorted(expected), (name,changes)
            rows.append(dict(round=i,case=name,ms=round(ms,2),changed=changes))
        def edit(crate, token, replacement):
            path = copy / crate / "src/lib.rs"
            src = path.read_text(encoding="utf-8")
            assert src.count(token) == 1
            path.write_text(src.replace(token, replacement), encoding="utf-8")
        whole = ["--workspace"]
        parts = ["layout","dispatch","storage","planning","measure"]
        for i in range(SAMPLES):
            full = Path(scratch) / f"whole-{i}"
            local = Path(scratch) / f"local-{i}"
            def cold():
                sample("whole_cold", full, whole, parts)
                sample("whole_clean", full, whole, [])
            def narrow():
                sample("dispatch_cold", local, [], ["dispatch","layout"])
                sample("dispatch_clean", local, [], [])
            for task in ((cold,narrow) if i%2 else (narrow,cold)):
                task()
            edit("dispatch","let mut acc = 0;",f"let mut acc = {i+1};")
            def change():
                sample("dispatch_edit",local,[],["dispatch"])
            def relink():
                sample("integrated_edit",full,whole,["dispatch","measure"])
            for task in ((relink,change) if i%2 else (change,relink)):
                task()
            edit("storage","0.03125", "0.0625")
            sample("unrelated", local, [], [])
            sample("storage_edit",full,whole,["storage","measure"])
            edit("layout","pub struct Rng(pub u32);","pub struct Rng(pub u32);\npub const RANGE: u32 = 17;")
            sample("interface_edit",full,whole,["layout","dispatch","planning","measure"])
            for crate in ("layout","dispatch","storage"):
                shutil.copyfile(ROOT / crate / "src/lib.rs",copy / crate / "src/lib.rs")
    (out / "builds.json").write_text(json.dumps(rows, indent=2))
    cases = sorted({r['case'] for r in rows})
    return dict(seconds=time.monotonic()-start,
                medians={k:round(median(r['ms'] for r in rows if r['case']==k),2) for k in cases})


def main():
    out = Path(sys.argv[1]).resolve()
    if out.is_relative_to(ROOT):
        raise ValueError("choose an output directory outside the study")
    out.mkdir(parents=True, exist_ok=False)
    info = dict(system=platform.system(),machine=platform.machine(),
                rustc=subprocess.check_output(["rustc","-vV"],text=True),
                sources={p.relative_to(ROOT).as_posix():sha(p)
                         for pat in ["*/src/*.rs","*/Cargo.toml","Cargo.toml","Cargo.lock","run.py"]
                         for p in sorted(ROOT.glob(pat))})
    info['execution'] = measurements(out)
    (out / "execution.json").write_text(json.dumps(info, indent=2))
    print('times captured',flush=True)
    info['build'] = build_graph(out)
    (out / "results.json").write_text(json.dumps(info,indent=2))
    print(info['build'])


if __name__ == "__main__":
    main()
