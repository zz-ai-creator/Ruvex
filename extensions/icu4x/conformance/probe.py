"""Run the pinned locale suites separately from the core acceptance ledger."""
import argparse
from collections import Counter
from itertools import batched
import json
from pathlib import Path
import subprocess
import sys
from time import perf_counter

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/conformance"))
import limits
import run

FORMATTERS = {
    "lists": "ListFormat",
    "durations": "DurationFormat",
    "relative": "RelativeTimeFormat",
    "names": "DisplayNames",
    "segments": "Segmenter",
}
PREFIXES = ("test/intl402/Intl/getCanonicalLocales/", "test/intl402/Locale/")


def selected_case(case, scope):
    if scope == "providers":
        return (case["scope"] == "intl" or "Temporal" in case["features"]
                or case["path"].startswith("test/built-ins/Temporal/"))
    if scope in FORMATTERS:
        return case["path"].startswith(f"test/intl402/{FORMATTERS[scope]}/")
    if scope == "intl":
        return case["scope"] == "intl"
    return case["path"].startswith(f"test/{scope}/Temporal/")


def source_results(host, batch, deadline, profile):
    """Repeat unchanged packets with only the source profile changed."""
    remaining = deadline - perf_counter()
    if remaining <= 0:
        raise TimeoutError("provider replay deadline")
    result = subprocess.run([host, "--" + profile], capture_output=True, check=True,
                            input=b"".join(x[2] for x in batch), timeout=min(remaining, 30))
    if result.stderr:
        raise ValueError("unexpected provider diagnostic")
    return [limits.unpack(profile, line.decode("ascii").split())
            for line in result.stdout.splitlines()]


def paired(entries, core, bundled, deadline, scope="intl"):
    """Run identical packets from one accounting profile."""
    for batch in batched((row for row in entries if selected_case(row[0], scope)), 32):
        left = run.probe(core, batch, deadline)
        right = run.probe(bundled, batch, deadline)
        replays = {}
        if scope == "providers":
            limited = [entry for entry, (a, _), (b, _) in zip(batch, left, right, strict=True)
                       if "limit-helper" in (a, b)]
            if limited:
                for profile in ("source-only", "standard-source"):
                    for (case, mode, _), a, b in zip(
                            limited, source_results(core, limited, deadline, profile),
                            source_results(bundled, limited, deadline, profile), strict=True):
                        evidence = replays.setdefault((case["path"], mode), {})
                        evidence[profile.replace("-", "_")] = dict(
                            core=a["status"], bundled=b["status"], bundled_offset=b["offset"],
                            before=run.classify(case, a["status"]), after=run.classify(case, b["status"]))
        for (case, mode, packet), (a, _), (b, offset) in zip(batch, left, right, strict=True):
            row = dict(path=case["path"], mode=mode, locale=case["locale"],
                       core=a, bundled=b, before=run.classify(case, a), after=run.classify(case, b))
            if (case["path"], mode) in replays:
                row.update(replays[case["path"], mode])
            if scope == "providers":
                control = row.get("standard_source", row)
                if control["bundled"] == "limit-fuel":
                    control["bundled_offset"] = control.get("bundled_offset", offset)
                    profile = "standard-source-resume" if control is not row else "fuel-only"
                    replay = limits.measure(bundled, packet, profile, deadline)
                    if not replay["pauses"] or replay["first_pc"] != control["bundled_offset"]:
                        raise ValueError(f"first suspension changed: {case['path']} {mode}")
                    row["bundled_resume"] = replay
            yield row


def common_locales(tags, core, bundled, deadline, service="DateTimeFormat"):
    """Require each host to negotiate each requested locale."""
    supported = set()
    for tag in sorted(tags):
        base, _, extension = tag.partition("-u-")
        if extension and not extension.startswith(("ca-", "tz-", "nu-")):
            continue
        name = json.dumps(tag, ensure_ascii=True)
        checks = [
            f"Intl.{service}.supportedLocalesOf([{name}])[0] === {name}",
            f"new Intl.Locale({name}).baseName === {json.dumps(base)}",
        ]
        if extension.startswith("ca-"):
            calendar = json.dumps(extension[3:])
            checks.append(f"new Intl.DateTimeFormat({name}).resolvedOptions().calendar === {calendar}")
        if extension.startswith("nu-"):
            system = json.dumps(extension[3:])
            for formatter in ("NumberFormat", "DateTimeFormat"):
                checks.append(f"new Intl.{formatter}({name}).resolvedOptions().numberingSystem === {system}")
        if extension.startswith("tz-"):
            checks.append(f"new Intl.Locale({name}).toString() === {name}")
        script = ("if (!(" + " && ".join(checks) + ")) throw 1").encode()
        case = dict(flags=[], scope="intl", locale=[], path="locale-check.js")
        batch = [(case, "raw", run.packet(case, "raw", script, []))]
        for host in dict.fromkeys((core, bundled)):
            [(status, _)] = run.probe(host, batch, deadline)
            if status != "normal":
                if status.startswith(("runtime-", "unsupported-")):
                    break
                raise ValueError(f"locale negotiation failed: {tag} {status}")
        else:
            supported.add(tag)
    return supported


def compare_hosts(corpus, core, bundled, scope="intl", *, locale_required=False, partition=(0, 1)):
    if core.samefile(bundled):
        raise ValueError("expected distinct host executables")
    index = corpus / "cases.jsonl"
    with index.open(encoding="utf8") as source:
        expected = set()
        tags = set()
        for case in map(json.loads, source):
            if (selected_case(case, scope) and (not locale_required or case["locale"])
                    and any(run.partitions([(case,)], *partition))):
                expected.update((case["path"], mode) for mode in case["modes"])
                if locale_required:
                    tags.update(case["locale"])
    deadline = perf_counter() + 240
    profile = {}
    if locale_required:
        available = common_locales(tags, core, bundled, deadline)
        profile = dict(profile="locale-required", locales=sorted(available),
                       unavailable=sorted(tags - available))
        sources = run.linked_sources(corpus / "tests.tar.gz", index, locales=available)
        entries = (row for row in sources if row[0]["locale"])
    else:
        entries = run.linked_sources(corpus / "tests.tar.gz", index)
    supplemental = Counter()
    supplemental_losses = 0
    if scope == "providers":
        entries = run.partitions(entries, *partition)
    changes = Counter()
    outcomes = Counter()
    lost = 0
    for row in paired(entries, core, bundled, deadline, scope):
        expected.remove((row["path"], row["mode"]))
        changes[row["before"] + " -> " + row["after"]] += 1
        outcomes[row["after"]] += 1
        if row["before"].endswith("-match") and not row["after"].endswith("-match"):
            lost += 1
        if "standard_source" in row:
            extra = row["standard_source"]
            supplemental[extra["before"] + " -> " + extra["after"]] += 1
            if extra["before"].endswith("-match") and not extra["after"].endswith("-match"):
                supplemental_losses += 1
        if locale_required:
            row["profile"] = "locale-required"
        print(json.dumps(row))
    if expected or not changes:
        raise ValueError("incomplete paired comparison")
    if scope == "providers":
        profile.update(partition=partition, standard_source=supplemental,
                       standard_source_losses=supplemental_losses)
    print(json.dumps(dict(scope=scope, index=run.digest(index), core=run.digest(core),
                          bundled=run.digest(bundled), changes=changes,
                          modes=sum(outcomes.values()), outcomes=outcomes,
                          lost_matches=lost, **profile)), file=sys.stderr)
    if lost or supplemental_losses:
        raise SystemExit(1)
    if any(outcome in change for change in (*changes, *supplemental) for outcome in
           ("unrun", "timeout", "driver-error", "storage-error", "harness-error", "invalid-bytecode")):
        raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("corpus", type=Path)
    suite = parser.add_mutually_exclusive_group()
    suite.add_argument("--compare-core", type=Path, metavar="HOST",
                       help="compare all Intl modes using identical default-budget packets")
    suite.add_argument("--dates", action="store_true", help="measure Intl.DateTimeFormat")
    suite.add_argument("--plurals", action="store_true", help="measure Intl.PluralRules")
    suite.add_argument("--services", action="store_true",
                        help="measure Collator and NumberFormat separately from locale metadata")
    scope = parser.add_mutually_exclusive_group()
    for key, formatter in FORMATTERS.items():
        scope.add_argument("--" + key, dest="formatter", action="store_const",
                           const=key, help="measure Intl." + formatter)
    scope.add_argument("--providers", nargs=2, type=int, metavar=("PART", "COUNT"),
                       help="compare a partition of all Intl and Temporal modes")
    scope.add_argument("--temporal-suite", choices=("built-ins", "intl402"),
                        help="compare the selected Temporal directory with --compare-core")
    parser.add_argument("--negotiated-locales", action="store_true",
                        help="single-host formatter diagnostic using live locale lookup")
    parser.add_argument("--diagnose-fuel", action="store_true",
                        help="replay fuel limits separately without changing primary outcomes")
    parser.add_argument("--locale-required", action="store_true",
                        help="separate paired probe for modes with explicit locale requirements")
    args = parser.parse_args()
    selected_scope = args.formatter or args.temporal_suite or "intl"
    if args.providers:
        if not args.compare_core or not 0 <= args.providers[0] < args.providers[1]:
            parser.error("--providers requires --compare-core and a valid zero-based partition")
        selected_scope = "providers"
    if args.negotiated_locales and (args.compare_core or not args.formatter):
        parser.error("--negotiated-locales requires a single-host formatter scope")
    if args.locale_required and (not args.compare_core or
                                 not (args.formatter or selected_scope == "intl402")):
        parser.error("--locale-required requires a paired Intl service or Temporal Intl suite")
    if selected_scope != "intl" and (args.services or args.plurals or args.dates):
        parser.error("choose one suite")
    if args.temporal_suite and not args.compare_core:
        parser.error("--temporal-suite requires --compare-core")
    if args.compare_core:
        if args.diagnose_fuel:
            parser.error("paired runs use only primary budgets")
        return compare_hosts(args.corpus, args.compare_core.resolve(), args.host.resolve(),
                             selected_scope,
                             locale_required=args.locale_required, partition=args.providers or (0, 1))
    prefixes = ("test/intl402/Collator/", "test/intl402/NumberFormat/") if args.services else PREFIXES
    if args.dates:
        prefixes = ("test/intl402/DateTimeFormat/",)
    elif args.formatter:
        prefixes = (f"test/intl402/{FORMATTERS[args.formatter]}/",)
    elif args.plurals:
        prefixes = ("test/intl402/PluralRules/",)
    locales = frozenset((HERE.parent / "src/locales.txt").read_text(encoding="ascii").splitlines())
    if args.negotiated_locales:
        with (args.corpus / "cases.jsonl").open(encoding="utf8") as source:
            tags = {tag for case in map(json.loads, source) if selected_case(case, selected_scope)
                    for tag in case["locale"]}
        service = FORMATTERS[selected_scope]
        locales = common_locales(tags, args.host, args.host, perf_counter() + 60, service)
        print(json.dumps(dict(profile="standard-source-negotiated", service=service,
                              locales=sorted(locales), unavailable=sorted(tags - locales))), file=sys.stderr)
    entries = run.linked_sources(args.corpus / "tests.tar.gz", args.corpus / "cases.jsonl",
                                 locales=locales)
    selected = (entry for entry in entries if entry[0]["path"].startswith(prefixes))
    counts = Counter()
    for batch in batched(selected, 32):
        result = subprocess.run([args.host.resolve(), "--standard-source"],
                                input=b"".join(row[2] for row in batch),
                                check=True, stdout=subprocess.PIPE, timeout=60)
        for (case, mode, packet), line in zip(batch, result.stdout.splitlines(), strict=True):
            status = limits.unpack("standard-source", line.decode("ascii").split())["status"]
            outcome = run.classify(case, status)
            counts[outcome] += 1
            record = dict(path=case["path"], mode=mode, status=status, outcome=outcome)
            if args.diagnose_fuel and status == "limit-fuel":
                profile = "standard-source-resume"
                replay = subprocess.run([args.host.resolve(), "--" + profile], input=packet,
                                        check=True, stdout=subprocess.PIPE, timeout=60)
                stats = limits.unpack(profile, replay.stdout.decode("ascii").split())
                if stats["pauses"] == 0 or stats["first_pc"] != int(line.split()[1]):
                    raise ValueError("fuel replay did not reproduce the initial suspension")
                record["diagnostic"] = dict(stats, outcome=run.classify(case, stats["status"]))
            print(json.dumps(record))
    if not counts:
        raise ValueError("empty locale selection")
    print(json.dumps(counts, sort_keys=True), file=sys.stderr)


if __name__ == "__main__":
    main()
