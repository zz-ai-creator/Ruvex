import unittest

import edition


class EditionTests(unittest.TestCase):
    def test_temporal_partitions_preserve_original_scopes(self):
        cases = [dict(path=str(i), features=features, scope=scope, modes=["strict"])
                 for i, (scope, features) in enumerate([
                     ("edition-review", ["Temporal"]), ("edition-review", []),
                     ("intl", ["Temporal", "Intl.DateTimeFormat"]), ("intl", []),
                     ("staging", ["Temporal"])])]
        rows = {(case["path"], "strict"): "mismatch" for case in cases}
        result = edition.report(cases, rows)
        self.assertEqual(result["feature_partitions"], {
            key: {"mismatch": 1} for key in ("edition-review-temporal",
                "edition-review-other", "intl-temporal", "intl-other", "staging")})
        self.assertEqual(result["original_review"], {"mismatch": 2})
        self.assertEqual(result["total"], 5)

    def test_preserves_all_modes_and_outcomes(self):
        cases = [
            dict(path=path, features=[feature], scope=scope, modes=["strict", "sloppy"])
            for path, feature, scope in [
                ("a", "iterator-includes", "edition-review"),
                ("b", "iterator-chunking", "edition-review"),
                ("c", "iterator-includes", "staging"),
                ("d", "iterator-helpers", "edition-review"),
                ("test/built-ins/Iterator/prototype/drop/limit-rangeerror.js",
                 "iterator-helpers", "edition-review"),
            ]
        ]
        rows = {(c["path"], m): "mismatch" if m == "strict" else "execution-match"
                for c in cases for m in c["modes"]}
        result = edition.report(cases, rows)
        self.assertEqual(result["total"], 10)
        self.assertEqual(result["original_review"], {"mismatch": 4, "execution-match": 4})
        for group, count in [("staging", 1), ("extension", 2), ("mixed-edition", 1),
                             ("pending-review", 1)]:
            self.assertEqual(result["groups"][group], {"mismatch": count, "execution-match": count})
        for incomplete in (cases[:-1], cases + cases[:1]):
            with self.assertRaises(ValueError):
                edition.report(incomplete, rows)

    def test_rule_breakdown_retains_failures_and_excludes_staging(self):
        cases = [
            dict(path=path, scope="edition-review", features=[], modes=["strict", "sloppy"])
            for path in edition.REVIEW_RULES
        ]
        rows = {(case["path"], mode): outcome for case in cases
                for mode, outcome in (("strict", "mismatch"), ("sloppy", "execution-match"))}
        next(c for c in cases if c["path"] in edition.LEGACY_CALLER)["scope"] = "staging"
        result = edition.report(cases, rows)
        for rule, count in [("non-strict-caller", 22), ("iterator-limit", 6),
                            ("data-view-bounds", 6), ("singleton-sort", 1),
                            ("promise-try-wrapping", 2)]:
            self.assertEqual(result["reviewed_rules"][rule],
                             {"mismatch": count, "execution-match": count})
        self.assertEqual(result["original_review"]["mismatch"], 37)

    def test_only_reviewed_accessors_have_a_version_conflict(self):
        for getter in ("byteLength", "byteOffset", "getInt8"):
            path = f"test/built-ins/DataView/prototype/{getter}/detached-buffer.js"
            group = edition.bucket(dict(path=path, scope="edition-review", features=[]))
            self.assertEqual(group, "pending-review" if getter == "getInt8" else "mixed-edition")

    def test_legacy_caller_does_not_hide_other_function_tests(self):
        for number in (74, 75, 76, 79, 93, 94):
            path = f"test/built-ins/Function/15.3.5.4_2-{number}gs.js"
            group = edition.bucket(dict(path=path, scope="edition-review", features=[]))
            self.assertEqual(group, "pending-review" if number in (74, 94) else "legacy-caller")

    def test_promise_identity_conflict_keeps_the_original_scores(self):
        for name in ("avoids-wrap", "avoids-wrap-for-subclass", "return-value"):
            path = f"test/built-ins/Promise/try/{name}.js"
            case = dict(path=path, scope="edition-review", features=["promise-try"],
                        modes=["strict", "sloppy"])
            result = edition.report([case], {(path, m): "mismatch" for m in case["modes"]})
            group = "pending-review" if name == "return-value" else "mixed-edition"
            self.assertEqual(result["groups"][group], {"mismatch": 2})
            self.assertEqual(result["original_review"], {"mismatch": 2})
