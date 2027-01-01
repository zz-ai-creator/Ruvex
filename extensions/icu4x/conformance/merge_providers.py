"""Verify the fixed provider cohort and keep standard-source replays separate."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

from probe import limits, run, selected_case
from compare import FAULTS, MATCHES


def transition(case, row):
    for field in ("core", "bundled"):
        if row[field] not in run.STATUS:
            raise ValueError("unknown provider status")
    before = run.classify(case, row["core"])
    after = run.classify(case, row["bundled"])
    if (before, after) != (row["before"], row["after"]):
        raise ValueError("inconsistent provider outcome")
    if before != after and (before in MATCHES or (after in FAULTS and before not in FAULTS)):
        raise ValueError(f"provider regression at {case['path']}: {before} -> {after}")
    for result in (before, after):
        if result not in {"execution-match", "parse-match", "resolution-match",
                          "unsupported", "mismatch", "limit"}:
            raise ValueError("provider execution fault")
    return before + " -> " + after


def resumed_match(case, row):
    control = row.get("standard_source", row)
    replay = row.get("bundled_resume")
    if control["bundled"] != "limit-fuel":
        if "bundled_resume" in row:
            raise ValueError("unexpected provider resume")
        return None
    profile = "standard-source-resume" if control is not row else "fuel-only"
    if not replay or replay.get("profile") != profile:
        raise ValueError("missing or inconsistent provider resume")
    keys = ("status", "offset", "first_pc", "pauses", "depth", "used", "peak", "collections")
    stats = limits.unpack(profile, [str(replay.get(key)) for key in keys])
    if not stats["pauses"] or stats["first_pc"] != control.get("bundled_offset"):
        raise ValueError("provider suspension changed")
    if run.classify(case, stats["status"]) not in MATCHES:
        raise ValueError(f"provider resume failed: {case['path']}")
    return profile


def coverage_path(case, row):
    """Require independent evidence even when both hosts fail identically."""
    profile = resumed_match(case, row)
    if profile:
        return profile
    control = row.get("standard_source", row)
    if control["after"] in MATCHES:
        return "primary" if control is row else "standard-source"
    # Locale-tagged packets require the separate negotiated-locale job.
    if (case["locale"] and control is row and row["bundled"] == "unsupported-host"
            and row["after"] == "unsupported"):
        return "explicit-locale-required"
    raise ValueError(f"unresolved bundled provider mode: {case['path']} {row['mode']}")


def provider_family(case):
    temporal = "Temporal" in case["features"] or case["path"].startswith(
        ("test/built-ins/Temporal/", "test/intl402/Temporal/"))
    if case["scope"] == "intl":
        return "intl-temporal" if temporal else "intl"
    return "temporal"


def verify(index, core, bundled, parts):
    if run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("unexpected inventory")
    identity = dict(index=run.INDEX_DIGEST, core=run.digest(core), bundled=run.digest(bundled))
    if identity["core"] == identity["bundled"]:
        raise ValueError("identical hosts")
    expected = {}
    with index.open(encoding="utf8") as stream:
        for case in map(json.loads, stream):
            if selected_case(case, "providers"):
                for mode in case["modes"]:
                    expected[case["path"], mode] = case
    seen = set()
    resumes = Counter()
    coverage = Counter()
    families = defaultdict(Counter)
    primary = Counter()
    supplemental = Counter()
    source_only = Counter()
    for folder in parts:
        summary = json.loads((folder / "summary.json").read_bytes())
        part, count = summary["partition"]
        if (count != len(parts) or not 0 <= part < count or part in seen
                or summary["scope"] != "providers" or any(summary[k] != v for k, v in identity.items())):
            raise ValueError("inconsistent provider partition")
        seen.add(part)
        changes = Counter()
        extra = Counter()
        outcomes = Counter()
        with (folder / "ledger.jsonl").open(encoding="utf8") as stream:
            for row in map(json.loads, stream):
                case = expected.pop((row["path"], row["mode"]), None)
                if (not case or not any(run.partitions([(case,)], part, count))
                        or case["locale"] != row["locale"]):
                    raise ValueError("unexpected provider entry")
                changes[transition(case, row)] += 1
                outcomes[row["after"]] += 1
                limited = "limit-helper" in (row["core"], row["bundled"])
                if any(limited != (key in row) for key in ("standard_source", "source_only")):
                    raise ValueError("inconsistent replay selection")
                if limited:
                    extra[transition(case, row["standard_source"])] += 1
                    bounded = row["source_only"]
                    source_only[transition(case, bounded)] += 1
                    # A larger function or aggregate budget must not be necessary
                    # to reproduce the same result or first fuel suspension.
                    for field in ("core", "bundled", "bundled_offset"):
                        if bounded[field] != row["standard_source"][field]:
                            raise ValueError(f"source-only divergence at {case['path']} {row['mode']}")
                profile = coverage_path(case, row)
                coverage[profile] += 1
                families[provider_family(case)][profile] += 1
                if profile in ("fuel-only", "standard-source-resume"):
                    resumes[profile] += 1
        if (changes != summary["changes"] or outcomes != summary["outcomes"]
                or extra != summary["standard_source"]
                or changes.total() != summary["modes"] or summary["lost_matches"]
                or summary["standard_source_losses"]):
            raise ValueError("inconsistent provider counts")
        primary.update(changes)
        supplemental.update(extra)
    if expected or not primary:
        raise ValueError("incomplete provider cohort")
    return dict(**identity, modes=primary.total(), changes=primary, standard_source=supplemental,
                source_only=source_only,
                bundled_resumed_matches=resumes, coverage_paths=coverage,
                coverage_by_family=dict(sorted(families.items())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("index", "core", "bundled"):
        parser.add_argument(key, type=Path)
    parser.add_argument("parts", nargs="+", type=Path)
    print(json.dumps(verify(**vars(parser.parse_args())), indent=2))
