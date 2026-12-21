import unittest

import edition


class EditionTests(unittest.TestCase):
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

    def test_only_reviewed_accessors_have_a_version_conflict(self):
        for getter in ("byteLength", "byteOffset", "getInt8"):
            path = f"test/built-ins/DataView/prototype/{getter}/detached-buffer.js"
            group = edition.bucket(dict(path=path, scope="edition-review", features=[]))
            self.assertEqual(group, "pending-review" if getter == "getInt8" else "mixed-edition")

    def test_legacy_caller_does_not_hide_other_function_tests(self):
        for number in (75, 76, 79):
            path = f"test/built-ins/Function/15.3.5.4_2-{number}gs.js"
            group = edition.bucket(dict(path=path, scope="edition-review", features=[]))
            self.assertEqual(group, "pending-review" if number == 76 else "legacy-caller")

    def test_promise_identity_conflict_keeps_the_original_scores(self):
        for name in ("avoids-wrap", "avoids-wrap-for-subclass", "return-value"):
            path = f"test/built-ins/Promise/try/{name}.js"
            case = dict(path=path, scope="edition-review", features=["promise-try"],
                        modes=["strict", "sloppy"])
            result = edition.report([case], {(path, m): "mismatch" for m in case["modes"]})
            group = "pending-review" if name == "return-value" else "mixed-edition"
            self.assertEqual(result["groups"][group], {"mismatch": 2})
            self.assertEqual(result["original_review"], {"mismatch": 2})
