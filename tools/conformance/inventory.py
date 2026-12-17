"""Generate a pinned, non-executing Test262 inventory without extracting the archive."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import tarfile

import yaml

PIN = json.loads(Path(__file__).with_name("pin.json").read_bytes())
META = re.compile(rb"/\*---(.*?)---\*/", re.S)
LOADER = getattr(yaml, "CBaseLoader", yaml.BaseLoader)


def modes(flags):
    choices = flags.intersection({"raw", "module", "onlyStrict", "noStrict"})
    if choices == {"module", "raw"}:
        return ["module"]
    if choices == {"raw", "noStrict"}:
        return ["raw"]
    if len(choices) > 1:
        raise ValueError(f"conflicting modes {sorted(choices)}")
    for flag, result in (("raw","raw"), ("module","module"),
                         ("onlyStrict","strict"), ("noStrict","sloppy")):
        if flag in flags:
            return [result]
    return ["sloppy", "strict"]


def sections(blob):
    categories = {}
    section = None
    for raw in blob.decode().splitlines():
        line = raw.strip()
        if line.startswith("## "):
            section = {"## Proposed language features":"proposal",
                       "## Standard language features":"standard",
                       "## Test-Harness Features":"host"}.get(line, section)
        elif line and not line.startswith("#"):
            if section is None:
                raise ValueError(line)
            feature = line.partition("#")[0].strip()
            if not feature or any(ch.isspace() for ch in feature):
                raise ValueError(f"invalid feature name {feature}")
            if feature in categories and categories[feature] != section:
                raise ValueError(f"ambiguous feature {feature}")
            categories[feature] = section
    return categories


def classify(path, keys, categories):
    if path.startswith("test/harness/"):
        return "harness-self-test"
    if path.startswith("test/intl402/"):
        return "intl"
    if path.startswith("test/annexB/"):
        return "annex-b"
    if path.startswith("test/staging/"):
        return "staging"
    if not path.startswith(("test/language/", "test/built-ins/")):
        return "unmapped"
    tags = {categories.get(k, "unmapped") for k in keys}
    for tag in ["unmapped", "proposal", "host"]:
        if tag in tags:
            return tag
    # Current test metadata does not itself prove the target edition.
    return "edition-review"


def describe(path, data, categories):
    match = META.search(data)
    if not match:
        return {"path": path, "scope":"unmapped", "modes":["unresolved"],
                "issue":"missing metadata"}
    record = yaml.load(match[1], Loader=LOADER)
    flags = set(record.get("flags") or [])
    features = sorted(record.get("features") or [])
    negative = record.get("negative") or {}
    test_modes = modes(flags)
    includes = list(record.get("includes") or [])
    harness = [] if "raw" in flags else ["assert.js", "sta.js"]
    if "async" in flags and "raw" not in flags:
        harness.append("doneprintHandle.js")
    return dict(path=path, flags=sorted(flags), modes=test_modes, features=features,
                scope=classify(path, features, categories), harness=harness+includes,
                phase=negative.get("phase","positive"), error=negative.get("type"),
                esid=record.get("esid"), locale=record.get("locale", []))


def inventory(archive, output):
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    if digest != PIN["archive_sha256"]:
        raise ValueError("archive hash mismatch")
    root = "test262-" + PIN["revision"] + "/"
    cases = []
    seen = set()
    features = None
    with tarfile.open(archive, "r|gz") as stream:
        for entry in stream:
            if not entry.isfile():
                continue
            if not entry.name.startswith(root):
                raise ValueError(entry.name)
            path = entry.name[len(root):]
            if ".." in path.split("/") or path in seen or path.startswith("/"):
                raise ValueError(path)
            seen.add(path)
            if path == "features.txt":
                features = sections(stream.extractfile(entry).read())
            if not path.startswith("test/") or not path.endswith(".js") or path.endswith("_FIXTURE.js"):
                continue
            if features is None:
                raise ValueError("feature data missing")
            data = stream.extractfile(entry).read()
            try:
                row = describe(path, data, features)
            except (ValueError, yaml.YAMLError) as exc:
                row = dict(path=path,scope="unmapped",modes=["unresolved"],issue=str(exc))
            row["sha256"] = hashlib.sha256(data).hexdigest()
            cases.append(row)
    if not cases:
        raise ValueError("empty archive")
    totals = collections.Counter()
    missing = collections.Counter()
    for case in cases:
        totals[case["scope"]] += len(case["modes"])
        for file in case.get("harness", []):
            if "harness/" + file not in seen:
                missing[file] += 1
    summary = dict(pin=PIN, files=len(cases), runs=sum(totals.values()), scopes=totals,
                   issues=sum("issue" in r for r in cases), missing_harness=missing, executed=0)
    output.mkdir(parents=True,exist_ok=False)
    with (output/"cases.jsonl").open("w",encoding="utf-8",newline="\n") as log:
        for row in sorted(cases, key=lambda r:r["path"]):
            print(json.dumps(row,sort_keys=True),file=log)
    summary["inventory_sha256"] = hashlib.sha256((output/"cases.jsonl").read_bytes()).hexdigest()
    (output/"summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
    print(json.dumps(summary,indent=2))


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args=parser.parse_args()
    inventory(args.archive,args.output)
