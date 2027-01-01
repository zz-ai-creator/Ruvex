import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import limits


class Replay(unittest.TestCase):
    def test_standard_source_replay_is_bounded_and_separate(self):
        fields = "normal 12 10 1 3 1000001 4096 0".split()
        for profile in ("standard-source", "helper-source"):
            with self.assertRaises(ValueError):
                limits.unpack(profile, fields)
            resume = profile + "-resume"
            self.assertEqual(limits.unpack(resume, fields)["used"], 1000001)
            with self.assertRaises(ValueError):
                limits.unpack(resume, "normal 12 10 8 3 8000001 4096 0".split())

    def test_resource_pressure_keeps_profiles_separate(self):
        def hit(status):
            return dict(status="limit-" + status, outcome="limit", profile="primary")

        def done(profile, used):
            return dict(profile=profile, used=used, peak=used // 10, outcome="execution-match")

        rows = [
            dict(attempts=[hit("fuel"), done("fuel-only", 2_000_000)]),
            dict(attempts=[hit("fuel"), hit("fuel"), done("long-fuel", 65_000_000)]),
            dict(attempts=[hit("work"), hit("fuel"), done("fuel-work", 3_000_000)]),
            dict(attempts=[hit("fuel"), hit("fuel")]),
        ]
        for row in rows:
            row["path"] = "test/built-ins/Array/prototype/sort/sample.js"
        result = limits.resource_pressure(rows)
        self.assertEqual(result["observed_limits"], {"limit-fuel": 3, "limit-work -> limit-fuel": 1})
        fuel = result["fuel_only_matches"]
        self.assertEqual((fuel["count"], fuel["p50"], fuel["p99"]), (2, 2_000_000, 65_000_000))
        self.assertEqual(fuel["by_family"], {
            "built-ins/Array": dict(count=2, total_steps=67_000_000,
                                    min_steps=2_000_000, peak_bytes=6_500_000)
        })
        self.assertEqual(fuel["within_slices"]["2"], 1)
        self.assertEqual(fuel["within_slices"]["128"], 2)
        self.assertEqual(limits.resource_pressure([])["fuel_only_matches"], {"count": 0})

    def replay(self, *statuses, case=None, pc=4):
        results = [dict(status=s, offset=4, first_pc=pc, pauses=1) for s in statuses]
        stream = iter(results)

        def measure_profile(host, packet, profile, deadline):
            return dict(next(stream), profile=profile)

        with patch.object(limits, "measure", side_effect=measure_profile) as measure:
            attempts = limits.inspect(case or {"phase": "positive"}, b"packet", "host", 0)
            return [c.args[2] for c in measure.call_args_list], limits.disposition(attempts)

    def test_paired_clock_keeps_primary_and_replay_checks(self):
        def check(output):
            proc = SimpleNamespace(stdout=output, stderr=b"")
            with patch.object(limits.subprocess, "run", return_value=proc) as command:
                rows = limits.paired_fuel({"phase": "positive"}, b"packet", "host", float("inf"))
                self.assertEqual(command.call_args.args[0], ["host", "--paired-fuel"])
                self.assertEqual(command.call_args.kwargs["input"], b"packet")
                return [a["profile"] for a in rows]

        primary = b"limit-fuel 31 40 5\n"
        short = b"normal 40 31 1 0 1000010 4096 0\n"
        self.assertEqual(check(b"normal 40 0 0\n"), ["primary"])
        self.assertEqual(check(primary + short), ["primary", "fuel-only"])
        self.assertEqual(check(primary + b"limit-fuel 35 31 63 0 64000000 4096 0\n"
                               + b"normal 99 31 64 0 64000005 4096 0\n"),
                         ["primary", "fuel-only", "long-fuel"])
        for invalid in (primary, primary + short.replace(b"31", b"33"), primary + short * 2,
                        b"normal 40 2 5\n" + short, b"normal 40\n", b"normal 40 1 1\n",
                        b"normal 40 1000001 0\n", b"normal 40 -1 0\n"):
            with self.assertRaises(ValueError):
                check(invalid)

    def test_follow_current_limit(self):
        self.assertEqual(self.replay("limit-fuel", "normal"),
                         (["primary", "fuel-only"], "supplemental-match"))
        self.assertEqual(self.replay("limit-fuel", "limit-fuel", "limit-fuel"),
                         (["primary", "fuel-only", "long-fuel"], "unresolved"))
        with self.assertRaises(ValueError):
            self.replay("limit-fuel", "normal", pc=5)

    def test_work_replay_uses_matching_suspension(self):
        rows = [dict(profile="primary", status="limit-work", offset=2),
                dict(profile="lookup-only", status="limit-fuel", offset=7),
                dict(profile="work-only", status="limit-fuel", offset=13),
                dict(profile="fuel-lookup", status="normal", pauses=1, first_pc=7),
                dict(profile="fuel-work", status="normal", pauses=2, first_pc=13)]

        def check(values):
            stream = iter(values)
            return limits.inspect({"phase": "positive"}, b"", None, 0, reader=lambda *_: next(stream))

        self.assertEqual(limits.disposition(check(rows)), "supplemental-match")
        for index, other_pc in ((3, 13), (4, 7)):
            for change in (dict(first_pc=other_pc), dict(pauses=0)):
                invalid = rows.copy()
                invalid[index] = dict(rows[index], **change)
                with self.assertRaisesRegex(ValueError, "first suspension changed"):
                    check(invalid)

    def test_source_limits(self):
        self.assertEqual(self.replay("limit-syntax", "normal", "normal")[0],
                         ["primary", "source-only", "standard-source"])
        self.assertEqual(self.replay("limit-syntax", "limit-compile", "normal", "normal")[0],
                         ["primary", "source-only", "source-functions", "standard-source"])
        self.assertEqual(self.replay("limit-helper", "limit-helper", "limit-helper", "normal"),
                         (["primary", "source-only", "source-functions", "standard-source"],
                          "supplemental-match"))
        self.assertEqual(self.replay("limit-syntax", "normal", "runtime-TypeError")[1],
                         "unexpected")

    def test_source_then_fuel(self):
        for status in ("limit-syntax", "limit-compile", "limit-helper"):
            self.assertEqual(self.replay(status, "limit-syntax", "limit-fuel", "normal"),
                             (["primary", "source-only", "standard-source", "standard-source-resume"],
                              "supplemental-match"))
            with self.assertRaisesRegex(ValueError, "first suspension changed"):
                self.replay(status, "limit-syntax", "limit-fuel", "normal", pc=99)
        self.assertEqual(self.replay("limit-syntax", "limit-compile", "limit-syntax",
                                     "limit-fuel", "limit-fuel")[1], "unresolved")

    def test_conflicting_results(self):
        self.assertEqual(self.replay("limit-work", "normal", "limit-work", "normal",
                                     "runtime-TypeError")[1], "unexpected")
        self.assertEqual(self.replay("runtime-TypeError", case={"phase": "runtime",
                                                                "error": "TypeError"})[1],
                         "primary-match")

    def test_invalid_counters(self):
        for reply in (b"normal 0 0 0 0 1 8388609 0", b"normal 0 1 0 0 1 0 0",
                      b"normal 0 1 1 0 1 0 0", b"normal 0 0 0 0 1000001 0 0"):
            with patch.object(limits.subprocess, "run", return_value=SimpleNamespace(
                    stdout=reply, stderr=b"")), self.assertRaises(ValueError):
                limits.measure("host", b"", "source-only", float("inf"))

    def test_reconstruct_counters_and_outcomes(self):
        case = {"phase": "positive"}
        primary = dict(profile="primary", status="limit-fuel", offset=4, outcome="limit")
        final = dict(profile="fuel-only", status="normal", offset=10, first_pc=4, pauses=1,
                     depth=1, used=1000003, peak=4096, collections=1, outcome="execution-match")
        self.assertEqual(limits.replay_attempts(case, [primary, final]), [primary, final])
        for invalid in [[], [primary], [primary, final, final],
                        [primary, dict(final, first_pc=5)], [primary, dict(final, used=42)],
                        [primary, dict(final, outcome="limit")], [primary, dict(final, pauses=True)]]:
            with self.assertRaises(ValueError):
                limits.replay_attempts(case, invalid)

    def test_non_intl_regressions_extend_the_edition_cohort_by_mode(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            index = root / "cases.jsonl"
            cases = [dict(path=str(i), scope=scope, modes=["strict", "sloppy"], phase="positive")
                     for i, scope in enumerate(("edition-review", "staging", "intl", "proposal"))]
            index.write_text("".join(json.dumps(c) + "\n" for c in cases))
            keys = [(c["path"], m) for c in cases for m in c["modes"]]
            results = dict.fromkeys(keys, "limit"), dict.fromkeys(keys, "limit-fuel")
            with patch.object(limits.run, "INDEX_DIGEST", limits.run.digest(index)), \
                    patch.object(limits.compare, "load", side_effect=lambda _: (results[0], results[1].copy())):
                def selected():
                    return set(limits.cohort(index, root, {"limit-fuel"}, (0, 1)))
                edition = {("0", "strict"), ("0", "sloppy")}
                self.assertEqual(selected(), edition)
                rows = [dict(path=c["path"], mode="strict", after="limit") for c in cases]
                (root / "trend.json").write_text(json.dumps(dict(delta=dict(regressions=rows))))
                self.assertEqual(selected(), edition | {("1", "strict"), ("3", "strict")})

    def test_work_recovery_requires_the_same_fuel_and_result(self):
        def attempt(profile, status, used, pauses):
            return dict(profile=profile, status=status, offset=13, first_pc=7 if pauses else 0,
                        pauses=pauses, used=used, outcome="limit" if status.startswith("limit-") else "execution-match")

        rows = [attempt("primary", "limit-work", 0, 0),
                attempt("lookup-only", "limit-fuel", 1000000, 0),
                attempt("work-only", "limit-fuel", 1000000, 0),
                attempt("fuel-lookup", "normal", 1150000, 1),
                attempt("fuel-work", "normal", 1150000, 1)]

        def check(attempts, historical="limit-work"):
            return limits.regression_evidence([dict(path="a", mode="strict", historical=historical, attempts=attempts,
                                                    disposition=limits.disposition(attempts))])

        self.assertEqual(check(rows), {
            "paths": {"fuel-lookup": 1}, "blocked": [], "clock_variations": [],
            "costs": [dict(path="a", mode="strict", profile="fuel-lookup",
                           used=1150000, pauses=1, excess_fuel=150000)]})
        storage = [attempt("primary", "limit-storage", 0, 0)]
        for previous in ("limit-work", "limit-fuel"):
            self.assertTrue(check(storage, previous)["blocked"])
            self.assertFalse(check(storage, previous)["costs"])
        self.assertEqual(check(storage, "limit-storage")["paths"], {"other-limit": 1})
        self.assertFalse(check([attempt("primary", "normal", 0, 0)])["costs"])
        fuel = check([rows[1] | {"profile": "primary"}, rows[3] | {"profile": "fuel-only"}])
        self.assertEqual(fuel["costs"][0]["excess_fuel"], 150000)
        self.assertEqual(fuel["costs"][0]["profile"], "fuel-only")
        for change in (dict(used=1150001), dict(first_pc=6), dict(offset=15), dict(pauses=2),
                       dict(status="limit-work", outcome="limit")):
            self.assertTrue(check(rows[:-1] + [dict(rows[-1], **change)])["blocked"])
        self.assertTrue(check(rows[:3] + [dict(rows[3], status="limit-work", outcome="limit"), rows[4]])["blocked"])
        self.assertEqual(fuel["paths"], {"fuel-only": 1})
        self.assertTrue(check([rows[1] | {"profile": "primary"}])["blocked"])
        self.assertEqual(check([attempt("primary", "normal", 0, 0)])["paths"], {"primary-retry": 1})

    def test_same_driver_replay_must_explain_changed_pause(self):
        primary = dict(profile="primary", status="normal", offset=33, outcome="execution-match")
        row = dict(path="a", mode="strict", historical="limit-fuel", attempts=[primary],
                   disposition="primary-match")

        def check():
            return limits.regression_evidence([row], {("a", "strict"): 11})

        primary.update(clock_reads=5, clock_range_ms=0)
        self.assertTrue(check()["blocked"])
        primary.update(clock_range_ms=101)
        self.assertEqual(check()["paths"], {"primary-retry": 1})
        self.assertEqual(check()["clock_variations"][0]["original_offset"], 11)
        self.assertEqual(limits.replay_attempts({"phase": "positive"}, [primary]), [primary])
        with self.assertRaises(ValueError):
            limits.replay_attempts({"phase": "positive"}, [dict(primary, clock_reads=True)])
        row["historical"] = "limit-work"
        self.assertTrue(check()["blocked"])
        primary.update(status="limit-work", outcome="limit")
        self.assertEqual(check()["blocked"][0]["offset"], 33)

    def test_verified_merge(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            host = root / "host"
            host.write_bytes(b"host")
            (root / "summary.json").write_text('{"driver":"old"}')
            (root / "ledger.jsonl").write_bytes(b"history")
            case = dict(path="test/a.js", phase="positive")
            pending = {("test/a.js", "strict"): "limit-storage"}
            statuses = {"limit-storage"}
            packet = [(case, "strict", b"source")]
            parts = [root / "p0", root / "p1"]
            def select(index, baseline, requested, part):
                return dict(pending) if any(limits.run.partitions(packet, *part)) else {}

            def merge(name, paths):
                return limits.merge(None, None, root, host, root / name, statuses, paths)

            with patch.object(limits, "cohort", side_effect=select), \
                    patch.object(limits.run, "linked_sources", return_value=packet), \
                    patch.object(limits, "measure", return_value=dict(
                        profile="primary", status="normal", offset=7)):
                for i, part in enumerate(parts):
                    limits.audit(None, None, root, host, part, statuses, (i, 2))
                result = merge("good", parts[::-1])
                self.assertEqual(result["dispositions"], {"primary-match": 1})
                self.assertEqual(result["conformance"], "not-evaluated")
                for paths in (parts[:1], [parts[0], parts[0]], []):
                    with self.assertRaises(ValueError):
                        merge("missing", paths)
                with patch.object(limits.run, "linked_sources", return_value=[(case, "strict", b"other")]):
                    with self.assertRaises(ValueError):
                        merge("wrong-packet", parts)
                host.write_bytes(b"new")
                with self.assertRaises(ValueError):
                    merge("wrong-host", parts)
                host.write_bytes(b"host")
                (parts[0] / "diagnostics.jsonl").write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    merge("tampered", parts)

    def test_bounded_replay_preserves_order_and_fails_closed(self):
        entries = [(dict(path=str(i)), "strict", bytes([i])) for i in range(24)]
        expected = {(c["path"], m): "limit-fuel" for c, m, _ in entries}
        for jobs in (1, 4, 8):
            with patch.object(limits, "paired_fuel", side_effect=lambda c, p, h, d: p):
                pending = expected.copy()
                result = list(limits.replay_selected(entries, pending, None, 0, jobs))
                self.assertFalse(pending)
                self.assertEqual([r[0] for r in result], list(expected))
                self.assertEqual([r[3] for r in result], [e[2] for e in entries])
        for jobs in (0, 9):
            with self.assertRaises(ValueError):
                list(limits.replay_selected([], {}, None, 0, jobs))
        with patch.object(limits, "paired_fuel", side_effect=TimeoutError("probe")):
            with self.assertRaises(TimeoutError):
                list(limits.replay_selected(entries, expected.copy(), None, 0, 2))
