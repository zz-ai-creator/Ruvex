"""Report known edition differences without changing the pinned Test262 matrix."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

import compare
from run import INDEX_DIGEST, PIN, digest

# ECMA-262 edition 17, 27.1.3.3. Neither method family is specified.
EXTENSIONS = {"iterator-includes", "iterator-chunking"}
# Sections 27.1.3.3.2 and 27.1.3.3.11 allow large positive limits.
# These files combine later upper-bound assertions with valid edition tests.
ITERATOR_LIMITS = {
    f"test/built-ins/Iterator/prototype/{method}/{case}.js"
    for method in ("drop", "take")
    for case in ("argument-effect-order", "argument-validation-failure-closes-underlying",
                 "limit-rangeerror")
}


# Sections 25.3.4.2 and 25.3.4.3 require TypeError for out-of-bounds
# views, while these pinned files also expect zero for such views.
VIEW_BOUNDS = {
    f"test/built-ins/DataView/prototype/{getter}/{case}.js"
    for getter in ("byteLength", "byteOffset")
    for case in ("detached-buffer", "resizable-array-buffer-auto", "resizable-array-buffer-fixed")
}


# These legacy tests read caller on a non-strict function and expect
# access to complete normally. Keep them distinct from the mandatory
# restricted properties of Function.prototype (ECMA-262 10.2.4).
LEGACY_CALLER = {
    f"test/built-ins/Function/15.3.5.4_2-{number}gs.js"
    for number in (12, 14, *range(75, 94))
} | {
    f"test/language/arguments-object/10.6-13-a-{number}.js"
    for number in (2, 3)
}


# Edition 17 section 23.1.3.30 still reads and writes a singleton.
SINGLETON_SORT = {"test/built-ins/Array/prototype/sort/precise-length-1-no-access.js"}


# Edition 17 section 27.2.4.8 creates the capability before calling the
# callback and returns its promise, even when the callback returns a promise.
PROMISE_WRAP = {
    "test/built-ins/Promise/try/avoids-wrap.js",
    "test/built-ins/Promise/try/avoids-wrap-for-subclass.js",
}

REVIEW_RULES = {
    path: rule
    for rule, paths in (
        ("non-strict-caller", LEGACY_CALLER),
        ("iterator-limit", ITERATOR_LIMITS),
        ("data-view-bounds", VIEW_BOUNDS),
        ("singleton-sort", SINGLETON_SORT),
        ("promise-try-wrapping", PROMISE_WRAP),
    )
    for path in paths
}


def bucket(case):
    if case["scope"] != "edition-review":
        return case["scope"]
    if case["path"] in LEGACY_CALLER:
        return "legacy-caller"
    if case["path"] in REVIEW_RULES:
        return "mixed-edition"
    if EXTENSIONS.intersection(case["features"]):
        return "extension"
    return "pending-review"


def report(cases, rows):
    remaining = dict(rows)
    groups = defaultdict(Counter)
    reviewed = defaultdict(Counter)
    partitions = defaultdict(Counter)
    original = Counter()
    for case in cases:
        group = bucket(case)
        # Split the historical scopes without removing later features from CI.
        partition = case["scope"]
        if partition in ("edition-review", "intl"):
            partition += "-temporal" if "Temporal" in case["features"] else "-other"
        for mode in case["modes"]:
            key = case["path"], mode
            if key not in remaining:
                raise ValueError(f"missing or duplicate test mode {key}")
            result = remaining.pop(key)
            groups[group][result] += 1
            partitions[partition][result] += 1
            if case["scope"] == "edition-review":
                original[result] += 1
                if (rule := REVIEW_RULES.get(case["path"])) is not None:
                    reviewed[rule][result] += 1
    if remaining:
        raise ValueError("unexpected test modes")
    return dict(pin=PIN, total=len(rows), original_review=original,
                groups=groups, feature_partitions=dict(partitions),
                reviewed_rules=reviewed, conformance="not-evaluated")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("index", type=Path)
    parser.add_argument("suite", type=Path)
    args = parser.parse_args()
    if digest(args.index) != INDEX_DIGEST:
        raise ValueError("case index changed")
    outcomes, _ = compare.load(args.suite)
    with args.index.open(encoding="utf8") as source:
        print(json.dumps(report(map(json.loads, source), outcomes), indent=2, sort_keys=True))
