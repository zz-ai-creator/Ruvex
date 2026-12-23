"""Run the pinned locale suites separately from the core acceptance ledger."""
import argparse
from collections import Counter
from itertools import batched
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/conformance"))
import limits
import run

PREFIXES = ("test/intl402/Intl/getCanonicalLocales/", "test/intl402/Locale/")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("corpus", type=Path)
    suite = parser.add_mutually_exclusive_group()
    suite.add_argument("--dates", action="store_true", help="measure Intl.DateTimeFormat")
    suite.add_argument("--plurals", action="store_true", help="measure Intl.PluralRules")
    suite.add_argument("--services", action="store_true",
                        help="measure Collator and NumberFormat separately from locale metadata")
    parser.add_argument("--diagnose-fuel", action="store_true",
                        help="replay fuel limits separately without changing primary outcomes")
    args = parser.parse_args()
    prefixes = ("test/intl402/Collator/", "test/intl402/NumberFormat/") if args.services else PREFIXES
    if args.dates:
        prefixes = ("test/intl402/DateTimeFormat/",)
    elif args.plurals:
        prefixes = ("test/intl402/PluralRules/",)
    locales = frozenset((HERE.parent / "src/locales.txt").read_text(encoding="ascii").splitlines())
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
