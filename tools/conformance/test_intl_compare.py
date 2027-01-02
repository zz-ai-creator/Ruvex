import unittest

from intl_compare import (compare_primary, helper_transitions, primary_failures,
                          regression_keys, verify_split)
import trend


class IntlComparison(unittest.TestCase):
    def test_split_preserves_losses_and_resource_failures_in_every_scope(self):
        keys = [(str(i), "strict") for i in range(6)]
        old = dict.fromkeys(keys, "unsupported")
        old[keys[1]] = "execution-match"
        new = dict(zip(keys, ("mismatch", "mismatch", "limit", "driver-error",
                              "mismatch", "limit"), strict=True))
        delta = trend.compare.diff(old, new)
        scopes = dict.fromkeys(keys, "intl")
        scopes[keys[4]] = "edition-review"
        scopes[keys[5]] = "staging"
        core, assigned = trend.split_regressions(delta["regressions"], scopes)
        self.assertEqual(assigned, delta["regressions"][:1])
        self.assertEqual(core, delta["regressions"][1:])
        self.assertEqual(delta["lost_matches"], 1)
        with self.assertRaises(ValueError):
            verify_split(delta, scopes)
        delta.update(intl_gate_count=1, blocking_count=5, deferred_count=0)
        self.assertEqual(verify_split(delta, scopes), {keys[0]})
        for change in (dict(blocking_count=4), dict(deferred_count=1), dict(intl_gate_count=0)):
            with self.assertRaises(ValueError):
                verify_split(dict(delta, **change), scopes)

    def test_extension_owns_the_whole_intl_scope_and_only_primary_counts(self):
        ok = dict(status="normal", outcome="execution-match")
        missing = dict(status="unsupported-runtime", outcome="unsupported")
        paused = dict(status="limit-fuel", outcome="limit", resume=ok)
        rows = [dict(path=str(i), mode="strict", icu_only=a, primary=b, bounded=ok)
                for i, (a, b) in enumerate(((ok, ok), (missing, ok), (missing, paused),
                                            (paused, ok), (ok, paused), (paused, paused)))]
        self.assertEqual(list(primary_failures(rows)), [(str(i), "strict") for i in range(2, 6)])

    def test_helper_recovery_tracks_runtime_errors_by_mode(self):
        a, b, c = ("a", "strict"), ("a", "sloppy"), ("b", "strict")
        frozen = {a: ["limit", "limit-helper"], b: ["limit", "limit-fuel"],
                  c: ["limit", "limit-helper"]}
        details = {a: "runtime-ReferenceError", b: "normal", c: "normal"}
        self.assertEqual(helper_transitions({a, b, c}, details, frozen),
                         {"runtime-ReferenceError": 1, "normal": 1})

    def test_regression_matrix_must_match_primary_ledger(self):
        outcomes = {("a", "strict"): "mismatch", ("a", "sloppy"): "limit"}
        row = dict(path="a", mode="strict", before="unsupported", after="mismatch")
        loss = dict(row, mode="sloppy", before="execution-match", after="limit")
        delta = dict(total=2, regressions=[row, loss], lost_matches=1, new_faults={"mismatch": 1})
        self.assertEqual(regression_keys(outcomes, delta), set(outcomes))
        for rows in ([row], [loss], [row, row], [dict(row, mode="sloppy"), loss],
                     [dict(row, before="limit"), loss], [dict(row, path="b"), loss]):
            with self.assertRaises(ValueError):
                regression_keys(outcomes, dict(delta, regressions=rows))

    def test_both_hosts_must_independently_keep_core_matches(self):
        key = ("a", "strict")
        core = {key: "execution-match"}
        ok = dict(status="normal", outcome="execution-match")
        paused = dict(status="limit-fuel", outcome="limit", resume=dict(status="normal"))
        missing = dict(status="unsupported-runtime", outcome="unsupported")

        def check(isolated, full):
            row = dict(path="a", mode="strict", primary=full, icu_only=isolated)
            return compare_primary(core, set(), [row], {}, paired=True)[1]

        self.assertEqual(check(ok, ok), [])
        for isolated, full in ((paused, ok), (missing, ok), (ok, paused)):
            self.assertEqual(check(isolated, full), [key])
        for invalid in ({}, dict(paused, outcome="execution-match"), dict(ok, status="timeout")):
            with self.assertRaises(ValueError):
                check(invalid, ok)

    def test_diagnostics_cannot_replace_primary_matches(self):
        core = {("a", "strict"): "execution-match", ("a", "sloppy"): "mismatch"}
        rows = [dict(path="a", mode="strict", primary=dict(status="limit-fuel", outcome="limit"),
                     resumed_outcome="execution-match"),
                dict(path="a", mode="sloppy", primary=dict(status="normal", outcome="execution-match"))]
        details = {("a", "sloppy"): "runtime-ReferenceError"}
        groups, lost = compare_primary(core, {("a", "sloppy")}, rows, details)
        self.assertEqual(lost, [("a", "strict")])
        self.assertEqual(groups["mismatch", "runtime-ReferenceError", "unmeasured", "normal"], 1)
        split = dict(rows[0], primary=dict(status="limit-helper", outcome="limit"),
                     bounded=dict(outcome="execution-match"))
        for bad in ([split, rows[1]], rows[:1], rows * 2, [dict(rows[0], path="b"), rows[1]],
                    [dict(rows[0], primary=dict(status="limit-fuel", outcome="execution-match")), rows[1]]):
            with self.assertRaises(ValueError):
                compare_primary(core, set(), bad, details)
